use super::{Changelists, File, Path, State, valid};
use serde_json::json;

fn file(path: &str, kind: &str) -> File {
    File {
        path: path.into(),
        kind: kind.into(),
        ..Default::default()
    }
}

#[test]
fn changelist_switch_keeps_both_versions_and_sorts_new_files_last() {
    let mut lists = Changelists::load(&json!({"groups":{"p":"Docs","q":"Docs"},"active":"Docs","lists":["Empty"]})).unwrap();
    let mut state = State {
        staged: vec![file("other", "A"), file("p", "M")],
        work: vec![file("q", "?"), file("other", "M"), file("p", "M")],
        ..Default::default()
    };
    lists.sort(&mut state, true);
    assert_eq!(&state.staged[..lists.staged], &[file("p", "M")]);
    assert_eq!(&state.work[..lists.work], &[file("p", "M"), file("q", "?")]);
    lists.active = Some("Empty".into());
    lists.sort(&mut state, false);
    assert_eq!((lists.staged, lists.work), (0, 0));
    lists.active = Some(String::new());
    lists.sort(&mut state, true);
    assert_eq!(&state.staged[..lists.staged], &[file("other", "A")]);
    assert_eq!(&state.work[..lists.work], &[file("other", "M")]);
    lists.active = None;
    lists.sort(&mut state, false);
    assert_eq!((lists.staged, lists.work), (2, 3));
}

#[test]
fn changelist_loads_legacy_groups_and_removes_assignments() {
    let mut lists = Changelists::load(&json!({"groups":{"file":"One","untouched":"Two"}})).unwrap();
    assert_eq!(lists.title(), msg!(all_changes));
    assert!(lists.names.contains("One"));
    lists.replace("One", "Renamed");
    assert_eq!(lists.group(Path::new("file")), "Renamed");
    lists.replace("Renamed", "");
    assert_eq!(lists.group(Path::new("file")), "");
    assert_eq!(lists.group(Path::new("untouched")), "Two");
    assert!(Changelists::load(&json!({"active":"Missing"})).is_err());
    assert!(!valid("default") && !valid("All changes") && !valid("x\ny"));
}
