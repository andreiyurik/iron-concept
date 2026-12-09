use crate::expr::Type;
use crate::source::SourceError;
use crate::time::Millis;
use crate::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct Generator(Shape);

#[derive(Debug, Clone, PartialEq)]
enum Shape {
    Sine { min: f64, max: f64, period: Millis },
    Walk { start: f64, step: f64, bounds: Option<(f64, f64)> },
    Step { before: Value, after: Value, at: Millis },
    Cycle { dwell: Millis, values: Vec<Value> },
}

pub const GRAMMAR: &str =
    "sim://sine:<min>:<max>:<period>, sim://walk:<start>:<step>[:<min>:<max>], sim://step:<before>:<after>:<at>, or sim://cycle:<dwell>:<v1>:<v2>[:<v>…]";

pub fn parse_sim(uri: &str) -> Result<Generator, SourceError> {
    Generator::parse(uri.strip_prefix("sim://").ok_or(SourceError::Scheme)?)
}

#[must_use]
pub fn seed(tag_path: &str) -> u64 {
    tag_path.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3))
}

const MAGNITUDE: f64 = 1e15;

fn syntax(message: impl Into<String>) -> SourceError {
    SourceError::Syntax(message.into())
}

fn number(text: &str) -> Result<f64, SourceError> {
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let well_formed = match unsigned.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(unsigned),
    };
    let n: f64 = well_formed.then(|| text.parse().ok()).flatten().ok_or_else(|| syntax(format!("'{text}' is not a number")))?;
    if n.abs() > MAGNITUDE {
        return Err(syntax(format!("'{text}' is outside ±1e15")));
    }
    Ok(n)
}

fn duration(text: &str, minimum: Millis) -> Result<Millis, SourceError> {
    let span = Millis::parse(text).ok_or_else(|| syntax(format!("'{text}' is not a duration (write 500ms, 60s, 1m)")))?;
    if span < minimum {
        return Err(syntax(format!("'{text}' is shorter than {}ms", minimum.as_ms())));
    }
    Ok(span)
}

fn value(text: &str) -> Result<Value, SourceError> {
    match text {
        "true" => Ok(Value::Bool(true)),
        "false" => Ok(Value::Bool(false)),
        _ => number(text).map(Value::Number).map_err(|_| syntax(format!("'{text}' is not a number, true, or false"))),
    }
}

fn kind(value: &Value) -> Type {
    match value {
        Value::Number(_) => Type::Number,
        Value::Bool(_) => Type::Bool,
    }
}

fn ordered(min: f64, max: f64) -> Result<(), SourceError> {
    if min < max {
        Ok(())
    } else {
        Err(syntax(format!("min ({min}) must be less than max ({max})")))
    }
}

impl Generator {
    pub fn parse(text: &str) -> Result<Generator, SourceError> {
        let (name, rest) = text.split_once(':').unwrap_or((text, ""));
        let args: Vec<&str> = if rest.is_empty() { Vec::new() } else { rest.split(':').collect() };
        let shape = match (name, &args[..]) {
            ("sine", [min, max, period]) => {
                let (min, max) = (number(min)?, number(max)?);
                ordered(min, max)?;
                Shape::Sine { min, max, period: duration(period, Millis::ONE)? }
            }
            ("sine", _) => return Err(syntax("sine takes three parameters: sine:<min>:<max>:<period>")),
            ("walk", [start, step, bounds @ ..]) if matches!(bounds.len(), 0 | 2) => {
                let (start, step) = (number(start)?, number(step)?);
                if step <= 0.0 {
                    return Err(syntax(format!("walk step ({step}) must be greater than 0")));
                }
                let bounds = match bounds {
                    [min, max] => {
                        let (min, max) = (number(min)?, number(max)?);
                        ordered(min, max)?;
                        if !(min..=max).contains(&start) {
                            return Err(syntax(format!("walk start ({start}) must lie within [{min}, {max}]")));
                        }
                        Some((min, max))
                    }
                    _ => None,
                };
                Shape::Walk { start, step, bounds }
            }
            ("walk", _) => return Err(syntax("walk takes two or four parameters: walk:<start>:<step>[:<min>:<max>]")),
            ("step", [before, after, at]) => Shape::Step { before: value(before)?, after: value(after)?, at: duration(at, Millis::ZERO)? },
            ("step", _) => return Err(syntax("step takes three parameters: step:<before>:<after>:<at>")),
            ("cycle", [dwell, values @ ..]) if values.len() >= 2 => {
                let dwell = duration(dwell, Millis::ONE)?;
                Shape::Cycle { dwell, values: values.iter().map(|v| value(v)).collect::<Result<_, _>>()? }
            }
            ("cycle", _) => return Err(syntax("cycle takes a dwell and at least two values: cycle:<dwell>:<v1>:<v2>[:<v>…]")),
            (other, _) => return Err(syntax(format!("unknown generator '{other}': expected sine, walk, step, or cycle"))),
        };
        let values: Vec<Value> = match &shape {
            Shape::Step { before, after, .. } => vec![*before, *after],
            Shape::Cycle { values, .. } => values.clone(),
            Shape::Sine { .. } | Shape::Walk { .. } => Vec::new(),
        };
        if values.windows(2).any(|pair| kind(&pair[0]) != kind(&pair[1])) {
            return Err(syntax(format!("{name} values must be all numbers or all true/false")));
        }
        Ok(Generator(shape))
    }

    #[must_use]
    pub fn kind(&self) -> Type {
        match &self.0 {
            Shape::Sine { .. } | Shape::Walk { .. } => Type::Number,
            Shape::Step { before, .. } => kind(before),
            Shape::Cycle { values, .. } => values.first().map_or(Type::Number, kind),
        }
    }

    #[must_use]
    pub fn value_at(&self, elapsed: Millis, scan: Millis, seed: u64) -> Value {
        let at = |span: Millis| u64::try_from(span.as_ms()).unwrap_or(0);
        let scan_ms = at(scan).max(1);
        let sample = at(elapsed) / scan_ms;
        let sample_ms = sample.saturating_mul(scan_ms);
        match &self.0 {
            Shape::Sine { min, max, period } => {
                let period = at(*period).max(1);
                let phase = (sample_ms % period) as f64 / period as f64;
                Value::Number((min + max) / 2.0 + (max - min) / 2.0 * (std::f64::consts::TAU * phase).sin())
            }
            Shape::Walk { start, step, bounds } => {
                let mut state = seed;
                let mut v = *start;
                for _ in 0..sample {
                    let u = (split_mix(&mut state) >> 11) as f64 / (1u64 << 53) as f64;
                    v += step * (2.0 * u - 1.0);
                    if let Some((min, max)) = bounds {
                        v = v.clamp(*min, *max);
                    }
                }
                Value::Number(v)
            }
            Shape::Step { before, after, at: step_at } => {
                if sample_ms < at(*step_at) {
                    *before
                } else {
                    *after
                }
            }
            Shape::Cycle { dwell, values } => {
                let index = (sample_ms / at(*dwell).max(1)) % values.len() as u64;
                values[usize::try_from(index).unwrap_or(0)]
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stepper {
    generator: Generator,
    scan: Millis,
    seed: u64,
    sample: u64,
    state: u64,
    walked: f64,
}

impl Generator {
    #[must_use]
    pub fn stepper(&self, scan: Millis, seed: u64) -> Stepper {
        let start = match &self.0 {
            Shape::Walk { start, .. } => *start,
            _ => 0.0,
        };
        Stepper { generator: self.clone(), scan: scan.max(Millis::ONE), seed, sample: 0, state: seed, walked: start }
    }
}

impl Stepper {
    #[must_use]
    pub fn scan(&self) -> Millis {
        self.scan
    }

    pub fn value(&mut self, sample: u64) -> Value {
        let Shape::Walk { start, step, bounds } = &self.generator.0 else {
            let elapsed = self.scan.saturating_mul(i64::try_from(sample).unwrap_or(i64::MAX));
            return self.generator.value_at(elapsed, self.scan, self.seed);
        };
        if sample < self.sample {
            self.sample = 0;
            self.state = self.seed;
            self.walked = *start;
        }
        while self.sample < sample {
            let u = (split_mix(&mut self.state) >> 11) as f64 / (1u64 << 53) as f64;
            self.walked += step * (2.0 * u - 1.0);
            if let Some((min, max)) = bounds {
                self.walked = self.walked.clamp(*min, *max);
            }
            self.sample += 1;
        }
        Value::Number(self.walked)
    }
}

fn split_mix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}
