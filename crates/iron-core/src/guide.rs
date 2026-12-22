pub struct Topic {
    pub name: &'static str,
    pub about: &'static str,
    pub text: &'static str,
}

macro_rules! topics {
    ($($name:literal: $about:literal),+ $(,)?) => {
        pub const TOPICS: &[Topic] = &[$(Topic { name: $name, about: $about, text: include_str!(concat!("guide/", $name, ".md")) }),+];
        pub const NAMES: &[&str] = &[$($name),+];
    };
}

topics! {
    "tags": "a tag's source per protocol, `simulate`, scaling, alarms; `evidence` for a fact from a document",
    "types": "a device type and its instances: two or more of the same equipment",
    "packages": "a ready device type with its screen, PLC blocks, and tests, from Git or a directory",
    "commands": "what writes to equipment: commands, their limits and feedback, rules, schedules",
    "plc": "a PLC program in Structured Text",
    "scenarios": "a simulation test",
    "dashboards": "a screen as a list of widgets",
    "mimics": "a process picture in SVG with live values",
    "notifications": "who is told about an alarm, and where the secrets go",
}

#[must_use]
pub fn find(name: &str) -> Option<&'static Topic> {
    TOPICS.iter().find(|topic| topic.name == name)
}
