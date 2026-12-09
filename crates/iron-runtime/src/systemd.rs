use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::net::{SocketAddr, UnixDatagram};
use std::time::Duration;

use iron_domain::report::quoted;
use tokio::sync::watch;

pub const SOCKET_VARIABLE: &str = "NOTIFY_SOCKET";
pub const WATCHDOG_USEC_VARIABLE: &str = "WATCHDOG_USEC";
pub const WATCHDOG_PID_VARIABLE: &str = "WATCHDOG_PID";
pub const READY: &str = "READY=1";
pub const WATCHDOG: &str = "WATCHDOG=1";
pub const STOPPING: &str = "STOPPING=1";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Environment {
    pub socket: Option<OsString>,
    pub watchdog_usec: Option<String>,
    pub watchdog_pid: Option<String>,
}

impl Environment {
    #[must_use]
    pub fn read() -> Environment {
        Environment {
            socket: std::env::var_os(SOCKET_VARIABLE),
            watchdog_usec: std::env::var(WATCHDOG_USEC_VARIABLE).ok(),
            watchdog_pid: std::env::var(WATCHDOG_PID_VARIABLE).ok(),
        }
    }
}

#[must_use]
pub fn watchdog_timeout(usec: Option<&str>, pid: Option<&str>, own_pid: u32) -> Option<Duration> {
    if pid.is_some_and(|pid| pid.trim().parse::<u32>() != Ok(own_pid)) {
        return None;
    }
    let usec = usec?.trim().parse::<u64>().ok().filter(|usec| *usec >= 2)?;
    Some(Duration::from_micros(usec))
}

pub fn address(socket: &OsStr) -> io::Result<SocketAddr> {
    match socket.as_encoded_bytes().split_first() {
        Some((b'@', name)) => abstract_address(name),
        Some((b'/', _)) => SocketAddr::from_pathname(socket),
        _ => Err(io::Error::new(io::ErrorKind::InvalidInput, "neither a path nor an abstract socket name")),
    }
}

#[cfg(target_os = "linux")]
fn abstract_address(name: &[u8]) -> io::Result<SocketAddr> {
    use std::os::linux::net::SocketAddrExt;
    SocketAddr::from_abstract_name(name)
}

#[cfg(not(target_os = "linux"))]
fn abstract_address(_: &[u8]) -> io::Result<SocketAddr> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "abstract socket names exist on Linux only"))
}

pub struct ServiceManager {
    socket: UnixDatagram,
    address: SocketAddr,
    watchdog: Option<Duration>,
    failing: bool,
}

impl ServiceManager {
    #[must_use]
    pub fn connect(environment: &Environment, own_pid: u32) -> Option<ServiceManager> {
        let socket = environment.socket.as_deref()?;
        let watchdog = watchdog_timeout(environment.watchdog_usec.as_deref(), environment.watchdog_pid.as_deref(), own_pid);
        let opened = address(socket).and_then(|address| {
            let datagram = UnixDatagram::unbound()?;
            datagram.set_nonblocking(true)?;
            Ok((datagram, address))
        });
        match opened {
            Ok((socket, address)) => Some(ServiceManager { socket, address, watchdog, failing: false }),
            Err(e) => {
                log::error!(
                    "cannot reach the service manager; systemd will not see this process start socket={} error={}",
                    quoted(&socket.to_string_lossy()),
                    quoted(&e.to_string())
                );
                None
            }
        }
    }

    #[must_use]
    pub fn watchdog(&self) -> Option<Duration> {
        self.watchdog
    }

    pub fn ready(&mut self, status: &str) {
        self.send(&format!("{READY}\nSTATUS={status}"));
    }

    pub async fn keep_alive(mut self, mut alive: watch::Receiver<bool>) {
        if let Some(timeout) = self.watchdog {
            let mut every = tokio::time::interval(timeout / 2);
            loop {
                tokio::select! {
                    biased;
                    _ = alive.wait_for(|alive| !*alive) => break,
                    _ = every.tick() => self.send(WATCHDOG),
                }
            }
        } else {
            let _ = alive.wait_for(|alive| !*alive).await;
        }
        self.send(STOPPING);
    }

    fn send(&mut self, message: &str) {
        match self.socket.send_to_addr(message.as_bytes(), &self.address) {
            Ok(_) if self.failing => {
                self.failing = false;
                log::info!("service manager notifications delivered again");
            }
            Ok(_) => {}
            Err(e) if !self.failing => {
                self.failing = true;
                log::warn!("cannot notify the service manager error={}", quoted(&e.to_string()));
            }
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_testkit::dir::TempDir;

    const OWN: u32 = 4242;

    fn listening(dir: &TempDir) -> (UnixDatagram, Environment) {
        let path = dir.join("notify");
        let listener = UnixDatagram::bind(&path).unwrap();
        listener.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
        let environment = Environment { socket: Some(path.into_os_string()), watchdog_usec: Some("100000".into()), watchdog_pid: None };
        (listener, environment)
    }

    fn received(listener: &UnixDatagram) -> Option<String> {
        let mut buffer = [0_u8; 512];
        listener.recv(&mut buffer).ok().map(|n| String::from_utf8_lossy(&buffer[..n]).into_owned())
    }

    #[test]
    fn req_dep_021_the_watchdog_is_armed_only_for_this_process_and_a_timeout_that_halves_above_zero() {
        assert_eq!(watchdog_timeout(Some("30000000"), None, OWN), Some(Duration::from_secs(30)));
        assert_eq!(watchdog_timeout(Some("30000000"), Some("4242"), OWN), Some(Duration::from_secs(30)));
        assert_eq!(watchdog_timeout(Some("30000000"), Some("4243"), OWN), None);
        assert_eq!(watchdog_timeout(Some("0"), None, OWN), None);
        assert_eq!(watchdog_timeout(Some("1"), None, OWN), None);
        assert_eq!(watchdog_timeout(Some("2"), None, OWN), Some(Duration::from_micros(2)));
        assert_eq!(watchdog_timeout(Some("soon"), None, OWN), None);
        assert_eq!(watchdog_timeout(None, None, OWN), None);
    }

    #[test]
    fn req_dep_021_the_socket_is_a_path_or_an_abstract_name() {
        assert_eq!(address(OsStr::new("/run/systemd/notify")).unwrap().as_pathname(), Some(std::path::Path::new("/run/systemd/notify")));
        assert!(address(OsStr::new("relative/notify")).is_err());
        assert!(address(OsStr::new("")).is_err());
        #[cfg(target_os = "linux")]
        {
            use std::os::linux::net::SocketAddrExt;
            assert_eq!(address(OsStr::new("@iron/notify")).unwrap().as_abstract_name(), Some(&b"iron/notify"[..]));
        }
    }

    #[test]
    fn req_dep_021_without_a_socket_nothing_is_notified() {
        assert!(ServiceManager::connect(&Environment::default(), OWN).is_none());
    }

    #[tokio::test]
    async fn req_dep_021_ready_carries_the_status_line() {
        let dir = TempDir::new("systemd-ready");
        let (listener, environment) = listening(&dir);
        let mut manager = ServiceManager::connect(&environment, OWN).unwrap();
        manager.ready("site greenhouse, config 1a2b3c4d");
        assert_eq!(received(&listener).as_deref(), Some("READY=1\nSTATUS=site greenhouse, config 1a2b3c4d"));
    }

    #[tokio::test]
    async fn req_dep_021_watchdog_pings_only_while_alive_and_stopping_ends_them() {
        let dir = TempDir::new("systemd-watchdog");
        let (listener, environment) = listening(&dir);
        let manager = ServiceManager::connect(&environment, OWN).unwrap();
        assert_eq!(manager.watchdog(), Some(Duration::from_millis(100)));
        let (alive, watched) = watch::channel(true);
        let pinging = tokio::spawn(manager.keep_alive(watched));
        let first_pings = tokio::task::spawn_blocking(move || {
            let pings: Vec<Option<String>> = (0..3).map(|_| received(&listener)).collect();
            (listener, pings)
        });
        let (listener, pings) = first_pings.await.unwrap();
        assert_eq!(pings, vec![Some(WATCHDOG.to_string()); 3]);
        alive.send_replace(false);
        tokio::time::timeout(Duration::from_secs(1), pinging).await.expect("keep_alive ends once the site is not alive").unwrap();
        let after = tokio::task::spawn_blocking(move || std::iter::from_fn(|| received(&listener)).collect::<Vec<_>>()).await.unwrap();
        let stopping = after.iter().position(|m| m == STOPPING).expect("STOPPING=1 once the site is not alive");
        assert_eq!(stopping, after.len() - 1, "nothing after STOPPING=1: {after:?}");
        assert!(after.len() <= 2, "at most one ping raced the change: {after:?}");
    }

    #[tokio::test]
    async fn req_dep_021_without_a_watchdog_only_stopping_is_sent() {
        let dir = TempDir::new("systemd-no-watchdog");
        let (listener, mut environment) = listening(&dir);
        environment.watchdog_usec = None;
        let manager = ServiceManager::connect(&environment, OWN).unwrap();
        let (alive, watched) = watch::channel(true);
        let pinging = tokio::spawn(manager.keep_alive(watched));
        tokio::time::sleep(Duration::from_millis(150)).await;
        alive.send_replace(false);
        pinging.await.unwrap();
        let all = tokio::task::spawn_blocking(move || std::iter::from_fn(|| received(&listener)).collect::<Vec<_>>()).await.unwrap();
        assert_eq!(all, vec![STOPPING.to_string()]);
    }
}
