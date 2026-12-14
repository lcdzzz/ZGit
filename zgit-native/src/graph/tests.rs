use super::*;

fn commit(id: &str, parents: &[&str]) -> Commit {
    Commit {
        id: id.into(),
        parents: parents.iter().map(|id| id.to_string()).collect(),
        ..Default::default()
    }
}

fn edges(row: &Commit) -> Vec<(u16, u16, u16)> {
    row.graph.below.iter().map(|e| (e.from, e.to, e.color)).collect()
}

#[test]
fn merge_keeps_each_line_until_the_common_parent() {
    let mut rows = [
        commit("merge", &["main", "topic"]),
        commit("topic", &["base"]),
        commit("main", &["base"]),
        commit("base", &["root"]),
        commit("root", &[]),
    ];
    layout(&mut rows, true);
    assert_eq!(rows.each_ref().map(|r| r.graph.lane), [0, 1, 0, 0, 0]);
    assert_eq!(edges(&rows[0]), [(0, 0, 0), (0, 1, 1)]);
    assert_eq!(edges(&rows[1]), [(0, 0, 0), (1, 1, 1)]);
    assert_eq!(edges(&rows[2]), [(1, 0, 1), (0, 0, 0)]);
    assert_eq!(edges(&rows[3]), [(0, 0, 0)]);
    assert!(edges(&rows[4]).is_empty());
}

#[test]
fn separate_merge_tip_keeps_the_current_line_until_the_shared_parent() {
    let mut rows = [
        commit("current", &["shared"]),
        commit("stable", &["older merge", "dev"]),
        commit("dev", &["previous"]),
        commit("older merge", &["earlier stable", "previous"]),
        commit("previous", &["shared"]),
        commit("shared", &["root"]),
        commit("earlier stable", &["root"]),
        commit("root", &[]),
    ];
    layout(&mut rows, true);
    assert_eq!(rows.each_ref().map(|r| r.graph.lane), [0, 1, 0, 2, 0, 0, 1, 0]);
    assert_eq!(rows.each_ref().map(|r| r.graph.color), [0, 1, 2, 1, 2, 2, 1, 2]);
    assert_eq!(edges(&rows[1]), [(0, 1, 0), (1, 2, 1), (1, 0, 2)]);
    assert_eq!(edges(&rows[4]), [(1, 0, 0), (2, 1, 1), (0, 0, 2)]);
}

#[test]
fn octopus_merge_reuses_lanes_after_the_join() {
    let mut rows = [
        commit("merge", &["a", "b", "c"]),
        commit("c", &["base"]),
        commit("b", &["base"]),
        commit("a", &["base"]),
        commit("base", &["one", "two"]),
        commit("two", &[]),
        commit("one", &[]),
    ];
    layout(&mut rows, true);
    assert_eq!(rows.each_ref().map(|r| r.graph.lane), [0, 2, 1, 0, 0, 1, 0]);
    assert_eq!(edges(&rows[0]), [(0, 0, 0), (0, 1, 1), (0, 2, 2)]);
    assert_eq!(edges(&rows[3]), [(1, 0, 1), (2, 0, 2), (0, 0, 0)]);
    assert_eq!(rows[4].graph.last_lane(), 1);
    assert_eq!(edges(&rows[5]), [(0, 0, 0)]);
    assert!(edges(&rows[6]).is_empty());
}

#[test]
fn a_full_page_only_extends_known_lines_when_unfiltered() {
    let mut rows: Vec<_> = (0..PAGE).map(|i| commit(&i.to_string(), &[&(i + 1).to_string()])).collect();
    rows[0].parents.push("hidden".into());
    layout(&mut rows, true);
    assert_eq!(edges(rows.last().unwrap()), [(1, 1, 1), (0, 0, 0)]);
    layout(&mut rows, false);
    assert_eq!(edges(&rows[0]), [(0, 0, 0)]);
    assert!(edges(rows.last().unwrap()).is_empty());
}
