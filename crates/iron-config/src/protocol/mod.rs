mod host;
mod section;

pub use section::Section;

use crate::diag::{self, Rule};
use crate::model::Connection;
use crate::schema::{self, FieldSpec};
use iron_domain::TagType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub rule: Rule,
    pub message: String,
    pub hint: String,
}

impl Problem {
    #[must_use]
    pub fn new(rule: Rule, message: &str, hint: &str) -> Problem {
        Problem { rule, message: message.to_string(), hint: hint.to_string() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clash {
    pub field: &'static str,
    pub problem: Problem,
}

fn same_host(host: &str) -> String {
    let name = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let bare = name.strip_prefix('[').and_then(|n| n.strip_suffix(']')).unwrap_or(&name);
    bare.parse::<std::net::IpAddr>().map_or_else(|_| name.clone(), |ip| ip.to_canonical().to_string())
}

macro_rules! protocols {
    ($($name:ident => $module:ident;)+) => {
        $(pub mod $module;)+

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Protocol {
            $($name,)+
        }

        #[derive(Debug, Clone, PartialEq)]
        pub enum Address {
            $($name($module::Address),)+
        }

        #[derive(Debug, Clone, PartialEq)]
        pub enum Settings {
            $($name($module::Settings),)+
        }

        impl Protocol {
            pub const ALL: &'static [Protocol] = &[$(Protocol::$name,)+];
            pub(crate) const CONNECTION_FIELDS: &'static [&'static [FieldSpec]] = &[$($module::CONNECTION_FIELDS,)+];

            #[must_use]
            pub fn scheme(self) -> &'static str {
                match self {
                    $(Protocol::$name => $module::SCHEME,)+
                }
            }

            #[must_use]
            pub fn connection_fields(self) -> &'static [FieldSpec] {
                match self {
                    $(Protocol::$name => $module::CONNECTION_FIELDS,)+
                }
            }

            pub fn parse(self, uri: &str) -> Result<Address, Problem> {
                self.only_a_name_as_host(uri)?;
                match self {
                    $(Protocol::$name => $module::parse(uri).map(Address::$name),)+
                }
            }

            #[must_use]
            pub fn literal(self, host: &str) -> Connection {
                match self {
                    $(Protocol::$name => $module::literal(host),)+
                }
            }

            pub fn read(self, section: &mut Section<'_>) -> Connection {
                match self {
                    $(Protocol::$name => $module::read(section),)+
                }
            }
        }

        impl Address {
            #[must_use]
            pub fn protocol(&self) -> Protocol {
                match self {
                    $(Address::$name(_) => Protocol::$name,)+
                }
            }

            #[must_use]
            pub fn host(&self) -> &str {
                match self {
                    $(Address::$name(address) => &address.host,)+
                }
            }

            #[must_use]
            pub fn misuse(&self, ty: Option<TagType>, access: Access) -> Vec<Problem> {
                match self {
                    $(Address::$name(address) => $module::misuse(address, ty, access),)+
                }
            }

            #[must_use]
            pub fn unfit(&self, ty: TagType, connection: &Connection) -> Option<Problem> {
                match (self, &connection.settings) {
                    $((Address::$name(address), Settings::$name(settings)) => $module::unfit(address, ty, settings),)+
                    _ => None,
                }
            }

            $(
                #[must_use]
                pub fn $module(&self) -> Option<&$module::Address> {
                    match self {
                        Address::$name(address) => Some(address),
                            _ => None,
                    }
                }
            )+
        }

        impl Settings {
            #[must_use]
            pub fn device(&self) -> String {
                match self {
                    $(Settings::$name(settings) => $module::device(settings),)+
                }
            }

            #[must_use]
            pub fn endpoint(&self) -> String {
                match self {
                    $(Settings::$name(settings) => $module::endpoint(settings),)+
                }
            }

            #[must_use]
            pub fn concerns(&self, name: &str) -> Vec<Problem> {
                match self {
                    $(Settings::$name(settings) => $module::concerns(name, settings),)+
                }
            }

            #[must_use]
            pub fn clash(&self, other: &Settings, other_name: &str) -> Option<Clash> {
                match (self, other) {
                    $((Settings::$name(settings), Settings::$name(other)) => $module::clash(settings, other, other_name),)+
                    #[allow(unreachable_patterns)]
                    _ => None,
                }
            }

            $(
                #[must_use]
                pub fn $module(&self) -> Option<&$module::Settings> {
                    match self {
                        Settings::$name(settings) => Some(settings),
                            _ => None,
                    }
                }
            )+
        }
    };
}

protocols! {
    Modbus => modbus;
    S7 => s7;
    Opcua => opcua;
    Mqtt => mqtt;
}

impl Protocol {
    #[must_use]
    pub fn of_scheme(scheme: &str) -> Option<Protocol> {
        Protocol::ALL.iter().copied().find(|p| p.scheme() == scheme)
    }

    fn only_a_name_as_host(self, uri: &str) -> Result<(), Problem> {
        let host = uri.split_once("://").map_or(uri, |(_, rest)| rest).split('/').next().unwrap_or_default();
        if !host.contains([':', '@']) {
            return match host::problem(host) {
                Some(problem) if !host.is_empty() => Err(problem),
                _ => Ok(()),
            };
        }
        let login = self.password_prefix().map(|prefix| format!(", a user in `user:`, its password in {prefix}<NAME>")).unwrap_or_default();
        let hint = format!(
            "Name the connection in config/connections.yaml: the address in `host:`, a port in `port:`{login}. Then write {}://<name>/ and the rest.",
            self.scheme()
        );
        Err(Problem::new(diag::BAD_ADDRESS, "the host in an address is only a name: it takes no port, user, or password", &hint))
    }

    #[must_use]
    pub fn password_prefix(self) -> Option<&'static str> {
        match self {
            Protocol::Opcua => Some(opcua::PASSWORD_VARIABLE_PREFIX),
            Protocol::Mqtt => Some(mqtt::PASSWORD_VARIABLE_PREFIX),
            Protocol::Modbus | Protocol::S7 => None,
        }
    }

    #[must_use]
    pub fn password_variable(self, alias: &str) -> Option<String> {
        match self {
            Protocol::Opcua => Some(opcua::password_variable(alias)),
            Protocol::Mqtt => Some(mqtt::password_variable(alias)),
            Protocol::Modbus | Protocol::S7 => None,
        }
    }

    #[must_use]
    pub fn covering(fields: &[&str]) -> Protocol {
        let covers = |p: &Protocol| fields.iter().all(|f| schema::find(p.connection_fields(), f).is_some());
        Protocol::ALL.iter().copied().find(covers).unwrap_or(Protocol::ALL[0])
    }

    #[must_use]
    pub fn schemes() -> String {
        Protocol::ALL.iter().map(|p| format!("{}://", p.scheme())).collect::<Vec<_>>().join(", ")
    }
}

impl Settings {
    #[must_use]
    pub fn login(&self, alias: &str) -> Option<(&str, String)> {
        match self {
            Settings::Opcua(settings) => Some((settings.user.as_deref()?, opcua::password_variable(alias))),
            Settings::Mqtt(settings) => Some((settings.user.as_deref()?, mqtt::password_variable(alias))),
            Settings::Modbus(_) | Settings::S7(_) => None,
        }
    }
}

impl Address {
    #[must_use]
    pub fn needs_feedback(&self) -> bool {
        self.sends_on_its_own()
    }

    #[must_use]
    pub fn sends_on_its_own(&self) -> bool {
        matches!(self, Address::Mqtt(_))
    }

    #[must_use]
    pub fn unconfirmed_by(&self, feedback: &Address) -> Option<Problem> {
        let Address::Mqtt(source) = feedback else { return None };
        let target = self.mqtt();
        if target.is_some_and(|target| target.topic == source.topic) {
            let message =
                "the feedback tag reads the topic this command is published on, so IRON would hear itself and call the command done";
            return Some(Problem::new(diag::MQTT_FEEDBACK, message, "Name a tag on the topic where the device reports its state."));
        }
        if target.is_some_and(|target| target.host == source.host) {
            return None;
        }
        let message = format!(
            "the feedback tag reads `mqtt://{}`, which is not the connection this command goes out on: a value said before the command would confirm it",
            source.host
        );
        let hint = "MQTT does not say when a value was measured, and only on the command's own connection does IRON know which messages came after it. Name a feedback tag that is read through the same connection as `target`, or one that is not read over MQTT.";
        Some(Problem::new(diag::MQTT_FEEDBACK, &message, hint))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::CONNECTION_FIELDS;

    #[test]
    fn the_schema_of_a_connection_is_the_fields_of_every_protocol_each_once() {
        for field in Protocol::ALL.iter().flat_map(|p| p.connection_fields()) {
            assert_eq!(CONNECTION_FIELDS.iter().filter(|f| *f == field).count(), 1, "{} means two things, or is missing", field.name);
        }
        for (i, field) in CONNECTION_FIELDS.iter().enumerate() {
            assert!(!CONNECTION_FIELDS[..i].iter().any(|f| f.name == field.name), "{} is listed twice", field.name);
        }
    }
}
