use super::Validator;
use crate::diag::{self, Rule};
use crate::model::{Connection, Field, Setting, MAX_PORT};
use crate::schema::{CONNECTIONS, CONNECTION_FIELDS};
use crate::yaml::{Node, Span, Value};
use iron_domain::decode::ByteOrder;
use iron_domain::path::{is_path_segment, Alias};
use iron_domain::poll::MAX_REGISTERS;
use iron_domain::time::Millis;
use std::collections::BTreeMap;
use std::net::IpAddr;

impl Validator<'_> {
    pub(super) fn connections(&mut self, file: &str, root: &Node) {
        const WHOLE: [(&str, (f64, f64)); 6] = [
            ("port", (1.0, MAX_PORT as f64)),
            ("unit", (0.0, 255.0)),
            ("retries", (0.0, 100.0)),
            ("max_block", (1.0, MAX_REGISTERS as f64)),
            ("max_gap", (0.0, MAX_REGISTERS as f64)),
            ("concurrency", (1.0, 64.0)),
        ];
        for c in root.entries().unwrap_or_default() {
            if !is_path_segment(&c.key) {
                let message = format!("connection alias `{}` is not a path segment", c.key);
                let hint = format!("Use lowercase letters, digits, and `_`, starting with a letter, such as `{}`.", Alias::of_host(&c.key));
                self.report(diag::ALIAS_NAME, file, &c.key, c.key_span, &message, &hint);
            }
            let fields = self.section(file, &c.key, c, "a connection");
            self.fields(file, &c.key, fields, &CONNECTION_FIELDS, None);
            if let Some(o) = c.value.get("order").filter(|o| o.as_str().and_then(ByteOrder::parse).is_none()) {
                let hint = format!("Use {}.", ByteOrder::NAMES);
                self.report(diag::CONNECTION, file, &format!("{}.order", c.key), o.span, "unknown byte order", &hint);
            }
            self.durations(file, &c.key, &c.value, &["timeout"]);
            if c.value.get("timeout").and_then(Node::as_millis) == Some(Millis::ZERO) {
                let span = c.value.get("timeout").map_or(c.key_span, |t| t.span);
                self.report(
                    diag::ZERO_TIMEOUT,
                    file,
                    &format!("{}.timeout", c.key),
                    span,
                    "timeout must be greater than zero",
                    "Write a timeout such as 1s.",
                );
            }
            let max_block = c.value.get("max_block").map(|m| m.as_f64().filter(|n| (1.0..=f64::from(MAX_REGISTERS)).contains(n)));
            self.max_blocks.insert(c.key.clone(), max_block);
            let host = c.value.get("host").and_then(Node::as_str).unwrap_or(&c.key);
            let defaults = Connection::literal(host);
            let whole = |key: &str| c.value.get(key).and_then(Node::as_f64).filter(|n| n.fract() == 0.0 && *n >= 0.0);
            let connection = Connection {
                port: whole("port").and_then(|n| u16::try_from(n as u64).ok()).unwrap_or(defaults.port),
                unit: whole("unit").and_then(|n| u8::try_from(n as u64).ok()).unwrap_or(defaults.unit),
                order: c.value.get("order").and_then(Node::as_str).and_then(ByteOrder::parse).unwrap_or(defaults.order),
                timeout: c.value.get("timeout").and_then(Node::as_millis).unwrap_or(defaults.timeout),
                retries: whole("retries").and_then(|n| u32::try_from(n as u64).ok()).unwrap_or(defaults.retries),
                max_block: whole("max_block").and_then(|n| u16::try_from(n as u64).ok()).unwrap_or(defaults.max_block),
                max_gap: whole("max_gap").and_then(|n| u16::try_from(n as u64).ok()).unwrap_or(defaults.max_gap),
                ..defaults
            };
            let written = |key: &str| c.value.get(key).is_some();
            let candidates = [
                ("host", connection.host.clone()),
                ("port", connection.port.to_string()),
                ("unit", connection.unit.to_string()),
                ("order", connection.order.name().to_string()),
                ("timeout", connection.timeout.text()),
                ("retries", connection.retries.to_string()),
                ("max_block", connection.max_block.to_string()),
                ("max_gap", connection.max_gap.to_string()),
            ];
            let defaults = candidates
                .into_iter()
                .filter(|(key, _)| !written(key))
                .map(|(key, value)| Setting { field: Field::Direct(key), value: Value::Raw(value) })
                .collect();
            let declaration = self.declaration(file, c, defaults, Vec::new());
            if let Ok(alias) = Alias::parse(&c.key) {
                self.project.connections.insert(alias.clone(), connection);
                if let Some(declaration) = declaration {
                    self.project.declared.connections.insert(alias, declaration);
                }
            }
            for (key, range) in WHOLE {
                self.numbers(diag::CONNECTION, file, &c.key, &c.value, &[key], range, true);
            }
        }
    }

    pub(super) fn check_modbus_connections(&mut self) {
        let mut found: Vec<(Rule, String, String, Span, String, String)> = Vec::new();
        let mut segments: BTreeMap<String, String> = BTreeMap::new();
        let has_connections_file = self.files.contains_key(CONNECTIONS.location.path());
        for u in &self.modbus {
            if let Some(max_block) = self.max_blocks.get(&u.host) {
                let Some(limit) = max_block.unwrap_or(Some(f64::from(MAX_REGISTERS))) else { continue };
                if let Some(width) = u.width.filter(|w| *w as f64 > limit) {
                    let message =
                        format!("this value needs {width} registers in one request, but connection `{}` has max_block {limit}", u.host);
                    let hint = format!("Raise max_block of `{}` to at least {width}; a value is never split across requests.", u.host);
                    found.push((diag::CONNECTION_BLOCK, u.file.clone(), u.path.clone(), u.span, message, hint));
                }
                continue;
            }
            if has_connections_file && !is_hostname_or_ip(&u.host) {
                let message = format!("`{}` is not an alias in config/connections.yaml, nor a hostname or IP address", u.host);
                let defined: Vec<&str> = self.max_blocks.keys().map(String::as_str).collect();
                let hint =
                    format!("Define `{}` in config/connections.yaml, or use an alias defined there ({}).", u.host, defined.join(", "));
                found.push((diag::UNDEFINED_ALIAS, u.file.clone(), u.path.clone(), u.span, message, hint));
                continue;
            }
            let segment = Alias::of_host(&u.host).into_string();
            let clash = if self.max_blocks.contains_key(&segment) {
                Some(format!("alias `{segment}`"))
            } else {
                segments.get(&segment).filter(|other| **other != u.host).map(|other| format!("host `{other}`"))
            };
            segments.entry(segment.clone()).or_insert_with(|| u.host.clone());
            if let Some(clash) = clash {
                let message = format!("host `{}` is named `{segment}` in system tags, the same as {clash}", u.host);
                let hint = "Define an alias for this host in config/connections.yaml and use it in the source.".to_string();
                found.push((diag::HOST_SEGMENT, u.file.clone(), u.path.clone(), u.span, message, hint));
            }
        }
        for (rule, file, path, span, message, hint) in found {
            self.report(rule, &file, &path, span, &message, &hint);
        }
    }
}

fn is_hostname_or_ip(host: &str) -> bool {
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
    bare.parse::<IpAddr>().is_ok() || is_hostname(host)
}

fn is_hostname(host: &str) -> bool {
    host.len() <= 253
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
}
