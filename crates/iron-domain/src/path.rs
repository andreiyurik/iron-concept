use std::borrow::Borrow;
use std::fmt;
use std::str::FromStr;

pub const SYSTEM_AREA: &str = "_iron";
const SEPARATOR: char = '.';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathError {
    Empty,
    OneSegment,
    EmptySegment,
    NotASegment,
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PathError::Empty => "the name is empty",
            PathError::OneSegment => "a path needs an area and a name separated by '.'",
            PathError::EmptySegment => "a path segment cannot be empty",
            PathError::NotASegment => {
                "a name is one segment: a lowercase ASCII letter followed by lowercase letters, digits, or '_', such as edge_01 or plc_01"
            }
        })
    }
}

impl std::error::Error for PathError {}

const fn dotted(text: &[u8]) -> Result<usize, PathError> {
    if text.is_empty() {
        return Err(PathError::Empty);
    }
    let mut segments = 1;
    let mut start = 0;
    let mut i = 0;
    while i < text.len() {
        if text[i] == b'.' {
            if i == start {
                return Err(PathError::EmptySegment);
            }
            segments += 1;
            start = i + 1;
        }
        i += 1;
    }
    if start == text.len() {
        return Err(PathError::EmptySegment);
    }
    Ok(segments)
}

#[must_use]
pub fn is_path_segment(name: &str) -> bool {
    segment_bytes(name.as_bytes())
}

const fn segment_bytes(text: &[u8]) -> bool {
    if text.is_empty() || !text[0].is_ascii_lowercase() {
        return false;
    }
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_') {
            return false;
        }
        i += 1;
    }
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment(&'static str);

impl Segment {
    #[must_use]
    pub const fn new(text: &'static str) -> Segment {
        assert!(segment_bytes(text.as_bytes()), "a segment is a lowercase ASCII letter followed by lowercase letters, digits, or '_'");
        Segment(text)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl From<Segment> for EdgeId {
    fn from(segment: Segment) -> EdgeId {
        EdgeId(segment.0.to_string())
    }
}

macro_rules! text_type {
    ($name:ident) => {
        impl $name {
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }

            #[must_use]
            pub fn into_string(self) -> String {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl Borrow<str> for $name {
            fn borrow(&self) -> &str {
                &self.0
            }
        }

        impl FromStr for $name {
            type Err = PathError;

            fn from_str(text: &str) -> Result<$name, PathError> {
                $name::parse(text)
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.0 == other
            }
        }

        impl PartialEq<&str> for $name {
            fn eq(&self, other: &&str) -> bool {
                self.0 == *other
            }
        }
    };
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TagPath(String);

text_type!(TagPath);

impl TagPath {
    pub fn parse(text: &str) -> Result<TagPath, PathError> {
        match dotted(text.as_bytes())? {
            1 => Err(PathError::OneSegment),
            _ => Ok(TagPath(text.to_string())),
        }
    }

    #[must_use]
    pub fn system(owner: &EdgeId) -> TagPath {
        TagPath(format!("{SYSTEM_AREA}{SEPARATOR}{owner}"))
    }

    #[must_use]
    pub fn reserved(owner: Leaf) -> TagPath {
        TagPath(format!("{SYSTEM_AREA}{SEPARATOR}{}", owner.0))
    }

    #[must_use]
    pub fn leaf(&self, leaf: Leaf) -> TagPath {
        TagPath(format!("{self}{SEPARATOR}{}", leaf.0))
    }

    #[must_use]
    pub fn segment(&self, segment: &Alias) -> TagPath {
        TagPath(format!("{self}{SEPARATOR}{segment}"))
    }

    pub fn child(&self, name: &str) -> Result<TagPath, PathError> {
        dotted(name.as_bytes())?;
        Ok(TagPath(format!("{self}{SEPARATOR}{name}")))
    }

    fn area_str(&self) -> &str {
        self.0.split(SEPARATOR).next().unwrap_or(&self.0)
    }

    #[must_use]
    pub fn area(&self) -> AreaName {
        AreaName(self.area_str().to_string())
    }

    #[must_use]
    pub fn in_area(&self, area: &AreaName) -> bool {
        self.area_str() == area.0
    }

    #[must_use]
    pub fn in_any(&self, areas: &[AreaName]) -> bool {
        areas.iter().any(|a| self.in_area(a))
    }

    #[must_use]
    pub fn is_system(&self) -> bool {
        self.area_str() == SYSTEM_AREA
    }

    #[must_use]
    pub fn system_owner(&self) -> Option<&str> {
        let mut segments = self.0.split(SEPARATOR);
        (segments.next() == Some(SYSTEM_AREA)).then(|| segments.next()).flatten().filter(|_| segments.next().is_some())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandPath(String);

text_type!(CommandPath);

impl CommandPath {
    pub fn parse(text: &str) -> Result<CommandPath, PathError> {
        TagPath::parse(text).map(|p| CommandPath(p.0))
    }

    #[must_use]
    pub fn area(&self) -> AreaName {
        AreaName(self.0.split(SEPARATOR).next().unwrap_or(&self.0).to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AreaName(String);

text_type!(AreaName);

impl AreaName {
    pub fn parse(text: &str) -> Result<AreaName, PathError> {
        match dotted(text.as_bytes())? {
            1 => Ok(AreaName(text.to_string())),
            _ => Err(PathError::NotASegment),
        }
    }

    #[must_use]
    pub fn system() -> AreaName {
        AreaName(SYSTEM_AREA.to_string())
    }

    #[must_use]
    pub fn is_system(&self) -> bool {
        self.0 == SYSTEM_AREA
    }
}

fn segment(text: &str) -> Result<String, PathError> {
    if text.is_empty() {
        Err(PathError::Empty)
    } else if is_path_segment(text) {
        Ok(text.to_string())
    } else {
        Err(PathError::NotASegment)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EdgeId(String);

text_type!(EdgeId);

impl EdgeId {
    pub fn parse(text: &str) -> Result<EdgeId, PathError> {
        segment(text).map(EdgeId)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Alias(String);

text_type!(Alias);

impl Alias {
    pub fn parse(text: &str) -> Result<Alias, PathError> {
        segment(text).map(Alias)
    }

    #[must_use]
    pub fn of_host(host: &str) -> Alias {
        let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
        let body: String = bare
            .chars()
            .map(|c| c.to_ascii_lowercase())
            .map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' { c } else { '_' })
            .collect();
        if bare.parse::<std::net::IpAddr>().is_ok() {
            Alias(format!("ip_{body}"))
        } else if body.starts_with(|c: char| c.is_ascii_digit() || c == '_') || body.is_empty() {
            Alias(format!("h_{body}"))
        } else {
            Alias(body)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaf(&'static str);

impl Leaf {
    #[must_use]
    pub const fn new(text: &'static str) -> Leaf {
        assert!(dotted(text.as_bytes()).is_ok(), "a leaf is one or more non-empty segments separated by '.'");
        Leaf(text)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}
