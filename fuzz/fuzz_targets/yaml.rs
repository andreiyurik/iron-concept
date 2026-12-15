#![no_main]

use iron_config::yaml::{self, Kind, Node};
use iron_core::edit::{edit_text, Edit, Value};
use iron_fuzz::{text, Input};
use libfuzzer_sys::fuzz_target;

struct Field {
    path: Vec<String>,
    kind: Kind,
}

fn fields(node: &Node, prefix: &[String], src: &str, out: &mut Vec<Field>) {
    assert!(node.span.start <= node.span.end && node.span.end <= src.len(), "span {:?} outside {} bytes", node.span, src.len());
    for entry in node.entries().unwrap_or_default() {
        assert!(entry.key_span.end <= src.len());
        let mut path = prefix.to_vec();
        path.push(entry.key.clone());
        fields(&entry.value, &path, src, out);
        out.push(Field { path, kind: entry.value.kind.clone() });
    }
}

fn at<'n>(root: &'n Node, path: &[String]) -> Option<&'n Node> {
    path.iter().try_fold(root, |node, key| node.get(key))
}

fn under(path: &[String], prefix: &[String]) -> bool {
    path.len() >= prefix.len() && path[..prefix.len()] == *prefix
}

fn key(bytes: &[u8]) -> String {
    let key: String = bytes.iter().map(|b| char::from(b'a' + b % 26)).collect();
    if key.is_empty() {
        "k".into()
    } else {
        key
    }
}

fuzz_target!(|data: &[u8]| {
    let mut input = Input::new(data);
    let op = input.byte();
    let pick = usize::from(input.u16());
    let new_key = key(input.until(0));
    let new_text = text(input.until(0)).into_owned();
    let src = text(input.rest()).into_owned();

    let (root, problems) = yaml::parse(&src);
    for problem in &problems {
        assert!(problem.span.start <= problem.span.end && problem.span.start <= src.len(), "{problem:?} outside {} bytes", src.len());
        assert!(yaml::line_col(&src, problem.span.start) <= yaml::line_col(&src, problem.span.end));
    }
    let Some(root) = root else { return };
    let mut before = Vec::new();
    fields(&root, &[], &src, &mut before);
    if !problems.is_empty() || before.is_empty() {
        return;
    }

    let target = &before[pick % before.len()];
    let value = if op & 0b100 == 0 { Value::Text(new_text.clone()) } else { Value::Raw(new_text.clone()) };
    let file = "config/tags/f.yaml".to_string();
    let (edit, changed) = match op % 3 {
        0 if matches!(target.kind, Kind::Scalar { .. }) => {
            (Edit::Set { file, path: target.path.clone(), value: value.clone() }, target.path.clone())
        }
        1 if matches!(target.kind, Kind::Map(_)) => {
            let mut changed = target.path.clone();
            changed.push(new_key.clone());
            (Edit::Add { file, path: target.path.clone(), key: new_key, value: value.clone() }, changed)
        }
        _ => (Edit::Remove { file, path: target.path.clone() }, target.path.clone()),
    };

    let Ok(out) = edit_text(&src, &edit) else { return };
    let (after_root, after_problems) = yaml::parse(&out);
    assert!(after_problems.is_empty(), "{edit:?} on {src:?} gave {out:?}: {after_problems:?}");
    let Some(after_root) = after_root else {
        let emptied = matches!(edit, Edit::Remove { .. }) && before.iter().all(|f| under(&f.path, &changed));
        assert!(emptied, "{edit:?} on {src:?} left no top-level mapping: {out:?}");
        return;
    };

    match &edit {
        Edit::Remove { .. } => assert!(at(&after_root, &changed).is_none(), "{changed:?} survived its removal in {out:?}"),
        Edit::Mimic { .. } | Edit::NewMimic { .. } => unreachable!("the target builds only YAML edits"),
        Edit::Set { .. } | Edit::Add { .. } => {
            let node = at(&after_root, &changed).unwrap_or_else(|| panic!("{changed:?} missing after {edit:?}: {out:?}"));
            match &value {
                Value::Text(t) => {
                    assert_eq!(node.as_str(), Some(t.as_str()), "{edit:?} on {src:?} gave {out:?}");
                    assert!(node.as_f64().is_none() && node.as_bool().is_none(), "text {t:?} reads back as a number or boolean");
                }
                Value::Raw(t) => assert_eq!(node.kind, Kind::Scalar { text: t.clone(), quoted: false }, "{edit:?} on {src:?} gave {out:?}"),
                Value::Seq(_) | Value::Map(_) => unreachable!(),
            }
        }
    }

    for field in &before {
        if under(&field.path, &changed) || under(&changed, &field.path) {
            continue;
        }
        let kept = at(&after_root, &field.path).unwrap_or_else(|| panic!("{:?} lost by {edit:?} on {src:?}: {out:?}", field.path));
        if matches!(field.kind, Kind::Scalar { .. }) {
            assert_eq!(kept.kind, field.kind, "{:?} changed by {edit:?}: {out:?}", field.path);
        }
    }
});
