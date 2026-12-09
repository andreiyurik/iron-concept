use serde_json::Value;

const FLOAT_TOLERANCE: f64 = 1e-9;

pub fn contains(got: &Value, want: &Value, at: &str) -> Result<(), String> {
    match (got, want) {
        (Value::Object(g), Value::Object(w)) if w.is_empty() && !g.is_empty() => Err(format!("{at}: got {got}, want {{}}")),
        (Value::Object(g), Value::Object(w)) => w.iter().try_for_each(|(k, wv)| {
            let here = format!("{at}.{k}");
            g.get(k).ok_or(format!("{here} missing")).and_then(|gv| contains(gv, wv, &here))
        }),
        (Value::Array(g), Value::Array(w)) if g.len() == w.len() => {
            g.iter().zip(w).enumerate().try_for_each(|(i, (gv, wv))| contains(gv, wv, &format!("{at}[{i}]")))
        }
        (Value::Number(g), Value::Number(w)) if close(g.as_f64(), w.as_f64()) => Ok(()),
        _ if got == want => Ok(()),
        _ => Err(format!("{at}: got {got}, want {want}")),
    }
}

fn close(got: Option<f64>, want: Option<f64>) -> bool {
    got.zip(want).is_some_and(|(g, w)| (g - w).abs() < FLOAT_TOLERANCE)
}
