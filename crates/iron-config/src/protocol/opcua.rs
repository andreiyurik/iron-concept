use super::{Access, Problem, Section};
use crate::diag;
use crate::model::{Connection, MAX_PORT};
use crate::schema::Shape::{Number, Text};
use crate::schema::{field, FieldSpec, EVIDENCE};
use iron_domain::time::Millis;
use iron_domain::TagType;

pub const SCHEME: &str = "opcua";
pub const CONNECTION_FIELDS: &[FieldSpec] = &[
    field("host", Text),
    field("port", Number),
    field("path", Text),
    field("security", Text),
    field("server_certificate", Text),
    field("user", Text),
    field("timeout", Text),
    EVIDENCE,
];
pub const DEFAULT_PORT: u16 = 4840;
pub const DEFAULT_TIMEOUT: Millis = Millis::from_secs(5);
pub const PASSWORD_VARIABLE_PREFIX: &str = "IRON_OPCUA_PASSWORD_";
const GRAMMAR: &str = "Expected opcua://<host>/[ns=<n>;]s=<name>, or i=<number> or g=<guid> in place of s=<name>.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub host: String,
    pub node: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    None,
    Aes128Sha256RsaOaep,
    Basic256Sha256,
    Aes256Sha256RsaPss,
}

impl Security {
    pub const ALL: [Security; 4] =
        [Security::None, Security::Aes128Sha256RsaOaep, Security::Basic256Sha256, Security::Aes256Sha256RsaPss];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Security::None => "none",
            Security::Aes128Sha256RsaOaep => "Aes128_Sha256_RsaOaep",
            Security::Basic256Sha256 => "Basic256Sha256",
            Security::Aes256Sha256RsaPss => "Aes256_Sha256_RsaPss",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Security> {
        Security::ALL.into_iter().find(|s| s.name() == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    #[must_use]
    pub fn parse(text: &str) -> Option<Fingerprint> {
        let hex: String = text.chars().filter(|c| *c != ':').collect();
        if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut bytes = [0; 32];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
        }
        Some(Fingerprint(bytes))
    }
}

impl std::fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":"))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub host: String,
    pub port: u16,
    pub path: String,
    pub security: Security,
    pub server_certificate: Option<Fingerprint>,
    pub user: Option<String>,
}

#[must_use]
pub fn password_variable(alias: &str) -> String {
    format!("{PASSWORD_VARIABLE_PREFIX}{}", alias.to_ascii_uppercase())
}

pub fn parse(uri: &str) -> Result<Address, Problem> {
    let malformed = |message: &str| Problem::new(diag::BAD_ADDRESS, message, GRAMMAR);
    let (host, node) = uri
        .strip_prefix("opcua://")
        .and_then(|rest| rest.split_once('/'))
        .filter(|(host, _)| !host.is_empty())
        .ok_or_else(|| malformed("expected a host and a node id"))?;
    let identifier = match node.strip_prefix("ns=") {
        Some(rest) => {
            let (namespace, identifier) = rest.split_once(';').ok_or_else(|| malformed("`ns=` needs a `;` and an identifier after it"))?;
            digits(namespace)
                .and_then(|n| n.parse::<u16>().ok())
                .ok_or_else(|| malformed("the namespace index must be a whole number, from 0 to 65535"))?;
            identifier
        }
        None => node,
    };
    let valid = match identifier.split_once('=') {
        Some(("s", name)) => !name.is_empty(),
        Some(("i", number)) => digits(number).is_some_and(|n| n.parse::<u32>().is_ok()),
        Some(("g", guid)) => is_guid(guid),
        _ => false,
    };
    if !valid {
        return Err(malformed(&format!("'{identifier}' is not a node identifier")));
    }
    Ok(Address { host: host.to_string(), node: node.to_string() })
}

fn digits(text: &str) -> Option<&str> {
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())).then_some(text)
}

fn is_guid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.iter().map(|g| g.len()).eq([8, 4, 4, 4, 12]) && groups.iter().all(|g| g.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[must_use]
pub fn misuse(_: &Address, _: Option<TagType>, _: Access) -> Vec<Problem> {
    Vec::new()
}

#[must_use]
pub fn unfit(_: &Address, _: TagType, _: &Settings) -> Option<Problem> {
    None
}

#[must_use]
pub fn endpoint(settings: &Settings) -> String {
    format!("{}:{}", settings.host, settings.port)
}

#[must_use]
pub fn concerns(name: &str, settings: &Settings) -> Vec<Problem> {
    let mut problems = Vec::new();
    if settings.security == Security::None {
        let message = format!("connection `{name}` is not encrypted and not authenticated: anyone on its network can read and change what passes");
        let hint = "In config/connections.yaml set `security: Basic256Sha256` (or stronger, as the server offers), `server_certificate`, and `user`.";
        problems.push(Problem::new(diag::OPEN_CONNECTION, &message, hint));
        return problems;
    }
    if settings.user.is_none() {
        let message = format!("connection `{name}` is encrypted, but IRON logs in to the server anonymously");
        let hint = format!("Set `user:` and give its password in the {} environment variable.", password_variable(name));
        problems.push(Problem::new(diag::OPEN_CONNECTION, &message, &hint));
    }
    if settings.server_certificate.is_none() {
        let message = format!("connection `{name}` trusts no server certificate yet, so it will not connect");
        let hint = "Start IRON once: the log line `server certificate not trusted` names the certificate's SHA-256. Compare it with the one the server shows, then write it as `server_certificate:`.";
        problems.push(Problem::new(diag::UNPINNED_CERTIFICATE, &message, hint));
    }
    problems
}

#[must_use]
pub fn literal(host: &str) -> Connection {
    let settings =
        Settings { host: host.to_string(), port: DEFAULT_PORT, path: String::new(), security: Security::None, server_certificate: None, user: None };
    Connection {
        timeout: DEFAULT_TIMEOUT,
        retries: 0,
        settings: super::Settings::Opcua(settings),
    }
}

pub fn read(section: &mut Section<'_>) -> Connection {
    let host = section.host();
    let port = section.whole("port", (1, MAX_PORT), DEFAULT_PORT);
    let path = section.text("path").unwrap_or_default().trim_start_matches('/').to_string();
    let names = Security::ALL.map(Security::name).join(", ");
    let unknown = Problem::new(diag::CONNECTION, "unknown security policy", &format!("Use one of {names}."));
    let security = section.one_of("security", Security::parse, unknown, (Security::None.name(), Security::None));
    let server_certificate = section.text("server_certificate").and_then(|text| {
        let parsed = Fingerprint::parse(text);
        if parsed.is_none() {
            let hint = "Write the 64 hexadecimal digits of the certificate's SHA-256, with or without colons.";
            section.problem("server_certificate", Problem::new(diag::CONNECTION, "not a SHA-256 fingerprint", hint));
        }
        parsed
    });
    let user = section.text("user").map(str::to_string);
    let open = section.text("security").is_none_or(|written| Security::parse(written) == Some(Security::None));
    if open {
        for field in ["server_certificate", "user"] {
            let message = format!("`{field}` has no effect without `security`: nothing would be encrypted, a password included");
            let hint = "Set `security: Basic256Sha256` or a stronger policy the server offers, or remove the field.";
            section.problem(field, Problem::new(diag::OPCUA_SECURITY, &message, hint));
        }
    }
    let timeout = section.positive_duration("timeout", DEFAULT_TIMEOUT);
    let settings = Settings { host, port, path, security, server_certificate, user };
    Connection { timeout, retries: 0, settings: super::Settings::Opcua(settings) }
}
