use crate::visible::one_line;
use serde::Serialize;
use std::fmt::Write;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct Location {
    pub file: String,
    pub path: String,
    pub line: usize,
    pub col: usize,
    pub end_line: usize,
    pub end_col: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct Diagnostic {
    pub code: &'static str,
    pub severity: Severity,
    pub location: Location,
    pub message: String,
    pub hint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirement: Option<&'static str>,
    pub docs: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub code: &'static str,
    pub requirement: Option<&'static str>,
    pub docs: &'static str,
}

impl Rule {
    #[must_use]
    pub fn severity(&self) -> Severity {
        if self.code.starts_with("IRON-W") {
            Severity::Warning
        } else {
            Severity::Error
        }
    }
}

macro_rules! rules {
    ($($name:ident = $code:literal, $req:expr, $docs:literal;)*) => {
        $(pub const $name: Rule = Rule { code: $code, requirement: $req, docs: $docs };)*
    };
}

rules! {
    YAML_SYNTAX      = "IRON-E001", Some("REQ-CFG-005"), "specs/config-lifecycle.md";
    YAML_SUBSET      = "IRON-E002", Some("REQ-CFG-005"), "specs/config-lifecycle.md";
    UNKNOWN_FIELD    = "IRON-E003", None, "specs/tag-model.md";
    BAD_VALUE        = "IRON-E004", None, "specs/tag-model.md";
    DURATION         = "IRON-E005", Some("REQ-TAG-014"), "specs/tag-model.md";
    SOURCE_XOR       = "IRON-E010", Some("REQ-TAG-002"), "specs/tag-model.md";
    UNKNOWN_SCHEME   = "IRON-E011", Some("REQ-TAG-005"), "specs/tag-model.md";
    BAD_ADDRESS      = "IRON-E012", Some("REQ-TAG-005"), "specs/protocol-drivers.md";
    DATASHEET_ADDR   = "IRON-E013", Some("REQ-DRV-009"), "specs/protocol-drivers.md";
    DUPLICATE_TAG    = "IRON-E014", Some("REQ-TAG-006"), "specs/tag-model.md";
    RESERVED_NAME    = "IRON-E015", Some("REQ-TAG-007"), "specs/tag-model.md";
    TARGET_IN_TAG    = "IRON-E016", Some("REQ-RWS-002"), "specs/read-write-separation.md";
    MISSING_RANGE    = "IRON-E017", None, "specs/tag-model.md";
    SIM_SOURCE       = "IRON-E018", Some("REQ-DRV-013"), "specs/protocol-drivers.md";
    SIM_TYPE         = "IRON-E019", Some("REQ-DRV-014"), "specs/protocol-drivers.md";
    EXPR_SYNTAX      = "IRON-E020", None, "specs/expressions.md";
    EXPR_TYPE        = "IRON-E021", Some("REQ-EXP-002"), "specs/expressions.md";
    EXPR_IF          = "IRON-E022", Some("REQ-EXP-001"), "specs/expressions.md";
    EXPR_REFERENCE   = "IRON-E023", Some("REQ-EXP-005"), "specs/expressions.md";
    EXPR_CYCLE       = "IRON-E024", Some("REQ-EXP-003"), "specs/expressions.md";
    EXPR_NO_INPUT    = "IRON-E025", Some("REQ-TAG-015"), "specs/tag-model.md";
    SIMULATE_PLACE   = "IRON-E026", Some("REQ-DRV-030"), "specs/protocol-drivers.md";
    PROCESS_REF      = "IRON-E027", Some("REQ-DRV-036"), "specs/protocol-drivers.md";
    PROCESS_TYPE     = "IRON-E028", Some("REQ-DRV-037"), "specs/protocol-drivers.md";
    PROCESS_CYCLE    = "IRON-E029", Some("REQ-DRV-038"), "specs/protocol-drivers.md";
    ALARM_ORDER      = "IRON-E040", Some("REQ-TAG-004"), "specs/alarm-engine.md";
    ALARM_FIELDS     = "IRON-E041", None, "specs/alarm-engine.md";
    ALARM_RANGE      = "IRON-E042", Some("REQ-TAG-003"), "specs/tag-model.md";
    ALARM_ACTION     = "IRON-E043", Some("REQ-ALM-001"), "specs/alarm-engine.md";
    ALARM_NAME       = "IRON-E044", Some("REQ-ALM-004"), "specs/alarm-engine.md";
    COMMAND          = "IRON-E050", None, "specs/command-path.md";
    COMMAND_TARGET   = "IRON-E051", Some("REQ-CMD-012"), "specs/command-path.md";
    COMMAND_FEEDBACK = "IRON-E052", Some("REQ-CMD-012"), "specs/command-path.md";
    COMMAND_LIMITS   = "IRON-E053", Some("REQ-CMD-012"), "specs/command-path.md";
    COMMAND_UNIT     = "IRON-E054", Some("REQ-CMD-012"), "specs/command-path.md";
    COMMAND_ROLE     = "IRON-E055", Some("REQ-SEC-006"), "specs/security.md";
    RULE             = "IRON-E056", Some("REQ-CMD-022"), "specs/command-path.md";
    RULE_AUTHORITY   = "IRON-E057", Some("REQ-CMD-022"), "specs/command-path.md";
    RULE_SCHEDULE    = "IRON-E058", Some("REQ-CMD-027"), "specs/command-path.md";
    RULE_STUCK       = "IRON-E059", Some("REQ-CMD-030"), "specs/command-path.md";
    CONNECTION       = "IRON-E060", None, "specs/protocol-drivers.md";
    CONNECTION_BLOCK = "IRON-E061", Some("REQ-DRV-020"), "specs/protocol-drivers.md";
    HOST_SEGMENT     = "IRON-E062", Some("REQ-DRV-019"), "specs/protocol-drivers.md";
    ZERO_TIMEOUT     = "IRON-E063", Some("REQ-DRV-025"), "specs/protocol-drivers.md";
    ALIAS_NAME       = "IRON-E064", Some("REQ-DRV-028"), "specs/protocol-drivers.md";
    ZERO_SCAN_RATE   = "IRON-E065", Some("REQ-DRV-034"), "specs/protocol-drivers.md";
    UNDEFINED_ALIAS  = "IRON-E066", Some("REQ-DRV-001"), "specs/protocol-drivers.md";
    EDIT             = "IRON-E070", None, "specs/config-lifecycle.md";
    MIMIC_EDIT       = "IRON-E071", Some("REQ-CFG-016"), "specs/config-lifecycle.md";
    MIMIC_READ_BACK  = "IRON-E072", Some("REQ-CFG-018"), "specs/config-lifecycle.md";
    MIMIC_CREATE     = "IRON-E073", Some("REQ-CFG-019"), "specs/config-lifecycle.md";
    MIMIC_CHARACTER  = "IRON-E074", Some("REQ-CFG-018"), "specs/config-lifecycle.md";
    MIMIC_EXACT      = "IRON-E075", Some("REQ-CFG-020"), "specs/config-lifecycle.md";
    HISTORIAN        = "IRON-E080", Some("REQ-HIS-013"), "specs/historian.md";
    RAW_RETENTION    = "IRON-E081", Some("REQ-HIS-014"), "specs/historian.md";
    NOTIFICATIONS    = "IRON-E090", Some("REQ-NTF-001"), "specs/notifications.md";
    SECRET_IN_CONFIG = "IRON-E091", Some("REQ-NTF-002"), "specs/notifications.md";
    MISSING_SECRET   = "IRON-E092", Some("REQ-NTF-024"), "specs/notifications.md";
    EVIDENCE         = "IRON-E100", Some("REQ-CFG-012"), "specs/config-lifecycle.md";
    TYPE_FILE        = "IRON-E101", Some("REQ-TYP-007"), "specs/device-types.md";
    TYPE_EXTENDS     = "IRON-E102", Some("REQ-TYP-008"), "specs/device-types.md";
    INSTANCE         = "IRON-E103", Some("REQ-TYP-012"), "specs/device-types.md";
    UNKNOWN_PARAM    = "IRON-E104", Some("REQ-TYP-009"), "specs/device-types.md";
    MISSING_PARAM    = "IRON-E105", Some("REQ-TYP-009"), "specs/device-types.md";
    PARAM_VALUE      = "IRON-E106", Some("REQ-TYP-009"), "specs/device-types.md";
    OVERRIDE         = "IRON-E107", Some("REQ-TYP-011"), "specs/device-types.md";
    SUBSTITUTION     = "IRON-E108", Some("REQ-TYP-010"), "specs/device-types.md";
    INSTANCE_COLLISION = "IRON-E109", Some("REQ-TYP-013"), "specs/device-types.md";
    MIMIC_XML        = "IRON-E110", Some("REQ-VIS-008"), "specs/visual-system.md";
    MIMIC_UNSAFE     = "IRON-E111", Some("REQ-VIS-008"), "specs/visual-system.md";
    MIMIC_UNKNOWN_BINDING = "IRON-E112", Some("REQ-VIS-010"), "specs/visual-system.md";
    MIMIC_BINDING_VALUE   = "IRON-E113", Some("REQ-VIS-010"), "specs/visual-system.md";
    MIMIC_TAG        = "IRON-E114", Some("REQ-VIS-011"), "specs/visual-system.md";
    MIMIC_COMMAND    = "IRON-E115", Some("REQ-VIS-012"), "specs/visual-system.md";
    MIMIC_DEPTH      = "IRON-E116", Some("REQ-VIS-008"), "specs/visual-system.md";
    MIMIC_NAMESPACE  = "IRON-E117", Some("REQ-VIS-028"), "specs/visual-system.md";
    MIMIC_DUPLICATE_ID = "IRON-E118", Some("REQ-VIS-028"), "specs/visual-system.md";
    MIXED_PROTOCOLS  = "IRON-E120", Some("REQ-DRV-041"), "specs/protocol-drivers.md";
    CONNECTION_FIELD = "IRON-E121", Some("REQ-DRV-041"), "specs/protocol-drivers.md";
    OPCUA_SECURITY   = "IRON-E122", Some("REQ-DRV-045"), "specs/protocol-drivers.md";
    MISSING_PASSWORD = "IRON-E123", Some("REQ-DRV-046"), "specs/protocol-drivers.md";
    PASSWORD_FIELD   = "IRON-E124", Some("REQ-DRV-046"), "specs/protocol-drivers.md";
    MQTT_PARAMETER   = "IRON-E127", Some("REQ-DRV-067"), "specs/protocol-drivers.md";
    MQTT_ENDLESS     = "IRON-E128", Some("REQ-DRV-069"), "specs/protocol-drivers.md";
    MQTT_FEEDBACK    = "IRON-E129", Some("REQ-DRV-072"), "specs/protocol-drivers.md";
    MQTT_CERTIFICATE = "IRON-E130", Some("REQ-DRV-073"), "specs/protocol-drivers.md";
    LINE_SETTINGS    = "IRON-E131", Some("REQ-DRV-075"), "specs/protocol-drivers.md";
    DUPLICATE_UNIT   = "IRON-E132", Some("REQ-DRV-075"), "specs/protocol-drivers.md";
    TRANSPORT_FIELD  = "IRON-E133", Some("REQ-DRV-075"), "specs/protocol-drivers.md";
    HOST             = "IRON-E134", Some("REQ-DRV-083"), "specs/protocol-drivers.md";
    COMMAND_ALONE    = "IRON-E135", Some("REQ-DRV-084"), "specs/protocol-drivers.md";
    NO_DRIVER        = "IRON-E136", Some("REQ-DRV-085"), "specs/protocol-drivers.md";
    PLC_SOURCE       = "IRON-E150", Some("REQ-PLC-003"), "specs/plc-logic.md";
    PLC_DIRECTORY    = "IRON-E151", Some("REQ-PLC-001"), "specs/plc-logic.md";
    PLC_VARIABLE     = "IRON-E152", Some("REQ-PLC-005"), "specs/plc-logic.md";
    PLC_TYPE         = "IRON-E153", Some("REQ-PLC-005"), "specs/plc-logic.md";
    PLC_DIRECTION    = "IRON-E154", Some("REQ-PLC-005"), "specs/plc-logic.md";
    PLC_PROGRAM      = "IRON-E155", Some("REQ-PLC-004"), "specs/plc-logic.md";
    PLC_AMBIGUOUS    = "IRON-E156", Some("REQ-PLC-005"), "specs/plc-logic.md";
    PLC_UNASSIGNED   = "IRON-E157", Some("REQ-PLC-015"), "specs/plc-logic.md";
    PLC_EXCHANGE     = "IRON-E158", Some("REQ-PLC-020"), "specs/plc-logic.md";
    PLC_NAMES        = "IRON-E159", Some("REQ-PLC-024"), "specs/plc-logic.md";
    DASHBOARD        = "IRON-E160", Some("REQ-VIS-033"), "specs/visual-system.md";
    DASHBOARD_TAG    = "IRON-E161", Some("REQ-VIS-034"), "specs/visual-system.md";
    DASHBOARD_COMMAND = "IRON-E162", Some("REQ-VIS-003"), "specs/visual-system.md";
    DASHBOARD_REFERENCE = "IRON-E163", Some("REQ-VIS-035"), "specs/visual-system.md";
    PACKAGE_FILE     = "IRON-E170", Some("REQ-PKG-002"), "specs/packages.md";
    PACKAGE_TYPE_NAME = "IRON-E171", Some("REQ-PKG-003"), "specs/packages.md";
    TYPE_CLASH       = "IRON-E172", Some("REQ-PKG-003"), "specs/packages.md";
    PACKAGE_NEEDS_IRON = "IRON-E173", Some("REQ-PKG-004"), "specs/packages.md";
    PACKAGE_LOCK     = "IRON-E174", Some("REQ-PKG-006"), "specs/packages.md";
    PACKAGE_IN_USE   = "IRON-E175", Some("REQ-PKG-010"), "specs/packages.md";
    PACKAGE_EDITED   = "IRON-E176", Some("REQ-PKG-009"), "specs/packages.md";
    PACKAGE_REFUSED  = "IRON-E177", Some("REQ-PKG-012"), "specs/packages.md";
    PACKAGE_INSTALLED = "IRON-E178", Some("REQ-PKG-007"), "specs/packages.md";
    NOT_IMPLEMENTED  = "IRON-E900", None, "business/roadmap.md";
    MISSING_UNIT     = "IRON-W001", None, "specs/tag-model.md";
    RETENTION_ORDER  = "IRON-W002", Some("REQ-HIS-014"), "specs/historian.md";
    BOOL_DEADBAND    = "IRON-W003", None, "specs/tag-model.md";
    NO_PROTECTION    = "IRON-W004", Some("REQ-CMD-022"), "specs/command-path.md";
    FEEDBACK_TOO_RARE = "IRON-W005", Some("REQ-CMD-033"), "specs/command-path.md";
    RULE_MAY_BE_REFUSED = "IRON-W090", Some("REQ-CMD-030"), "specs/command-path.md";
    TYPE_UNUSED      = "IRON-W100", None, "specs/device-types.md";
    SAME_DEVICE      = "IRON-W101", Some("REQ-TYP-028"), "specs/device-types.md";
    OPEN_CONNECTION  = "IRON-W120", Some("REQ-DRV-045"), "specs/protocol-drivers.md";
    UNPINNED_CERTIFICATE = "IRON-W121", Some("REQ-DRV-044"), "specs/protocol-drivers.md";
    SHARED_CLIENT_ID = "IRON-W122", Some("REQ-DRV-074"), "specs/protocol-drivers.md";
    PLC_UNBOUND      = "IRON-W150", Some("REQ-PLC-006"), "specs/plc-logic.md";
    PLC_UNREAD       = "IRON-W151", Some("REQ-PLC-006"), "specs/plc-logic.md";
    PLC_NOT_CARRIED  = "IRON-W152", Some("REQ-PLC-020"), "specs/plc-logic.md";
    PLC_UNSIMULATED  = "IRON-W153", Some("REQ-PLC-003"), "specs/plc-logic.md";
    PLC_COUNTING     = "IRON-W154", Some("REQ-PLC-017"), "specs/plc-logic.md";
    PACKAGE_DIFFERS  = "IRON-W170", Some("REQ-PKG-009"), "specs/packages.md";
    NOT_VALIDATED    = "IRON-W900", None, "business/roadmap.md";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub tags: usize,
    pub commands: usize,
    pub diagnostics: Vec<Diagnostic>,
}

impl Report {
    #[must_use]
    pub fn errors(&self) -> usize {
        self.diagnostics.iter().filter(|d| d.severity == Severity::Error).count()
    }

    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.errors() == 0
    }

    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        let mut doc = serde_json::to_value(self).unwrap_or_default();
        doc["status"] = if self.is_valid() { "ok" } else { "invalid" }.into();
        doc
    }

    #[must_use]
    pub fn text(&self) -> String {
        let mut out = self.problems();
        let errors = self.errors();
        let warnings = self.diagnostics.len() - errors;
        let counts = format!("{}, {}", plural(self.tags, "tag"), plural(self.commands, "command"));
        let _ = match (errors, warnings) {
            (0, 0) => writeln!(out, "✅ {counts} — valid"),
            (0, w) => writeln!(out, "✅ {counts} — valid, {}", plural(w, "warning")),
            (e, w) => writeln!(out, "{counts} — {}, {}", plural(e, "error"), plural(w, "warning")),
        };
        out
    }

    #[must_use]
    pub fn problems(&self) -> String {
        let mut out = String::new();
        for d in &self.diagnostics {
            let mark = if d.severity == Severity::Error { "❌" } else { "⚠️ " };
            let l = &d.location;
            let subject = if l.path.is_empty() { String::new() } else { format!("  {}", one_line(&l.path)) };
            let rule = d.requirement.map_or_else(|| d.code.to_string(), |r| format!("{} · {r}", d.code));
            let (file, message, hint) = (one_line(&l.file), one_line(&d.message), one_line(&d.hint));
            let _ = write!(out, "{mark} {file}:{}:{}{subject}\n   {message}  [{rule}]\n   hint: {hint}\n", l.line, l.col);
        }
        out
    }
}

#[must_use]
pub fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}
