use super::mimic::{MimicEdit, Page};
use super::{apply, report, Edit};
use iron_config::diag;
use iron_config::mimic::{Address, MimicName};
use iron_config::yaml::Span;
use iron_config::{Files, Report};
use serde_json::{Map, Value as Json};

const SHAPES: &str = "set takes element with attribute and value, or element with text; remove takes element, and attribute to remove only that; add takes parent, index, and fragment, or page [width, height] to create the file";
const HINT: &str = "Nothing was written. Send each edit in the shape of docs/specs/api.md, the iron dev editor.";

pub fn apply_json(files: &Files, edits: &[Json]) -> Result<Files, Report> {
    let parsed = edits
        .iter()
        .enumerate()
        .map(|(i, edit)| {
            parse(edit)
                .map_err(|(file, message)| report(diag::MIMIC_EDIT, &file, "", Span::default(), &format!("edits[{i}]"), &message, HINT))
        })
        .collect::<Result<Vec<_>, _>>()?;
    apply(files, &parsed)
}

fn parse(edit: &Json) -> Result<Edit, (String, String)> {
    let object = edit.as_object().ok_or_else(|| (String::new(), "an edit is a JSON object".to_string()))?;
    let file = object.get("file").and_then(Json::as_str).unwrap_or_default().to_string();
    let fail = |message: String| (file.clone(), message);
    let mimic = MimicName::of_file(&file)
        .ok_or_else(|| fail(format!("'{file}' cannot be edited here: only config/mimics/<name>.svg, the name a lowercase path segment")))?;
    let mut keys: Vec<&str> = object.keys().map(String::as_str).filter(|k| !matches!(*k, "op" | "file")).collect();
    keys.sort_unstable();
    let field = Fields(object);
    let change = match (object.get("op").and_then(Json::as_str), keys.as_slice()) {
        (Some("set"), ["attribute", "element", "value"]) => {
            MimicEdit::SetAttribute { element: field.address("element"), name: field.text("attribute"), value: field.text("value") }
        }
        (Some("set"), ["element", "text"]) => MimicEdit::SetText { element: field.address("element"), text: field.text("text") },
        (Some("remove"), ["element"]) => MimicEdit::RemoveElement { element: field.address("element") },
        (Some("remove"), ["attribute", "element"]) => {
            MimicEdit::RemoveAttribute { element: field.address("element"), name: field.text("attribute") }
        }
        (Some("add"), ["fragment", "index", "parent"]) => {
            MimicEdit::AddElement { parent: field.address("parent"), index: field.index("index"), fragment: field.text("fragment") }
        }
        (Some("add"), ["page"]) => MimicEdit::AddFile { page: field.page("page") },
        (Some("set" | "remove" | "add"), _) => return Err(fail(format!("the fields {keys:?} fit no edit: {SHAPES}"))),
        _ => return Err(fail("op is set, add, or remove".into())),
    };
    match field.0.iter().find_map(|(key, value)| field.wrong(key, value)) {
        Some(message) => Err(fail(message)),
        None => Ok(Edit::Mimic { mimic, change }),
    }
}

struct Fields<'a>(&'a Map<String, Json>);

impl Fields<'_> {
    fn text(&self, key: &str) -> String {
        self.0.get(key).and_then(Json::as_str).unwrap_or_default().to_string()
    }

    fn address(&self, key: &str) -> Address {
        match self.0.get(key) {
            Some(Json::String(id)) => Address::Id(id.clone()),
            Some(Json::Array(items)) => Address::Position(items.iter().filter_map(index).collect()),
            _ => Address::Position(Vec::new()),
        }
    }

    fn index(&self, key: &str) -> usize {
        self.0.get(key).and_then(index).unwrap_or_default()
    }

    fn page(&self, key: &str) -> Page {
        let side = |i: usize| self.0.get(key).and_then(|p| p.get(i)).and_then(Json::as_f64).unwrap_or_default();
        Page { width: side(0), height: side(1) }
    }

    fn wrong(&self, key: &str, value: &Json) -> Option<String> {
        let fits = match key {
            "op" | "file" | "attribute" | "value" | "text" | "fragment" => value.is_string(),
            "element" | "parent" => match value {
                Json::String(id) => !id.is_empty(),
                Json::Array(items) => items.iter().all(|i| index(i).is_some()),
                _ => false,
            },
            "index" => index(value).is_some(),
            "page" => value.as_array().is_some_and(|sides| sides.len() == 2 && sides.iter().all(Json::is_number)),
            _ => false,
        };
        (!fits).then(|| match key {
            "element" | "parent" => format!("{key} is an id (a non-empty string) or a position (a list of child indexes from the root)"),
            "index" => "index is a child index: 0 or more".into(),
            "page" => "page is [width, height]".into(),
            _ => format!("{key} is a string"),
        })
    }
}

fn index(value: &Json) -> Option<usize> {
    value.as_u64().and_then(|n| usize::try_from(n).ok())
}
