use iron_domain::probe::{Job, Scan, Scanner, Target};

use crate::process_log::aside;

pub fn probe(target: &Target, job: Job) -> Scan {
    aside(format_args!("⚠️  {}\n", target.notice()));
    match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime.block_on(iron_drivers::probe::probe(target, job)),
        Err(e) => Scanner::new(job).unreached(format!("cannot start the probe: {e}")),
    }
}
