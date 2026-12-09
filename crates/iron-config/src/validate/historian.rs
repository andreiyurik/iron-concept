use super::Validator;
use crate::diag;
use crate::schema::{self, HISTORIAN_FIELDS};
use crate::yaml::{Node, Span};
use iron_domain::history::{Keep, Retention, Width};
use iron_domain::time::Millis;
use std::collections::{BTreeMap, BTreeSet};

impl Validator<'_> {
    pub(super) fn historian(&mut self, file: &str, root: &Node) {
        let mut retention = Retention::default();
        let mut spans: BTreeMap<String, Span> = BTreeMap::new();
        let mut rejected: BTreeSet<String> = BTreeSet::new();
        let Some(entries) = root.entries() else {
            let hint = "Write `retention:` with the periods indented below it.";
            self.report(diag::HISTORIAN, file, "", root.span, "the historian configuration must be a mapping", hint);
            return;
        };
        for e in entries {
            if e.key != "retention" {
                self.report(
                    diag::HISTORIAN,
                    file,
                    &e.key,
                    e.key_span,
                    &format!("unknown field '{}'", e.key),
                    &schema::known_fields(&HISTORIAN_FIELDS),
                );
                continue;
            }
            if matches!(e.value.as_str(), Some("" | "null" | "~")) {
                continue;
            }
            let Some(periods) = e.value.entries() else {
                let hint = "Indent the periods below `retention:`, such as `raw: 90d`.";
                self.report(diag::HISTORIAN, file, "retention", e.key_span, "retention must be a mapping", hint);
                continue;
            };
            for p in periods {
                let path = format!("retention.{}", p.key);
                if !Retention::KEYS.contains(&p.key.as_str()) {
                    let hint = format!("Known fields: {}.", Retention::KEYS.join(", "));
                    self.report(diag::HISTORIAN, file, &path, p.key_span, &format!("unknown field '{}'", p.key), &hint);
                    continue;
                }
                let hint = "Write a duration such as 90d or 730d, or `forever`; there is no year unit.";
                match p.value.as_str().and_then(Keep::parse) {
                    Some(Keep::For(Millis::ZERO)) => {
                        rejected.insert(p.key.clone());
                        self.report(diag::HISTORIAN, file, &path, p.value.span, "a retention period of zero keeps nothing", hint)
                    }
                    Some(keep) => {
                        retention.set(&p.key, keep);
                        spans.insert(p.key.clone(), p.value.span);
                    }
                    None => {
                        rejected.insert(p.key.clone());
                        self.report(diag::HISTORIAN, file, &path, p.value.span, "not a retention period", hint);
                    }
                }
            }
        }
        let span = |key: &str| spans.get(key).copied().unwrap_or(root.span);
        if !rejected.contains("raw") && !retention.raw_outlives_widest_bucket() {
            let hint = "Keep raw samples at least 1d: the 1-day rollup is computed from them when the day closes.";
            self.report(diag::RAW_RETENTION, file, "retention.raw", span("raw"), "raw retention is shorter than one day", hint);
        }
        let aggregate_key = |w: Width| format!("aggregates_{}", w.name());
        for (coarse, fine) in retention.shorter_than_finer() {
            let key = aggregate_key(coarse);
            if rejected.contains(&key) || rejected.contains(&aggregate_key(fine)) {
                continue;
            }
            let message = format!("{}-aggregates are kept for less time than {}-aggregates", coarse.name(), fine.name());
            let hint = "Keep each coarser rollup at least as long as the finer one; long trends read the coarse ones.";
            self.report(diag::RETENTION_ORDER, file, &format!("retention.{key}"), span(&key), &message, hint);
        }
        self.project.historian = retention;
    }
}
