use iron_config::binding::{COMMAND, COMMAND_VALUE, PREFIX, QUALITY, TAG};
use iron_config::mimic::{document, Address, Element, DIR};
use iron_config::model::Project;
use serde_json::{json, Map, Value as Json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub element: Json,
    pub shape: String,
    pub label: String,
    pub attributes: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub file: String,
    pub title: Option<String>,
    pub elements: usize,
    pub labels: Vec<String>,
    pub bindings: Vec<Binding>,
    pub unbound_tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Button {
    pub label: String,
    pub command: String,
    pub value: String,
}

#[must_use]
pub fn file(name: &str) -> String {
    format!("{DIR}{name}.svg")
}

#[must_use]
pub fn buttons(svg: &str) -> Vec<Button> {
    let button = |b: Binding| {
        let command = b.attributes.get(COMMAND)?.clone();
        Some(Button { label: b.label, command, value: b.attributes.get(COMMAND_VALUE).cloned().unwrap_or_default() })
    };
    read(svg).map(|(_, bindings, _)| bindings.into_iter().filter_map(button).collect()).unwrap_or_default()
}

fn read(svg: &str) -> Option<(usize, Vec<Binding>, Vec<String>)> {
    let root = document(svg).ok()?;
    let (mut bindings, mut labels) = (Vec::new(), Vec::new());
    visit(&root, &mut Vec::new(), &mut bindings, &mut labels);
    Some((root.count(), bindings, labels))
}

fn visit(element: &Element, at: &mut Vec<usize>, bindings: &mut Vec<Binding>, labels: &mut Vec<String>) {
    let attributes: BTreeMap<String, String> =
        element.attributes.iter().filter_map(|a| Some((a.name.strip_prefix(PREFIX)?.to_string(), a.value.clone()))).collect();
    if !attributes.is_empty() {
        let address = element.attribute("id").map_or_else(|| Address::Position(at.clone()), |id| Address::Id(id.value.clone()));
        let element_json = match address {
            Address::Id(id) => json!(id),
            Address::Position(position) => json!(position),
        };
        bindings.push(Binding { element: element_json, shape: element.name.clone(), label: words(element), attributes });
    } else if matches!(element.name.as_str(), "text" | "tspan") {
        labels.extend(own_text(element));
    }
    for (i, child) in element.children.iter().enumerate() {
        at.push(i);
        visit(child, at, bindings, labels);
        at.pop();
    }
}

fn own_text(element: &Element) -> Option<String> {
    element.text.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
}

fn words(element: &Element) -> String {
    let drawn = matches!(element.name.as_str(), "text" | "tspan").then(|| own_text(element)).flatten();
    let below = element.children.iter().map(words).filter(|w| !w.is_empty());
    drawn.into_iter().chain(below).collect::<Vec<_>>().join(" ")
}

impl Binding {
    pub fn tags(&self) -> impl Iterator<Item = &String> {
        [TAG, QUALITY].into_iter().filter_map(|name| self.attributes.get(name))
    }
}

impl Drawing {
    #[must_use]
    pub fn tags(&self) -> BTreeSet<&str> {
        self.bindings.iter().flat_map(Binding::tags).map(String::as_str).collect()
    }

    #[must_use]
    pub fn commands(&self) -> BTreeSet<&str> {
        self.bindings.iter().filter_map(|b| b.attributes.get(COMMAND)).map(String::as_str).collect()
    }

    #[must_use]
    pub fn to_json(&self) -> Json {
        let binding = |b: &Binding| {
            let mut doc = Map::from_iter(b.attributes.iter().map(|(k, v)| (k.replace('-', "_"), json!(v))));
            doc.insert("element".into(), b.element.clone());
            doc.insert("shape".into(), json!(b.shape));
            if !b.label.is_empty() {
                doc.insert("label".into(), json!(b.label));
            }
            Json::Object(doc)
        };
        json!({
            "file": self.file,
            "title": self.title,
            "elements": self.elements,
            "labels": self.labels,
            "tags": self.tags(),
            "commands": self.commands(),
            "bindings": self.bindings.iter().map(binding).collect::<Vec<_>>(),
            "unbound_tags": self.unbound_tags,
        })
    }
}

#[must_use]
pub fn drawings(project: &Project) -> BTreeMap<String, Drawing> {
    let area = |tag: &str| tag.split('.').next().unwrap_or_default().to_string();
    project
        .mimics
        .iter()
        .filter_map(|(name, mimic)| {
            let (elements, bindings, labels) = read(&mimic.svg)?;
            let mut drawing =
                Drawing { file: file(name), title: mimic.title.clone(), elements, labels, bindings, unbound_tags: Vec::new() };
            let bound = drawing.tags();
            let areas: BTreeSet<String> = bound.iter().map(|t| area(t)).collect();
            let missing = |t: &&str| areas.contains(&area(t)) && !bound.contains(*t);
            let unbound: Vec<String> = project.tags.keys().map(|t| t.as_str()).filter(missing).map(str::to_string).collect();
            drawing.unbound_tags = unbound;
            Some((name.clone(), drawing))
        })
        .collect()
}
