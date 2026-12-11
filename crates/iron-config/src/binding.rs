pub const PREFIX: &str = "data-iron-";
pub const ANIMATIONS: [&str; 3] = ["spin", "pulse", "flow"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Need {
    Any,
    Bool,
    Numeric,
}

pub struct Attribute {
    pub name: &'static str,
    pub needs_tag: Option<Need>,
    pub expects: &'static str,
    check: fn(&str) -> bool,
}

pub const TAG: &str = "tag";
pub const QUALITY: &str = "quality";
pub const COMMAND: &str = "command";
pub const COMMAND_VALUE: &str = "command-value";
pub const FORMAT: &str = "format";
pub const FILL: &str = "fill";
pub const RANGE: &str = "range";

const CLASSES: &str = "space-separated class names of letters, digits, - and _";
const FLAG: &str = "empty, or true";

const fn bound(name: &'static str, needs_tag: Need, expects: &'static str, check: fn(&str) -> bool) -> Attribute {
    Attribute { name, needs_tag: Some(needs_tag), expects, check }
}

const fn free(name: &'static str, expects: &'static str, check: fn(&str) -> bool) -> Attribute {
    Attribute { name, needs_tag: None, expects, check }
}

pub static ATTRIBUTES: [Attribute; 14] = [
    free(TAG, "a tag path such as pump_01.running", is_name),
    bound(
        FORMAT,
        Need::Any,
        "printf text with exactly one conversion, %d, %f, or %s, with optional flags, width, and .precision; %% is a percent sign",
        is_format,
    ),
    bound("class-true", Need::Bool, CLASSES, is_classes),
    bound("class-false", Need::Bool, CLASSES, is_classes),
    bound("animate-true", Need::Bool, "one of spin, pulse, flow", is_animation),
    bound("animate-false", Need::Bool, "one of spin, pulse, flow", is_animation),
    bound(FILL, Need::Numeric, "vertical or horizontal, on a rect that also has data-iron-range", is_direction),
    bound(RANGE, Need::Numeric, "[min, max] with min below max, such as [0, 100]", is_range),
    bound(
        "color-map",
        Need::Numeric,
        "two or more `value:#rrggbb` stops separated by spaces, values ascending, such as `0:#2563eb 100:#dc2626`",
        is_color_map,
    ),
    bound("visible-true", Need::Bool, FLAG, is_flag),
    bound("visible-false", Need::Bool, FLAG, is_flag),
    free(QUALITY, "a tag path whose quality this element shows", is_name),
    free(COMMAND, "a command path such as pump_01.start_cmd", is_name),
    free(COMMAND_VALUE, "the value to send: a number, or true or false", is_value),
];

#[must_use]
pub fn find(name: &str) -> Option<&'static Attribute> {
    ATTRIBUTES.iter().find(|a| a.name == name)
}

#[must_use]
pub fn names() -> Vec<String> {
    ATTRIBUTES.iter().map(|a| format!("{PREFIX}{}", a.name)).collect()
}

impl Attribute {
    #[must_use]
    pub fn accepts(&self, value: &str) -> bool {
        (self.check)(value)
    }
}

fn is_name(value: &str) -> bool {
    !value.is_empty() && !value.contains(char::is_whitespace)
}

fn is_classes(value: &str) -> bool {
    let mut tokens = value.split_whitespace().peekable();
    tokens.peek().is_some() && tokens.all(|t| t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
}

fn is_animation(value: &str) -> bool {
    ANIMATIONS.contains(&value)
}

fn is_direction(value: &str) -> bool {
    matches!(value, "vertical" | "horizontal")
}

fn is_flag(value: &str) -> bool {
    value.is_empty() || value == "true"
}

fn is_value(value: &str) -> bool {
    value == "true" || value == "false" || number(value).is_some()
}

fn number(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

#[must_use]
pub fn command_value(text: &str, numeric: bool) -> Option<f64> {
    match (numeric, text) {
        (false, "true") => Some(1.0),
        (false, "false") => Some(0.0),
        (true, _) => number(text),
        (false, _) => None,
    }
}

fn is_range(value: &str) -> bool {
    let bounds = value.trim().strip_prefix('[').and_then(|v| v.strip_suffix(']')).and_then(|v| v.split_once(','));
    bounds.and_then(|(min, max)| Some((number(min)?, number(max)?))).is_some_and(|(min, max)| min < max)
}

fn is_color_map(value: &str) -> bool {
    let stops: Option<Vec<f64>> = value.split_whitespace().map(stop).collect();
    stops.is_some_and(|s| s.len() >= 2 && s.windows(2).all(|w| w[0] < w[1]))
}

fn stop(text: &str) -> Option<f64> {
    let (at, color) = text.split_once(':')?;
    let hex = color.strip_prefix('#')?;
    (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(())?;
    number(at)
}

fn is_format(value: &str) -> bool {
    let mut rest = value;
    let mut conversions = 0;
    while let Some(at) = rest.find('%') {
        rest = &rest[at + 1..];
        if let Some(after) = rest.strip_prefix('%') {
            rest = after;
            continue;
        }
        let Some(length) = conversion_length(rest) else { return false };
        rest = &rest[length..];
        conversions += 1;
    }
    conversions == 1
}

fn conversion_length(spec: &str) -> Option<usize> {
    let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let flags = spec.len() - spec.trim_start_matches(['-', '+', ' ', '0']).len();
    let mut at = flags + digits(&spec[flags..]);
    if spec[at..].starts_with('.') {
        let precision = digits(&spec[at + 1..]);
        (precision > 0).then_some(())?;
        at += 1 + precision;
    }
    spec[at..].starts_with(['d', 'f', 's']).then_some(at + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_vis_010_format_has_exactly_one_conversion() {
        for good in ["%.1f °C", "%d", "%5.2f%%", "level %s", "%-8d rpm", "%05.1f"] {
            assert!(is_format(good), "{good}");
        }
        for bad in ["no conversion", "%d and %d", "%", "%x", "%.f", "100%", "%5"] {
            assert!(!is_format(bad), "{bad}");
        }
    }

    #[test]
    fn req_vis_010_range_and_color_map_must_be_ordered() {
        assert!(is_range("[0, 100]") && is_range("[-5.5,5]"));
        assert!(!is_range("[100, 0]") && !is_range("0, 100") && !is_range("[0, nan]"));
        assert!(is_color_map("0:#2563eb 50:#16a34a 100:#dc2626"));
        assert!(!is_color_map("0:#2563eb") && !is_color_map("50:#2563eb 0:#dc2626") && !is_color_map("0:blue 1:red"));
    }
}
