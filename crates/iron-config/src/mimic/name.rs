use super::DIR;
use iron_domain::path::is_path_segment;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MimicName {
    name: String,
    file: String,
}

impl MimicName {
    #[must_use]
    pub fn parse(name: &str) -> Option<MimicName> {
        is_path_segment(name).then(|| MimicName { name: name.to_string(), file: format!("{DIR}{name}.svg") })
    }

    #[must_use]
    pub fn of_file(file: &str) -> Option<MimicName> {
        file.strip_prefix(DIR).and_then(|rest| rest.strip_suffix(".svg")).and_then(MimicName::parse)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn file(&self) -> &str {
        &self.file
    }
}

impl fmt::Display for MimicName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
