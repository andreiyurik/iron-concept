use super::mimic::{Exact, MimicEdit, Page};
use super::{apply, report, Edit};
use iron_config::diag;
use iron_config::mimic::{Address, MimicName};
use iron_config::yaml::Span;
use iron_config::{Files, Report};
use serde_json::{Map, Value as Json};

const SHAPES: &str = "set takes element with attribute and value, or element with text; remove takes element, and attribute to remove only that; add takes parent, index, and fragment, with exact to place it exactly, or page [width, height] to create the file";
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

pub(super) fn parse(edit: &Json) -> Result<Edit, (String, String)> {
    let object = edit.as_object().ok_or_else(|| (String::new(), "an edit is a JSON object".to_string()))?;
    let file = object.get("file").and_then(Json::as_str).unwrap_or_default().to_string();
    let fail = |message: String| (file.clone(), message);
    let mimic = MimicName::of_file(&file)
        .ok_or_else(|| fail(format!("'{file}' cannot be edited here: only config/mimics/<name>.svg, the name a lowercase path segment")))?;
    edit_of(object, mimic).map_err(fail)
}

fn edit_of(object: &Map<String, Json>, mimic: MimicName) -> Result<Edit, String> {
    let mut keys: Vec<&str> = object.keys().map(String::as_str).filter(|k| !matches!(*k, "op" | "file")).collect();
    keys.sort_unstable();
    let field = Fields(object);
    let change = match (object.get("op").and_then(Json::as_str), keys.as_slice()) {
        (Some("set"), ["attribute", "element", "value"]) => {
            MimicEdit::SetAttribute { element: field.address("element")?, name: field.text("attribute")?, value: field.text("value")? }
        }
        (Some("set"), ["element", "text"]) => MimicEdit::SetText { element: field.address("element")?, text: field.text("text")? },
        (Some("remove"), ["element"]) => MimicEdit::RemoveElement { element: field.address("element")? },
        (Some("remove"), ["attribute", "element"]) => {
            MimicEdit::RemoveAttribute { element: field.address("element")?, name: field.text("attribute")? }
        }
        (Some("add"), ["fragment", "index", "parent"]) => MimicEdit::AddElement {
            parent: field.address("parent")?,
            index: field.index("index")?,
            fragment: field.text("fragment")?,
            exact: None,
        },
        (Some("add"), ["exact", "fragment", "index", "parent"]) => MimicEdit::AddElement {
            parent: field.address("parent")?,
            index: field.index("index")?,
            fragment: field.text("fragment")?,
            exact: Some(field.exact("exact")?),
        },
        (Some("add"), ["page"]) => return Ok(Edit::NewMimic { mimic, page: field.page("page")? }),
        (Some("set" | "remove" | "add"), _) => {
            let known = ["attribute", "element", "value", "text", "parent", "index", "fragment", "exact", "page"];
            return Err(match keys.iter().find(|k| !known.contains(k)) {
                Some(unknown) => format!("unknown key '{unknown}': {SHAPES}"),
                None => format!("the keys {keys:?} fit no edit: {SHAPES}"),
            });
        }
        _ => return Err("op is set, add, or remove".into()),
    };
    Ok(Edit::Mimic { mimic, change })
}

struct Fields<'a>(&'a Map<String, Json>);

impl Fields<'_> {
    fn text(&self, key: &str) -> Result<String, String> {
        self.0.get(key).and_then(Json::as_str).map(str::to_string).ok_or_else(|| format!("{key} is a string"))
    }

    fn address(&self, key: &str) -> Result<Address, String> {
        let wrong = || format!("{key} is an id (a non-empty string) or a position (a list of child indexes from the root)");
        match self.0.get(key) {
            Some(Json::String(id)) if !id.is_empty() => Ok(Address::Id(id.clone())),
            Some(Json::Array(items)) => items.iter().map(index).collect::<Option<_>>().map(Address::Position).ok_or_else(wrong),
            _ => Err(wrong()),
        }
    }

    fn index(&self, key: &str) -> Result<usize, String> {
        self.0.get(key).and_then(index).ok_or_else(|| format!("{key} is a child index: 0 or more"))
    }

    fn exact(&self, key: &str) -> Result<Exact, String> {
        let wrong = || format!("{key} is {{\"skip\": a count of characters, \"before\": whitespace, \"after\": whitespace}}");
        let object = self.0.get(key).and_then(Json::as_object).ok_or_else(wrong)?;
        let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        if keys != ["after", "before", "skip"] {
            return Err(wrong());
        }
        let inner = Fields(object);
        Ok(Exact { skip: inner.index("skip")?, before: inner.text("before")?, after: inner.text("after")? })
    }

    fn page(&self, key: &str) -> Result<Page, String> {
        match self.0.get(key).and_then(Json::as_array).map(Vec::as_slice) {
            Some([width, height]) => match (width.as_f64(), height.as_f64()) {
                (Some(width), Some(height)) => Ok(Page { width, height }),
                _ => Err(format!("{key} is [width, height], two numbers")),
            },
            _ => Err(format!("{key} is [width, height], two numbers")),
        }
    }
}

fn index(value: &Json) -> Option<usize> {
    value.as_u64().and_then(|n| usize::try_from(n).ok())
}
