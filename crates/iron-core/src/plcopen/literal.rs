use iron_logic::outline;

const UNITS_IN_NANOSECONDS: [(&str, f64); 7] =
    [("MS", 1e6), ("US", 1e3), ("NS", 1.0), ("D", 86_400e9), ("H", 3_600e9), ("M", 60e9), ("S", 1e9)];

pub fn meaning(text: &str) -> String {
    if text.contains(['\'', '"']) {
        return text.to_string();
    }
    let text: String = text.split_whitespace().collect();
    let text = without_outer_parentheses(&text);
    let (ty, value) = text.split_once('#').map_or((String::new(), text), |(ty, value)| (ty.to_ascii_uppercase(), value));
    let said = match ty.as_str() {
        "T" | "TIME" | "LT" | "LTIME" => duration(value).map(|ns| format!("T#{ns}ns")),
        "D" | "DATE" | "DT" | "DATE_AND_TIME" | "TOD" | "TIME_OF_DAY" => date(value).map(|parts| format!("D#{parts:?}")),
        "" => number(value),
        other if outline::elementary(other).is_some() => number(value).or_else(|| Some(value.to_string())),
        _ => number(text),
    };
    said.unwrap_or_else(|| text.to_string())
}

fn number(text: &str) -> Option<String> {
    let digits = text.replace('_', "");
    let whole = |radix: &str, digits: &str| i128::from_str_radix(digits, radix.parse().ok().filter(|radix| (2..=36).contains(radix))?).ok();
    if let Some((radix, digits)) = digits.split_once('#') {
        return whole(radix, digits).map(|n| n.to_string());
    }
    if !digits.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '+') {
        return None;
    }
    whole("10", &digits).map(|n| n.to_string()).or_else(|| digits.parse::<f64>().ok().map(|n| n.to_string()))
}

fn duration(text: &str) -> Option<f64> {
    let text = text.replace('_', "").to_ascii_uppercase();
    let (mut rest, mut total) = (text.as_str(), 0.0);
    while !rest.is_empty() {
        let end = rest.find(|c: char| c.is_ascii_alphabetic())?;
        let (unit, size) = UNITS_IN_NANOSECONDS.iter().find(|(unit, _)| rest[end..].starts_with(unit))?;
        total += rest[..end].parse::<f64>().ok()? * size;
        rest = &rest[end + unit.len()..];
    }
    Some(total)
}

fn date(text: &str) -> Option<Vec<u32>> {
    let mut parts = text.split(['-', ':', '.']).map(|part| part.parse().ok()).collect::<Option<Vec<u32>>>()?;
    while parts.last() == Some(&0) {
        parts.pop();
    }
    Some(parts)
}

fn without_outer_parentheses(text: &str) -> &str {
    let Some(inner) = text.strip_prefix('(').and_then(|text| text.strip_suffix(')')) else { return text };
    let mut depth = 0_i32;
    let closes_early = inner.chars().any(|c| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        depth < 0
    });
    if closes_early {
        text
    } else {
        without_outer_parentheses(inner)
    }
}

#[cfg(test)]
mod tests {
    use super::meaning;

    #[test]
    fn req_plc_020_two_spellings_of_one_value_are_the_same_value() {
        let same = [
            ("DATE_AND_TIME#2026-1-1-0:0", "DT#2026-01-01-00:00:00"),
            ("TIME#1m2s0ms", "T#62s"),
            ("LTIME#2ms0us0ns", "LTIME#2MS"),
            ("WORD#16#FF", "255"),
            ("REAL#1E-06", "0.000001"),
            ("((MAX - 1))", "MAX-1"),
            ("1_000", "1000"),
        ];
        for (one, other) in same {
            assert_eq!(meaning(one), meaning(other), "{one}");
        }
        let different = [
            ("T#1s", "T#1ms"),
            ("DT#2026-01-01-00:00:01", "DT#2026-01-01-00:01:00"),
            ("16#10", "10"),
            ("(a)+(b)", "a)+(b"),
            ("'1 0'", "'10'"),
            ("TOD#10:00", "T#10h"),
            ("E_Step#1", "1"),
        ];
        for (one, other) in different {
            assert_ne!(meaning(one), meaning(other), "{one}");
        }
    }
}
