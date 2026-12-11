const SECONDS_PER_DAY: u32 = 86_400;
const DAYS_IN_WEEK: i64 = 7;
const THURSDAY: i64 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeOfDay(u32);

impl TimeOfDay {
    pub const MIDNIGHT: TimeOfDay = TimeOfDay(0);
    pub const END_OF_DAY: TimeOfDay = TimeOfDay(SECONDS_PER_DAY);

    #[must_use]
    pub fn parse(text: &str) -> Option<TimeOfDay> {
        TimeOfDay::parse_end(text).filter(|t| *t != TimeOfDay::END_OF_DAY)
    }

    #[must_use]
    pub fn parse_end(text: &str) -> Option<TimeOfDay> {
        let (hours, minutes) = text.split_once(':')?;
        let two_digits = |s: &str| (s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u32>().ok()).flatten();
        let (hours, minutes) = (two_digits(hours)?, two_digits(minutes)?);
        let seconds = hours * 3600 + minutes * 60;
        (minutes < 60 && seconds <= SECONDS_PER_DAY).then_some(TimeOfDay(seconds))
    }

    #[must_use]
    pub fn of_seconds(seconds: u32) -> Option<TimeOfDay> {
        (seconds < SECONDS_PER_DAY).then_some(TimeOfDay(seconds))
    }
}

impl std::fmt::Display for TimeOfDay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:02}:{:02}", self.0 / 3600, self.0 % 3600 / 60)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Days(u8);

impl Days {
    pub const NAMES: [&'static str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    pub const EVERY: Days = Days(0b111_1111);

    #[must_use]
    pub fn parse(text: &str) -> Option<Days> {
        let mut days = 0u8;
        for part in text.split(',').map(str::trim) {
            let (first, last) = part.split_once('-').unwrap_or((part, part));
            let (first, last) = (Days::index(first.trim())?, Days::index(last.trim())?);
            let span = (last + 7 - first) % 7;
            for offset in 0..=span {
                days |= 1 << ((first + offset) % 7);
            }
        }
        Some(Days(days))
    }

    fn index(name: &str) -> Option<usize> {
        Days::NAMES.iter().position(|n| *n == name)
    }

    #[must_use]
    pub fn names(self) -> Vec<&'static str> {
        Days::NAMES.iter().enumerate().filter(|(weekday, _)| self.has(*weekday)).map(|(_, name)| *name).collect()
    }

    #[must_use]
    pub fn has(self, weekday: usize) -> bool {
        self.0 & (1 << weekday) != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    day: i64,
    time: TimeOfDay,
}

impl LocalTime {
    #[must_use]
    pub fn new(year: i64, month: u32, day: u32, time: TimeOfDay) -> LocalTime {
        LocalTime { day: days_since_epoch(year, month, day), time }
    }

    fn weekday(self) -> usize {
        weekday_of(self.day)
    }

    fn yesterday(self) -> usize {
        weekday_of(self.day - 1)
    }
}

fn weekday_of(day: i64) -> usize {
    usize::try_from((day + THURSDAY).rem_euclid(DAYS_IN_WEEK)).unwrap_or(0)
}

fn days_since_epoch(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * i64::from((month + 9) % 12) + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub from: TimeOfDay,
    pub to: TimeOfDay,
    pub days: Days,
}

impl Window {
    #[must_use]
    pub fn holds(&self, now: LocalTime) -> bool {
        if self.from < self.to {
            self.days.has(now.weekday()) && self.from <= now.time && now.time < self.to
        } else {
            (self.days.has(now.weekday()) && self.from <= now.time) || (self.days.has(now.yesterday()) && now.time < self.to)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct At {
    pub at: TimeOfDay,
    pub days: Days,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Crossing {
    previous: Option<LocalTime>,
    fired_on: Option<i64>,
}

impl Crossing {
    pub fn step(&mut self, at: &At, now: Option<LocalTime>) -> bool {
        let previous = std::mem::replace(&mut self.previous, now);
        let (Some(previous), Some(now)) = (previous, now) else { return false };
        let crossed = previous.day < now.day || previous.time < at.at;
        let reached = at.days.has(now.weekday()) && at.at <= now.time && crossed && self.fired_on.is_none_or(|fired| now.day > fired);
        if reached {
            self.fired_on = Some(now.day);
        }
        reached
    }
}
