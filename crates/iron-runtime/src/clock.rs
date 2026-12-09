use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Weak};
use std::time::Duration;

use iron_transport::{CheckedClock, Clock};

pub const CHECK_EVERY: Duration = Duration::from_secs(10);
pub const RTC_CLASS: &str = "/sys/class/rtc";
pub const RTC_PLAUSIBLE_FROM_UNIX_SECS: u64 = 1_767_225_600;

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

fn set_the_clock_and_kept_time(device: &Path) -> Option<bool> {
    let set_the_clock = std::fs::read_to_string(device.join("hctosys")).ok()?.trim() == "1";
    let reads = std::fs::read_to_string(device.join("since_epoch")).ok().and_then(|text| text.trim().parse::<u64>().ok());
    Some(set_the_clock && reads.is_some_and(|secs| secs >= RTC_PLAUSIBLE_FROM_UNIX_SECS))
}

#[must_use]
pub fn set_from_rtc(rtc_class: &Path) -> Option<bool> {
    let answers: Vec<bool> =
        std::fs::read_dir(rtc_class).ok()?.filter_map(|device| set_the_clock_and_kept_time(&device.ok()?.path())).collect();
    (!answers.is_empty()).then(|| answers.contains(&true))
}

#[must_use]
pub fn checked() -> Option<bool> {
    trust(ntp_synchronized(), set_from_rtc(Path::new(RTC_CLASS)))
}

pub async fn keep_checking(clock: &Arc<CheckedClock>, check: fn() -> Option<bool>, every: Duration) {
    clock.trust.set(tokio::task::spawn_blocking(check).await.ok().flatten());
    match clock.trusted() {
        Some(true) => return,
        Some(false) => log::warn!(
            "the clock is not trusted yet: no NTP sync and no RTC that kept its time; samples are marked clock_suspect until it is"
        ),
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
