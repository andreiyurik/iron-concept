use super::Validator;
use crate::diag::{self, Diagnostic};
use crate::files::Files;
use crate::model::{Liveness, Notifications, Recipient, Step};
use crate::schema::{self, CHANNEL_FIELDS, LIVENESS_FIELDS, NOTIFICATIONS, NOTIFICATION_FIELDS, POLICIES, STEP_FIELDS};
use crate::yaml::{self, Entry, Node, Span};
use iron_domain::path::is_path_segment;
use iron_domain::time::Millis;
use std::collections::BTreeSet;

pub const TELEGRAM_TOKEN_VARIABLE: &str = "IRON_TELEGRAM_TOKEN";

#[must_use]
pub fn missing_secrets(files: &Files, is_set: impl Fn(&str) -> bool) -> Vec<Diagnostic> {
    let mut v = Validator::new(files);
    let file = NOTIFICATIONS.location.path();
    let telegram = files.get(file).and_then(|src| yaml::parse(src).0).and_then(|root| {
        let recipients = root.get("recipients")?.entries()?.to_vec();
        recipients.into_iter().find_map(|r| {
            let address = r.value.entries()?.iter().find(|a| a.key == "telegram")?.key_span;
            Some((format!("recipients.{}.telegram", r.key), address))
        })
    });
    if let Some((path, span)) = telegram.filter(|_| !is_set(TELEGRAM_TOKEN_VARIABLE)) {
        let message = format!("a recipient is reached through Telegram, but {TELEGRAM_TOKEN_VARIABLE} is not set");
        let hint = format!(
            "Set the bot's token in the server's environment: `read -rs {TELEGRAM_TOKEN_VARIABLE} && export {TELEGRAM_TOKEN_VARIABLE}` in a shell, or an EnvironmentFile only its owner can read for a service. It never goes in config/. To send nothing, remove {file}."
        );
        v.report(diag::MISSING_SECRET, file, &path, span, &message, &hint);
    }
    v.diags
}

impl Validator<'_> {
    pub(super) fn notifications(&mut self, file: &str, root: &Node) {
        self.refuse_secrets(file, "", root);
        let mut config = Notifications::default();
        let Some(entries) = root.entries() else {
            let hint = "Write `recipients:` and `policies:` with their entries indented below.";
            self.report(diag::NOTIFICATIONS, file, "", root.span, "the notification configuration must be a mapping", hint);
            return;
        };
        let mut references = Vec::new();
        for e in entries.iter().filter(|e| e.key != SECRET_FIELD) {
            match e.key.as_str() {
                "recipients" => self.recipients(file, e, &mut config),
                "policies" => self.policies(file, e, &mut config, &mut references),
                "liveness" => self.liveness(file, e, &mut config, &mut references),
                "link" => match e.value.as_str().filter(|url| https_url(url)) {
                    Some(url) => config.link = Some(url.to_string()),
                    None => {
                        let hint = "Write the https:// address of this site's UI, or leave `link` out to send no URL.";
                        self.report(diag::NOTIFICATIONS, file, "link", e.value.span, "link must be an https:// URL", hint);
                    }
                },
                other => {
                    let hint = schema::known_fields(&NOTIFICATION_FIELDS);
                    self.report(diag::NOTIFICATIONS, file, other, e.key_span, &format!("unknown field '{other}'"), &hint);
                }
            }
        }
        let declared: BTreeSet<&str> =
            root.get("recipients").and_then(Node::entries).unwrap_or_default().iter().map(|r| r.key.as_str()).collect();
        for Reference { path, span, name } in references {
            if !declared.contains(name.as_str()) {
                let hint = "Define the recipient under `recipients:`, or correct the name.";
                self.report(diag::NOTIFICATIONS, file, &path, span, &format!("no recipient named '{name}'"), hint);
            }
        }
        self.project.notifications = Some(config);
    }

    fn refuse_secrets(&mut self, file: &str, path: &str, node: &Node) {
        let join = |key: &str| if path.is_empty() { key.to_string() } else { format!("{path}.{key}") };
        match &node.kind {
            yaml::Kind::Map(entries) => {
                for e in entries {
                    if e.key == SECRET_FIELD {
                        let hint = "Secrets never go in configuration: set the bot token in the IRON_TELEGRAM_TOKEN environment variable.";
                        let message = "a token in configuration would be published with the repository";
                        self.report(diag::SECRET_IN_CONFIG, file, &join(&e.key), e.key_span, message, hint);
                    } else {
                        self.refuse_secrets(file, &join(&e.key), &e.value);
                    }
                }
            }
            yaml::Kind::Seq(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.refuse_secrets(file, &format!("{path}[{i}]"), item);
                }
            }
            yaml::Kind::Scalar { .. } => {}
        }
    }

    fn recipients(&mut self, file: &str, e: &Entry, config: &mut Notifications) {
        let Some(recipients) = e.value.entries() else {
            let hint = "Indent each recipient below `recipients:`, such as `shift_operator: { telegram: 123456789 }`.";
            self.report(diag::NOTIFICATIONS, file, "recipients", e.key_span, "recipients must be a mapping", hint);
            return;
        };
        for r in recipients.iter().filter(|r| r.key != SECRET_FIELD) {
            let path = format!("recipients.{}", r.key);
            if !is_path_segment(&r.key) {
                let hint = "A recipient name is a lowercase letter followed by lowercase letters, digits, or '_'.";
                self.report(diag::NOTIFICATIONS, file, &path, r.key_span, "not a recipient name", hint);
                continue;
            }
            let addresses: Vec<&Entry> = r.value.entries().unwrap_or_default().iter().filter(|a| a.key != SECRET_FIELD).collect();
            let [address] = addresses.as_slice() else {
                let hint = "Give exactly one address, such as `telegram: 123456789`.";
                self.report(diag::NOTIFICATIONS, file, &path, r.key_span, "a recipient has exactly one address", hint);
                continue;
            };
            if address.key != "telegram" {
                let at = format!("{path}.{}", address.key);
                let message = format!("unknown channel '{}'", address.key);
                self.report(
                    diag::NOTIFICATIONS,
                    file,
                    &at,
                    address.key_span,
                    &message,
                    &format!("Known channels: {}.", schema::names(&CHANNEL_FIELDS).join(", ")),
                );
                continue;
            }
            match address.value.as_str().filter(|chat| telegram_chat(chat)) {
                Some(chat) => {
                    config.recipients.insert(r.key.clone(), Recipient { channel: "telegram".into(), address: chat.to_string() });
                }
                None => {
                    let hint = "A Telegram chat id is an integer (negative for a group) or a channel's \"@username\" in quotes.";
                    let at = format!("{path}.telegram");
                    self.report(diag::NOTIFICATIONS, file, &at, address.value.span, "not a Telegram chat id", hint);
                }
            }
        }
    }

    fn recipient_list(&mut self, file: &str, path: &str, node: &Node, references: &mut Vec<Reference>) -> Vec<String> {
        let Some(items) = node.items() else {
            let hint = "Write the recipients as a list, such as `notify: [shift_operator]`.";
            self.report(diag::NOTIFICATIONS, file, path, node.span, "notify must be a list of recipient names", hint);
            return Vec::new();
        };
        let mut names = Vec::new();
        for item in items {
            match item.as_str() {
                Some(name) => {
                    references.push(Reference { path: path.to_string(), span: item.span, name: name.to_string() });
                    names.push(name.to_string());
                }
                None => self.report(diag::NOTIFICATIONS, file, path, item.span, "not a recipient name", "Write each recipient's name."),
            }
        }
        names
    }

    fn policies(&mut self, file: &str, e: &Entry, config: &mut Notifications, references: &mut Vec<Reference>) {
        let Some(policies) = e.value.entries() else {
            let hint = "Indent the policies below `policies:`, named critical, high, medium, or low.";
            self.report(diag::NOTIFICATIONS, file, "policies", e.key_span, "policies must be a mapping", hint);
            return;
        };
        for p in policies.iter().filter(|p| p.key != SECRET_FIELD) {
            let path = format!("policies.{}", p.key);
            let Some(priority) = Notifications::priority_of(&p.key) else {
                let hint = format!("A policy is named for the priority it applies to: {}.", schema::names(&POLICIES).join(", "));
                self.report(diag::NOTIFICATIONS, file, &path, p.key_span, &format!("unknown policy '{}'", p.key), &hint);
                continue;
            };
            let Some(items) = p.value.items().filter(|items| !items.is_empty()) else {
                let hint = "Write the steps as a list: `- notify: [shift_operator]`, then `- after: 5m` with its `notify`.";
                self.report(diag::NOTIFICATIONS, file, &path, p.key_span, "a policy is a non-empty list of steps", hint);
                continue;
            };
            let mut steps: Vec<Step> = Vec::new();
            for (i, item) in items.iter().enumerate() {
                if let Some(step) = self.step(file, &format!("{path}[{i}]"), item, steps.last(), references) {
                    steps.push(step);
                }
            }
            config.policies.insert(priority, steps);
        }
    }

    fn step(&mut self, file: &str, at: &str, item: &Node, previous: Option<&Step>, references: &mut Vec<Reference>) -> Option<Step> {
        let Some(fields) = item.entries() else {
            let hint = "A step has `notify:` and, unless it is at once, `after:`.";
            self.report(diag::NOTIFICATIONS, file, at, item.span, "a step must be a mapping", hint);
            return None;
        };
        for f in fields.iter().filter(|f| f.key != SECRET_FIELD && schema::find(&STEP_FIELDS, &f.key).is_none()) {
            let message = format!("unknown field '{}'", f.key);
            self.report(diag::NOTIFICATIONS, file, &format!("{at}.{}", f.key), f.key_span, &message, &schema::known_fields(&STEP_FIELDS));
        }
        let after = match item.get("after") {
            None => Millis::ZERO,
            Some(n) => {
                let Some(after) = n.as_millis() else {
                    self.report(
                        diag::NOTIFICATIONS,
                        file,
                        &format!("{at}.after"),
                        n.span,
                        "not a duration",
                        "Write a duration such as 5m or 1h.",
                    );
                    return None;
                };
                after
            }
        };
        if let Some(previous) = previous.filter(|p| p.after >= after) {
            let hint = format!("Each step comes after the one before it, which is due after {} ms.", previous.after.as_ms());
            let span = item.get("after").map_or(item.span, |n| n.span);
            let message = "steps must be in strictly increasing order of `after`";
            self.report(diag::NOTIFICATIONS, file, &format!("{at}.after"), span, message, &hint);
            return None;
        }
        let Some(notify) = item.get("notify") else {
            let hint = "Name who is told at this step: `notify: [shift_operator]`.";
            self.report(diag::NOTIFICATIONS, file, at, item.span, "a step needs `notify`", hint);
            return None;
        };
        let notify = self.recipient_list(file, &format!("{at}.notify"), notify, references);
        Some(Step { after, notify })
    }

    fn liveness(&mut self, file: &str, e: &Entry, config: &mut Notifications, references: &mut Vec<Reference>) {
        let Some(fields) = e.value.entries() else {
            let hint = "Indent `every`, `notify`, and `ping_every` below `liveness:`.";
            self.report(diag::NOTIFICATIONS, file, "liveness", e.key_span, "liveness must be a mapping", hint);
            return;
        };
        let mut liveness = Liveness::default();
        for f in fields.iter().filter(|f| f.key != SECRET_FIELD) {
            let path = format!("liveness.{}", f.key);
            match f.key.as_str() {
                "every" | "ping_every" => match f.value.as_millis().filter(|span| span.is_positive()) {
                    Some(span) if f.key == "every" => liveness.every = span,
                    Some(span) => liveness.ping_every = span,
                    None => {
                        let hint = "Write a duration above zero, such as 24h or 5m.";
                        self.report(diag::NOTIFICATIONS, file, &path, f.value.span, "not a duration above zero", hint);
                    }
                },
                "notify" => liveness.notify = self.recipient_list(file, &path, &f.value, references),
                other => {
                    let hint = schema::known_fields(&LIVENESS_FIELDS);
                    self.report(diag::NOTIFICATIONS, file, &path, f.key_span, &format!("unknown field '{other}'"), &hint);
                }
            }
        }
        config.liveness = liveness;
    }
}

const SECRET_FIELD: &str = "token";

struct Reference {
    path: String,
    span: Span,
    name: String,
}

fn https_url(text: &str) -> bool {
    text.strip_prefix("https://").is_some_and(|rest| !rest.is_empty() && !rest.contains(char::is_whitespace))
}

fn telegram_chat(text: &str) -> bool {
    match text.strip_prefix('@') {
        Some(name) => !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
        None => {
            let digits = text.strip_prefix('-').unwrap_or(text);
            (1..=16).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) && !digits.starts_with('0')
        }
    }
}
