pub const BLANK: &str = include_str!("types/blank.yaml");

pub const STARTERS: [(&str, &str); 6] = [
    ("motor", include_str!("types/motor.yaml")),
    ("centrifugal_pump", include_str!("types/centrifugal_pump.yaml")),
    ("valve_onoff", include_str!("types/valve_onoff.yaml")),
    ("control_valve", include_str!("types/control_valve.yaml")),
    ("tank", include_str!("types/tank.yaml")),
    ("greenhouse_zone", include_str!("types/greenhouse_zone.yaml")),
];

pub const NAMES: [&str; STARTERS.len()] = {
    let mut names = [""; STARTERS.len()];
    let mut i = 0;
    while i < names.len() {
        names[i] = STARTERS[i].0;
        i += 1;
    }
    names
};

#[must_use]
pub fn find(name: &str) -> Option<&'static str> {
    STARTERS.iter().find(|(starter, _)| *starter == name).map(|(_, text)| *text)
}
