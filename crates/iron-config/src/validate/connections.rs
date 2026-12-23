use super::{ConnectionUse, Validator};
use crate::diag::{self, Diagnostic, Severity};
use crate::files::Files;
use crate::model::{Connection, Project};
use crate::protocol::{Access, Clash, Problem, Protocol, Section};
use crate::schema::{self, CONNECTIONS, CONNECTION_FIELDS};
use crate::yaml::{self, Node};
use iron_domain::path::{is_path_segment, Alias};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

#[must_use]
pub fn missing_passwords(files: &Files, project: &Project, is_set: impl Fn(&str) -> bool) -> Vec<Diagnostic> {
    let mut v = Validator::new(files);
    let file = CONNECTIONS.location.path();
    let Some(root) = files.get(file).and_then(|src| yaml::parse(src).0) else { return Vec::new() };
    for c in root.entries().unwrap_or_default() {
        let login = project.connections.get(c.key.as_str()).and_then(|connection| connection.settings.login(&c.key));
        if let Some((user, variable)) = login.filter(|(_, variable)| !is_set(variable)) {
            let message = format!("`{}` logs in as `{user}`, but {variable} is not set", c.key);
            let hint = format!("Set the password in the server's environment: `read -rs {variable} && export {variable}` in a shell, or an EnvironmentFile only its owner can read for a service.");
            v.report(diag::MISSING_PASSWORD, file, &format!("{}.user", c.key), c.key_span, &message, &hint);
        }
    }
    v.diags
}

impl Validator<'_> {
    pub(super) fn connections(&mut self, file: &str, root: &Node) {
        let mut sound: Vec<(&str, Connection)> = Vec::new();
        for c in root.entries().unwrap_or_default() {
            if !is_path_segment(&c.key) {
                let message = format!("connection alias `{}` is not a path segment", c.key);
                let hint = format!("Use lowercase letters, digits, and `_`, starting with a letter, such as `{}`.", Alias::of_host(&c.key));
                self.report(diag::ALIAS_NAME, file, &c.key, c.key_span, &message, &hint);
            }
            let fields = self.section(file, &c.key, c, "a connection");
            let used_by = self.uses.iter().find(|u| u.address.host() == c.key).map(|u| u.address.protocol());
            let written: Vec<&str> =
                fields.iter().map(|f| f.key.as_str()).filter(|f| schema::find(CONNECTION_FIELDS, f).is_some()).collect();
            let protocol = used_by.unwrap_or_else(|| Protocol::covering(&written));
            let hint = protocol.password_variable(&c.key).map_or_else(
                || format!("Remove it: a {}:// connection takes no password.", protocol.scheme()),
                |variable| format!("Remove it and set the {variable} environment variable of the server."),
            );
            let published = "a password in configuration would be published with the repository";
            self.fields(file, &c.key, fields, CONNECTION_FIELDS, Some(("password", diag::PASSWORD_FIELD, published, &hint)));
            let known = protocol.connection_fields();
            for f in fields.iter().filter(|f| written.contains(&f.key.as_str()) && schema::find(known, &f.key).is_none()) {
                let message = format!("`{}` does not apply to a {}:// connection", f.key, protocol.scheme());
                let hint = format!("Remove it. A {}:// connection takes: {}.", protocol.scheme(), schema::known_fields(known));
                self.report(diag::CONNECTION_FIELD, file, &format!("{}.{}", c.key, f.key), f.key_span, &message, &hint);
            }
            let mut section = Section::new(c);
            let connection = protocol.read(&mut section);
            let Section { defaults, problems, .. } = section;
            let concerns = if problems.is_empty() { connection.settings.concerns(&c.key) } else { Vec::new() };
            if problems.is_empty() {
                let is_error = |clash: &Clash| clash.problem.rule.severity() == Severity::Error;
                let clashes = sound.iter().filter_map(|(name, other)| connection.settings.clash(&other.settings, name));
                let clash = clashes.reduce(|worst, next| if is_error(&next) && !is_error(&worst) { next } else { worst });
                if clash.as_ref().is_none_or(|c| !is_error(c)) {
                    sound.push((&c.key, connection.clone()));
                }
                if let Some(Clash { field, problem: p }) = clash {
                    let span = c.value.get(field).map_or(c.key_span, |node| node.span);
                    self.report(p.rule, file, &format!("{}.{field}", c.key), span, &p.message, &p.hint);
                }
            }
            for (field, span, p) in problems {
                self.report(p.rule, file, &format!("{}.{field}", c.key), span, &p.message, &p.hint);
            }
            for p in concerns {
                self.report(p.rule, file, &c.key, c.key_span, &p.message, &p.hint);
            }
            let declaration = self.declaration(file, c, defaults, Vec::new());
            self.connections.insert(c.key.clone(), connection.clone());
            if let Ok(alias) = Alias::parse(&c.key) {
                self.project.connections.insert(alias.clone(), connection);
                if let Some(declaration) = declaration {
                    self.project.declared.connections.insert(alias, declaration);
                }
            }
        }
    }

    pub(super) fn check_commanded_connections(&mut self) {
        if self.has_errors() {
            return;
        }
        let alias = |u: &ConnectionUse| {
            let host = u.address.host();
            self.connections.get_key_value(host).map_or_else(|| Alias::of_host(host).into_string(), |(alias, _)| alias.clone())
        };
        let read: BTreeSet<String> = self.uses.iter().filter(|u| u.access == Access::Read).map(alias).collect();
        let alone = self.uses.iter().filter(|u| u.access == Access::Write && !read.contains(&alias(u)));
        let found: Vec<_> = alone.map(|u| (u.file.clone(), u.path.clone(), u.span, u.address.host().to_string())).collect();
        for (file, path, span, host) in found {
            let message = format!("no tag reads `{host}`, so IRON would not connect to it and could not send this command");
            let hint = "Add a tag whose `source` is on the same connection: best, the value this command changes.";
            self.report(diag::COMMAND_ALONE, &file, &path, span, &message, hint);
        }
    }

    pub(super) fn check_connections(&mut self) {
        let mut found: Vec<(&ConnectionUse, Problem)> = Vec::new();
        let mut segments: BTreeMap<String, &str> = BTreeMap::new();
        let mut protocols: BTreeMap<&str, Protocol> = BTreeMap::new();
        let has_connections_file = self.files.contains_key(CONNECTIONS.location.path());
        for u in &self.uses {
            let (host, protocol) = (u.address.host(), u.address.protocol());
            let seen = protocols.contains_key(host);
            let first = *protocols.entry(host).or_insert(protocol);
            if first != protocol {
                let message = format!("`{host}` is used by both {}:// and {}:// addresses", first.scheme(), protocol.scheme());
                let hint =
                    "One connection speaks one protocol. Define an alias for each in config/connections.yaml, both with the same `host`.";
                found.push((u, Problem::new(diag::MIXED_PROTOCOLS, &message, hint)));
                continue;
            }
            if !seen && !self.connections.contains_key(host) {
                found.extend(protocol.literal(host).settings.concerns(host).into_iter().map(|p| (u, p)));
            }
            if u.access == Access::Write {
                continue;
            }
            if let Some(connection) = self.connections.get(host) {
                found.extend(u.ty.and_then(|ty| u.address.unfit(ty, connection)).map(|p| (u, p)));
                continue;
            }
            if has_connections_file && !is_hostname_or_ip(host) {
                let message = format!("`{host}` is not an alias in config/connections.yaml, nor a hostname or IP address");
                let defined: Vec<&str> = self.connections.keys().map(String::as_str).collect();
                let hint = format!("Define `{host}` in config/connections.yaml, or use an alias defined there ({}).", defined.join(", "));
                found.push((u, Problem::new(diag::UNDEFINED_ALIAS, &message, &hint)));
                continue;
            }
            let segment = Alias::of_host(host).into_string();
            let clash = if self.connections.contains_key(&segment) {
                Some(format!("alias `{segment}`"))
            } else {
                segments.get(&segment).filter(|other| **other != host).map(|other| format!("host `{other}`"))
            };
            if let Some(clash) = clash {
                let message = format!("host `{host}` is named `{segment}` in system tags, the same as {clash}");
                let hint = "Define an alias for this host in config/connections.yaml and use it in the source.";
                found.push((u, Problem::new(diag::HOST_SEGMENT, &message, hint)));
            }
            segments.entry(segment).or_insert(host);
        }
        let found: Vec<_> = found.into_iter().map(|(u, p)| (u.file.clone(), u.path.clone(), u.span, p)).collect();
        for (file, path, span, p) in found {
            self.report(p.rule, &file, &path, span, &p.message, &p.hint);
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
