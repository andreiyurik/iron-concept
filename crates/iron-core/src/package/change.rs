use super::content::{hash, hidden_by_escapes, is_licence, Refusal};
use super::lock::{self, line_of, Lock, Locked, LOCK};
use super::source::{from_project, Failure, Fetched, Source};
use super::{about_file, contents, directory, located, mounted, names, own_problems, stated, Stated, AUTHORS_WORDS, MANIFEST};
use crate::edit::{inline, Value};
use crate::plc::{diagnostic, span};
use iron_config::diag::{plural, Diagnostic, Report, PACKAGE_EDITED, PACKAGE_INSTALLED, PACKAGE_IN_USE, PACKAGE_REFUSED, TYPE_UNUSED};
use iron_config::model::{Position, Project};
use iron_config::schema::{type_name, INSTANCES, SCENARIOS_DIR, TAGS};
use iron_config::visible::one_line;
use iron_config::yaml::{self, line_col, Node};
use iron_config::{check, Files};
use serde_json::{json, Value as Json};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

const LEFT_OUT_SHOWN: usize = 20;
const MAX_BENCH: usize = 100_000;
const EXAMINED_WITHIN: Duration = Duration::from_secs(20);
const EXAMINER_STACK: usize = 16 * 1024 * 1024;

pub struct Add<'a> {
    pub source: &'a str,
    pub at: Option<&'a str>,
    pub hash: Option<&'a str>,
}

pub struct Update<'a> {
    pub name: &'a str,
    pub at: Option<&'a str>,
    pub hash: Option<&'a str>,
    pub discard_changes: bool,
}

pub struct Planned {
    pub changed: Files,
    pub removed: BTreeSet<String>,
    pub hash: Option<String>,
    pub json: Json,
    pub text: String,
}

pub enum Plan {
    Refused(Report),
    Unchanged(Planned),
    Change(Planned),
}

type Directory<'a> = &'a dyn Fn(&str) -> Result<PathBuf, String>;

fn refused(diagnostics: Vec<Diagnostic>) -> Plan {
    Plan::Refused(Report { tags: 0, commands: 0, diagnostics })
}

struct Arrived {
    stated: Stated,
    contents: Files,
    left_out: Vec<String>,
    notes: Vec<String>,
    locked: Locked,
}

pub fn add(root: &Path, files: &Files, ask: &Add, directory_of: Directory) -> Result<Plan, String> {
    let source = Source::parse(ask.source)?;
    let recorded = match &source {
        Source::Directory(path) => from_project(root, &directory_of(path)?)?,
        Source::Remote(url) | Source::LocalRepository(url) => url.clone(),
    };
    let arrived = match arrive(&source, recorded, ask.at, ask.hash, directory_of)? {
        Ok(arrived) => arrived,
        Err(found) => return Ok(refused(found)),
    };
    let mut lock = match lock::read(files) {
        Ok(lock) => lock,
        Err(found) => return Ok(refused(found)),
    };
    let name = arrived.stated.name.clone();
    if let Some(found) = already_there(files, &lock, &name) {
        return Ok(refused(vec![found]));
    }
    let next = instance_command(&arrived.contents);
    let text = format!("✅ package {name}: {} from {}\n", plural(arrived.contents.len(), "file"), arrived.locked.source);
    Ok(Plan::Change(planned(files, &mut lock, arrived, Files::new(), text, next)))
}

pub fn update(files: &Files, ask: &Update, directory_of: Directory) -> Result<Plan, String> {
    let (mut lock, old) = match installed(files, ask.name, ask.discard_changes)? {
        Ok(found) => found,
        Err(found) => return Ok(refused(found)),
    };
    let from = lock[ask.name].clone();
    let restores = ask.discard_changes && ask.at.is_none();
    let (at, expected) = if restores { (from.commit.as_deref(), Some(ask.hash.unwrap_or(&from.hash))) } else { (ask.at, ask.hash) };
    let arrived = match arrive(&Source::parse(&from.source)?, from.source.clone(), at, expected, directory_of) {
        Err(why) if restores => {
            let files = directory(ask.name);
            return Err(format!("cannot bring back what was installed ({why}); restore it with git checkout -- {files}, or give --at"));
        }
        arrived => arrived?,
    };
    let mut arrived = match arrived {
        Ok(arrived) => arrived,
        Err(found) => return Ok(refused(found)),
    };
    if restores && arrived.locked.hash == from.hash {
        arrived.locked = from.clone();
    }
    if arrived.stated.name != ask.name {
        return Err(format!(
            "{} now holds package '{}', not '{}'; remove one and add the other",
            from.source, arrived.stated.name, ask.name
        ));
    }
    let same = arrived.locked == from && arrived.contents == old;
    let text =
        if same { format!("✅ package {} is up to date\n", ask.name) } else { format!("✅ package {} from {}\n", ask.name, from.source) };
    let next = "Read the diff and `equipment`, fix what `diagnostics` names, then run iron test.".to_string();
    let mut plan = planned(files, &mut lock, arrived, old, text, next);
    plan.json["from"] = json!(from);
    Ok(if same { Plan::Unchanged(plan) } else { Plan::Change(plan) })
}

#[must_use]
pub fn installed_from(files: &Files, name: &str) -> Option<String> {
    lock::read(files).ok()?.get(name).map(|locked| locked.source.clone())
}

pub fn remove(files: &Files, name: &str, discard_changes: bool) -> Result<Plan, String> {
    let (mut lock, old) = match installed(files, name, discard_changes)? {
        Ok(found) => found,
        Err(found) => return Ok(refused(found)),
    };
    let used = uses(files, name);
    if !used.is_empty() {
        return Ok(refused(used));
    }
    let from = lock.remove(name);
    let mut removed: BTreeSet<String> = mounted(&old, name).into_keys().collect();
    let mut changed = Files::new();
    if lock.is_empty() {
        removed.insert(LOCK.to_string());
    } else {
        changed.insert(LOCK.to_string(), lock::text(&lock));
    }
    let json = json!({ "name": name, "from": from });
    Ok(Plan::Change(Planned { changed, removed, hash: None, json, text: format!("✅ package {name} removed\n") }))
}

#[must_use]
pub fn list(files: &Files) -> (Json, String) {
    let lock = lock::read(files).unwrap_or_default();
    let project = check(files).project;
    let mut text = String::new();
    let packages = names(files).into_iter().map(|name| {
        let inside = contents(files, name);
        let locked = lock.get(name);
        let types = types_of(&project, name);
        let instances: Vec<&String> = instances_of(&project, &types).map(|(instance, _)| instance).collect();
        let edited = locked.is_none_or(|locked| locked.hash != hash(&inside));
        let version =
            locked.and_then(|locked| locked.at.as_ref().or(locked.commit.as_ref())).map(|at| format!(" at {at}")).unwrap_or_default();
        let source = locked.map_or("unknown source", |locked| locked.source.as_str());
        let mark = if edited { "  ⚠️  edited since it was installed" } else { "" };
        let _ = writeln!(
            text,
            "{name}  {}{}{mark}\n  types      {}\n  instances  {}",
            one_line(source),
            one_line(&version),
            listed(&types),
            listed(&instances)
        );
        json!({
            "name": name,
            "installed": locked,
            "edited": edited,
            "types": types,
            "instances": instances,
            "scenarios": scenarios(&inside),
            "stated": stated(&inside).ok(),
        })
    });
    let packages: Vec<Json> = packages.collect();
    if packages.is_empty() {
        text.push_str("no packages; iron package add SOURCE installs one\n");
        return (json!({ "status": "ok", "packages": packages }), text);
    }
    (json!({ "status": "ok", "packages": packages, "notice": AUTHORS_WORDS }), text)
}

fn listed(names: &[&String]) -> String {
    if names.is_empty() {
        "none".into()
    } else {
        names.iter().map(|name| name.as_str()).collect::<Vec<_>>().join(", ")
    }
}

fn arrive(
    source: &Source,
    recorded: String,
    at: Option<&str>,
    expected: Option<&str>,
    directory_of: Directory,
) -> Result<Result<Arrived, Vec<Diagnostic>>, String> {
    let Fetched { contents, left_out, commit } = match source.fetch(at, directory_of) {
        Ok(fetched) => fetched,
        Err(Failure::Unreachable(why)) => return Err(why),
        Err(Failure::Refused(refusals)) => return Ok(Err(refusals.iter().map(|r| refusal(r, &recorded)).collect())),
    };
    let hash = hash(&contents);
    if let Some(expected) = expected.filter(|expected| *expected != hash) {
        return Err(format!("{recorded} now holds {hash}, not {expected}; nothing written: look at it again with --dry-run"));
    }
    let examined = {
        let (contents, recorded) = (contents.clone(), recorded.clone());
        within(EXAMINED_WITHIN, move || examine(&contents, &recorded))
    };
    let (stated, notes) =
        match examined.ok_or_else(|| format!("{recorded} takes longer than {} s to check, so it is refused", EXAMINED_WITHIN.as_secs()))? {
            Ok(examined) => examined,
            Err(found) => return Ok(Err(found)),
        };
    let locked = Locked { source: recorded, at: at.map(str::to_string), commit, hash };
    Ok(Ok(Arrived { stated, contents, left_out, notes, locked }))
}

fn within<T: Send + 'static>(time: Duration, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (done, wait) = std::sync::mpsc::channel();
    let worker = std::thread::Builder::new().stack_size(EXAMINER_STACK);
    worker.spawn(move || _ = done.send(work())).ok()?;
    wait.recv_timeout(time).ok()
}

fn largest_bench(contents: &Files) -> usize {
    let leaves = contents.iter().filter(|(file, _)| type_name(file).is_some()).filter_map(|(_, src)| yaml::parse(src).0);
    let tags = contents.iter().filter(|(file, _)| TAGS.location.holds(file)).filter_map(|(_, src)| yaml::parse(src).0);
    let instances: usize = tags.filter_map(|root| root.get(INSTANCES)?.entries().map(<[_]>::len)).sum();
    leaves.map(|root| leaves_of(&root)).sum::<usize>() * instances
}

fn leaves_of(node: &Node) -> usize {
    let entries = node.entries().unwrap_or_default().iter().map(|e| &e.value);
    entries.chain(node.items().unwrap_or_default()).map(leaves_of).sum::<usize>().max(1)
}

fn examine(contents: &Files, source: &str) -> Result<(Stated, Vec<String>), Vec<Diagnostic>> {
    let hidden = hidden_by_escapes(contents);
    if !hidden.is_empty() {
        return Err(hidden.iter().map(|r| refusal(r, source)).collect());
    }
    let stated = stated(contents)?;
    let own = own_problems(contents);
    if !own.is_empty() {
        return Err(located(own, &stated.name));
    }
    let size = largest_bench(contents);
    if size > MAX_BENCH {
        let message = format!("the instances of the package's own project expand to {size} values; at most {MAX_BENCH}");
        return Err(vec![refusal(&Refusal { file: MANIFEST.into(), message }, source)]);
    }
    let bench = crate::validate(contents);
    if !bench.is_valid() {
        return Err(located(bench.diagnostics, &stated.name));
    }
    let unproven = bench.diagnostics.iter().filter(|d| d.code == TYPE_UNUSED.code);
    let mut notes: Vec<String> =
        unproven.map(|d| format!("the package's own project has no instance of type {}, so nothing checked it", d.location.path)).collect();
    if scenarios(contents) == 0 {
        notes.push("the package has no scenarios, so nothing proves what it does".into());
    }
    Ok((stated, notes))
}

fn refusal(refusal: &Refusal, source: &str) -> Diagnostic {
    let hint = format!("Nothing was written. This is for the author of {source} to correct.");
    about_file(PACKAGE_REFUSED, &refusal.file, format!("{}: {}", refusal.file.escape_debug(), refusal.message), &hint)
}

fn planned(files: &Files, lock: &mut Lock, arrived: Arrived, old: Files, mut text: String, next: String) -> Planned {
    let Arrived { stated, contents, left_out, mut notes, locked } = arrived;
    let name = stated.name.clone();
    let removed = old.keys().filter(|inner| !contents.contains_key(*inner)).map(|inner| format!("{}{inner}", directory(&name))).collect();
    let mut changed = mounted(&contents, &name);
    lock.insert(name.clone(), locked.clone());
    changed.insert(LOCK.to_string(), lock::text(lock));
    changed.retain(|file, text| files.get(file) != Some(text));
    let licences = contents.keys().filter(|inner| is_licence(inner));
    notes.extend(licences.map(|inner| format!("the text of {inner} is installed and left out of the diff")));
    notes.iter().for_each(|note| _ = writeln!(text, "⚠️  {}", one_line(note)));
    if !left_out.is_empty() {
        let shown: Vec<String> = left_out.iter().take(LEFT_OUT_SHOWN).map(|file| file.escape_debug().to_string()).collect();
        let more = left_out.len() - shown.len();
        let more = if more == 0 { String::new() } else { format!(" and {more} more") };
        let _ = writeln!(text, "not installed, because IRON has no use for them: {}{more}", shown.join(", "));
    }
    let hash = Some(locked.hash.clone());
    let json = json!({
        "name": name,
        "to": locked,
        "stated": stated,
        "notice": AUTHORS_WORDS,
        "notes": notes,
        "left_out": left_out,
        "next": next,
    });
    Planned { changed, removed, hash, json, text }
}

fn already_there(files: &Files, lock: &Lock, name: &str) -> Option<Diagnostic> {
    if let Some(locked) = lock.get(name) {
        let version = locked.at.as_ref().or(locked.commit.as_ref()).map(|at| format!(" at {at}")).unwrap_or_default();
        let message = format!("package '{name}' is already installed from {}{version}", locked.source);
        let hint = format!("A project holds one version of a package: iron package update {name} --at VERSION changes it. A different package of the same name replaces it after iron package remove {name}.");
        return Some(diagnostic(PACKAGE_INSTALLED, line_of(files, name), message, hint));
    }
    names(files).contains(name).then(|| {
        let file = format!("{}{MANIFEST}", directory(name));
        about_file(
            PACKAGE_INSTALLED,
            &file,
            format!("{} exists and {LOCK} does not name it", directory(name)),
            "Move the directory out of the project, then add the package.",
        )
    })
}

type Installed = Result<(Lock, Files), Vec<Diagnostic>>;

fn installed(files: &Files, name: &str, discard_changes: bool) -> Result<Installed, String> {
    let lock = match lock::read(files) {
        Ok(lock) => lock,
        Err(found) => return Ok(Err(found)),
    };
    let Some(locked) = lock.get(name) else {
        let known: Vec<&String> = lock.keys().collect();
        return Err(format!("no package '{}' is installed; installed: {}", name.escape_debug(), listed(&known)));
    };
    let old = contents(files, name);
    if hash(&old) != locked.hash && !discard_changes {
        let inside = directory(name);
        let hint = format!("Nothing was written. To keep the change, move it into a type of your own that extends the package's, or into an instance's override. --discard-changes gives it up; `git diff HEAD -- {inside}` shows what is not committed yet and `git log -p -- {inside}` the rest.");
        let message = format!("the files of package '{name}' were changed since it was installed");
        return Ok(Err(vec![diagnostic(PACKAGE_EDITED, line_of(files, name), message, hint)]));
    }
    Ok(Ok((lock, old)))
}

fn types_of<'p>(project: &'p Project, package: &str) -> Vec<&'p String> {
    let inside = directory(package);
    project.types.iter().filter(|(_, ty)| ty.at.file.starts_with(&inside)).map(|(name, _)| name).collect()
}

fn instances_of<'p>(project: &'p Project, types: &[&'p String]) -> impl Iterator<Item = (&'p String, &'p Position)> {
    let types: Vec<String> = types.iter().map(|ty| (*ty).clone()).collect();
    project.instances.iter().filter(move |(_, instance)| types.contains(&instance.of)).map(|(name, instance)| (name, &instance.at))
}

fn uses(files: &Files, package: &str) -> Vec<Diagnostic> {
    let project = check(files).project;
    let types = types_of(&project, package);
    let inside = directory(package);
    let children = project.types.iter().filter(|(_, ty)| !ty.at.file.starts_with(&inside));
    let children = children.filter(|(_, ty)| ty.extends.as_ref().is_some_and(|parent| types.contains(&parent)));
    let found = |what: &str, name: &str, at: &Position| {
        let src = files.get(&at.file).map_or("", String::as_str);
        let start = src.char_indices().map(|(offset, _)| offset).find(|offset| line_col(src, *offset) == (at.line, at.col)).unwrap_or(0);
        let message = format!("{what} '{name}' uses package '{package}'");
        diagnostic(
            PACKAGE_IN_USE,
            span(&at.file, src, name, start, start),
            message,
            "Nothing was written. Remove it, or give it another type, first.".into(),
        )
    };
    let instances = instances_of(&project, &types).map(|(name, at)| found("instance", name, at));
    instances.chain(children.map(|(name, ty)| found("type", name, &ty.at))).collect()
}

fn scenarios(contents: &Files) -> usize {
    contents.keys().filter(|file| file.starts_with(SCENARIOS_DIR)).count()
}

fn instance_command(contents: &Files) -> String {
    let project = check(contents).project;
    let first = contents.keys().filter_map(|file| type_name(file)).find_map(|name| Some((name, project.types.get(name)?)));
    let Some((name, ty)) = first else { return String::new() };
    let required = ty.params.iter().filter(|(_, param)| param.default.is_none());
    let required: Vec<String> = required.map(|(param, _)| format!("{param}: {}", inline(&Value::Text("…".into())))).collect();
    let params = if required.is_empty() { String::new() } else { format!(" --params '{}'", required.join(", ")) };
    format!("One line per device: iron generate instance {name}_1 --type {name}{params}")
}
