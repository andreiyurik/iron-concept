use super::{apply_unchecked, Edit, Member, Value};
use iron_config::check;
use iron_config::model::Project;
use iron_config::schema::INSTANCES;
use iron_config::yaml::{self, Node};
use iron_config::Files;

const REMOVED: &str = "null";

pub struct Inherited {
    pub of: String,
    pub type_file: String,
    pub(super) file: String,
    entry: Vec<String>,
    pub(super) path: Vec<String>,
}

impl Inherited {
    #[must_use]
    pub fn find(files: &Files, entry: &[String]) -> Option<Inherited> {
        let [name, member, ..] = entry else { return None };
        let project = check(files).project;
        let instance = project.instances.get(name)?;
        let section = match (instance.tags.contains(member), instance.commands.contains(member)) {
            (true, _) => "tags",
            (_, true) => "commands",
            _ => return None,
        };
        let path = [INSTANCES, name, section].map(str::to_string).into_iter().chain(entry[1..].iter().cloned()).collect();
        let type_file = project.types.get(&instance.of).map_or_else(String::new, |of| of.at.file.clone());
        Some(Inherited { of: instance.of.clone(), type_file, file: instance.at.file.clone(), entry: entry.to_vec(), path })
    }

    #[must_use]
    pub fn exists(&self, files: &Files) -> bool {
        holds(&check(files).project, &self.entry)
    }

    #[must_use]
    pub fn set(self, files: &Files, value: Value) -> Edit {
        set_with_parents(files, self.file, self.path, value)
    }

    #[must_use]
    pub fn remove(self, files: &Files) -> Edit {
        let undo = Edit::Remove { file: self.file.clone(), path: self.path.clone() };
        let mut after = files.clone();
        match apply_unchecked(files, std::slice::from_ref(&undo)) {
            Ok(changed) => after.extend(changed),
            Err(_) => return self.set(files, Value::Raw(REMOVED.into())),
        }
        if self.exists(&after) {
            self.set(files, Value::Raw(REMOVED.into()))
        } else {
            undo
        }
    }
}

fn holds(project: &Project, entry: &[String]) -> bool {
    let name = entry[..2].join(".");
    let declared = &project.declared;
    let Some(declaration) = declared.tags.get(name.as_str()).or_else(|| declared.commands.get(name.as_str())) else { return false };
    let Some((first, rest)) = entry[2..].split_first() else { return true };
    let field = declaration.effective().iter().find(|m| m.key == *first).map(|m| &m.value);
    let step = |value: Option<&'_ Value>, key: &String| -> Option<Value> {
        match value? {
            Value::Map(members) => yaml::member(members, key).cloned(),
            _ => None,
        }
    };
    rest.iter().fold(field.cloned(), |value, key| step(value.as_ref(), key)).is_some()
}

#[must_use]
pub fn set_with_parents(files: &Files, file: String, path: Vec<String>, value: Value) -> Edit {
    let root = files.get(&file).and_then(|src| yaml::parse(src).0);
    let depth = root.as_ref().map_or(0, |root| depth_of(root, &path));
    if depth >= path.len() {
        return Edit::Set { file, path, value };
    }
    let nested = path[depth + 1..].iter().rev().fold(value, |inner, key| Value::Map(vec![Member::new(key.clone(), inner)]));
    Edit::Add { file, path: path[..depth].to_vec(), key: path[depth].clone(), value: nested }
}

fn depth_of(root: &Node, path: &[String]) -> usize {
    let mut node = root;
    path.iter().take_while(|key| node.child(key).map(|next| node = next).is_some()).count()
}
