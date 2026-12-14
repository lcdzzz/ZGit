use super::Plan;

#[test]
fn plan_moves_rows_without_changing_comments_or_subjects() {
    let source = "p abc1234  # One\n# note\npick 1234abc 二\r\n\npick 1234def Three";
    let plan = Plan::parse(source).unwrap();
    assert_eq!(plan.steps[0].title, "One");
    assert_eq!(plan.render(&[(0, 0), (1, 0), (2, 0)]).unwrap(), source);
    assert_eq!(
        plan.render(&[(2, 1), (0, 4), (1, 5)]).unwrap(),
        "reword 1234def Three\n# note\nfixup abc1234  # One\r\n\ndrop 1234abc 二"
    );
}

#[test]
fn plan_rejects_duplicate_missing_and_invalid_steps() {
    let plan = Plan::parse("pick 1234 One\npick 2345 Two\n").unwrap();
    for steps in [
        &[(0, 0)][..],
        &[(0, 0), (0, 1)],
        &[(1, 5), (0, 4)],
        &[(0, 3), (1, 1)],
        &[(0, 5), (1, 5)],
        &[(0, 0), (2, 0)],
        &[(0, 0), (1, 6)],
    ] {
        assert!(plan.render(steps).is_err());
    }
}

#[test]
fn complex_plans_keep_the_git_editor() {
    for step in [
        "merge -C 1234 name",
        "reset onto",
        "exec echo ok",
        "label branch",
        "update-ref refs/heads/topic",
        "fixup -C 2345 title",
        "break",
        "unknown",
    ] {
        assert!(Plan::parse(&format!("pick 1234 One\n{step}\n")).is_none());
    }
    assert!(Plan::parse(&"pick 1234 change\n".repeat(513)).is_none());
}
