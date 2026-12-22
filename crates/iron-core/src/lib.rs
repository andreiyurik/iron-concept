pub mod edit;
pub mod explain;
pub mod generate;
pub mod io_list;
pub mod manifest;
pub mod mcp;
pub mod ops;
pub mod probe;
pub mod project;
pub mod scaffold;
pub mod sim;
pub mod starters;

pub use iron_config::{check, missing_secrets, validate, Checked, Diagnostic, Files, Report, Severity, TELEGRAM_TOKEN_VARIABLE};
