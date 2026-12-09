use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Weak};
use std::time::Duration;

use iron_transport::{CheckedClock, Clock};

pub const CHECK_EVERY: Duration = Duration::from_secs(10);
pub const RTC_CLASS: &str = "/sys/class/rtc";

#[must_use]
pub fn trust(ntp_synchronized: Option<bool>, set_from_rtc: Option<bool>) -> Option<bool> {
    match (ntp_synchronized, set_from_rtc) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (None, None) => None,
        _ => Some(false),
    }
}

#[must_use]
pub fn ntp_answer(printed: &str) -> Option<bool> {
    match printed.trim() {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

fn ntp_synchronized() -> Option<bool> {
    let output =
        Command::new("timedatectl").args(["show", "--property=NTPSynchronized", "--value"]).env_remove("NOTIFY_SOCKET").output().ok()?;
    output.status.success().then(|| ntp_answer(&String::from_utf8_lossy(&output.stdout))).flatten()
}

#[must_use]
pub fn set_from_rtc(rtc_class: &Path) -> Option<bool> {
    let answers: Vec<bool> = std::fs::read_dir(rtc_class)
        .ok()?
        .filter_map(|device| std::fs::read_to_string(device.ok()?.path().join("hctosys")).ok())
        .map(|text| text.trim() == "1")
        .collect();
    (!answers.is_empty()).then(|| answers.contains(&true))
}

#[must_use]
pub fn checked() -> Option<bool> {
    trust(ntp_synchronized(), set_from_rtc(Path::new(RTC_CLASS)))
}

pub fn keep_checking(clock: &Arc<CheckedClock>, check: fn() -> Option<bool>, every: Duration) {
    clock.trust.set(check());
    match clock.trusted() {
        Some(true) => return,
        Some(false) => log::warn!("the clock is not trusted yet: no NTP sync and no RTC; samples are marked clock_suspect until it is"),
        None => log::info!("the clock's trust cannot be checked here; samples are not marked for it"),
    }
    let clock: Weak<CheckedClock> = Arc::downgrade(clock);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(every).await;
            let Ok(answer) = tokio::task::spawn_blocking(check).await else { return };
            let Some(clock) = clock.upgrade() else { return };
            clock.trust.set(answer);
            if clock.trusted() == Some(true) {
                log::info!("the clock is trusted now; samples are no longer marked clock_suspect");
                return;
            }
        }
    });
}
