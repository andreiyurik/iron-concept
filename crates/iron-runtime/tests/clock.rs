use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use iron_runtime::clock::{keep_checking, ntp_answer, set_from_rtc, trust, CHECK_EVERY, RTC_PLAUSIBLE_FROM_UNIX_SECS};
use iron_testkit::dir::TempDir;
use iron_transport::{CheckedClock, Clock};

const KEPT: u64 = RTC_PLAUSIBLE_FROM_UNIX_SECS;
const LOST: u64 = 42;

fn rtc_class(devices: &[(&str, Option<&str>, u64)]) -> TempDir {
    let dir = TempDir::new("rtc");
    for (name, hctosys, since_epoch) in devices {
        std::fs::create_dir_all(dir.join(name)).unwrap();
        std::fs::write(dir.join(name).join("since_epoch"), format!("{since_epoch}\n")).unwrap();
        if let Some(text) = hctosys {
            std::fs::write(dir.join(name).join("hctosys"), text).unwrap();
        }
    }
    dir
}

#[test]
fn req_dep_024_timedatectl_answers_yes_no_or_nothing_known() {
    assert_eq!(ntp_answer("yes\n"), Some(true));
    assert_eq!(ntp_answer("no\n"), Some(false));
    assert_eq!(ntp_answer(""), None);
    assert_eq!(ntp_answer("Failed to connect to bus"), None);
}

#[test]
fn req_dep_024_an_rtc_that_set_the_clock_at_boot_is_found_among_the_devices() {
    assert_eq!(set_from_rtc(rtc_class(&[("rtc0", Some("0\n"), KEPT), ("rtc1", Some("1\n"), KEPT)]).path()), Some(true));
    assert_eq!(set_from_rtc(rtc_class(&[("rtc0", Some("0\n"), KEPT)]).path()), Some(false));
    assert_eq!(set_from_rtc(rtc_class(&[("rtc0", None, KEPT)]).path()), None, "a device without hctosys answers nothing");
    assert_eq!(set_from_rtc(rtc_class(&[]).path()), None);
    assert_eq!(set_from_rtc(&TempDir::new("no-rtc").join("missing")), None);
}

#[test]
fn req_dep_024_an_rtc_that_lost_its_time_does_not_trust_the_clock_while_ntp_is_unsynchronized() {
    let lost = rtc_class(&[("rtc0", Some("1\n"), LOST)]);
    assert_eq!(trust(Some(false), set_from_rtc(lost.path())), Some(false));
    let unreadable = rtc_class(&[("rtc0", Some("1\n"), KEPT)]);
    std::fs::write(unreadable.join("rtc0").join("since_epoch"), "").unwrap();
    assert_eq!(trust(Some(false), set_from_rtc(unreadable.path())), Some(false));
    assert_eq!(trust(Some(false), set_from_rtc(rtc_class(&[("rtc0", Some("1\n"), KEPT)]).path())), Some(true));
}

#[test]
fn req_dep_024_either_source_trusts_the_clock_and_only_two_unknowns_leave_it_unknown() {
    assert_eq!(trust(Some(true), None), Some(true));
    assert_eq!(trust(Some(false), Some(true)), Some(true));
    assert_eq!(trust(None, Some(true)), Some(true));
    assert_eq!(trust(Some(false), Some(false)), Some(false));
    assert_eq!(trust(Some(false), None), Some(false));
    assert_eq!(trust(None, Some(false)), Some(false));
    assert_eq!(trust(None, None), None);
}

static NTP: AtomicU8 = AtomicU8::new(0);

fn scripted() -> Option<bool> {
    match NTP.load(Ordering::SeqCst) {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

#[tokio::test]
async fn req_dep_024_the_clock_is_checked_again_until_trusted_and_then_stays_trusted() {
    assert_eq!(CHECK_EVERY, Duration::from_secs(10));
    let every = Duration::from_millis(200);
    let clock = Arc::new(CheckedClock::default());
    keep_checking(&clock, scripted, every).await;
    assert_eq!(clock.trusted(), Some(false));
    NTP.store(1, Ordering::SeqCst);
    assert_eq!(clock.trusted(), Some(false), "not before the next check");
    tokio::time::sleep(every * 2).await;
    assert_eq!(clock.trusted(), Some(true));
    NTP.store(2, Ordering::SeqCst);
    tokio::time::sleep(every * 3).await;
    assert_eq!(clock.trusted(), Some(true), "kept trusted for the run");
}
