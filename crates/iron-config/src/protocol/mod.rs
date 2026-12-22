mod section;

pub use section::Section;

use crate::diag::Rule;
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
        matches!(self, Address::Mqtt(_))
    }

    #[must_use]
    pub fn hears_itself_on(&self, read: &Address) -> bool {
        matches!((self, read), (Address::Mqtt(target), Address::Mqtt(source)) if target.topic == source.topic)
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
