use super::Problem;
use crate::diag;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const LONGEST_NAME: usize = 253;
const LONGEST_LABEL: usize = 63;

fn is_ipv6(text: &str) -> bool {
    text.split_once('%').map_or(text, |(address, _zone)| address).parse::<Ipv6Addr>().is_ok()
}

fn looks_like_ipv4(text: &str) -> bool {
    text.rsplit('.').next().is_some_and(|last| !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()))
}

fn is_name(text: &str) -> bool {
    let label = |label: &str| {
        (1..=LONGEST_LABEL).contains(&label.len())
            && label.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    text.len() <= LONGEST_NAME && text.strip_suffix('.').unwrap_or(text).split('.').all(label)
}

pub(super) fn is_reachable(text: &str) -> bool {
    if looks_like_ipv4(text) {
        return text.parse::<Ipv4Addr>().is_ok();
    }
    is_name(text) || is_ipv6(text)
}

fn meant(text: &str) -> Option<String> {
    let bare = text.trim().split_once("://").map_or(text.trim(), |(_, rest)| rest).split('/').next()?;
    if let Some(address) = bare.strip_prefix('[').and_then(|rest| rest.split(']').next()).filter(|address| is_ipv6(address)) {
        return Some(format!("Write `host: \"{address}\"`, without the brackets."));
    }
    if let Some((host, port)) = bare.split_once(':').filter(|(host, port)| is_reachable(host) && port.parse::<u16>().is_ok_and(|p| p > 0)) {
        return Some(format!("Write `host: {host}` and, on a line of its own, `port: {port}`."));
    }
    is_reachable(bare).then(|| format!("Write `host: {bare}`: only the address, without a scheme, a path, or spaces."))
}

pub(super) fn problem(text: &str) -> Option<Problem> {
    if is_reachable(text) {
        return None;
    }
    let message = match text {
        "" => "`host` is empty".to_string(),
        _ if text.parse::<IpAddr>().is_err() && looks_like_ipv4(text) => {
            format!("`{text}` is not an IP address: it takes four numbers from 0 to 255, with no leading zeros")
        }
        _ => format!("`{text}` is not a host name or an IP address"),
    };
    let hint =
        meant(text).unwrap_or_else(|| "Write the device's IP address, such as 192.168.1.10, or its name on the network.".to_string());
    Some(Problem::new(diag::HOST, &message, &hint))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_drv_083_a_host_is_one_name_or_one_address() {
        for good in ["192.168.10.20", "plc-01", "plc_01", "PLC.local", "broker.farm.", "1plc.example", "::1", "fe80::1%eth0", "a"] {
            assert_eq!(problem(good), None, "{good}");
        }
        let hinted = [
            ("10.0.0.1:1883", "`host: 10.0.0.1` and, on a line of its own, `port: 1883`"),
            ("opc.tcp://plc_01:4840/ua", "`port: 4840`"),
            ("mqtt://broker.farm", "`host: broker.farm`"),
            ("[::1]", "`host: \"::1\"`"),
            ("[::1]:502", "`host: \"::1\"`"),
            ("10.0.0.1/24", "`host: 10.0.0.1`"),
            ("10.0.0.300", "192.168.1.10"),
            ("192.168.1", "192.168.1.10"),
            ("192.168.010.5", "192.168.1.10"),
            ("", "192.168.1.10"),
            ("my plc", "192.168.1.10"),
            ("plc..local", "192.168.1.10"),
            ("-oProxy", "192.168.1.10"),
            ("10.0.0.1:99999", "192.168.1.10"),
        ];
        for (bad, hint) in hinted {
            let found = problem(bad).unwrap_or_else(|| panic!("{bad} is accepted"));
            assert!(found.hint.contains(hint), "{bad}: {found:?}");
        }
    }
}
