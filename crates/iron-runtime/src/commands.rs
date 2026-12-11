use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use iron_command::{Commander, Definition, Journal, Settings};
use iron_config::model::{AlarmInfo, Connection, Project, Source};
use iron_domain::command::grace;
use iron_domain::path::{CommandPath, TagPath};
use iron_domain::time::Millis;
use iron_domain::transport::DEFAULT_HEARTBEAT_INTERVAL;
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage};
use iron_domain::Sample;
use iron_drivers::modbus::Tcp;
use iron_edge::{Commands, EdgeConfig, ModbusPlan, Plan};
use iron_server::Server;
use iron_transport::{Clock, CommandSender, EdgeConnector};
use tokio::task::JoinHandle;

use crate::automation::Automation;
use crate::subsystem::Subsystem;
use crate::{Error, CLOSE_GRACE};

pub const COMMAND_JOURNAL_FILE: &str = "commands.db";
pub const RESULT_RETENTION: Millis = Millis::from_mins(10);
pub const CORRECTION_ALARM: &str = "correction";
pub const CORRECTION_PRIORITY: u8 = 1;
pub const CORRECTION_TAG_PREFIX: &str = "_iron.server.commands";

fn command_service(mut task: JoinHandle<()>, inbox_held_open: Commander, automation: Automation) -> Subsystem {
    Subsystem::spawn("commands", CLOSE_GRACE, move |stop| async move {
        let _inbox_held_open = inbox_held_open;
        tokio::select! {
            () = stop.asked() => {}
            () = automation.run() => {}
            ended = &mut task => return ended.map_err(|e| e.to_string()),
        }
        task.abort();
        let _ = task.await;
        Ok(())
    })
}

pub struct Wired {
    pub edge: iron_edge::Running,
    pub beside: Router,
    pub service: Subsystem,
    pub recovered: Vec<String>,
}

fn connection_of(project: &Project, source: &Source) -> Connection {
    match source {
        Source::Modbus(m) => project.connections.get(m.host.as_str()).cloned().unwrap_or_else(|| Connection::literal(&m.host)),
        Source::Sim(_) | Source::Unsupported(_) => Connection::literal("localhost"),
    }
}

#[must_use]
pub fn definitions(project: &Project) -> BTreeMap<CommandPath, Definition> {
    project
        .commands
        .iter()
        .map(|(path, c)| {
            let connection = connection_of(project, &c.target);
            let grace = grace(DEFAULT_HEARTBEAT_INTERVAL, connection.timeout, connection.retries);
            (
                path.clone(),
                Definition {
                    unit: c.unit.clone(),
                    description: c.description.clone(),
                    protection: c.protection.clone(),
                    rules: c.rules.clone(),
                    ..Definition::new(c.def.clone(), grace)
                },
            )
        })
        .collect()
}

#[must_use]
pub fn longest_window(definitions: &BTreeMap<CommandPath, Definition>) -> Millis {
    definitions.values().map(|d| d.def.window(d.grace)).max().unwrap_or(Millis::ZERO)
}

#[must_use]
pub fn correction_alarm_tag(command: &str) -> Option<TagPath> {
    TagPath::parse(&format!("{CORRECTION_TAG_PREFIX}.{command}")).ok()
}

fn correction_alarm_info(command: &CommandPath) -> AlarmInfo {
    AlarmInfo {
        priority: CORRECTION_PRIORITY,
        message: format!("A result for {command} arrived after its outcome was recorded; the command journal was corrected"),
        suppressed_when: None,
        cause: Some("The edge reported a result after the Command Service had recorded the command as outcome unknown, or contradicted an authoritative EXPIRED: the link or the edge was slow or failed while the command was in flight.".to_string()),
        consequence: Some("What the operator was told about this command was incomplete: the write may have happened when the screen said its outcome was unknown.".to_string()),
        operator_action: Some(format!("Read the command's record in the command journal, check the process, and decide whether {command} needs to be issued again.")),
        adjustable: false,
    }
}

fn register_correction_alarms(server: &Arc<Server>, project: &Project) -> Result<(), Error> {
    let mut journal = server.journal();
    for path in project.commands.keys() {
        let Some(tag) = correction_alarm_tag(path.as_str()) else { continue };
        journal
            .add_system_alarm(&tag, CORRECTION_ALARM, correction_alarm_info(path))
            .map_err(|e| Error::Refused(format!("cannot register the correction alarm of {path}: {e}")))?;
    }
    Ok(())
}

fn correction_notice(server: &Arc<Server>, clock: Arc<dyn Clock>) -> iron_command::CorrectionNotice {
    let server = Arc::downgrade(server);
    Arc::new(move |entry: &iron_command::Entry| {
        let (Some(server), Some(tag)) = (server.upgrade(), correction_alarm_tag(&entry.request.command)) else { return };
        let now = clock.now();
        let raised = [AlarmTransition::Active, AlarmTransition::Rtn]
            .into_iter()
            .enumerate()
            .map(|(i, transition)| {
                let ts = now.saturating_add(Millis::from_ms(i64::try_from(i).unwrap_or(0)));
                DataMessage::Alarm(AlarmEvent { tag: tag.clone(), alarm: CORRECTION_ALARM.to_string(), transition, ts })
            })
            .collect::<Vec<_>>();
        drop(tokio::task::spawn_blocking(move || server.ingest_own(&raised)));
    })
}

pub struct Wiring<'a> {
    pub simulated: bool,
    pub project: &'a Project,
    pub hash: &'a str,
    pub dir: &'a Path,
    pub server: &'a Arc<Server>,
    pub clock: Arc<dyn Clock>,
    pub site_zone: fn() -> Option<jiff::tz::TimeZone>,
}

pub fn wire(wiring: &Wiring<'_>, plan: Plan, config: EdgeConfig, edges: EdgeConnector, sender: CommandSender) -> Result<Wired, Error> {
    let definitions = definitions(wiring.project);
    let dial = |m: &ModbusPlan| Tcp { host: m.host.clone(), port: m.port };
    let refused = |e: &dyn std::fmt::Display| Error::Refused(e.to_string());
    let path = wiring.dir.join(COMMAND_JOURNAL_FILE);
    let journal = Journal::open(&path).map_err(|e| Error::Refused(format!("cannot open {}: {e}", path.display())))?;
    let commands = Commands::from_project(wiring.project, &config, wiring.simulated);
    let edge =
        iron_edge::start_commanding(plan, config, wiring.project, &commands, wiring.clock.clone(), dial, edges).map_err(|e| refused(&e))?;
    let server = Arc::downgrade(wiring.server);
    let current: iron_command::FeedbackSource = Arc::new(move |tag: &str| {
        let state = server.upgrade()?.current(tag)?;
        state.value.map(|value| Sample { value, quality: state.quality })
    });
    let settings = Settings { config_hash: wiring.hash.to_string(), retention: RESULT_RETENTION };
    register_correction_alarms(wiring.server, wiring.project)?;
    let notice = correction_notice(wiring.server, wiring.clock.clone());
    let running = iron_command::start(definitions, journal, sender, wiring.clock.clone(), current.clone(), notice, settings)
        .map_err(|e| Error::Refused(format!("cannot start the Command Service: {e}")))?;
    let automation = Automation::new(running.commander.clone(), current, wiring.clock.clone(), wiring.site_zone);
    let service = command_service(running.task, running.commander.clone(), automation);
    let beside = iron_command::router(running.commander);
    Ok(Wired { edge, beside, service, recovered: running.recovered })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use iron_transport::{in_process, Bus, Config, SystemClock};

    use super::*;
    use crate::subsystem::Subsystems;

    #[tokio::test]
    async fn req_dep_018_the_command_service_runs_until_asked_after_http_drops_its_commander() {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let Bus { commands, edges, .. } = in_process(Config::new("site", "h", Vec::new()), clock.clone()).unwrap();
        let settings = Settings { config_hash: "h".to_string(), retention: RESULT_RETENTION };
        let feedback: iron_command::FeedbackSource = Arc::new(|_: &str| None);
        let notice: iron_command::CorrectionNotice = Arc::new(|_: &iron_command::Entry| {});
        let running = iron_command::start(
            BTreeMap::new(),
            Journal::open_in_memory().unwrap(),
            commands,
            clock.clone(),
            feedback.clone(),
            notice,
            settings,
        )
        .unwrap();
        let automation = Automation::new(running.commander.clone(), feedback, clock, || None);
        let mut subsystems = Subsystems::default();
        subsystems.register(command_service(running.task, running.commander.clone(), automation));
        drop(running.commander);
        let stopped = subsystems.run_until(tokio::time::sleep(Duration::from_millis(200))).await;
        assert_eq!(stopped, Ok(()), "the service ended before it was asked to stop");
        drop(edges);
    }
}
