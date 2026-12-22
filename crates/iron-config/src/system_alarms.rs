use crate::model::{historian_full_alarm, historian_full_tag, AlarmInfo, Project, HISTORIAN_FULL_ALARM, SYSTEM_ALARM_PRIORITY};
use iron_domain::alarm::AlarmKey;
use iron_domain::path::{CommandPath, TagPath};
use iron_domain::rule::RulePath;

pub const CORRECTION_ALARM: &str = "correction";
pub const CORRECTION_TAG_PREFIX: &str = "_iron.server.commands";
pub const RULE_ALARM: &str = "failed";
pub const BLIND_ALARM: &str = "blind";
pub const RULE_TAG_PREFIX: &str = "_iron.server.rules";

#[must_use]
pub fn correction_alarm(command: &str) -> Option<AlarmKey> {
    key(CORRECTION_TAG_PREFIX, command, CORRECTION_ALARM)
}

#[must_use]
pub fn rule_alarm(rule: &str) -> Option<AlarmKey> {
    key(RULE_TAG_PREFIX, rule, RULE_ALARM)
}

#[must_use]
pub fn blind_alarm() -> Option<AlarmKey> {
    Some(AlarmKey { tag: TagPath::parse(RULE_TAG_PREFIX).ok()?, alarm: BLIND_ALARM.to_string() })
}

fn key(prefix: &str, of: &str, alarm: &str) -> Option<AlarmKey> {
    Some(AlarmKey { tag: TagPath::parse(&format!("{prefix}.{of}")).ok()?, alarm: alarm.to_string() })
}

#[must_use]
pub fn system_alarms(project: &Project) -> Vec<(AlarmKey, AlarmInfo)> {
    let full = AlarmKey { tag: historian_full_tag(), alarm: HISTORIAN_FULL_ALARM.to_string() };
    let of_command = project.commands.iter().flat_map(|(path, command)| {
        let correction = correction_alarm(path.as_str()).map(|key| (key, correction_info(path)));
        let rules = command.rules.iter().filter_map(|rule| {
            let rule = RulePath::new(path, &rule.name);
            Some((rule_alarm(&rule.to_string())?, rule_info(&rule)))
        });
        correction.into_iter().chain(rules)
    });
    let has_rules = project.commands.values().any(|command| !command.rules.is_empty());
    let blind = blind_alarm().filter(|_| has_rules).map(|key| (key, blind_info()));
    std::iter::once((full, historian_full_alarm())).chain(blind).chain(of_command).collect()
}

fn correction_info(command: &CommandPath) -> AlarmInfo {
    AlarmInfo {
        priority: SYSTEM_ALARM_PRIORITY,
        message: format!("A result for {command} arrived after its outcome was recorded; the command journal was corrected"),
        suppressed_when: None,
        cause: Some("The edge reported a result after the Command Service had recorded the command as outcome unknown, or contradicted an authoritative EXPIRED: the link or the edge was slow or failed while the command was in flight.".to_string()),
        consequence: Some("What the operator was told about this command was incomplete: the write may have happened when the screen said its outcome was unknown.".to_string()),
        operator_action: Some(format!("Read the command's record in the command journal, check the process, and decide whether {command} needs to be issued again.")),
        adjustable: false,
    }
}

fn rule_info(rule: &RulePath) -> AlarmInfo {
    AlarmInfo {
        priority: SYSTEM_ALARM_PRIORITY,
        message: format!("The rule {rule} acted, but its command did not take effect"),
        suppressed_when: None,
        cause: Some("The command was refused by a check, expired, failed, or ended with its outcome unknown; its record in the command journal names the reason.".to_string()),
        consequence: Some("The equipment may not be where the rule wants it. The rule does not retry: it acts again only at its next change.".to_string()),
        operator_action: Some(format!("Check the equipment and move it by hand if needed: put the rule in manual, then send {}.", rule.command)),
        adjustable: false,
    }
}

fn blind_info() -> AlarmInfo {
    AlarmInfo {
        priority: SYSTEM_ALARM_PRIORITY,
        message: "Rules cannot act: what they need to decide has been unreadable for minutes".to_string(),
        suppressed_when: None,
        cause: Some("A tag in a rule's condition, or the feedback a rule waits for after a start, is not GOOD: a failed sensor, device, or link. For a schedule: the server's clock is not trusted or its time zone is unknown. The server's log names the rules.".to_string()),
        consequence: Some("These rules send nothing until they can see again, whatever happens in the process.".to_string()),
        operator_action: Some("Look for tags that are not GOOD, watch the process by hand, and put the rules in manual while repairing.".to_string()),
        adjustable: false,
    }
}
