#![cfg(unix)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{add_user, eventually, fixture, get_as, known, login, options, plant, start, Fixture, NOTIFICATIONS, NOTIFY_TAGS};
use iron_command::journal::NewCommand;
use iron_command::{Journal, ManualChange};
use iron_domain::auth::Role;
use iron_domain::path::TagPath;
use iron_domain::time::Timestamp;
use iron_domain::transport::{DataMessage, SampleMessage};
use iron_domain::{Quality, Value};
use iron_edge::buffer::Changes;
use iron_edge::store::{Batch, Store as BufferStore};
use iron_runtime::backup::{restore, save, Buffer, Restored, Saved};
use iron_runtime::{Error, Secret};
use iron_testkit::store::{single_i64, texts};
use iron_testkit::telegram::FakeTelegram;
use iron_testkit::time::ms;
use sha2::{Digest, Sha256};

const SAMPLES: &str = "SELECT t.path || ' ' || s.ts FROM samples s JOIN tags t ON t.id = s.tag_id";
const STORES: [&str; 5] = ["historian.db", "alarms.db", "buffer.db", "commands.db", "auth.db"];

fn save_now(file: &Path, data: &Path) -> Result<Saved, Error> {
    save(file, Some(data), false, &mut |_| {})
}

fn restore_now(file: &Path, data: &Path) -> Result<Restored, Error> {
    restore(file, Some(data), None, &mut |_| {})
}

fn refusal<T>(result: Result<T, Error>) -> String {
    result.map(|_| ()).expect_err("expected a refusal").to_string()
}

fn set(path: &Path, sql: &str) -> BTreeSet<String> {
    texts(path, sql).into_iter().collect()
}

fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(tree(&path));
        } else {
            found.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
    found
}

fn beside(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(dir.parent().unwrap()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

async fn ran_for_a_moment(f: &Fixture) {
    let site = start(f).await;
    known(site.address, "plant.level").await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    site.shutdown().await.unwrap();
}

fn repacked(file: &Path, to: &Path, edit: impl Fn(&str, &mut Vec<u8>)) {
    repacked_without(file, to, None, edit);
}

fn repacked_without(file: &Path, to: &Path, left_out: Option<&str>, edit: impl Fn(&str, &mut Vec<u8>)) {
    let mut archive = tar::Archive::new(std::fs::File::open(file).unwrap());
    let mut out = tar::Builder::new(std::fs::File::create(to).unwrap());
    let mut sums = String::new();
    for entry in archive.entries().unwrap() {
        let mut entry = entry.unwrap();
        let name = entry.path().unwrap().to_string_lossy().into_owned();
        if left_out == Some(name.as_str()) {
            continue;
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if name == "SHA256SUMS" {
            bytes = sums.clone().into_bytes();
        }
        edit(&name, &mut bytes);
        let sum: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        sums.push_str(&format!("{sum}  {name}\n"));
        let mut header = tar::Header::new_ustar();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o600);
        out.append_data(&mut header, &name, bytes.as_slice()).unwrap();
    }
    out.into_inner().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_007_a_backup_under_load_loses_no_stored_sample_and_its_gap_starts_where_the_buffer_ends() {
    let tags: String = (0..80)
        .map(|n| format!("  t{n:02}:\n    source: sim://sine:0:100:3s\n    type: float64\n    unit: \"%\"\n    scan_rate: 100ms\n    range: [0, 100]\n"))
        .collect();
    let f = fixture("backup-load", &[("config/tags/plant.yaml", &format!("plant:\n{tags}"))]);
    let site = start(&f).await;
    known(site.address, "plant.t00").await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let live = f.data.join("historian.db");
    let mut restored = Vec::new();
    for round in 0..8 {
        let before = set(&live, SAMPLES);
        let (file, data) = (f.root.join(&format!("round {round}.tar")), f.data.clone());
        let saving = file.clone();
        let saved = tokio::task::spawn_blocking(move || save_now(&saving, &data)).await.unwrap().unwrap();
        assert!(!saved.without_buffer, "{saved}");
        assert!(saved.left_out.is_empty(), "{saved}");
        let dir = f.root.join(&format!("restored {round}"));
        restore_now(&file, &dir).unwrap();
        restored.push((dir, before));
        tokio::time::sleep(Duration::from_millis(130)).await;
    }
    site.shutdown().await.unwrap();
    let everything = set(&live, SAMPLES);
    for (dir, before) in restored {
        let history = set(&dir.join("historian.db"), SAMPLES);
        assert!(before.is_subset(&history), "{} stored samples are missing in {}", before.difference(&history).count(), dir.display());
        let buffer = dir.join("buffer.db");
        let waiting = set(&buffer, "SELECT tag || ' ' || ts FROM messages WHERE kind = 0");
        let covered = single_i64(&buffer, "SELECT covered_until FROM state");
        assert_eq!(single_i64(&buffer, "SELECT clean FROM state"), 0, "a restored site always reports that alarm events may be lost");
        let owed = everything.iter().filter(|s| s.rsplit(' ').next().unwrap().parse::<i64>().unwrap() <= covered);
        let lost: Vec<_> = owed.filter(|s| !history.contains(*s) && !waiting.contains(*s)).collect();
        assert!(lost.is_empty(), "{} samples before the gap are in neither store: {:?}", lost.len(), lost.first());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_008_009_a_restore_brings_the_site_back_and_keeps_the_data_it_replaces() {
    let f = plant("backup restore");
    add_user(&f, "anna", Role::Operator);
    let site = start(&f).await;
    let a = site.address;
    known(a, "plant.level").await;
    let cookie = login(a, "anna").await;
    let file = f.root.join("farm backup.tar");
    let running = refusal(restore_now(&f.root.join("nothing.tar"), &f.data));
    assert!(running.contains("cannot read") && running.contains("nothing.tar"), "{running}");
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let saved = save_now(&file, &f.data).unwrap();
    let hash = site.config_hash.clone();
    assert_eq!((saved.site.as_deref(), saved.config_hash.as_deref()), (Some("plant"), Some(hash.as_str())));
    let shown = saved.to_string();
    assert!(shown.contains("config/ is text you keep in Git") && shown.contains("iron restore '"), "{shown}");
    let refused = refusal(restore_now(&file, &f.data));
    assert!(refused.contains("a site is running") && refused.contains("Ctrl-C"), "{refused}");
    let history = set(&f.data.join("historian.db"), SAMPLES);
    assert_eq!(get_as(a, &cookie, "/api/v1/alarms").await.status, 200);
    site.shutdown().await.unwrap();

    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let mut archive = tar::Archive::new(std::fs::File::open(&file).unwrap());
    let mut first = archive.entries().unwrap().next().unwrap().unwrap();
    let mut text = String::new();
    first.read_to_string(&mut text).unwrap();
    let manifest: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(manifest["iron"], env!("CARGO_PKG_VERSION"));
    assert_eq!((manifest["config_format"].clone(), manifest["config_hash"].clone()), (1.into(), hash.into()));

    let replaced = tree(&f.data);
    let restored = restore(&file, Some(&f.data), Some(&f.project), &mut |_| {}).unwrap();
    let shown = restored.to_string();
    assert!(shown.contains("the configuration here is the one the backup was taken under"), "{shown}");
    let kept = restored.kept_aside.expect("the old data is kept");
    let renamed: BTreeMap<PathBuf, Vec<u8>> =
        replaced.into_iter().map(|(path, bytes)| (kept.join(path.strip_prefix(&f.data).unwrap()), bytes)).collect();
    assert_eq!(tree(&kept), renamed, "the replaced data is kept byte for byte");
    let now = set(&f.data.join("historian.db"), SAMPLES);
    assert!(!now.is_empty() && now.is_subset(&history), "the history is a moment of the one that ran");
    let site = start(&f).await;
    known(site.address, "plant.level").await;
    assert_eq!(get_as(site.address, &cookie, "/api/v1/session").await.json()["user"], serde_json::Value::Null, "no old login is valid");
    login(site.address, "anna").await;
    site.shutdown().await.unwrap();
    assert!(single_i64(&f.data.join("historian.db"), "SELECT count(*) FROM area_gaps") > 0, "what the restore lost is a gap");

    std::fs::write(
        f.project.join("config/tags/more.yaml"),
        "yard:\n  x:\n    source: sim://sine:0:1:1s\n    type: float64\n    unit: \"1\"\n    range: [0, 1]\n",
    )
    .unwrap();
    let fresh = f.root.join("fresh");
    std::fs::create_dir(&fresh).unwrap();
    let onto_empty = restore(&file, Some(&fresh), Some(&f.project), &mut |_| {}).unwrap();
    assert_eq!(onto_empty.kept_aside, None);
    assert!(onto_empty.to_string().contains("the backup was taken under"), "{onto_empty}");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_009_a_damaged_or_newer_backup_changes_nothing() {
    let f = plant("backup-damaged");
    ran_for_a_moment(&f).await;
    let file = f.root.join("good.tar");
    save_now(&file, &f.data).unwrap();
    let good = std::fs::read(&file).unwrap();
    let samples = |dir: &Path| set(&dir.join("historian.db"), SAMPLES);
    let (before, history) = (tree(&f.data), samples(&f.data));
    let bad = f.root.join("bad.tar");
    let mut refused = 0;
    let mut try_with = |bytes: &[u8], what: &str| {
        std::fs::write(&bad, bytes).unwrap();
        let elsewhere = f.root.join("elsewhere");
        match restore_now(&bad, &elsewhere) {
            Ok(_) => {
                assert_eq!(samples(&elsewhere), history, "{what}: accepted, so it must hold the same");
                std::fs::remove_dir_all(&elsewhere).unwrap();
            }
            Err(e) => {
                refused += 1;
                assert!(e.to_string().contains("othing was changed"), "{what}: {e}");
                assert!(!elsewhere.exists(), "{what}");
                assert!(refusal(restore_now(&bad, &f.data)).contains("othing was changed"));
            }
        }
        assert_eq!(tree(&f.data), before, "{what}: the site's data is untouched");
        let left: Vec<String> = beside(&f.data).into_iter().filter(|name| name.contains("restor")).collect();
        assert!(left.is_empty(), "{what}: {left:?}");
    };
    for step in 0..40 {
        let at = (good.len() - 1024) * step / 40 + step * 37 % 512;
        let mut flipped = good.clone();
        flipped[at] ^= 1 << (step % 8);
        try_with(&flipped, &format!("bit flipped at {at}"));
    }
    for step in 0..12 {
        try_with(&good[..good.len() * step / 12], &format!("cut to {step}/12"));
    }
    assert!(refused >= 45, "{refused} of 52 were refused; the rest only touched padding");

    let newer = f.root.join("newer.tar");
    for (from, to) in
        [("\"iron\": \"", "\"iron\": \"9"), ("\"format\": 1", "\"format\": 2"), ("\"config_format\": 1", "\"config_format\": 2")]
    {
        repacked(&file, &newer, |name, bytes| {
            if name == "snapshot.json" {
                *bytes = String::from_utf8(bytes.clone()).unwrap().replacen(from, to, 1).into_bytes();
            }
        });
        let message = refusal(restore_now(&newer, &f.data));
        assert!(message.contains("which is older") && message.contains("Nothing was changed"), "{to}: {message}");
    }
    repacked(&file, &newer, |name, bytes| {
        if name == "alarms.db" {
            bytes[60..64].copy_from_slice(&99_u32.to_be_bytes());
        }
    });
    let message = refusal(restore_now(&newer, &f.data));
    assert!(message.contains("schema version 99 is newer"), "{message}");
    repacked(&file, &newer, |_, _| {});
    restore_now(&newer, &f.root.join("repacked")).expect("an unchanged copy packed by another program is good");
    assert_eq!(tree(&f.data), before);
}

fn issued(request_id: &str, at: i64) -> NewCommand {
    NewCommand {
        request_id: request_id.to_string(),
        command: "site.speed_setpoint".to_string(),
        value: Value::Number(77.0),
        previous: None,
        issued_at: Timestamp::from_epoch_ms(at),
        ttl: ms(5_000),
        deadline: Timestamp::from_epoch_ms(at + 5_000),
        awaits_feedback: false,
        config_hash: "h".to_string(),
        identity: "anna".to_string(),
        role: "operator".to_string(),
        confirmed: true,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_010_a_command_in_flight_ends_as_unknown_and_is_never_sent_again() {
    let device = iron_testkit::modbus::device();
    let port = iron_testkit::modbus::listen(device.clone()).await.port();
    let f = fixture(
        "backup-command",
        &[
            (
                "config/tags/site.yaml",
                "site:\n  speed:\n    source: modbus://plc_01/holding/0\n    type: uint16\n    scan_rate: 100ms\n    range: [0, 100]\n",
            ),
            (
                "config/commands/speed.yaml",
                "site:\n  speed_setpoint:\n    target: modbus://plc_01/holding/1\n    type: uint16\n    limits: [0, 100]\n",
            ),
            ("config/connections.yaml", &common::connections(port)),
        ],
    );
    let on_the_device = || {
        let mut o = options(&f);
        o.sim = false;
        o
    };
    iron_runtime::start(on_the_device()).await.unwrap().shutdown().await.unwrap();
    let journal = f.data.join("commands.db");
    let id = {
        let mut commands = Journal::open(&journal).unwrap();
        let id = commands.issue(&issued("in-flight", common::now_ms())).unwrap();
        let manual = ManualChange {
            scope: "site".into(),
            manual: true,
            identity: "anna".into(),
            role: "operator".into(),
            reason: None,
            ts: Timestamp::from_epoch_ms(common::now_ms()),
        };
        commands.change_manual(&manual).unwrap();
        id
    };
    let rows = "SELECT id || ' ' || state || ' ' || ts FROM events ORDER BY seq";
    let at_the_backup = texts(&journal, rows);
    let file = f.root.join("commands.tar");
    save_now(&file, &f.data).unwrap();
    Journal::open(&journal).unwrap().issue(&issued("after the backup", common::now_ms())).unwrap();
    let restored = restore_now(&file, &f.data).unwrap();
    assert_eq!((restored.unfinished_commands, restored.in_manual.as_slice()), (1, ["site".to_string()].as_slice()));
    assert_eq!(texts(&journal, rows), at_the_backup, "a restore writes nothing into the journal");
    let site = iron_runtime::start(on_the_device()).await.unwrap();
    assert!(site.warnings.iter().any(|w| w.contains(&id) && w.contains("outcome unknown")), "{:?}", site.warnings);
    eventually("the device is polled", || async { (iron_testkit::modbus::requests(&device).len() > 10).then_some(()) }).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    site.shutdown().await.unwrap();
    assert_eq!(iron_testkit::modbus::writes(&device), vec![], "nothing was written to the device");
    let after = texts(&journal, rows);
    assert_eq!(after[..at_the_backup.len()], at_the_backup, "the journal is only appended to");
    assert_eq!(after.len(), at_the_backup.len() + 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_022_a_message_from_before_the_backup_is_never_sent_after_a_restore() {
    let f = fixture("backup-notify", &[("config/tags/plant.yaml", NOTIFY_TAGS), ("config/notifications.yaml", NOTIFICATIONS)]);
    let site = iron_runtime::start(with_telegram(&f, iron_testkit::telegram::closed_port())).await.unwrap();
    let queue = f.data.join("notify.db");
    eventually("a message waits", || async { (single_i64(&queue, "SELECT count(*) FROM outbox") > 0).then_some(()) }).await;
    let file = f.root.join("notify.tar");
    save_now(&file, &f.data).unwrap();
    site.shutdown().await.unwrap();
    let restored = restore_now(&file, &f.data).unwrap();
    assert!(restored.unsent_messages > 0 && restored.unacknowledged == 1, "{restored}");
    let last = single_i64(&f.data.join("alarms.db"), "SELECT max(seq) FROM journal");
    assert_eq!(single_i64(&queue, "SELECT value FROM marks WHERE name = 'last_seq'"), last);
    assert_eq!(single_i64(&queue, "SELECT count(*) FROM episodes"), 1, "an alarm still unacknowledged goes on escalating");
    let bot = FakeTelegram::start();
    let site = iron_runtime::start(with_telegram(&f, bot.base())).await.unwrap();
    let told = std::sync::Mutex::new(String::new());
    eventually("the loss is told", || async {
        let mut told = told.lock().unwrap();
        told.push_str(&sent(&bot));
        told.contains("alarm events").then_some(())
    })
    .await;
    site.shutdown().await.unwrap();
    let text = told.into_inner().unwrap() + &sent(&bot);
    assert!(text.contains("IRON was restored from a backup"), "{text}");
    assert_eq!(told_up_to(&text, last), Vec::<i64>::new(), "entries up to {last} were told again: {text}");
}

fn sent(bot: &FakeTelegram) -> String {
    bot.take().iter().map(iron_testkit::telegram::Request::text).collect::<Vec<_>>().join("\n")
}

fn leading_number(text: &str) -> Option<i64> {
    text.chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_007_020_a_backup_refuses_what_it_cannot_do_and_leaves_nothing_behind() {
    let f = plant("backup-refusals");
    let file = f.root.join("x.tar");
    let nothing = refusal(save_now(&file, &f.root.join("no-such")));
    assert!(nothing.contains("no site has run in") && nothing.contains("--data-dir"), "{nothing}");
    ran_for_a_moment(&f).await;
    let existing = f.root.join("existing.tar");
    std::fs::write(&existing, "mine").unwrap();
    let link = f.root.join("link.tar");
    std::os::unix::fs::symlink(&existing, &link).unwrap();
    for (target, expect) in [
        (existing.clone(), "--overwrite"),
        (link.clone(), "a link"),
        (f.root.path().to_path_buf(), "is a folder"),
        (f.data.join("inside.tar"), "inside the data directory"),
        (f.root.join("no/such/x.tar"), "folder"),
    ] {
        let message = refusal(save_now(&target, &f.data));
        assert!(message.contains(expect), "{}: {message}", target.display());
    }
    assert!(refusal(save(&link, Some(&f.data), true, &mut |_| {})).contains("a link"));
    assert_eq!(std::fs::read(&existing).unwrap(), b"mine");
    save(&existing, Some(&f.data), true, &mut |_| {}).unwrap();
    restore_now(&existing, &f.root.join("from the link")).unwrap();

    let through_a_link = f.root.join("data-link");
    std::os::unix::fs::symlink(&f.data, &through_a_link).unwrap();
    restore_now(&existing, &through_a_link).unwrap();
    assert!(std::fs::symlink_metadata(&through_a_link).unwrap().is_symlink(), "a linked data directory stays linked");

    let home = f.root.join("home");
    std::fs::create_dir(&home).unwrap();
    std::fs::write(home.join("letter.txt"), "dear").unwrap();
    assert!(refusal(restore_now(&existing, &home)).contains("holds other files"));

    let alarms = f.data.join("alarms.db");
    let mut bytes = std::fs::read(&alarms).unwrap();
    bytes[4096..8192].fill(0xa5);
    std::fs::write(&alarms, bytes).unwrap();
    assert!(refusal(save_now(&file, &f.data)).contains("alarms.db"));
    std::fs::remove_file(&alarms).unwrap();
    assert!(refusal(save_now(&file, &f.data)).contains("alarms.db is missing"));
    assert!(!file.exists());
    let left: Vec<String> = beside(&f.data).into_iter().filter(|name| name.contains("unfinished") || name.contains("restoring")).collect();
    assert!(left.is_empty(), "{left:?}");
    assert!(STORES.iter().filter(|name| **name != "alarms.db").all(|name| f.data.join(name).is_file()));
}

#[tokio::test(flavor = "multi_thread")]
async fn req_dep_028_one_data_directory_serves_one_site_at_a_time() {
    let f = plant("one-site");
    let site = start(&f).await;
    let second = refusal(iron_runtime::start(options(&f)).await.map(|_| ()));
    assert!(second.contains("another IRON is using the data directory"), "{second}");
    known(site.address, "plant.level").await;
    site.shutdown().await.unwrap();
    start(&f).await.shutdown().await.unwrap();
}

fn steady(tags: &[(&str, &str)]) -> String {
    let one = |(name, source): &(&str, &str)| {
        format!(
            "  {name}:\n    source: sim://sine:{source}:5s\n    type: float64\n    unit: \"%\"\n    scan_rate: 100ms\n    range: [0, 100]\n    alarms:\n      high: {{ limit: 80, priority: 1, message: \"{name} high\" }}\n"
        )
    };
    format!("plant:\n{}", tags.iter().map(one).collect::<String>())
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ntf_030_first_notifications_tell_an_alarm_that_is_active_once_and_leave_what_is_over_to_history() {
    let all_high = steady(&[("known", "90:91"), ("open", "90:91"), ("over", "90:91")]);
    let f = fixture("notify-later", &[("config/tags/plant.yaml", &all_high)]);
    let journal = f.data.join("alarms.db");
    let until = |sql: &'static str, count: i64| {
        let journal = &journal;
        eventually(sql, move || async move { (single_i64(journal, sql) == count).then_some(()) })
    };
    let site = start(&f).await;
    until("SELECT count(*) FROM alarms WHERE unacknowledged = 1", 3).await;
    site.shutdown().await.unwrap();
    std::fs::write(f.project.join("config/tags/plant.yaml"), steady(&[("known", "90:91"), ("open", "90:91"), ("over", "10:11")])).unwrap();
    let site = start(&f).await;
    until("SELECT count(*) FROM alarms WHERE tag = 'plant.over' AND active = 0", 1).await;
    site.shutdown().await.unwrap();
    {
        let project = iron_config::check(&iron_config::load(&f.project).unwrap()).project;
        let mut alarms = iron_server::AlarmJournal::open(&journal, &project).unwrap();
        let anna = iron_domain::auth::Actor { identity: "anna".into(), role: Role::Operator };
        let now = Timestamp::from_epoch_ms(common::now_ms());
        alarms.act(&TagPath::parse("plant.known").unwrap(), "high", &iron_domain::alarm_state::Action::Acknowledge, &anna, now).unwrap();
    }
    let policy = "recipients:\n  op: { telegram: 42 }\n  boss: { telegram: 77 }\npolicies:\n  critical:\n    - notify: [op]\n    - after: 1s\n      notify: [boss]\n";
    std::fs::write(f.project.join("config/notifications.yaml"), policy).unwrap();
    let bot = FakeTelegram::start();
    for round in 0..2 {
        let site = iron_runtime::start(with_telegram(&f, bot.base())).await.unwrap();
        tokio::time::sleep(Duration::from_secs(4)).await;
        site.shutdown().await.unwrap();
        let text = sent(&bot);
        let told = |what: &str| text.matches(what).count();
        let first = usize::from(round == 0);
        assert!(!text.contains("plant.over"), "{text}");
        assert_eq!((told("ACTIVE</b>\nplant.open"), told("ACTIVE</b>\nplant.known")), (first, first), "round {round}: {text}");
        assert_eq!(told("ACKNOWLEDGED by anna</b>\nplant.known"), first, "{text}");
        assert_eq!((told("UNACKNOWLEDGED FOR"), told("UNACKNOWLEDGED FOR 0 s</b>\nplant.known")), (first, 0), "round {round}: {text}");
    }
}

fn told_up_to(text: &str, last: i64) -> Vec<i64> {
    text.split('#').skip(1).filter_map(|t| leading_number(t).filter(|seq| *seq <= last)).collect()
}

fn with_telegram(f: &Fixture, api: String) -> iron_runtime::Options {
    let mut o = options(f);
    o.notify.telegram_token = Secret::new("123456789:AAH-runtime-test-TOKEN_value");
    o.notify.ping_url = None;
    o.notify.telegram_api = api;
    o.notify.proxy_from_env = false;
    o
}

fn put_waiting(buffer: &Path, count: u64, stopped_cleanly: bool) -> i64 {
    let now = common::now_ms();
    let puts = (0..count).map(|n| {
        let sample = SampleMessage {
            tag: TagPath::parse("plant.level").unwrap(),
            value: Some(Value::Number(n as f64)),
            quality: Quality::Good,
            ts: Timestamp::from_epoch_ms(now - 1_000 + i64::try_from(n).unwrap()),
            clock_suspect: false,
        };
        (1_000_000 + n, DataMessage::Sample(sample))
    });
    let batch = Batch {
        changes: Changes { puts: puts.collect(), removes: [].into() },
        pending_gap: None,
        covered_until: Timestamp::from_epoch_ms(now),
        clean: stopped_cleanly,
    };
    BufferStore::open(buffer, Timestamp::from_epoch_ms(now)).unwrap().store.write(&batch).unwrap();
    now
}

fn stored_between(f: &Path, from: i64, to: i64) -> i64 {
    let sql = format!(
        "SELECT count(*) FROM samples s JOIN tags t ON t.id = s.tag_id WHERE t.path = 'plant.level' AND s.ts >= {from} AND s.ts < {to}"
    );
    single_i64(&f.join("historian.db"), &sql)
}

fn gaps(data: &Path) -> i64 {
    single_i64(&data.join("historian.db"), "SELECT count(*) FROM area_gaps")
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_022_a_backup_of_a_stopped_site_still_marks_the_gap_and_reports_lost_alarm_events() {
    let f = plant("backup-stopped");
    ran_for_a_moment(&f).await;
    assert_eq!(single_i64(&f.data.join("buffer.db"), "SELECT clean FROM state"), 1, "the site stopped cleanly");
    let file = f.root.join("stopped.tar");
    save_now(&file, &f.data).unwrap();
    let restored = restore_now(&file, &f.data).unwrap();
    assert_eq!(restored.buffer, Buffer::InPlace);
    assert_eq!(single_i64(&f.data.join("buffer.db"), "SELECT clean FROM state"), 0);
    ran_for_a_moment(&f).await;
    assert!(single_i64(&f.data.join("historian.db"), "SELECT count(*) FROM gaps WHERE alarm_events_lost = 1") > 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_023_a_buffer_kept_elsewhere_is_put_back_by_the_command_the_restore_prints() {
    let f = plant("backup elsewhere");
    let there = f.root.join("fast disk");
    std::fs::create_dir(&there).unwrap();
    let elsewhere = || {
        let mut o = options(&f);
        o.buffer_path = Some(there.join("buffer.db"));
        o
    };
    let site = iron_runtime::start(elsewhere()).await.unwrap();
    known(site.address, "plant.level").await;
    site.shutdown().await.unwrap();
    let until = put_waiting(&there.join("buffer.db"), 50, true);
    let file = f.root.join("elsewhere.tar");
    save_now(&file, &f.data).unwrap();
    let refused = refusal(restore_now(&file, &f.data));
    assert!(refused.contains("fast disk/buffer.db") && refused.contains("Move that file away"), "{refused}");
    std::fs::remove_dir_all(&there).unwrap();
    std::fs::create_dir(&there).unwrap();
    let restored = restore_now(&file, &f.data).unwrap();
    let shown = restored.to_string();
    assert!(shown.contains("one step is left") && !shown.contains("shows a gap"), "{shown}");
    let Buffer::Elsewhere { waiting, command: Some(command), .. } = restored.buffer else { panic!("{shown}") };
    assert!(waiting >= 50, "{waiting}");
    assert_eq!((stored_between(&f.data, until - 1_000, until - 950), gaps(&f.data)), (0, 0));
    assert!(std::process::Command::new("sh").args(["-c", &command]).status().unwrap().success(), "{command}");
    let site = iron_runtime::start(elsewhere()).await.unwrap();
    eventually("the waiting samples are stored", || async { (stored_between(&f.data, until - 1_000, until - 950) == 50).then_some(()) })
        .await;
    eventually("the gap is stored", || async { (gaps(&f.data) > 0).then_some(()) }).await;
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_022_an_alarm_acknowledged_before_the_backup_stops_escalating() {
    let f = fixture("backup-closed", &[("config/tags/plant.yaml", NOTIFY_TAGS), ("config/notifications.yaml", NOTIFICATIONS)]);
    let site = iron_runtime::start(with_telegram(&f, iron_testkit::telegram::closed_port())).await.unwrap();
    let queue = f.data.join("notify.db");
    eventually("an episode opens", || async { (single_i64(&queue, "SELECT count(*) FROM episodes") > 0).then_some(()) }).await;
    site.shutdown().await.unwrap();
    iron_testkit::store::execute(&f.data.join("alarms.db"), "UPDATE alarms SET unacknowledged = 0");
    let file = f.root.join("closed.tar");
    save_now(&file, &f.data).unwrap();
    assert_eq!(restore_now(&file, &f.data).unwrap().unacknowledged, 0);
    assert_eq!(single_i64(&queue, "SELECT count(*) FROM episodes"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_009_a_backup_with_right_checksums_but_a_missing_or_corrupt_store_is_refused() {
    let f = plant("backup-inside");
    ran_for_a_moment(&f).await;
    let file = f.root.join("good.tar");
    save_now(&file, &f.data).unwrap();
    let before = tree(&f.data);
    let bad = f.root.join("bad.tar");
    repacked(&file, &bad, |name, bytes| {
        if name == "historian.db" {
            let middle = bytes.len() / 2 / 4096 * 4096;
            bytes[middle..middle + 4096].fill(0xa5);
        }
    });
    let message = refusal(restore_now(&bad, &f.data));
    assert!(message.contains("historian.db in the backup cannot be used"), "{message}");
    let announced = |bytes: &mut Vec<u8>, edit: &dyn Fn(&mut serde_json::Value)| {
        let mut manifest: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        edit(&mut manifest);
        *bytes = manifest.to_string().into_bytes();
    };
    repacked_without(&file, &bad, Some("alarms.db"), |name, bytes| {
        if name == "snapshot.json" {
            announced(bytes, &|manifest| drop(manifest["files"].as_object_mut().unwrap().remove("alarms.db")));
        }
    });
    let message = refusal(restore_now(&bad, &f.data));
    assert!(message.contains("does not hold the alarms (alarms.db)"), "{message}");
    repacked(&file, &bad, |name, bytes| {
        if name == "snapshot.json" {
            announced(bytes, &|manifest| {
                manifest["files"]["alarms.db"] = u64::MAX.into();
                manifest["files"]["auth.db"] = u64::MAX.into();
            });
        }
    });
    let message = refusal(restore_now(&bad, &f.data));
    assert!(message.contains("snapshot.json cannot be read"), "{message}");
    assert_eq!(tree(&f.data), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_007_every_certificate_file_is_saved_and_what_is_left_out_is_named() {
    let f = plant("backup-certificates");
    ran_for_a_moment(&f).await;
    let tls = f.data.join("tls");
    std::fs::create_dir_all(tls.join("old")).unwrap();
    std::fs::write(tls.join("chain.pem"), "chain").unwrap();
    let pipe = std::process::Command::new("mkfifo").arg(tls.join("pipe")).status().unwrap();
    assert!(pipe.success());
    std::os::unix::fs::symlink("/etc/hostname", tls.join("link.pem")).unwrap();
    let file = f.root.join("certificates.tar");
    let saved = save_now(&file, &f.data).unwrap();
    assert_eq!(saved.left_out, ["tls/link.pem", "tls/old", "tls/pipe"]);
    let fresh = f.root.join("fresh");
    restore_now(&file, &fresh).unwrap();
    assert_eq!(std::fs::read(fresh.join("tls/chain.pem")).unwrap(), b"chain");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_024_a_workshop_another_user_prepared_is_never_used_and_a_folder_others_can_change_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let f = plant("backup-workshop");
    ran_for_a_moment(&f).await;
    let file = f.root.join("w.tar");
    let elsewhere = f.root.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("mine"), "mine").unwrap();
    let (trap, prepared) = (f.root.join("w.tar.unfinished-1-0"), f.root.join("w.tar.unfinished"));
    std::os::unix::fs::symlink(&elsewhere, &trap).unwrap();
    std::fs::create_dir(&prepared).unwrap();
    let mut told = Vec::new();
    save(&file, Some(&f.data), false, &mut |line| told.push(line.to_string())).unwrap();
    assert!(told.iter().any(|line| line.contains("w.tar.unfinished-1-0")), "{told:?}");
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 1);
    assert_eq!(std::fs::read_dir(&prepared).unwrap().count(), 0);
    let open_to_all = f.root.join("open");
    std::fs::create_dir(&open_to_all).unwrap();
    let mode = |dir: &Path, mode: u32| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
    mode(&open_to_all, 0o777);
    mode(f.root.path(), 0o755);
    let message = refusal(save_now(&open_to_all.join("w.tar"), &f.data));
    assert!(
        message.contains("other users of this computer can change") && message.contains("mount it again with -o umask=077"),
        "{message}"
    );
    assert!(refusal(restore_now(&file, &open_to_all.join("data"))).contains("other users of this computer can change"));
    mode(f.root.path(), 0o700);
    save_now(&open_to_all.join("w.tar"), &f.data).expect("nobody else can enter the folder around it");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_dep_028_req_ops_024_a_lock_that_cannot_be_taken_refuses_the_start_and_a_link_is_not_followed() {
    let f = plant("site-lock-link");
    ran_for_a_moment(&f).await;
    let file = f.root.join("l.tar");
    save_now(&file, &f.data).unwrap();
    let lock = f.data.join("site.lock");
    let victim = f.root.join("victim");
    std::fs::remove_file(&lock).unwrap();
    std::os::unix::fs::symlink(&victim, &lock).unwrap();
    let refused_start = || async { refusal(iron_runtime::start(options(&f)).await.map(|_| ())) };
    assert!(refused_start().await.contains("cannot lock"));
    assert!(refusal(restore_now(&file, &f.data)).contains("cannot tell whether a site is running"));
    assert!(!victim.exists(), "a dangling link creates nothing");
    std::fs::remove_file(&lock).unwrap();
    std::fs::create_dir(&lock).unwrap();
    assert!(refused_start().await.contains("cannot lock"));
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_009_a_wrong_path_is_answered_with_what_to_do() {
    let f = plant("backup-paths");
    ran_for_a_moment(&f).await;
    let missing = f.root.join("usb/farm.tar");
    for message in [refusal(save_now(&missing, &f.data)), refusal(restore_now(&missing, &f.data))] {
        assert!(message.contains("does not exist") && message.contains("mount it first"), "{message}");
    }
    let folder = refusal(restore_now(f.root.path(), &f.data));
    assert!(folder.contains("is a folder. Name the backup file in it"), "{folder}");
    let file = refusal(restore_now(&f.root.join("farm.tar"), &f.data));
    assert!(file.contains("there is no such file"), "{file}");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_023_a_buffer_under_another_name_in_the_data_directory_is_put_back_too() {
    let f = plant("backup-renamed");
    let edge = f.data.join("edge.db");
    let renamed = || {
        let mut o = options(&f);
        o.buffer_path = Some(edge.clone());
        o
    };
    let site = iron_runtime::start(renamed()).await.unwrap();
    known(site.address, "plant.level").await;
    site.shutdown().await.unwrap();
    let until = put_waiting(&edge, 50, true);
    let file = f.root.join("renamed.tar");
    let saved = save_now(&file, &f.data).unwrap();
    assert!(saved.left_out.is_empty(), "{:?}", saved.left_out);
    let restored = restore_now(&file, &f.data).unwrap();
    let shown = restored.to_string();
    let Buffer::Elsewhere { command: Some(command), .. } = restored.buffer else { panic!("{shown}") };
    assert!(std::process::Command::new("sh").args(["-c", &command]).status().unwrap().success(), "{command}");
    let site = iron_runtime::start(renamed()).await.unwrap();
    eventually("the waiting samples are stored", || async { (stored_between(&f.data, until - 1_000, until - 950) == 50).then_some(()) })
        .await;
    eventually("the gap is stored", || async { (gaps(&f.data) > 0).then_some(()) }).await;
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_ops_025_text_in_a_backup_cannot_forge_the_answer() {
    let f = plant("backup-forged");
    ran_for_a_moment(&f).await;
    let file = f.root.join("good.tar");
    save_now(&file, &f.data).unwrap();
    let forged = f.root.join("forged.tar");
    let with = |field: &str, value: &str| {
        repacked(&file, &forged, |name, bytes| {
            if name == "snapshot.json" {
                let mut manifest: serde_json::Value = serde_json::from_slice(bytes).unwrap();
                manifest[field] = value.into();
                *bytes = manifest.to_string().into_bytes();
            }
        });
        restore_now(&forged, &f.root.join("fresh"))
    };
    for (field, value) in [
        ("site", "farm\nnext: sudo rm -r /srv"),
        ("site", "farm\u{1b}[2J"),
        ("site", "farm\u{202e}"),
        ("config_hash", "0\n0"),
        ("buffer_was_at", "/fast/buffer.db\n"),
        ("buffer_was_at", "fast/buffer.db"),
        ("buffer_was_at", "/fast/../etc/x.sh"),
    ] {
        let message = refusal(with(field, value));
        assert!(message.contains("is damaged or is not a backup") && !message.contains(char::is_control), "{field} {value:?}: {message}");
        assert!(!f.root.join("fresh").exists());
    }
    let missing = with("buffer_was_at", "/no-such-folder/buffer.db").unwrap().to_string();
    assert!(!missing.contains(" mv ") && !missing.contains("install -d"), "{missing}");
    assert!(missing.contains("/no-such-folder does not exist") && missing.contains("IRON_BUFFER_PATH"), "{missing}");
    std::fs::remove_dir_all(f.root.join("fresh")).unwrap();
    let not_ours = with("buffer_was_at", "/etc/x.sh").unwrap().to_string();
    assert!(!not_ours.contains(" mv ") && not_ours.contains("/etc belongs to root"), "{not_ours}");
}
