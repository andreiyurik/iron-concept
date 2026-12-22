mod section;

pub use section::Section;

use crate::diag::Rule;
use crate::model::Connection;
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

            #[must_use]
            pub fn scheme(self) -> &'static str {
                match self {
                    $(Protocol::$name => $module::SCHEME,)+
                }
            }

            #[must_use]
            pub fn connection_fields(self) -> &'static [&'static str] {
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
                    #[allow(unreachable_patterns)]
                    _ => None,
                }
            }

            $(
                #[must_use]
                pub fn $module(&self) -> Option<&$module::Address> {
                    match self {
                        Address::$name(address) => Some(address),
                        #[allow(unreachable_patterns)]
                        _ => None,
                    }
                }
            )+
        }

        impl Settings {
            $(
                #[must_use]
                pub fn $module(&self) -> Option<&$module::Settings> {
                    match self {
                        Settings::$name(settings) => Some(settings),
                        #[allow(unreachable_patterns)]
                        _ => None,
                    }
                }
            )+
        }
    };
}

protocols! {
    Modbus => modbus;
}

impl Protocol {
    #[must_use]
    pub fn of_scheme(scheme: &str) -> Option<Protocol> {
        Protocol::ALL.iter().copied().find(|p| p.scheme() == scheme)
    }

    #[must_use]
    pub fn covering(fields: &[&str]) -> Protocol {
        let covers = |p: &Protocol| fields.iter().all(|f| p.connection_fields().contains(f));
        Protocol::ALL.iter().copied().find(covers).unwrap_or(Protocol::ALL[0])
    }

    #[must_use]
    pub fn schemes() -> String {
        Protocol::ALL.iter().map(|p| format!("{}://", p.scheme())).collect::<Vec<_>>().join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{self, CONNECTION_FIELDS};

    #[test]
    fn every_connection_field_belongs_to_a_protocol_and_every_protocol_field_is_in_the_schema() {
        for protocol in Protocol::ALL {
            for name in protocol.connection_fields() {
                assert!(schema::find(&CONNECTION_FIELDS, name).is_some(), "{name} of {} is not in the schema", protocol.scheme());
            }
        }
        for field in CONNECTION_FIELDS {
            assert!(Protocol::ALL.iter().any(|p| p.connection_fields().contains(&field.name)), "{} belongs to no protocol", field.name);
        }
    }
}
