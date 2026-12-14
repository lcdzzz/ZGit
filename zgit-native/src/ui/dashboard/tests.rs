use super::Dashboard;
use std::{collections::BTreeSet, path::PathBuf};

#[test]
fn a_retry_keeps_other_results_and_counts_only_the_new_selection() {
    let mut board = Dashboard::default();
    board.checked.extend(["a", "b", "c"].map(PathBuf::from));
    board.begin();
    board.results.insert("a".into(), (false, "first".into()));
    board.results.insert("b".into(), (true, "hook".into()));
    assert_eq!(board.finish(), [1, 1, 1]);
    assert_eq!(board.checked, BTreeSet::from(["b".into(), "c".into()]));
    board.begin();
    assert_eq!(board.results.len(), 1);
    board.results.insert("b".into(), (false, "second".into()));
    board.results.insert("c".into(), (false, "third".into()));
    assert_eq!(board.finish(), [2, 0, 0]);
    assert!(board.checked.is_empty());
    assert_eq!(board.results[std::path::Path::new("a")].1, "first");
}
