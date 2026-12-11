use crate::expr::{self, Expr, Type};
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
    Follow { target: Expr, tau: Millis },
    Integrate { rate: Expr, start: f64, min: f64, max: f64 },
    Calc(Expr),
}

pub const GRAMMAR: &str =
    "sim://sine:<min>:<max>:<period>, sim://walk:<start>:<step>[:<min>:<max>], sim://step:<before>:<after>:<at>, sim://cycle:<dwell>:<v1>:<v2>[:<v>…], sim://follow:<expr>:<tau>, sim://integrate:<expr>:<start>:<min>:<max>, or sim://calc:<expr>";

pub fn parse_sim(uri: &str) -> Result<Generator, SourceError> {
    Generator::parse(uri.strip_prefix("sim://").ok_or(SourceError::Scheme)?)
}

#[must_use]
pub fn seed(tag_path: &str) -> u64 {
    crate::fnv::fnv1a_64(tag_path.as_bytes())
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

fn expression(text: &str) -> Result<Expr, SourceError> {
    expr::parse(text).map_err(|e| syntax(format!("expression '{text}': {}", e.message)))
}

fn within(start: f64, min: f64, max: f64, what: &str) -> Result<(), SourceError> {
    if (min..=max).contains(&start) {
        Ok(())
    } else {
        Err(syntax(format!("{what} start ({start}) must lie within [{min}, {max}]")))
    }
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
                        within(start, min, max, "walk")?;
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
            ("follow", [target, tau]) => Shape::Follow { target: expression(target)?, tau: duration(tau, Millis::ONE)? },
            ("follow", _) => return Err(syntax("follow takes an expression and a time constant: follow:<expr>:<tau>")),
            ("integrate", [rate, start, min, max]) => {
                let (start, min, max) = (number(start)?, number(min)?, number(max)?);
                ordered(min, max)?;
                within(start, min, max, "integrate")?;
                Shape::Integrate { rate: expression(rate)?, start, min, max }
            }
            ("integrate", _) => {
                return Err(syntax("integrate takes an expression, a start, and bounds: integrate:<expr>:<start>:<min>:<max>"))
            }
            ("calc", [source]) => Shape::Calc(expression(source)?),
            ("calc", _) => return Err(syntax("calc takes one expression: calc:<expr>")),
            (other, _) => {
                return Err(syntax(format!("unknown generator '{other}': expected sine, walk, step, cycle, follow, integrate, or calc")))
            }
        };
        let values: Vec<Value> = match &shape {
            Shape::Step { before, after, .. } => vec![*before, *after],
            Shape::Cycle { values, .. } => values.clone(),
            _ => Vec::new(),
        };
        if values.windows(2).any(|pair| kind(&pair[0]) != kind(&pair[1])) {
            return Err(syntax(format!("{name} values must be all numbers or all true/false")));
        }
        Ok(Generator(shape))
    }

    #[must_use]
    pub fn kind(&self) -> Option<Type> {
        match &self.0 {
            Shape::Sine { .. } | Shape::Walk { .. } | Shape::Follow { .. } | Shape::Integrate { .. } => Some(Type::Number),
            Shape::Step { before, .. } => Some(kind(before)),
            Shape::Cycle { values, .. } => Some(values.first().map_or(Type::Number, kind)),
            Shape::Calc(_) => None,
        }
    }

    #[must_use]
    pub fn expression(&self) -> Option<&Expr> {
        match &self.0 {
            Shape::Follow { target: e, .. } | Shape::Integrate { rate: e, .. } | Shape::Calc(e) => Some(e),
            _ => None,
        }
    }

    #[must_use]
    pub fn is_process(&self) -> bool {
        self.expression().is_some()
    }

    #[must_use]
    pub fn refs(&self) -> Vec<&str> {
        self.expression().map_or_else(Vec::new, Expr::refs)
    }

    #[must_use]
    pub fn value_at(&self, elapsed: Millis, scan: Millis, seed: u64) -> Option<Value> {
        let sample = whole_ms(elapsed) / whole_ms(scan).max(1);
        match &self.0 {
            Shape::Walk { start, step, bounds } => {
                let mut memory = Memory { sample: 0, state: seed, level: None };
                Some(Value::Number(memory.walk(sample, *start, *step, *bounds)))
            }
            _ => self.pure_at(sample, scan),
        }
    }

    fn pure_at(&self, sample: u64, scan: Millis) -> Option<Value> {
        let sample_ms = sample.saturating_mul(whole_ms(scan).max(1));
        match &self.0 {
            Shape::Sine { min, max, period } => {
                let period = whole_ms(*period).max(1);
                let phase = (sample_ms % period) as f64 / period as f64;
                Some(Value::Number((min + max) / 2.0 + (max - min) / 2.0 * (std::f64::consts::TAU * phase).sin()))
            }
            Shape::Step { before, after, at } => Some(if sample_ms < whole_ms(*at) { *before } else { *after }),
            Shape::Cycle { dwell, values } => {
                let index = (sample_ms / whole_ms(*dwell).max(1)) % values.len() as u64;
                values.get(usize::try_from(index).unwrap_or(0)).copied()
            }
            Shape::Walk { .. } | Shape::Follow { .. } | Shape::Integrate { .. } | Shape::Calc(_) => None,
        }
    }
}

fn whole_ms(span: Millis) -> u64 {
    u64::try_from(span.as_ms()).unwrap_or(0)
}

pub type Inputs<'a> = &'a dyn Fn(&str) -> Option<Value>;

#[derive(Debug, Clone, PartialEq)]
struct Memory {
    sample: u64,
    state: u64,
    level: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stepper {
    generator: Generator,
    scan: Millis,
    seed: u64,
    memory: Memory,
}

impl Generator {
    #[must_use]
    pub fn stepper(&self, scan: Millis, seed: u64) -> Stepper {
        Stepper { generator: self.clone(), scan: scan.max(Millis::ONE), seed, memory: Memory { sample: 0, state: seed, level: None } }
    }
}

impl Stepper {
    #[must_use]
    pub fn scan(&self) -> Millis {
        self.scan
    }

    pub fn value(&mut self, sample: u64, inputs: Inputs) -> Option<Value> {
        let Stepper { generator, scan, seed, memory } = self;
        if sample < memory.sample {
            *memory = Memory { sample: 0, state: *seed, level: None };
        }
        let elapsed = scan.as_ms() as f64 / 1000.0 * (sample - memory.sample) as f64;
        let value = match &generator.0 {
            Shape::Walk { start, step, bounds } => Some(Value::Number(memory.walk(sample, *start, *step, *bounds))),
            Shape::Follow { target, tau } => memory.follow(number_of(target, inputs), tau.as_ms() as f64 / 1000.0, elapsed),
            Shape::Integrate { rate, start, min, max } => {
                Some(Value::Number(memory.integrate(number_of(rate, inputs), (*start, *min, *max), elapsed)))
            }
            Shape::Calc(source) => source.value(inputs),
            _ => generator.pure_at(sample, *scan),
        };
        memory.sample = sample;
        value
    }
}

impl Memory {
    fn walk(&mut self, sample: u64, start: f64, step: f64, bounds: Option<(f64, f64)>) -> f64 {
        let mut v = self.level.unwrap_or(start);
        for _ in self.sample..sample {
            let u = (split_mix(&mut self.state) >> 11) as f64 / (1u64 << 53) as f64;
            v += step * (2.0 * u - 1.0);
            if let Some((min, max)) = bounds {
                v = v.clamp(min, max);
            }
        }
        self.level = Some(v);
        v
    }

    fn follow(&mut self, goal: Option<f64>, tau_seconds: f64, elapsed: f64) -> Option<Value> {
        self.level = match (self.level, goal) {
            (Some(level), Some(goal)) => Some(goal + (level - goal) * (-elapsed / tau_seconds).exp()),
            (level, goal) => level.or(goal),
        };
        self.level.map(Value::Number)
    }

    fn integrate(&mut self, rate: Option<f64>, (start, min, max): (f64, f64, f64), elapsed: f64) -> f64 {
        let level = match (self.level, rate) {
            (Some(level), Some(rate)) => (level + rate * elapsed).clamp(min, max),
            (level, _) => level.unwrap_or(start),
        };
        self.level = Some(level);
        level
    }
}

fn number_of(e: &Expr, inputs: Inputs) -> Option<f64> {
    match e.value(inputs)? {
        Value::Number(n) => Some(n),
        Value::Bool(_) => None,
    }
}

fn split_mix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

pub fn ranks(dependencies: &[Vec<usize>]) -> Result<Vec<usize>, Vec<usize>> {
    let count = dependencies.len();
    let mut ranks = vec![0; count];
    for _ in 0..=count {
        let mut changed = false;
        for (node, needs) in dependencies.iter().enumerate() {
            let rank = needs.iter().map(|&need| ranks[need] + 1).max().unwrap_or(0);
            changed |= rank != ranks[node];
            ranks[node] = rank;
        }
        if !changed {
            return Ok(ranks);
        }
    }
    Err(ranks.iter().enumerate().filter(|(_, &rank)| rank >= count).map(|(node, _)| node).collect())
}
