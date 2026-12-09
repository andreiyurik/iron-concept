use iron_domain::time::{Millis, Timestamp};

pub const TELEGRAM_LIMIT: usize = 4096;
pub const MAX_UNITS: usize = 4000;
pub const ELLIPSIS: char = '…';
pub const SEPARATOR: &str = "\n\n";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Text {
    pub html: String,
    pub units: usize,
}

impl Text {
    pub fn plain(&mut self, text: &str) -> &mut Text {
        self.html.push_str(&escape(text));
        self.units += text.encode_utf16().count();
        self
    }

    pub fn bold(&mut self, text: &str) -> &mut Text {
        self.html.push_str("<b>");
        self.plain(text);
        self.html.push_str("</b>");
        self
    }

    pub fn line(&mut self) -> &mut Text {
        self.plain("\n")
    }

    pub fn append(&mut self, other: &Text) -> &mut Text {
        self.html.push_str(&other.html);
        self.units += other.units;
        self
    }

    #[must_use]
    pub fn joined(parts: &[&Text]) -> Text {
        let mut out = Text::default();
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                out.plain(SEPARATOR);
            }
            out.append(part);
        }
        out
    }
}

#[must_use]
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            other => out.push(other),
        }
    }
    out
}

#[must_use]
pub fn shorten(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push(ELLIPSIS);
    out
}

#[must_use]
pub fn utc(at: Timestamp) -> String {
    let seconds = at.epoch_ms().div_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let of_day = seconds.rem_euclid(86_400);
    let (year, month, day) = civil(days);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC", of_day / 3600, of_day % 3600 / 60, of_day % 60)
}

fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[must_use]
pub fn duration(span: Millis) -> String {
    let ms = span.as_ms();
    let minutes = ms.max(0) / 60_000;
    match (minutes / 1440, minutes % 1440 / 60, minutes % 60) {
        (0, 0, 0) => format!("{} s", ms.max(0) / 1000),
        (0, 0, m) => format!("{m} min"),
        (0, h, 0) => format!("{h} h"),
        (0, h, m) => format!("{h} h {m} min"),
        (d, 0, _) => format!("{d} d"),
        (d, h, _) => format!("{d} d {h} h"),
    }
}
