use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub type Files = BTreeMap<String, String>;

#[must_use]
pub fn path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel)
}

#[must_use]
pub fn vector(name: &str) -> Value {
    let file = path("conformance").join(name);
    let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    oneyaml::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

#[must_use]
pub fn vector_projects() -> Vec<(String, Files)> {
    let mut names: Vec<String> = std::fs::read_dir(path("conformance"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".yaml"))
        .collect();
    names.sort();
    let mut projects = Vec::new();
    for name in names {
        let doc = vector(&name);
        for case in doc["cases"].as_array().into_iter().flatten() {
            if let Some(files) = case["files"].as_object().and_then(string_files) {
                projects.push((format!("{name}: {}", case["name"].as_str().unwrap_or("?")), files));
            }
        }
    }
    projects
}

fn string_files(files: &serde_json::Map<String, Value>) -> Option<Files> {
    files.iter().map(|(file, text)| Some((file.clone(), text.as_str()?.to_string()))).collect()
}
