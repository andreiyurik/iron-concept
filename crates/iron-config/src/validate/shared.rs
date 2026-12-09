use super::{ModbusUse, Validator};
use crate::diag::{self, Rule};
use crate::model::{Declaration, Misplaced, Position, Setting};
use crate::schema::{self, FieldSpec, EVIDENCE, EVIDENCE_DOCUMENT, EVIDENCE_KEYS, EVIDENCE_QUOTE, QUOTE_MAX_CHARS};
use crate::yaml::{self, Entry, Member, Node};
use iron_domain::source::{parse_modbus, SourceError, Table};
use iron_domain::TagType;

pub(super) const SCHEMES: [&str; 10] = ["modbus", "modbus+rtu", "opcua", "s7", "mqtt", "i2c", "gpio", "1wire", "spi", "sim"];

impl Validator<'_> {
    pub(super) fn declaration(
        &mut self,
        file: &str,
        entry: &Entry,
        defaults: Vec<Setting>,
        overrides: Vec<Setting>,
    ) -> Option<Declaration> {
        let src = self.files.get(file).map_or("", String::as_str);
        let (line, col) = yaml::line_col(src, entry.key_span.start);
        let written =
            entry.value.entries().unwrap_or_default().iter().map(|e| Member { key: e.key.clone(), value: e.value.to_value() }).collect();
        match Declaration::new(Position { file: file.into(), line, col }, written, defaults, overrides) {
            Ok(declaration) => Some(declaration),
            Err(Misplaced::NoParent(field) | Misplaced::NotWritten(field) | Misplaced::AlreadyWritten(field)) => {
                let path = format!("{}.{}", entry.key, field.dotted());
                let message = format!("`{}` has no place for the value the model holds", field.dotted());
                let hint = "Write the enclosing entry as a mapping.";
                self.report(diag::BAD_VALUE, file, &path, entry.key_span, &message, hint);
                None
            }
        }
    }

    pub(super) fn section<'n>(&mut self, file: &str, path: &str, entry: &'n Entry, what: &str) -> &'n [Entry] {
        if entry.key.starts_with('_') {
            let message = "names beginning with '_' are reserved for IRON's system tags";
            self.report(diag::RESERVED_NAME, file, path, entry.key_span, message, "Choose another name.");
            return &[];
        }
        entry.value.entries().unwrap_or_else(|| {
            let hint = "Write the name, a colon, and its fields indented below.";
            self.report(diag::BAD_VALUE, file, path, entry.key_span, &format!("{what} must be a mapping"), hint);
            &[]
        })
    }

    pub(super) fn fields(
        &mut self,
        file: &str,
        path: &str,
        fields: &[Entry],
        known: &[FieldSpec],
        forbidden: Option<(&str, Rule, &str, &str)>,
    ) {
        for f in fields {
            let at = format!("{path}.{}", f.key);
            match forbidden {
                Some((name, rule, message, hint)) if f.key == name => self.report(rule, file, &at, f.key_span, message, hint),
                _ if schema::find(known, &f.key).is_none() => {
                    let hint = schema::known_fields(known);
                    self.report(diag::UNKNOWN_FIELD, file, &at, f.key_span, &format!("unknown field '{}'", f.key), &hint);
                }
                _ if f.key == EVIDENCE.name => self.evidence(file, &at, f),
                _ => {}
            }
        }
    }

    fn evidence(&mut self, file: &str, path: &str, field: &Entry) {
        let hint = format!(
            "Write `evidence: {{ document: <a path, a URL, or a document code>, at: <p. 47, or sheet and row>, quote: <at most {QUOTE_MAX_CHARS} characters> }}`; only `document` is required."
        );
        let Some(keys) = field.value.entries() else {
            self.report(diag::EVIDENCE, file, path, field.value.span, "`evidence` must be a mapping", &hint);
            return;
        };
        for k in keys {
            let at = format!("{path}.{}", k.key);
            let text = k.value.as_str().map(str::trim);
            let message = if !EVIDENCE_KEYS.contains(&k.key.as_str()) {
                format!("unknown evidence key '{}'", k.key)
            } else if text.is_none_or(str::is_empty) {
                format!("`{}` must be one non-empty value", k.key)
            } else if k.key == EVIDENCE_QUOTE && text.is_some_and(|q| q.chars().count() > QUOTE_MAX_CHARS) {
                format!("`quote` is longer than {QUOTE_MAX_CHARS} characters")
            } else {
                continue;
            };
            self.report(diag::EVIDENCE, file, &at, k.key_span, &message, &hint);
        }
        if field.value.get(EVIDENCE_DOCUMENT).is_none() {
            self.report(diag::EVIDENCE, file, path, field.key_span, "`evidence` needs a `document`", &hint);
        }
    }

    pub(super) fn durations(&mut self, file: &str, base: &str, node: &Node, keys: &[&str]) {
        for key in keys {
            if let Some(n) = node.get(key).filter(|n| n.as_millis().is_none()) {
                let hint = "Write digits, an optional fraction, and a unit with nothing between: 500ms, 5s, 4.1m, 1h.";
                self.report(diag::DURATION, file, &format!("{base}.{key}"), n.span, "not a duration", hint);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn numbers(&mut self, rule: Rule, file: &str, base: &str, node: &Node, keys: &[&str], (min, max): (f64, f64), whole: bool) {
        for key in keys {
            let Some(n) = node.get(key) else { continue };
            if !n.as_f64().is_some_and(|v| v >= min && v <= max && (!whole || v.fract() == 0.0)) {
                let kind = if whole { "a whole number" } else { "a number" };
                let range = if max.is_finite() { format!("from {min} to {max}") } else { format!("{min} or greater") };
                let message = format!("`{key}` must be {kind}, {range}");
                self.report(rule, file, &format!("{base}.{key}"), n.span, &message, "Correct the value.");
            }
        }
    }

    pub(super) fn pair(&mut self, file: &str, path: &str, node: &Node, ordered: bool) -> Option<(f64, f64)> {
        let pair = match node.items() {
            Some([a, b]) => a.as_f64().zip(b.as_f64()),
            _ => None,
        };
        let valid = pair.filter(|(a, b)| a != b && (!ordered || a < b));
        if valid.is_none() {
            let need = if ordered { "two numbers [min, max] with min < max" } else { "two different numbers" };
            self.report(diag::BAD_VALUE, file, path, node.span, &format!("expected {need}"), "Example: [0, 200]");
        }
        valid
    }

    pub(super) fn tag_type(&mut self, rule: Rule, file: &str, path: &str, entry: &Entry) -> Option<TagType> {
        let ty = entry.value.get("type").and_then(Node::as_str).and_then(TagType::parse);
        if ty.is_none() {
            let span = entry.value.get("type").map_or(entry.key_span, |n| n.span);
            self.report(rule, file, path, span, "missing or unknown `type`", &format!("Use {}.", TagType::NAMES));
        }
        ty
    }

    pub(super) fn source(&mut self, file: &str, path: &str, node: &Node, ty: Option<TagType>, writable: bool) {
        let (rule, what) = if writable { (diag::COMMAND, "target") } else { (diag::UNKNOWN_SCHEME, "source") };
        let scheme = node.as_str().and_then(|uri| uri.split_once("://")).map(|(s, _)| s);
        if !scheme.is_some_and(|s| SCHEMES.contains(&s)) {
            let hint = format!("Write a URI such as modbus://plc_01/holding/0x1000. Known schemes: {}.", SCHEMES.join(", "));
            self.report(rule, file, path, node.span, &format!("unknown {what} scheme"), &hint);
            return;
        }
        if scheme == Some("sim") && !writable {
            self.sim_source(file, path, node, ty);
            return;
        }
        if scheme != Some("modbus") {
            return;
        }
        match parse_modbus(node.as_str().unwrap_or_default()) {
            Ok(m) => {
                if m.bit.is_some() && ty.is_some_and(|t| t != TagType::Bool) {
                    let hint = "Remove `?bit=` or make the tag `type: bool`.";
                    self.report(diag::BAD_ADDRESS, file, path, node.span, "`bit` applies to bool tags only", hint);
                }
                if !writable {
                    let width = ty.map(|t| if matches!(m.table, Table::Coil | Table::Discrete) { 1 } else { t.register_count() });
                    self.modbus.push(ModbusUse { file: file.into(), path: path.into(), span: node.span, host: m.host.clone(), width });
                }
                if writable && !matches!(m.table, Table::Coil | Table::Holding) {
                    let hint = "A command can write a `coil` or a `holding` register.";
                    self.report(diag::COMMAND, file, path, node.span, "this Modbus table is read-only", hint);
                }
            }
            Err(SourceError::DatasheetNotation { suggested }) => {
                let hint = format!("Source addresses are zero-based protocol addresses. This one is most likely {suggested} (0x{suggested:04X}). If you mean the literal address, write it in hexadecimal.");
                self.report(diag::DATASHEET_ADDR, file, path, node.span, "datasheet address notation is not accepted", &hint);
            }
            Err(SourceError::Syntax(message)) => {
                let hint = "Expected modbus://<host>/<table>/<address>[?bit=<n>][&order=<order>].";
                self.report(diag::BAD_ADDRESS, file, path, node.span, &message, hint);
            }
            Err(SourceError::Scheme) => {}
        }
    }
}
