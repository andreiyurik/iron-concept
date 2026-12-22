use iron_core::project::write;
use iron_core::Files;
use iron_testkit::dir::TempDir;

fn files(texts: &[(&str, &str)]) -> Files {
    texts.iter().map(|(file, text)| ((*file).to_string(), (*text).to_string())).collect()
}

fn left(dir: &TempDir) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(dir.join("config/tags")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[cfg(unix)]
#[test]
fn req_agt_016_a_batch_with_a_file_that_cannot_be_written_changes_nothing_and_modes_are_kept() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("project-batch");
    let before = files(&[("config/tags/a.yaml", "a: 1\n"), ("config/tags/b.yaml", "b: 1\n")]);
    write(dir.path(), &Files::new(), &before).unwrap();
    let mode = |name: &str, mode: u32| std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(mode)).unwrap();
    mode("config/tags/a.yaml", 0o640);
    mode("config/tags/b.yaml", 0o440);
    let after = files(&[("config/tags/a.yaml", "a: 2\n"), ("config/tags/b.yaml", "b: 2\n"), ("config/commands/c.yaml", "c: 2\n")]);
    let error = write(dir.path(), &before, &after).unwrap_err().to_string();
    assert!(error.contains("b.yaml"), "{error}");
    assert_eq!(std::fs::read_to_string(dir.join("config/tags/a.yaml")).unwrap(), "a: 1\n");
    assert!(!dir.join("config/commands").exists(), "a directory made for the batch is gone again");
    assert_eq!(left(&dir), ["a.yaml", "b.yaml"], "no temporary file is left");
    mode("config/tags/b.yaml", 0o600);
    write(dir.path(), &before, &after).unwrap();
    let kept = std::fs::metadata(dir.join("config/tags/a.yaml")).unwrap().permissions().mode() & 0o777;
    assert_eq!((std::fs::read_to_string(dir.join("config/tags/b.yaml")).unwrap().as_str(), kept), ("b: 2\n", 0o640));
    assert_eq!(left(&dir), ["a.yaml", "b.yaml"]);
}

#[test]
fn req_agt_017_one_file_changed_since_it_was_read_keeps_the_whole_batch_from_being_written() {
    let dir = TempDir::new("project-stale");
    let before = files(&[("config/tags/a.yaml", "a: 1\n"), ("config/tags/b.yaml", "b: 1\n")]);
    write(dir.path(), &Files::new(), &before).unwrap();
    std::fs::write(dir.join("config/tags/b.yaml"), "b: by hand\n").unwrap();
    let error = write(dir.path(), &before, &files(&[("config/tags/a.yaml", "a: 2\n"), ("config/tags/b.yaml", "b: 2\n")])).unwrap_err();
    assert!(error.to_string().contains("changed on disk"), "{error}");
    assert_eq!(std::fs::read_to_string(dir.join("config/tags/a.yaml")).unwrap(), "a: 1\n");
    assert_eq!(left(&dir), ["a.yaml", "b.yaml"]);
}
