use super::opcua::Fingerprint;
use super::{same_host, Access, Clash, Problem, Section};
use crate::diag;
use crate::model::{Connection, MAX_PORT};
use crate::schema::Shape::{Number, Text};
use crate::schema::{field, FieldSpec, EVIDENCE};
use iron_domain::time::Millis;
use iron_domain::TagType;

pub const SCHEME: &str = "mqtt";
pub const CONNECTION_FIELDS: &[FieldSpec] = &[
    field("host", Text),
    field("port", Number),
    field("security", Text),
    field("server_certificate", Text),
    field("user", Text),
    field("client_id", Text),
    field("max_age", Text),
    field("timeout", Text),
    EVIDENCE,
];
pub const OPEN_PORT: u16 = 1883;
pub const TLS_PORT: u16 = 8883;
pub const DEFAULT_TIMEOUT: Millis = Millis::from_secs(5);
pub const DEFAULT_MAX_AGE: Millis = Millis::from_secs(600);
pub const PASSWORD_VARIABLE_PREFIX: &str = "IRON_MQTT_PASSWORD_";
const LONGEST_TOPIC: usize = u16::MAX as usize;
const NO_LIMIT: &str = "none";
const GRAMMAR: &str = "Expected mqtt://<host>/<topic>, then optionally ? and, separated by &: field=<key.key> for one value of a JSON payload, true=<word>&false=<word> for a bool, availability=<topic>, max_age=<duration>.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Words {
    pub yes: String,
    pub no: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaxAge {
    Limit(Millis),
    Unlimited,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub host: String,
    pub topic: String,
    pub field: Vec<String>,
    pub words: Option<Words>,
    pub availability: Option<String>,
    pub max_age: Option<MaxAge>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    None,
    Tls,
}

impl Security {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Security::None => "none",
            Security::Tls => "tls",
        }
    }

    fn parse(name: &str) -> Option<Security> {
        [Security::None, Security::Tls].into_iter().find(|s| s.name() == name)
    }

    fn port(self) -> u16 {
        match self {
            Security::None => OPEN_PORT,
            Security::Tls => TLS_PORT,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub server_certificate: Option<Fingerprint>,
    pub user: Option<String>,
    pub client_id: Option<String>,
    pub max_age: Millis,
}

impl Settings {
    #[must_use]
    pub fn max_age_of(&self, address: &Address) -> Option<Millis> {
        match address.max_age {
            Some(MaxAge::Unlimited) => None,
            Some(MaxAge::Limit(limit)) => Some(limit),
            None => Some(self.max_age),
        }
    }
}

#[must_use]
pub fn password_variable(alias: &str) -> String {
    format!("{PASSWORD_VARIABLE_PREFIX}{}", alias.to_ascii_uppercase())
}

#[must_use]
pub fn device(settings: &Settings) -> String {
    format!("mqtt {}:{}", same_host(&settings.host), settings.port)
}

#[must_use]
pub fn endpoint(settings: &Settings) -> String {
    format!("{}:{}", settings.host, settings.port)
}

fn malformed(message: &str) -> Problem {
    Problem::new(diag::BAD_ADDRESS, message, GRAMMAR)
}

fn topic(text: &str) -> Result<String, Problem> {
    if text.is_empty() {
        return Err(malformed("the topic is missing"));
    }
    if text.contains(['+', '#']) {
        let hint = "Name the one topic the value is on, exactly as the device publishes it: + and # would mix several devices into one tag.";
        return Err(Problem::new(diag::BAD_ADDRESS, &format!("topic '{text}' has a wildcard"), hint));
    }
    if text.starts_with("$share/") {
        let hint = "Write the topic after `$share/<group>/`: in a shared subscription the broker would give each message to only one client of the group.";
        return Err(Problem::new(diag::BAD_ADDRESS, "a shared subscription is not a topic", hint));
    }
    if text.contains('\0') || text.len() > LONGEST_TOPIC {
        return Err(malformed("the topic is not one MQTT allows"));
    }
    Ok(text.to_string())
}

pub fn parse(uri: &str) -> Result<Address, Problem> {
    let (host, rest) = uri
        .strip_prefix("mqtt://")
        .and_then(|rest| rest.split_once('/'))
        .filter(|(host, _)| !host.is_empty())
        .ok_or_else(|| malformed("expected a host and a topic"))?;
    let (name, query) = rest.split_once('?').map_or((rest, None), |(name, query)| (name, Some(query)));
    let mut address =
        Address { host: host.to_string(), topic: topic(name)?, field: Vec::new(), words: None, availability: None, max_age: None };
    let (mut yes, mut no) = (None, None);
    let mut seen: Vec<&str> = Vec::new();
    for parameter in query.into_iter().flat_map(|q| q.split('&')) {
        let (key, value) = parameter.split_once('=').ok_or_else(|| malformed(&format!("'{parameter}' is not <name>=<value>")))?;
        if value.is_empty() || seen.contains(&key) {
            return Err(malformed(&format!("`{key}` is empty, or given twice")));
        }
        seen.push(key);
        match key {
            "field" => {
                address.field = value.split('.').map(str::to_string).collect();
                if address.field.iter().any(String::is_empty) {
                    return Err(malformed(&format!("'{value}' is not a path of JSON keys such as ENERGY.Power")));
                }
            }
            "true" => yes = Some(value.to_string()),
            "false" => no = Some(value.to_string()),
            "availability" => address.availability = Some(topic(value)?),
            "max_age" if value == NO_LIMIT => address.max_age = Some(MaxAge::Unlimited),
            "max_age" => {
                let limit = Millis::parse(value).filter(|limit| *limit > Millis::ZERO);
                address.max_age = Some(MaxAge::Limit(limit.ok_or_else(|| malformed("`max_age` is a duration such as 15m, or none"))?));
            }
            _ => return Err(malformed(&format!("unknown parameter `{key}`"))),
        }
    }
    address.words = match (yes, no) {
        (None, None) => None,
        (Some(yes), Some(no)) if yes != no => Some(Words { yes, no }),
        _ => return Err(malformed("`true` and `false` go together and name two different payloads")),
    };
    Ok(address)
}

#[must_use]
pub fn misuse(address: &Address, ty: Option<TagType>, access: Access) -> Vec<Problem> {
    let mut problems = Vec::new();
    if address.words.is_some() && ty.is_some_and(|ty| ty != TagType::Bool) {
        let hint = "Remove `true` and `false`, or make the type bool.";
        problems.push(Problem::new(diag::MQTT_PARAMETER, "`true` and `false` name the payloads of a bool, not of a number", hint));
    }
    let index = |key: &String| key.bytes().all(|b| b.is_ascii_digit());
    if access == Access::Write {
        if address.availability.is_some() || address.max_age.is_some() {
            let hint = "Remove them from the target. They belong in the `source` of the command's feedback tag.";
            problems.push(Problem::new(diag::MQTT_PARAMETER, "`availability` and `max_age` say when a reading is old; a command has none", hint));
        }
        if address.field.iter().any(index) {
            let hint = "A command publishes an object that holds the one field, such as field=state for {\"state\":\"ON\"}.";
            problems.push(Problem::new(diag::MQTT_PARAMETER, "a command cannot set one element of a JSON array", hint));
        }
    } else if address.max_age == Some(MaxAge::Unlimited) && address.availability.is_none() {
        let hint = "Add availability=<topic> with the topic on which the device, or its last will, says online and offline; or give `max_age` a duration.";
        problems.push(Problem::new(diag::MQTT_ENDLESS, "with `max_age=none` nothing would show that the device died", hint));
    }
    problems
}

#[must_use]
pub fn unfit(_: &Address, _: TagType, _: &Settings) -> Option<Problem> {
    None
}

#[must_use]
pub fn clash(settings: &Settings, other: &Settings, other_name: &str) -> Option<Clash> {
    let id = settings.client_id.as_ref().filter(|id| other.client_id.as_ref() == Some(id))?;
    settings.host.eq_ignore_ascii_case(&other.host).then(|| {
        let hint = "Remove `client_id`, and IRON makes a unique one; or give each connection its own.";
        let (rule, message) = if settings.port == other.port {
            (diag::CONNECTION, format!("`{other_name}` connects to the same broker with the same client_id `{id}`: the broker would drop one for the other, without end"))
        } else {
            (diag::SHARED_CLIENT_ID, format!("`{other_name}` has the same client_id `{id}` on port {} of this host: if both ports are of one broker, it would drop one connection for the other, without end", other.port))
        };
        Clash { field: "client_id", problem: Problem::new(rule, &message, hint) }
    })
}

#[must_use]
pub fn concerns(name: &str, settings: &Settings) -> Vec<Problem> {
    let login = format!("`user:` with its password in the {} environment variable", password_variable(name));
    let (message, hint) = match (settings.security, &settings.user) {
        (Security::Tls, Some(_)) => return Vec::new(),
        (Security::Tls, None) => (
            format!("connection `{name}` is encrypted, but IRON logs in to the broker anonymously: whoever reaches the broker may be able to send values and commands"),
            format!("Make the broker ask for a password, and set {login}."),
        ),
        (Security::None, None) => (
            format!("connection `{name}` uses an open broker: anyone on its network can read, forge values, and send commands"),
            format!("Give the broker a TLS listener and users, then set `security: tls` and {login}."),
        ),
        (Security::None, Some(_)) => (
            format!("connection `{name}` is not encrypted: anyone on its network can read the password and everything else that passes"),
            "Give the broker a TLS listener, then set `security: tls`.".to_string(),
        ),
    };
    vec![Problem::new(diag::OPEN_CONNECTION, &message, &hint)]
}

#[must_use]
pub fn literal(host: &str) -> Connection {
    let settings = Settings {
        host: host.to_string(),
        port: OPEN_PORT,
        security: Security::None,
        server_certificate: None,
        user: None,
        client_id: None,
        max_age: DEFAULT_MAX_AGE,
    };
    Connection { timeout: DEFAULT_TIMEOUT, retries: 0, settings: super::Settings::Mqtt(settings) }
}

pub fn read(section: &mut Section<'_>) -> Connection {
    let host = section.host();
    let unknown = Problem::new(diag::CONNECTION, "unknown `security` for an MQTT broker", "Use tls or none.");
    let security = section.one_of("security", Security::parse, unknown, (Security::None.name(), Security::None));
    let port = section.whole("port", (1, MAX_PORT), security.port());
    let server_certificate = section.fingerprint("server_certificate");
    if security == Security::None {
        let hint = "Set `security: tls`, or remove the field.";
        let message = "`server_certificate` has no effect without `security: tls`";
        section.problem("server_certificate", Problem::new(diag::MQTT_CERTIFICATE, message, hint));
    }
    let user = section.text("user").map(str::to_string);
    let client_id = section.text("client_id").map(str::to_string);
    let max_age = section.positive_duration("max_age", DEFAULT_MAX_AGE);
    let timeout = section.positive_duration("timeout", DEFAULT_TIMEOUT);
    let settings = Settings { host, port, security, server_certificate, user, client_id, max_age };
    Connection { timeout, retries: 0, settings: super::Settings::Mqtt(settings) }
}
