use crate::platform::process::default_git;
use crate::{
    diff::{compare, text},
    git::{Repo, display},
    graph::Query,
};
#[cfg(target_os = "macos")]
use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    process::{Command, Output},
    time::Instant,
};
use tempfile::TempDir;

struct Fixture(TempDir, Repo);
impl Fixture {
    fn run(&self, args: &[&str]) -> Output {
        Command::new(default_git())
            .current_dir(self.0.path())
            .env("GIT_EDITOR", "true")
            .env("GIT_SEQUENCE_EDITOR", "true")
            .args(args)
            .output()
            .unwrap()
    }
    fn git(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(out.status.success(), "{args:?} {}", display(&out.stderr));
        display(&out.stdout)
    }
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let repo = Repo::restricted(temp.path().into(), default_git());
        let mut s = Self(temp, repo);
        s.git(&["init", "-b", "main"]);
        s.git(&["config", "user.email", "test@example.invalid"]);
        s.git(&["config", "user.name", "Tester"]);
        s.git(&["config", "commit.gpgsign", "false"]);
        s.git(&["config", "core.hooksPath", ".git/hooks"]);
        s.git(&["config", "core.autocrlf", "false"]);
        s.1 = s.1.trust().unwrap();
        s
    }
    fn write(&self, p: &str, v: &str) {
        fs::write(self.0.path().join(p), v).unwrap()
    }
    fn base() -> Self {
        let s = Self::new();
        s.write("file", "a\nb\nc\n");
        s.git(&["add", "file"]);
        s.git(&["commit", "-m", "base"]);
        s
    }
    fn conflict() -> Self {
        let s = Self::base();
        s.git(&["switch", "-c", "topic"]);
        s.write("file", "topic\n");
        s.git(&["commit", "-am", "topic"]);
        s.git(&["switch", "main"]);
        s.write("file", "main\n");
        s.git(&["commit", "-am", "main"]);
        s
    }
}
#[test]
#[cfg(target_os = "macos")]
#[ignore = "Keep 210 MB resident while reading a repository."]
fn reads_continue_above_the_memory_target() {
    use crate::memory;
    const CHILD: &str = "ZGIT_TEST_HIGH_MEMORY_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", std::thread::current().name().unwrap(), "--nocapture"])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let s = Fixture::base();
    s.write("file", "changed\n");
    let restricted = Repo::restricted(s.0.path().into(), default_git());
    let mut resident = vec![0u8; 210_000_000];
    for byte in resident.iter_mut().step_by(4096) {
        *byte = 1;
    }
    let used = crate::platform::memory::footprint();
    eprintln!("Footprint before history, status and diff: {used} bytes");
    assert!(used > 200_000_000);
    assert!(memory::compact_history());
    let mut slow_read = tokio::process::Command::new("/bin/sleep");
    slow_read.arg("0.12");
    crate::git::execute(slow_read, &[], &s.1.cancel, false).unwrap();
    let rows = memory::read(|| restricted.history(&Query::default())).unwrap();
    assert_eq!(rows[0].title, "base");
    let details = memory::read(|| restricted.details(&rows[0], None)).unwrap();
    assert_eq!(details.files.len(), 1);
    let state = memory::read(|| s.1.status()).unwrap();
    let patch = memory::read(|| s.1.diff(&state.work[0], true)).unwrap();
    assert_eq!(patch.layout.added, 1);
    std::hint::black_box(resident);
}

#[test]
fn restricted_history_matches_git_without_invoking_helpers() {
    let s = Fixture::base();
    s.write("spy", "#!/bin/sh\ntouch invoked\nexit 1\n");
    let spy = s.0.path().join("spy");
    #[cfg(target_os = "macos")]
    fs::set_permissions(&spy, fs::Permissions::from_mode(0o755)).unwrap();
    let head = s.git(&["rev-parse", "HEAD"]);
    s.git(&["config", "core.fsmonitor", spy.to_str().unwrap()]);
    s.git(&["config", "diff.evil.textconv", spy.to_str().unwrap()]);
    s.write(".gitattributes", "* diff=evil\n");
    let r = Repo::restricted(s.0.path().into(), spy);
    let log = r.history(&Query::default()).unwrap();
    assert_eq!(log[0].id, head.trim());
    assert_eq!(log[0].title, "base");
    assert!(r.status().is_err());
    assert!(r.stage(Path::new("file"), false).is_err());
    assert!(!s.0.path().join("invoked").exists());
}
#[test]
fn compare_history_with_git_for_a_local_checkout() {
    let fixture;
    let path = if let Some(path) = std::env::var_os("ZGIT_TEST_HISTORY_ROOT") {
        path
    } else {
        fixture = Fixture::conflict();
        fixture.git(&["commit-graph", "write", "--reachable"]);
        fixture.0.path().as_os_str().to_owned()
    };
    let restricted = Repo::restricted(path.into(), default_git());
    let trusted = restricted.clone().trust().unwrap();
    let expected = display(
        &trusted
            .read(
                &["rev-list", "--date-order", "--branches", "--remotes", "--tags", "HEAD", "--"],
                &[],
            )
            .unwrap(),
    );
    let ids: Vec<_> = expected.lines().collect();
    for offset in (0..ids.len()).step_by(crate::graph::PAGE) {
        let q = Query {
            offset,
            ..Default::default()
        };
        let a = restricted.history(&q).unwrap();
        let b = trusted.history(&q).unwrap();
        assert_eq!(a.len(), b.len());
        assert_eq!(a.len(), crate::graph::PAGE.min(ids.len() - offset));
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            assert_eq!(y.id, ids[i + offset], "Git row {}", offset + i + 1);
            assert_eq!(x.id, y.id, "restricted row {}", offset + i + 1);
            assert_eq!(x.parents, y.parents);
            assert_eq!(x.graph, y.graph);
        }
    }
    eprintln!("Verified {} rows in both modes", ids.len());
}

#[test]
fn default_history_includes_other_branch_tips_and_their_labels() {
    let s = Fixture::base();
    s.git(&["switch", "-c", "dev"]);
    s.git(&["commit", "--allow-empty", "-m", "topic only"]);
    s.git(&["update-ref", "refs/remotes/old/dev", "HEAD"]);
    s.git(&["switch", "main"]);
    s.git(&["commit", "--allow-empty", "-m", "stable only"]);
    s.git(&["merge", "--no-ff", "dev", "-m", "merge dev"]);
    s.git(&["update-ref", "refs/remotes/old/stable", "HEAD"]);
    s.git(&["update-ref", "refs/remotes/origin/stable", "HEAD"]);
    s.git(&["switch", "-c", "dev2", "HEAD~2"]);
    s.git(&["commit", "--allow-empty", "-m", "current"]);
    s.git(&["update-ref", "refs/remotes/old/dev2", "HEAD"]);
    s.git(&["update-ref", "refs/heads/main", "HEAD"]);
    s.git(&["update-ref", "refs/heads/dev", "HEAD"]);
    s.git(&["tag", "-a", "v1", "-m", "Base", "HEAD~1"]);
    s.git(&["pack-refs", "--all"]);
    let restricted = Repo::restricted(s.0.path().into(), "unused".into());
    for r in [&restricted, &s.1] {
        let rows = r.history(&Query::default()).unwrap();
        assert_eq!(rows.len(), 5);
        let head = r
            .history(&Query {
                head_only: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(head.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["current", "base"]);
        let current = rows.iter().find(|c| c.title == "current").unwrap();
        assert!(current.refs.contains("HEAD") && current.refs.contains("refs/heads/dev2") && current.refs.contains("old/dev2"));
        let merge = rows.iter().find(|c| c.title == "merge dev").unwrap();
        assert!(merge.refs.contains("old/stable") && merge.refs.contains("origin/stable"));
        assert_eq!(merge.parents.len(), 2);
        assert_eq!(
            merge.graph.below.iter().filter(|e| usize::from(e.from) == merge.graph.lane).count(),
            2
        );
        assert!(rows.iter().any(|c| c.refs.contains("old/dev")));
        assert!(rows.last().unwrap().refs.contains("refs/tags/v1"));
    }
}

#[test]
fn history_draws_the_same_merge_in_both_modes_and_skips_hidden_parents() {
    let s = Fixture::base();
    s.git(&["switch", "-c", "topic"]);
    s.git(&["commit", "--allow-empty", "-m", "topic"]);
    s.git(&["switch", "main"]);
    s.git(&["commit", "--allow-empty", "-m", "main"]);
    s.git(&["merge", "--no-ff", "topic", "-m", "merge into main"]);
    let restricted = Repo::restricted(s.0.path().into(), "unused".into());
    let history = |repo: &Repo| {
        repo.history(&Query::default())
            .unwrap()
            .into_iter()
            .map(|c| (c.title, c.graph))
            .collect::<Vec<_>>()
    };
    let trusted = history(&s.1);
    assert_eq!(history(&restricted), trusted);
    assert_eq!(trusted[0].1.below.len(), 2);
    let topic = trusted.iter().position(|(title, _)| title == "topic").unwrap();
    let main = trusted.iter().position(|(title, _)| title == "main").unwrap();
    assert!(topic < 3 && main < 3);
    assert_eq!(trusted[topic].1.lane, 1);
    assert_eq!(trusted[main].1.lane, 0);
    let filtered =
        s.1.history(&Query {
            grep: "main".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(filtered.len(), 2);
    assert_eq!(filtered[0].parents.len(), 2);
    assert_eq!(filtered[0].graph.below.len(), 1);
    assert!(filtered[1].graph.below.is_empty());
}

#[test]
fn stage_first_hunk_preserves_unrelated_staged_content() {
    let s = Fixture::base();
    s.write("other", "keep");
    s.git(&["add", "other"]);
    s.write("file", "A\nb\nC\n");
    let f = s.1.status().unwrap().work.remove(0);
    let patch = s.1.diff(&f, true).unwrap();
    let selected = patch
        .rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| (r.hunk == 1).then_some(i))
        .collect();
    s.1.partial(&patch, &selected).unwrap();
    assert_eq!(s.git(&["show", ":file"]), "A\nb\nc\n");
    assert_eq!(s.git(&["show", ":other"]), "keep");
    assert_eq!(fs::read_to_string(s.0.path().join("file")).unwrap(), "A\nb\nC\n");
    s.1.stage(Path::new("file"), true).unwrap();
    assert_eq!(s.git(&["show", ":file"]), "a\nb\nc\n");
}
#[test]
fn reject_external_index_content_worktree_change_and_lock() {
    let s = Fixture::base();
    s.write("file", "changed\n");
    let patch = s.1.diff(&s.1.status().unwrap().work[0], true).unwrap();
    let sel = BTreeSet::from([0]);
    s.write(".git/index.lock", "lock");
    assert!(s.1.partial(&patch, &sel).is_err());
    fs::rename(s.0.path().join(".git/index.lock"), s.0.path().join("saved-lock")).unwrap();
    s.write("file", "external\n");
    assert!(s.1.partial(&patch, &sel).is_err());
    s.git(&["add", "file"]);
    s.write("file", "changed\n");
    assert!(s.1.partial(&patch, &sel).is_err());
    assert_eq!(s.git(&["show", ":file"]), "external\n");
}
#[test]
fn preserve_newlines_and_raw_path_bytes() {
    let patch = compare(Path::new("abc"), "aa\r\nbb", "aa\r\ncc\n").unwrap();
    assert_eq!(patch.render(&BTreeSet::new()), b"aa\r\nbb");
    assert_eq!(patch.render(&(0..patch.rows.len()).collect()), b"aa\r\ncc\n");
    let s = Fixture::base();
    #[cfg(target_os = "macos")]
    {
        let invalid = crate::git::parse(b"? :(glob)*\n\xff\0").unwrap();
        assert_eq!(invalid.work[0].path.as_os_str().as_bytes(), b":(glob)*\n\xff");
        let p = Path::new(":(glob)*\nfile");
        fs::write(s.0.path().join(p), "one").unwrap();
        assert_eq!(s.1.status().unwrap().work[0].path, p);
        s.1.stage(p, false).unwrap();
        assert_eq!(s.1.status().unwrap().staged[0].path, p);
    }
    #[cfg(target_os = "windows")]
    {
        assert!(crate::git::parse(b"? a\xff\0").is_err());
        s.write("文件 [a].txt", "new");
        s.1.stage(Path::new("文件 [a].txt"), false).unwrap();
    }
}
#[test]
fn refuse_binary_oversize_symlink_and_filters() {
    assert!(text(&[0, 3]).is_err());
    assert!(text(&[255, 254]).is_err());
    assert!(text(&vec![65; 4097]).is_err());
    let s = Fixture::base();
    s.write("file", "hello");
    s.write(".gitattributes", "file filter=other\n");
    let f = s.1.status().unwrap().work.remove(0);
    assert!(s.1.diff(&f, true).unwrap().snap.is_none());
    #[cfg(target_os = "macos")]
    std::os::unix::fs::symlink("file", s.0.path().join("link")).unwrap();
    #[cfg(target_os = "macos")]
    assert!(crate::diff::load(&s.0.path().join("link")).is_err());
}
#[test]
fn commit_hook_failure_preserves_index() {
    let s = Fixture::base();
    s.write("file", "new");
    s.git(&["add", "file"]);
    s.write(".git/hooks/pre-commit", "#!/bin/sh\nexit 1\n");
    #[cfg(target_os = "macos")]
    fs::set_permissions(s.0.path().join(".git/hooks/pre-commit"), fs::Permissions::from_mode(0o755)).unwrap();
    let tree = s.1.index_tree().unwrap();
    assert!(s.1.write(s.1.cmd(&["commit", "-m", "blocked"]).unwrap(), &[]).is_err());
    assert_eq!(s.1.index_tree().unwrap(), tree);
    assert_eq!(s.git(&["log", "-1", "--format=%s"]).trim(), "base");
}
#[test]
fn custom_markers_block_manual_and_editor_staging() {
    let s = Fixture::conflict();
    s.write(".gitattributes", "file conflict-marker-size=10\n");
    s.git(&["config", "merge.conflictstyle", "diff3"]);
    assert!(!s.run(&["merge", "topic"]).status.success());
    let path = Path::new("file");
    let c = s.1.conflict(path, String::new()).unwrap();
    let value = text(&c.original.current).unwrap();
    assert!(value.contains("<<<<<<<<<< HEAD") && value.contains("|||||||||| "));
    assert!(s.1.save(&c.original, value).is_err());
    assert!(s.1.stage_resolution(path).is_err());
    assert_eq!(s.1.status().unwrap().conflicts.len(), 1);
    s.write("file", "checked\n");
    s.1.stage_resolution(path).unwrap();
    assert_eq!(s.git(&["show", ":file"]), "checked\n");
}

#[test]
fn retry_after_save_with_locked_index() {
    let s = Fixture::conflict();
    assert!(!s.run(&["merge", "topic"]).status.success());
    let state = s.1.status().unwrap();
    assert_eq!(state.conflicts[0].kind, "UU");
    let c = s.1.conflict(Path::new("file"), state.operation).unwrap();
    assert!(c.magic.is_none());
    assert_eq!(c.sides[1].as_deref(), Some("main\n"));
    s.write(".git/index.lock", "lock");
    let result = s.1.save(&c.original, "both\n").unwrap();
    assert!(s.1.resolve(&result).is_err());
    assert_eq!(fs::read_to_string(s.0.path().join("file")).unwrap(), "both\n");
    fs::rename(s.0.path().join(".git/index.lock"), s.0.path().join("old-lock")).unwrap();
    s.1.resolve(&result).unwrap();
    assert!(s.1.status().unwrap().conflicts.is_empty());
    assert_eq!(s.git(&["show", ":file"]), "both\n");
}
#[test]
fn external_editor_keeps_file_and_proposed_result() {
    let s = Fixture::conflict();
    assert!(!s.run(&["merge", "topic"]).status.success());
    let c = s.1.conflict(Path::new("file"), "Merge".into()).unwrap();
    s.write("file", "external");
    let e = s.1.save(&c.original, "proposal").unwrap_err();
    assert_eq!(fs::read_to_string(s.0.path().join("file")).unwrap(), "external");
    let copy = e.to_string();
    assert_eq!(
        fs::read_to_string(copy.strip_prefix("Review the proposed result at ").unwrap()).unwrap(),
        "proposal"
    );
}
#[test]
fn magic_only_accepts_clean_three_way_results() {
    let s = Fixture::base();
    for (base, a, b) in [
        ("one\n", "x\none\n", "y\none\n"),
        ("base\n", "a\n", "b\n"),
        ("base\n", "", "updated\n"),
    ] {
        assert!(s.1.auto_merge(base, a, b).is_err())
    }
    assert_eq!(s.1.auto_merge("a\nb\nc\n", "A\nb\nc\n", "a\nb\nC\n").unwrap(), "A\nb\nC\n")
}
#[test]
fn rebase_state_survives_reopen_and_external_continue() {
    let s = Fixture::conflict();
    s.git(&["switch", "topic"]);
    for i in 1..10 {
        s.write("later", &i.to_string());
        s.git(&["add", "later"]);
        s.git(&["commit", "-m", "later"]);
    }
    assert!(!s.run(&["rebase", "-i", "main"]).status.success());
    let reopen = || {
        Repo::restricted(s.0.path().into(), default_git())
            .trust()
            .unwrap()
            .status()
            .unwrap()
    };
    let st = reopen();
    assert_eq!(st.operation, "Rebase");
    assert_eq!(st.progress, "1 / 10");
    let c = s.1.conflict(Path::new("file"), st.operation).unwrap();
    assert_eq!(c.sides[1].as_deref(), Some("main\n"));
    assert_eq!(c.sides[2].as_deref(), Some("topic\n"));
    s.write("file", "resolved");
    s.git(&["add", "file"]);
    s.git(&["rebase", "--continue"]);
    assert!(reopen().operation.is_empty());
    assert_eq!(s.git(&["rev-list", "--count", "main..HEAD"]).trim(), "10");
}
#[test]
fn compare_git_and_gix_index_history_and_objects() {
    let s = Fixture::base();
    s.git(&["commit-graph", "write", "--reachable", "--split"]);
    let repo = gix::open(s.0.path()).unwrap();
    assert!(repo.commit_graph_if_enabled().unwrap().is_some());
    let index = repo.index().unwrap();
    let entry = &index.entries()[0];
    let oid = entry.id.to_string();
    assert_eq!(s.git(&["rev-parse", ":file"]).trim(), oid);
    assert_eq!(repo.find_object(entry.id).unwrap().data, s.1.blob(&oid).unwrap());
    let rows = s.1.history(&Query::default()).unwrap();
    let file = s.1.files(&rows[0]).unwrap().remove(0);
    assert_eq!(file.new, oid);
    assert_eq!(s.1.diff(&file, false).unwrap().rows.len(), 3);
}
#[test]
#[ignore = "Run this benchmark in the large ZGit checkout."]
fn large_checkout() {
    let measure = |phase: &str| {
        // This call reads the VM information for this test process.
        let bytes = crate::platform::memory::footprint();
        assert!(bytes > 0);
        eprintln!("{phase} footprint in MiB {:.2}", bytes as f64 / 1048576.);
    };
    measure("Before open");
    let root = std::env::current_dir().unwrap().parent().unwrap().to_owned();
    let repo = Repo::restricted(root, default_git());
    let expected = Command::new(default_git())
        .current_dir(&repo.root)
        .args([
            "--no-optional-locks",
            "rev-list",
            "--date-order",
            "--branches",
            "--remotes",
            "--tags",
            "HEAD",
            "-1024",
            "--",
        ])
        .output()
        .unwrap();
    assert!(expected.status.success());
    let expected = display(&expected.stdout);
    let expected: Vec<_> = expected.lines().collect();
    for offset in (0..expected.len()).step_by(crate::graph::PAGE) {
        let rows = repo
            .history(&Query {
                offset,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(rows.len(), crate::graph::PAGE.min(expected.len() - offset));
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row.id, expected[i + offset], "large history row {}", i + offset + 1);
        }
    }
    eprintln!("Verified the first {} commits across pages", expected.len());
    let mut timings = vec![];
    for _ in 0..10 {
        let start = Instant::now();
        let rows = repo.history(&Query::default()).unwrap();
        assert_eq!(rows.len(), 256);
        timings.push(start.elapsed().as_millis());
    }
    eprintln!("Restricted history, 256 rows, ms {timings:?}");
    let r = repo.trust().unwrap();
    let start = Instant::now();
    let log = r.history(&Query::default()).unwrap();
    eprintln!("Trusted history ms {}", start.elapsed().as_millis());
    assert!(
        log.iter()
            .map(|c| c.id.as_str())
            .eq(expected.iter().copied().take(crate::graph::PAGE))
    );
    measure("Open");
    let mut n = 0;
    let start = Instant::now();
    'outer: for commit in log {
        let files = match r.files(&commit) {
            Ok(f) => f,
            Err(e) if e.to_string().contains("8 MiB") => {
                eprintln!("File list limit reached at {}", commit.id);
                continue;
            }
            Err(e) => panic!("{e:#}"),
        };
        for file in files {
            if r.diff(&file, false).is_ok() {
                n += 1
            }
            if n == 50 {
                break 'outer;
            }
        }
    }
    assert_eq!(n, 50);
    eprintln!("50 diffs ms {}", start.elapsed().as_millis());
    measure("50 diffs");
    drop(r);
    measure("After close");
}
#[test]
#[ignore = "Build the application before the IPC test."]
fn editor_session_replays_the_real_plan() {
    let s = Fixture::base();
    s.write("file", "update");
    s.git(&["commit", "-am", "second"]);
    let exe = packaged_editor();
    let (tx, rx) = async_channel::bounded::<crate::ipc::Prompt>(1);
    let driver = std::thread::spawn(move || {
        let plan = rx.recv_blocking().unwrap();
        assert_eq!(plan.role, 1);
        assert!(plan.contents.contains("second"));
        plan.reply.send(Some(plan.contents.replacen("pick ", "reword ", 1))).unwrap();
        let editor = rx.recv_blocking().unwrap();
        assert_eq!(editor.role, 2);
        editor.reply.send(Some("changed by editor\n".into())).unwrap();
    });
    s.1.serial(true, || s.1.interactive(s.1.cmd(&["rebase", "-i", "HEAD~1"])?, false, tx, &exe))
        .unwrap();
    driver.join().unwrap();
    assert_eq!(s.git(&["log", "-1", "--format=%s"]).trim(), "changed by editor");
}
#[test]
fn conflict_with_no_base_and_deleted_side() {
    let s = Fixture::base();
    s.git(&["switch", "-c", "topic"]);
    s.write("new", "topic");
    s.git(&["add", "new"]);
    s.git(&["rm", "file"]);
    s.git(&["commit", "-m", "topic"]);
    s.git(&["switch", "main"]);
    s.write("file", "main");
    s.write("new", "main");
    s.git(&["add", "new"]);
    s.git(&["commit", "-am", "main"]);
    assert!(!s.run(&["merge", "topic"]).status.success());
    let st = s.1.status().unwrap();
    assert_eq!(st.conflicts.len(), 2);
    let c = s.1.conflict(Path::new("new"), st.operation.clone()).unwrap();
    assert!(c.sides[0].is_none() && c.magic.is_none());
    assert!(s.1.conflict(Path::new("file"), st.operation).is_err());
}

fn local_destination(s: &Fixture) -> TempDir {
    let dest = tempfile::tempdir().unwrap();
    let path = dest.path().to_str().unwrap();
    s.git(&["init", "--bare", "-b", "main", path]);
    s.git(&["remote", "add", "origin", path]);
    assert_eq!(s.git(&["remote", "get-url", "--push", "origin"]).trim(), path);
    dest
}

#[test]
fn preview_is_local_and_commit_includes_only_reviewed_bytes() {
    let s = Fixture::base();
    let dest = local_destination(&s);
    s.write("file", "reviewed\n");
    s.git(&["add", "file"]);
    s.write("file", "not included\n");
    let review = s.1.status().unwrap();
    assert_eq!(review.staged.len(), 1);
    assert_eq!(review.work.len(), 1);
    let diff = s.1.diff(&review.staged[0], false).unwrap();
    assert!(diff.rows.iter().any(|r| r.sign == '+' && r.content == "reviewed\n"));
    let id = s.1.commit_review(&review, "reviewed", false, None).unwrap();
    assert_eq!(s.git(&["show", "HEAD:file"]), "reviewed\n");
    assert_eq!(s.1.status().unwrap().work.len(), 1);
    let plan = s.1.plan(None).unwrap();
    assert_eq!(plan.head, id);
    assert_eq!(plan.count, 2);
    assert_eq!(plan.commits[0].title, "reviewed");
    assert_eq!(s.1.files(&plan.commits[0]).unwrap()[0].modes, "100644 100644");
    assert_eq!(s.1.files(&plan.commits[1]).unwrap()[0].modes, "000000 100644");
    assert_eq!(plan.target.name(), "origin/main");
    assert!(!dest.path().join("refs/heads/main").exists());
}
#[test]
fn changed_selection_or_hook_blocks_commit() {
    let s = Fixture::base();
    s.write("file", "code");
    s.git(&["add", "file"]);
    let review = s.1.status().unwrap();
    s.write("another", "extra");
    s.git(&["add", "another"]);
    assert_eq!(
        s.1.commit_review(&review, "stale", false, None).unwrap_err().to_string(),
        msg!(commit_stale)
    );
    let fresh = s.1.status().unwrap();
    assert!(s.1.commit_review(&fresh, "  ", false, None).is_err());
    s.write(".git/hooks/pre-commit", "#!/bin/sh\nexit 1\n");
    #[cfg(target_os = "macos")]
    fs::set_permissions(s.0.path().join(".git/hooks/pre-commit"), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(s.1.commit_review(&fresh, "blocked", false, None).is_err());
    assert_eq!(s.1.status().unwrap().head, review.head);
}
#[test]
fn push_feedback_separates_a_successful_push_from_a_tracking_failure() {
    use crate::workflow::PushResult;
    let s = Fixture::base();
    let dest = local_destination(&s);
    s.git(&["config", "remote.origin.fetch", "+refs/heads/other:refs/remotes/origin/other"]);
    let plan = s.1.plan(None).unwrap();
    assert!(plan.set_upstream);
    let (tx, _) = async_channel::bounded(1);
    let result = s.1.push_review(&plan, tx).unwrap();
    assert!(matches!(result, PushResult::TrackingWarning(_)));
    assert_eq!(fs::read_to_string(dest.path().join("refs/heads/main")).unwrap().trim(), plan.head);
    assert!(result.detail(&plan).contains(msg!(push_result_tracking)));
}

#[test]
fn push_feedback_uses_the_result_from_git_when_tracking_is_stale() {
    let s = Fixture::base();
    let dest = local_destination(&s);
    let (tx, _) = async_channel::bounded(1);
    let first = s.1.plan(None).unwrap();
    assert!(first.confirmation().contains("main → origin/main"));
    assert!(first.confirmation().contains(&first.head[..8]));
    assert!(first.confirmation().contains("1 outgoing commit"));
    assert!(!first.confirmation().contains(dest.path().to_str().unwrap()));
    assert_eq!(s.1.push_review(&first, tx.clone()).unwrap().title(), "Branch created");
    s.git(&["commit", "--allow-empty", "-m", "next"]);
    let next = s.1.plan(None).unwrap();
    let updated = s.1.push_review(&next, tx.clone()).unwrap();
    assert_eq!(updated.title(), "Push successful");
    assert!(updated.detail(&next).contains("1 commit"));
    assert!(updated.detail(&next).contains("origin/main"));
    s.git(&["update-ref", "refs/remotes/origin/main", &first.head]);
    let stale = s.1.plan(None).unwrap();
    assert_eq!(stale.count, 1);
    let current = s.1.push_review(&stale, tx).unwrap();
    assert_eq!(current.title(), "Already up to date");
    assert!(!current.detail(&stale).contains("1 commit"));
}

#[test]
fn push_multiple_urls_does_not_claim_success_for_an_unreachable_url() {
    let s = Fixture::base();
    let origin = local_destination(&s);
    let missing = s.0.path().join("missing.git");
    for url in [origin.path(), missing.as_path()] {
        s.git(&["config", "--add", "remote.origin.pushurl", url.to_str().unwrap()]);
    }
    let plan = s.1.plan(None).unwrap();
    let (tx, _) = async_channel::bounded(1);
    let error = s.1.push_review(&plan, tx).unwrap_err().to_string();
    assert!(error.contains("URL 1 · Branch created"), "{error}");
    assert!(error.contains("URL 2 · No result from Git"), "{error}");
    assert!(!error.contains("missing.git"));
    assert!(!s.run(&["config", "branch.main.remote"]).status.success());
}

#[test]
fn push_multiple_urls_reviews_one_branch_and_reports_each_result() {
    let s = Fixture::base();
    let origin = local_destination(&s);
    let old = tempfile::tempdir().unwrap();
    let path = old.path().to_str().unwrap();
    s.git(&["init", "--bare", "-b", "main", path]);
    s.git(&["remote", "add", "old", path]);
    s.git(&["push", "-u", "origin", "main"]);
    for i in 0..14 {
        s.git(&["commit", "--allow-empty", "-m", &format!("next {i}")]);
    }
    s.git(&["push", "old", "main"]);
    for url in [path, origin.path().to_str().unwrap()] {
        s.git(&["config", "--add", "remote.origin.pushurl", url]);
    }
    let plan = s.1.plan(None).unwrap();
    assert_eq!(plan.count, 14);
    assert_eq!(plan.commits.len(), 14);
    assert!(plan.confirmation().contains("2 push URLs"));
    assert!(!plan.confirmation().contains(path));
    let batch = workspace_request(crate::batch::Operation::Push, "");
    assert!(batch.prepare(&s.1, None).unwrap().text.contains("2 push URLs"));
    let (tx, _) = async_channel::bounded(1);
    let result = s.1.push_review(&plan, tx).unwrap();
    let detail = result.detail(&plan);
    assert!(detail.contains("URL 1 · Already up to date"), "{detail}");
    assert!(detail.contains("URL 2 · Push successful"), "{detail}");
    assert!(!detail.contains(path));
    for repo in [&old, &origin] {
        assert_eq!(fs::read_to_string(repo.path().join("refs/heads/main")).unwrap().trim(), plan.head);
    }
}

#[test]
fn push_multiple_urls_allows_retry_after_partial_failure() {
    let s = Fixture::base();
    let origin = local_destination(&s);
    let other = tempfile::tempdir().unwrap();
    let path = other.path().to_str().unwrap();
    s.git(&["init", "--bare", "-b", "main", path]);
    s.git(&["push", "-u", "origin", "main"]);
    s.git(&["push", path, "main"]);
    s.git(&["commit", "--allow-empty", "-m", "next"]);
    for url in [origin.path().to_str().unwrap(), path] {
        s.git(&["config", "--add", "remote.origin.pushurl", url]);
    }
    s.git(&["-C", path, "config", "receive.hideRefs", "refs/heads/main"]);
    let plan = s.1.plan(None).unwrap();
    let (tx, _) = async_channel::bounded(1);
    let error = s.1.push_review(&plan, tx.clone()).unwrap_err().to_string();
    assert!(error.contains("URL 1 · Push successful"), "{error}");
    assert!(error.contains("URL 2 · Push failed"), "{error}");
    assert!(!error.contains(path));
    assert_ne!(fs::read_to_string(other.path().join("refs/heads/main")).unwrap().trim(), plan.head);
    s.git(&["-C", path, "config", "--unset", "receive.hideRefs"]);
    let retry = s.1.plan(None).unwrap();
    assert_eq!(retry.count, 0);
    assert!(retry.can_push());
    let result = s.1.push_review(&retry, tx).unwrap();
    assert!(result.detail(&retry).contains("URL 2 · Push successful"));
    assert_eq!(fs::read_to_string(other.path().join("refs/heads/main")).unwrap().trim(), plan.head);
}

#[test]
fn push_multiple_urls_rechecks_all_addresses_and_blocks_mirrors() {
    let s = Fixture::base();
    let origin = local_destination(&s);
    let url = origin.path().to_str().unwrap();
    s.git(&["config", "--add", "remote.origin.pushurl", url]);
    s.git(&["config", "--add", "remote.origin.pushurl", "unused"]);
    let plan = s.1.plan(None).unwrap();
    s.git(&["config", "remote.origin.pushurl", "changed", "unused"]);
    let (tx, _) = async_channel::bounded(1);
    assert_eq!(s.1.push_review(&plan, tx).unwrap_err().to_string(), msg!(target_changed));
    assert!(!origin.path().join("refs/heads/main").exists());
    s.git(&["config", "remote.origin.mirror", "true"]);
    assert!(s.1.plan(None).is_err());
}

#[test]
fn push_dev2_to_one_remote_at_a_time() {
    let s = Fixture::base();
    s.git(&["branch", "-m", "dev2"]);
    let origin = local_destination(&s);
    let old = tempfile::tempdir().unwrap();
    let path = old.path().to_str().unwrap();
    s.git(&["init", "--bare", "-b", "dev2", path]);
    s.git(&["remote", "add", "old", path]);
    s.git(&["push", "-u", "origin", "dev2"]);
    let base = s.1.status().unwrap().head;
    for i in 1..=3 {
        s.git(&["commit", "--allow-empty", "-m", &format!("change {i}")]);
    }
    s.git(&["push", "old", "dev2"]);
    s.write("file", "reviewed\n");
    s.git(&["add", "file"]);
    let head = s.1.commit_review(&s.1.status().unwrap(), "readme", false, None).unwrap();
    s.git(&["tag", "dev2"]);
    let targets = s.1.push_targets().unwrap();
    let options = targets.options();
    assert_eq!(options.iter().map(|t| t.name()).collect::<Vec<_>>(), ["old/dev2", "origin/dev2"]);
    let default = s.1.plan_for(&targets, None).unwrap();
    assert!(default.confirmation().contains("4 outgoing commits"));
    assert!(default.confirmation().contains("dev2 → origin/dev2"));
    assert_eq!(default.target.name(), "origin/dev2");
    assert_eq!(default.count, 4);
    let selected = s.1.plan(Some(options[0].clone())).unwrap();
    assert!(selected.confirmation().contains("dev2 → old/dev2"));
    assert!(selected.confirmation().contains("1 outgoing commit"));
    assert_eq!(selected.count, 1);
    assert_eq!(selected.commits[0].id, head);
    let tip = |repo: &TempDir| fs::read_to_string(repo.path().join("refs/heads/dev2")).unwrap().trim().to_owned();
    let (tx, _) = async_channel::bounded(1);
    s.1.push_review(&selected, tx.clone()).unwrap();
    assert_eq!(tip(&old), head);
    assert_eq!(tip(&origin), base);
    assert_eq!(s.1.status().unwrap().upstream, "origin/dev2");
    assert!(!s.1.plan(Some(selected.target)).unwrap().can_push());
    let remaining = s.1.plan(None).unwrap();
    assert_eq!(remaining.count, 4);
    s.1.push_review(&remaining, tx).unwrap();
    assert_eq!(tip(&origin), head);
    assert!(!s.1.plan(None).unwrap().can_push());
}

#[test]
fn push_targets_remain_available_when_the_upstream_is_unusable() {
    let s = Fixture::base();
    let _origin = local_destination(&s);
    s.git(&["config", "branch.main.remote", "gone"]);
    s.git(&["config", "branch.main.merge", "refs/heads/release/stable"]);
    assert!(s.1.plan(None).is_err());
    let targets = s.1.push_targets().unwrap();
    assert_eq!(targets.options().len(), 1);
    let selected = s.1.plan_for(&targets, Some(targets.options().remove(0))).unwrap();
    assert_eq!(selected.target.name(), "origin/main");
    assert!(!selected.set_upstream);
    assert!(targets.parse("gone/main").is_err());
    assert_eq!(targets.parse("origin/feature/ui").unwrap().branch, "feature/ui");
    s.git(&["config", "branch.main.remote", "origin"]);
    let targets = s.1.push_targets().unwrap();
    assert_eq!(targets.options()[1].name(), "origin/release/stable");
    assert_eq!(s.1.plan(None).unwrap().target, targets.options()[1]);
}

#[test]
fn first_push_to_local_fixture_and_followup_preview() {
    let s = Fixture::base();
    assert!(s.1.plan(None).is_err());
    let dest = local_destination(&s);
    let initial = s.1.plan(None).unwrap();
    let (tx, _) = async_channel::bounded(1);
    s.1.push_review(&initial, tx.clone()).unwrap();
    assert_eq!(
        fs::read_to_string(dest.path().join("refs/heads/main")).unwrap().trim(),
        initial.head
    );
    let empty = s.1.plan(None).unwrap();
    assert!(!empty.can_push());
    assert_eq!(empty.count, 0);
    assert_eq!(s.1.status().unwrap().upstream, "origin/main");
    s.write("file", "new");
    s.git(&["commit", "-am", "first"]);
    let first = s.1.plan(None).unwrap();
    assert_eq!(first.count, 1);
    s.write("file", "more");
    s.git(&["commit", "-am", "second"]);
    assert!(s.1.push_review(&first, tx.clone()).is_err());
    let second = s.1.plan(None).unwrap();
    assert_eq!(second.count, 2);
    let another = tempfile::tempdir().unwrap();
    s.git(&["remote", "set-url", "--push", "origin", another.path().to_str().unwrap()]);
    assert!(s.1.push_review(&second, tx).is_err());
    assert_eq!(
        fs::read_to_string(dest.path().join("refs/heads/main")).unwrap().trim(),
        initial.head
    );
}

#[test]
fn aligned_diff_keeps_both_line_numbers_and_unicode_boundaries() {
    let patch = compare(Path::new("sample.rs"), "A\n中文🍎!\nold\nB\nC\n", "A\n中文🍐!\nB\nnew\nC\n").unwrap();
    let layout = &patch.layout;
    assert_eq!((layout.removed, layout.added), (2, 2));
    assert_eq!(layout.hunks, vec![(1, 1), (5, 4)]);
    let pair = &layout.pairs[1];
    assert_eq!(&patch.rows[pair.left.unwrap()].content[pair.left_mark.clone()], "🍎");
    assert_eq!(&patch.rows[pair.right.unwrap()].content[pair.right_mark.clone()], "🍐");
    assert!(layout.pairs[2].right.is_none());
    assert!(layout.pairs[4].left.is_none());
    assert_eq!((layout.pairs[3].old_line, layout.pairs[3].new_line), (4, 3));
}

#[test]
fn review_marks_line_endings_and_measures_wide_text() {
    let p = compare(Path::new("a"), "你好\r\nline\n", "你好\nline").unwrap();
    assert!(p.layout.endings);
    assert_eq!(p.layout.columns, 4);
    assert_eq!((p.layout.removed, p.layout.added), (2, 2));
    let p = compare(Path::new("b"), "a\n", "b\n").unwrap();
    assert!(!p.layout.endings);
}

#[test]
fn include_tracked_uses_exact_paths_and_excludes_new_files() {
    let s = Fixture::base();
    let name = if cfg!(windows) { "a [b] 中" } else { "a\nb" };
    s.write(name, "first");
    s.git(&["add", name]);
    s.git(&["commit", "-m", "second"]);
    s.write(name, "updated");
    s.write("file", "edited");
    s.write("untracked", "local");
    let review = s.1.status().unwrap();
    s.1.stage_tracked(&review, None).unwrap();
    let actual = s.1.status().unwrap();
    assert_eq!(actual.staged.len(), 2);
    assert_eq!(actual.work.len(), 1);
    assert_eq!(actual.work[0].kind, "?");
    assert!(s.1.stage_tracked(&review, None).is_err());
}

#[test]
fn amend_and_preview_diverged_branch() {
    let s = Fixture::base();
    let _dest = local_destination(&s);
    let before = s.1.plan(None).unwrap();
    let (tx, _) = async_channel::bounded(1);
    s.1.push_review(&before, tx.clone()).unwrap();
    let review = s.1.status().unwrap();
    s.1.commit_review(&review, "调整说明", true, None).unwrap();
    let plan = s.1.plan(None).unwrap();
    assert!(plan.behind && !plan.can_push());
    assert!(s.1.push_review(&plan, tx).is_err());
    assert_eq!(s.git(&["log", "-1", "--format=%s"]).trim(), "调整说明");
    assert_eq!(s.git(&["rev-list", "--count", "HEAD"]).trim(), "1");
}

#[test]
fn history_filters_by_author_date_branch_path_and_hash() {
    let s = Fixture::base();
    s.git(&["switch", "-c", "topic"]);
    s.write("docs", "first\n");
    s.git(&["add", "docs"]);
    s.git(&["commit", "--author", "Other Author <other@example.invalid>", "-m", "Update [docs]"]);
    let tip = s.git(&["rev-parse", "HEAD"]).trim().to_owned();
    s.git(&["switch", "main"]);
    let mut query = Query {
        branch: "topic".into(),
        author: "other author".into(),
        since: "2000-01-01".into(),
        path: "docs".into(),
        grep: "[docs]".into(),
        ..Default::default()
    };
    let rows = s.1.history(&query).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, tip);
    assert_eq!(rows[0].date.len(), 16);
    assert!(rows[0].refs.contains("refs/heads/topic"));
    query.author = "Tester".into();
    assert!(s.1.history(&query).unwrap().is_empty());
    query.author.clear();
    query.since = "2099-01-01".into();
    assert!(s.1.history(&query).unwrap().is_empty());
    let hash = Query {
        grep: tip[..10].into(),
        ..Default::default()
    };
    assert_eq!(s.1.history(&hash).unwrap()[0].id, tip);
    let invalid = Query {
        branch: "--all".into(),
        ..Default::default()
    };
    assert!(s.1.history(&invalid).is_err());
}

#[test]
fn read_only_details_compare_arbitrary_commits_without_git() {
    let s = Fixture::base();
    s.git(&["rm", "file"]);
    s.git(&["commit", "-m", "Remove"]);
    std::fs::create_dir(s.0.path().join("folder")).unwrap();
    s.write("folder/new", "new\n");
    s.git(&["add", "folder"]);
    s.git(&["commit", "-m", "Add", "-m", "Second line"]);
    let r = Repo::restricted(s.0.path().into(), s.0.path().join("no-git"));
    let log = r.history(&Query::default()).unwrap();
    let initial = r.details(&log[2], None).unwrap();
    assert_eq!(initial.files[0].kind, "A");
    let normal = r.details(&log[0], None).unwrap();
    assert_eq!(normal.files.len(), 1);
    assert!(normal.message.contains("Second line"));
    assert_eq!(normal.files, s.1.files(&log[0]).unwrap());
    let compared = r.details(&log[0], Some(&log[2].id)).unwrap();
    assert!(!compared.truncated);
    assert_eq!(compared.files.len(), 2);
    assert_eq!(compared.files[0].kind, "D");
    assert_eq!(compared.files[1].path, Path::new("folder/new"));
    assert_eq!(r.diff(&compared.files[0], false).unwrap().layout.removed, 3);
    assert_eq!(r.diff(&compared.files[1], false).unwrap().layout.added, 1);
    assert!(r.status().is_err());
}

#[test]
fn large_history_details_have_a_visible_limit() {
    let s = Fixture::new();
    let blob = s.git(&["hash-object", "-w", "--stdin"]);
    let entries = (0..2100)
        .map(|n| format!("100644 blob {}\tf{n:04}\n", blob.trim()))
        .collect::<String>();
    let mut tree = Command::new(default_git())
        .current_dir(s.0.path())
        .arg("mktree")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut tree.stdin.take().unwrap(), entries.as_bytes()).unwrap();
    let id = tree.wait_with_output().unwrap();
    assert!(id.status.success());
    let root = s.git(&["commit-tree", display(&id.stdout).trim(), "-m", "Import"]);
    s.git(&["update-ref", "refs/heads/main", root.trim()]);
    let rows = s.1.history(&Query::default()).unwrap();
    let details = s.1.details(&rows[0], None).unwrap();
    assert!(details.truncated);
    assert_eq!(details.files.len(), 2000);
    assert!(details.more);
    let next = s.1.detail_page(&rows[0], None, None, 1).unwrap();
    assert!(!next.more && !next.truncated);
    assert_eq!(next.files.len(), 100);
    assert_eq!(next.files[0].path, Path::new("f2000"));
}

#[test]
fn history_operations_check_the_branch_and_preserve_local_work() {
    use crate::graph::LogOperation::{Branch, Pick, Revert};
    let s = Fixture::base();
    s.git(&["switch", "-c", "topic"]);
    s.write("file", "update\n");
    s.git(&["commit", "-am", "Update"]);
    let id = s.git(&["rev-parse", "HEAD"]).trim().to_owned();
    s.git(&["switch", "main"]);
    let state = s.1.status().unwrap();
    let apply = |op| s.1.apply_commit(op, &id, &state.branch, &state.head);
    assert!(apply(Branch("--force")).is_err());
    apply(Branch("review")).unwrap();
    assert_eq!(s.git(&["rev-parse", "review"]).trim(), id);
    assert_eq!(s.1.status().unwrap().branch, "main");
    assert!(s.1.apply_commit(Pick, &id, "other", &state.head).is_err());
    s.write("file", "local\n");
    assert!(apply(Pick).is_err());
    assert!(apply(Revert).is_err());
    assert_eq!(fs::read_to_string(s.0.path().join("file")).unwrap(), "local\n");
    s.write("file", "a\nb\nc\n");
    apply(Pick).unwrap();
    assert_eq!(s.git(&["show", "HEAD:file"]), "update\n");
    assert!(apply(Revert).is_err());
    let head = s.1.status().unwrap().head;
    s.1.apply_commit(Revert, &head, "main", &head).unwrap();
    assert_eq!(s.git(&["show", "HEAD:file"]), "a\nb\nc\n");
}

#[test]
fn oversized_status_fails_before_allocating_the_file_list() {
    let data = b"? file\0".repeat(32769);
    assert_eq!(crate::git::parse(&data).unwrap_err().to_string(), msg!(status_limit));
}

#[test]
fn daily_file_log_and_blame_keep_both_names() {
    let s = Fixture::base();
    s.git(&["mv", "file", "file with space"]);
    s.git(&["commit", "-m", "Rename"]);
    s.write("file with space", "a\nnew\nc\n");
    s.git(&["commit", "-am", "Edit"]);
    let q = Query {
        path: "file with space".into(),
        follow: true,
        ..Default::default()
    };
    let log = s.1.history(&q).unwrap();
    assert_eq!(log.len(), 3);
    let files: Vec<_> = log.iter().map(|c| s.1.details(c, None).unwrap().files.remove(0)).collect();
    assert_eq!(files[0].kind, "M");
    assert_eq!(files[1].kind, "R");
    let across = s.1.detail_page(&log[0], Some(&log[2].id), Some(&files[2]), 0).unwrap();
    assert_eq!(across.files.len(), 1);
    assert_eq!(across.files[0].old, files[2].new);
    assert_eq!(across.files[0].new, files[0].new);
    assert_eq!(files[2].path, Path::new("file"));
    assert_eq!(s.1.diff(&files[0], false).unwrap().layout.added, 1);
    let b = s.1.blame("HEAD", Path::new(&q.path)).unwrap();
    assert_eq!(b.lines.len(), 3);
    assert_eq!(b.commits[b.lines[0].0].id, log[2].id);
    assert_eq!(b.commits[b.lines[1].0].summary, "Edit");
    assert_eq!(b.lines[1].1, "new");
    assert_eq!(b.commits[b.lines[1].0].date.len(), 10);
    assert_eq!(s.1.blame(&log[2].id, Path::new("file")).unwrap().lines[1].1, "b");
    let restricted = Repo::restricted(s.0.path().into(), s.0.path().join("no-git"));
    assert!(restricted.blame("HEAD", Path::new("file")).is_err());
    assert!(restricted.branches().is_err());
}

#[test]
fn daily_blame_jump_loads_only_the_exact_commit() {
    let s = Fixture::base();
    let blame = s.1.blame("HEAD", Path::new("file")).unwrap();
    let query = Query {
        grep: blame.commits[blame.lines[0].0].id.clone(),
        ..Default::default()
    };
    s.write(&query.grep, "This path matches the commit ID.\n");
    s.git(&["commit", "--allow-empty", "-m", "Another commit"]);
    assert!(query.exact_commit());
    let commits = s.1.history(&query).unwrap();
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].id, query.grep);
    assert_eq!(s.1.details(&commits[0], None).unwrap().files.len(), 1);
    assert!(!Query { regex: true, ..query }.exact_commit());
}

#[test]
fn daily_branches_and_case_sensitive_log() {
    let s = Fixture::base();
    let head = s.1.status().unwrap().head;
    s.git(&["switch", "-c", "topic"]);
    s.git(&["commit", "--allow-empty", "-m", "ABC"]);
    s.git(&["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    s.git(&["switch", "main"]);
    let refs = s.1.branches().unwrap();
    assert_eq!(refs.len(), 3);
    assert!(refs.iter().any(|b| b.current && b.name == "main"));
    assert!(refs.iter().any(|b| b.remote && b.name == "origin/topic"));
    let topic = refs.iter().find(|b| b.name == "topic").unwrap();
    let mut q = Query {
        branch: "refs/heads/main".into(),
        extra_branches: vec![topic.reference.clone()],
        regex: true,
        grep: "^ab.".into(),
        ..Default::default()
    };
    assert_eq!(s.1.history(&q).unwrap().len(), 1);
    q.match_case = true;
    assert!(s.1.history(&q).unwrap().is_empty());
    assert!(s.1.switch_branch(&topic.reference, &head, &head, "main").is_err());
    s.1.switch_branch(&topic.reference, &topic.tip, &head, "main").unwrap();
    assert_eq!(s.1.status().unwrap().branch, "topic");
}

#[test]
fn daily_partial_scan_matches_the_full_status() {
    let s = Fixture::base();
    s.write("other", "untouched\n");
    let mut old = s.1.status().unwrap();
    s.write("file", "changed\n");
    let paths = BTreeSet::from([std::path::PathBuf::from("file")]);
    assert!(old.merge_paths(s.1.status_paths(&[Path::new("file")]).unwrap(), &paths));
    assert_eq!(old, s.1.status().unwrap());
    s.git(&["mv", "file", "renamed"]);
    let paths = BTreeSet::from([std::path::PathBuf::from("file"), "renamed".into()]);
    assert!(old.merge_paths(s.1.status_paths(&[Path::new("file"), Path::new("renamed")]).unwrap(), &paths));
    assert_eq!(old, s.1.status().unwrap());
    s.git(&["switch", "-c", "another"]);
    assert!(!old.merge_paths(s.1.status_paths(&[Path::new("file")]).unwrap(), &paths));
}

#[test]
fn daily_fold_maps_changes_and_preserves_staging_bytes() {
    let s = Fixture::base();
    let a = (0..80).map(|n| format!("line {n}\n")).collect::<String>();
    s.write("file", &a);
    s.git(&["commit", "-am", "Long"]);
    let b = a.replace("line 2\n", "line   2\n").replace("line 53\n", "change\n");
    s.write("file", &b);
    let f = s.1.status().unwrap().work.remove(0);
    let precise = s.1.diff(&f, true).unwrap();
    let ignored = s.1.diff_options(&f, true, true).unwrap();
    assert!(ignored.snap.is_none());
    assert_eq!(ignored.layout.added, 1);
    assert_eq!(ignored.original[&2].content, "line 2\n");
    assert_eq!(ignored.rows[2].content, "line   2\n");
    assert_eq!(precise.layout.added, 2);
    let mut p = crate::alignment::Projection::default();
    for split in [true, false] {
        p.expanded.clear();
        p.build(&precise, split, true);
        assert!(p.rows.len() < 26);
        for &(u, d) in &precise.layout.hunks {
            let target = if split { d } else { u };
            assert_eq!(p.rows[p.position(target)], (target, 0))
        }
        p.expanded.extend(p.rows.iter().filter(|(_, n)| *n > 0).map(|(i, _)| *i));
        p.build(&precise, split, true);
        assert_eq!(p.rows.len(), if split { 80 } else { 82 });
    }
    let selected = (0..precise.rows.len()).collect();
    assert_eq!(precise.render(&selected), b.as_bytes());
}

#[test]
fn daily_track_a_remote_reference_without_fetching() {
    let s = Fixture::base();
    s.git(&["config", "remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"]);
    s.git(&["update-ref", "refs/remotes/origin/feature/ui", "HEAD"]);
    let branch = s.1.branches().unwrap().into_iter().find(|b| b.remote).unwrap();
    let state = s.1.status().unwrap();
    s.1.switch_branch(&branch.reference, &branch.tip, &state.head, &state.branch)
        .unwrap();
    let current = s.1.status().unwrap();
    assert_eq!(current.branch, "feature/ui");
    assert_eq!(current.upstream, "origin/feature/ui");
    s.git(&["commit", "--allow-empty", "-m", "Local"]);
    assert!(s.1.branches().unwrap().iter().any(|b| b.current && b.tracking == "ahead 1"));
}

#[test]
fn daily_ignore_spaces_preserves_blank_line_at_eof() {
    let s = Fixture::base();
    s.write("file", "a\nb\nc\n    ");
    let f = s.1.status().unwrap().work.remove(0);
    let patch = s.1.diff_options(&f, true, true).unwrap();
    assert_eq!(patch.layout.added, 1);
    assert!(patch.snap.is_none());
}

#[test]
#[ignore = "Repeat local reads in disposable repositories."]
fn sustained_daily_reads() {
    let a = Fixture::base();
    let b = Fixture::base();
    let file = Path::new("file");
    let mut samples = vec![];
    for i in 0..120 {
        let s = if i % 2 == 0 { &a } else { &b };
        s.write("file", &format!("x\n{i}\n"));
        let status = s.1.status_paths(&[file]).unwrap();
        assert_eq!(status.work.len(), 1);
        let patch = s.1.diff_options(&status.work[0], true, true).unwrap();
        assert!(patch.layout.added > 0);
        let log =
            s.1.history(&Query {
                follow: true,
                path: "file".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(s.1.blame(&log[0].id, file).unwrap().lines.len(), 3);
        assert!(s.1.branches().unwrap()[0].current);
        if i % 20 == 19 {
            samples.push(crate::platform::memory::footprint());
        }
    }
    eprintln!("120 review cycles. Physical footprint in bytes {samples:?}");
    assert!(samples.iter().all(|&used| used > 0 && used < crate::memory::TARGET));
    assert!(samples[5] < samples[0] + 10_000_000);
}

#[test]
fn rollback_and_restore_preserve_index_and_reject_external_edits() {
    let s = Fixture::base();
    s.write("file", "staged\nb\nc\n");
    s.git(&["add", "file"]);
    s.write("file", "staged\nchanged\nnew\n");
    let state = s.1.status().unwrap();
    let patch = s.1.diff(&state.work[0], true).unwrap();
    let sel = patch
        .rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| (r.content == "new\n").then_some(i))
        .collect();
    let plan = s.1.rollback((&state).into(), &patch, &sel).unwrap();
    assert_eq!(plan.next, "staged\nchanged\n");
    assert!(plan.preview().unwrap().contains("new"));
    let undo = s.1.replace_reviewed(&plan).unwrap();
    assert_eq!(s.git(&["show", ":file"]), "staged\nb\nc\n");
    s.1.replace_reviewed(&undo).unwrap();
    assert_eq!(fs::read_to_string(s.0.path().join("file")).unwrap(), "staged\nchanged\nnew\n");
    let plan = s.1.rollback((&state).into(), &patch, &BTreeSet::new()).unwrap();
    assert_eq!(plan.next, "staged\nb\nc\n");
    s.write("file", "external\n");
    assert!(s.1.replace_reviewed(&plan).is_err());
    assert_eq!(fs::read_to_string(s.0.path().join("file")).unwrap(), "external\n");
}

#[test]
fn undo_leaves_changes_staged_and_recorded_in_reflog() {
    let s = Fixture::base();
    s.git(&["switch", "-c", "topic"]);
    s.write("file", "committed\n");
    s.git(&["commit", "-am", "second"]);
    let state = s.1.status().unwrap();
    s.git(&["update-ref", "refs/remotes/origin/topic", &state.head]);
    assert!(s.1.undo_commit(&(&state).into()).is_err());
    s.write("file", "third\n");
    s.git(&["commit", "-am", "third"]);
    let state = s.1.status().unwrap();
    s.write("file", "newer\n");
    s.1.undo_commit(&(&state).into()).unwrap();
    assert_eq!(s.git(&["show", ":file"]), "third\n");
    assert_eq!(fs::read_to_string(s.0.path().join("file")).unwrap(), "newer\n");
    assert!(s.1.records(false).unwrap().iter().any(|e| e.id == state.head));
    assert!(s.1.undo_commit(&(&state).into()).is_err());
}

#[test]
fn stash_select_apply_drop_and_guard() {
    use crate::actions::StashAction;
    let s = Fixture::base();
    let pos = (&s.1.status().unwrap()).into();
    s.write("file", "stash one\n");
    s.write("new", "untracked\n");
    s.1.stash_save(&pos, "one", false, Some(Path::new("file"))).unwrap();
    let one = s.1.records(true).unwrap().remove(0);
    assert!(one.title.contains("one"));
    assert!(s.1.stash_preview(&one).unwrap().contains("stash one"));
    assert!(s.0.path().join("new").exists());
    s.1.stash_save(&pos, "two", true, None).unwrap();
    assert!(s.1.stash_change(&pos, &one, StashAction::Drop, "").is_err());
    let entries = s.1.records(true).unwrap();
    assert_eq!(entries.len(), 2);
    assert!(s.1.stash_preview(&entries[0]).unwrap().contains("untracked"));
    s.1.stash_change(&pos, &entries[1], StashAction::Apply, "").unwrap();
    s.1.stash_change(&pos, &entries[1], StashAction::Drop, "").unwrap();
    s.1.stash_change(&pos, &entries[0], StashAction::Pop, "").unwrap();
    assert!(s.1.records(true).unwrap().is_empty());
    assert_eq!(fs::read_to_string(s.0.path().join("file")).unwrap(), "stash one\n");
    assert!(s.0.path().join("new").exists());
}

#[test]
fn branch_operations_guard_tips_and_protect_primary_branches() {
    use crate::actions::BranchAction::*;
    let s = Fixture::base();
    let state = s.1.status().unwrap();
    let pos = (&state).into();
    let run = |branch: &str, action, name: &str| s.1.change_branch(&pos, &format!("refs/heads/{branch}"), &state.head, action, name);
    run("main", New, "feature").unwrap();
    assert!(run("main", Rename, "dev").is_err());
    run("feature", Rename, "replacement").unwrap();
    run("replacement", Delete, "").unwrap();
    assert_eq!(s.1.branches().unwrap().len(), 1);
}

#[test]
fn single_file_stash_rejects_other_staged_files() {
    let s = Fixture::base();
    let pos = (&s.1.status().unwrap()).into();
    s.write("other", "keep staged\n");
    s.git(&["add", "other"]);
    s.write("file", "save this\n");
    let save = || s.1.stash_save(&pos, "single", false, Some(Path::new("file")));
    assert!(save().is_err());
    assert!(s.1.records(true).unwrap().is_empty());
    assert_eq!(s.git(&["show", ":other"]), "keep staged\n");
    assert_eq!(fs::read_to_string(s.0.path().join("file")).unwrap(), "save this\n");
    s.git(&["restore", "--staged", "other"]);
    s.git(&["add", "file"]);
    save().unwrap();
    let e = s.1.records(true).unwrap().remove(0);
    let preview = s.1.stash_preview(&e).unwrap();
    assert!(preview.contains("save this") && !preview.contains("keep staged"));
}

#[test]
fn track_remote_and_reject_stale_update() {
    use crate::actions::{BranchAction, UpdateMethod};
    let s = Fixture::base();
    s.git(&["switch", "-c", "feature"]);
    s.git(&["remote", "add", "origin", "."]);
    s.write("file", "ahead\n");
    s.git(&["commit", "-am", "ahead"]);
    let tip = s.1.status().unwrap().head;
    s.git(&["switch", "main"]);
    s.git(&["fetch", "origin"]);
    let pos = (&s.1.status().unwrap()).into();
    let remote = "refs/remotes/origin/feature";
    s.1.change_branch(&pos, remote, &tip, BranchAction::Track, "").unwrap();
    let plan = s.1.update_plan(&pos, "origin/feature").unwrap();
    assert_eq!(plan.incoming, 1);
    s.git(&["update-ref", remote, "HEAD"]);
    assert!(s.1.integrate(&plan, UpdateMethod::FastForward).is_err());
    assert!(s.1.change_branch(&pos, remote, &tip, BranchAction::Merge, "").is_err());
    s.1.change_branch(&pos, "refs/heads/feature", &tip, BranchAction::Merge, "")
        .unwrap();
    assert_eq!(s.1.status().unwrap().head, tip);
}

#[test]
fn stash_one_literal_new_file_keeps_neighbors() {
    let s = Fixture::base();
    let pos = (&s.1.status().unwrap()).into();
    s.write("[a]", "picked\n");
    s.write("a", "keep\n");
    s.1.stash_save(&pos, "one", true, Some(Path::new("[a]"))).unwrap();
    assert!(!s.0.path().join("[a]").exists());
    assert!(s.0.path().join("a").exists());
}

#[test]
fn preview_fetch_and_update_diverged_branch() {
    use crate::actions::UpdateMethod::*;
    let source = Fixture::base();
    let s = Fixture::base();
    s.git(&["remote", "add", "origin", source.0.path().to_str().unwrap()]);
    s.git(&["fetch", "origin"]);
    s.git(&["switch", "-c", "feature", "--track", "origin/main"]);
    s.write("local", "local\n");
    s.git(&["add", "local"]);
    s.git(&["commit", "-m", "work"]);
    let pos = (&s.1.status().unwrap()).into();
    source.write("file", "incoming\n");
    source.git(&["commit", "-am", "upstream"]);
    let plan = s.1.fetch_update(&pos, "origin/main", async_channel::bounded(1).0).unwrap();
    assert_eq!((plan.incoming, plan.outgoing), (1, 1));
    assert!(plan.preview.contains("upstream") && plan.preview.contains("file"));
    assert!(s.1.integrate(&plan, FastForward).is_err());
    s.write("local", "test\n");
    assert!(s.1.integrate(&plan, Rebase).is_err());
    let plan = s.1.update_plan(&pos, "origin/main").unwrap();
    s.1.integrate(&plan, Rebase).unwrap();
    assert_eq!(fs::read_to_string(s.0.path().join("local")).unwrap(), "test\n");
    assert_eq!(fs::read_to_string(s.0.path().join("file")).unwrap(), "incoming\n");
    assert!(s.1.integrate(&plan, Merge).is_err());
}

#[test]
fn input_line_endings_allow_plain_lf_only() {
    let s = Fixture::base();
    s.git(&["config", "core.autocrlf", "input"]);
    s.write("file", "a\nnew\nc\n");
    let state = s.1.status().unwrap();
    let diff = s.1.diff(&state.work[0], true).unwrap();
    let restore = s.1.rollback((&state).into(), &diff, &BTreeSet::new()).unwrap();
    assert_eq!(restore.next, "a\nb\nc\n");
    s.1.replace_reviewed(&restore).unwrap();
    s.write("file", "a\nnew\nc\n");
    let diff = s.1.diff(&state.work[0], true).unwrap();
    s.1.partial(&diff, &(0..diff.rows.len()).collect()).unwrap();
    assert_eq!(s.git(&["show", ":file"]), "a\nnew\nc\n");
    s.write("file", "a\r\nchanged\nc\n");
    let diff = s.1.diff(&s.1.status().unwrap().work[0], true).unwrap();
    assert!(diff.snap.is_none());
}

#[test]
fn soft_reset_refuses_shared_history_and_preserves_files() {
    let s = Fixture::base();
    let base = s.1.status().unwrap().head;
    s.git(&["switch", "-c", "feature"]);
    s.write("file", "one\n");
    s.git(&["commit", "-am", "first"]);
    let first = s.1.status().unwrap().head;
    s.git(&["update-ref", "refs/remotes/origin/feature", &first]);
    for i in 2..=3 {
        s.write("file", &format!("{i}\n"));
        s.git(&["commit", "-am", "work"]);
    }
    let pos = (&s.1.status().unwrap()).into();
    assert!(s.1.reset_staged(&pos, &base).is_err());
    s.1.reset_staged(&pos, &first).unwrap();
    assert_eq!(s.git(&["show", ":file"]), "3\n");
    assert!(s.1.status().unwrap().work.is_empty());
    assert_eq!(s.1.status().unwrap().head, first);
}

#[test]
fn restore_from_history_rechecks_index_and_allows_undo() {
    let s = Fixture::base();
    let id = s.git(&["rev-parse", "HEAD:file"]);
    s.write("file", "replacement\n");
    s.git(&["commit", "-am", "later"]);
    let state = s.1.status().unwrap();
    let plan = s.1.historical_file((&state).into(), Path::new("file"), id.trim()).unwrap();
    let undo = s.1.replace_reviewed(&plan).unwrap();
    assert_eq!(fs::read_to_string(s.0.path().join("file")).unwrap(), "a\nb\nc\n");
    s.git(&["add", "file"]);
    assert!(s.1.replace_reviewed(&undo).is_err());
}

#[test]
fn stash_conflict_keeps_record_and_branch_restores_from_base() {
    use crate::actions::StashAction;
    let s = Fixture::base();
    s.write("file", "stored\n");
    s.git(&["stash", "push"]);
    let record = s.1.records(true).unwrap().remove(0);
    let pos = (&s.1.status().unwrap()).into();
    s.1.stash_change(&pos, &record, StashAction::Branch, "recovered").unwrap();
    assert_eq!(s.1.status().unwrap().branch, "recovered");
    assert_eq!(s.1.records(true).unwrap().len(), 1);
    s.write("file", "conflicting\n");
    s.git(&["commit", "-am", "conflict"]);
    let pos = (&s.1.status().unwrap()).into();
    assert!(s.1.stash_change(&pos, &record, StashAction::Pop, "").is_err());
    assert_eq!(s.1.records(true).unwrap()[0].id, record.id);
    assert_eq!(s.1.status().unwrap().conflicts.len(), 1);
}

#[test]
fn changelist_commits_only_staged_bytes_and_keeps_other_lists() {
    let s = Fixture::base();
    s.write("file", "reviewed\n");
    s.write("other", "separate\n");
    s.git(&["add", "file", "other"]);
    s.write("file", "later\n");
    s.write("other", "also later\n");
    let review = s.1.status().unwrap();
    let selected = BTreeSet::from(["file".into()]);
    s.1.commit_review(&review, "one list", false, Some(&selected)).unwrap();
    assert_eq!(s.git(&["show", "HEAD:file"]), "reviewed\n");
    assert_eq!(s.git(&["ls-tree", "--name-only", "HEAD"]), "file\n");
    assert_eq!(s.git(&["show", ":other"]), "separate\n");
    let now = s.1.status().unwrap();
    assert_eq!(now.staged, vec![review.staged[1].clone()]);
    assert_eq!(now.work, review.work);
}

#[test]
fn changelist_checks_hidden_files_and_hooks_before_commit() {
    let s = Fixture::base();
    s.write("file", "one");
    s.write("other", "two");
    s.git(&["add", "file", "other"]);
    let review = s.1.status().unwrap();
    let selected = BTreeSet::from(["file".into()]);
    let commit = |r| s.1.commit_review(r, "test", false, Some(&selected));
    s.write("other", "three");
    s.git(&["add", "other"]);
    assert_eq!(commit(&review).unwrap_err().to_string(), msg!(commit_stale));
    let now = s.1.status().unwrap();
    s.write(".git/hooks/pre-commit", "#!/bin/sh\ngit diff --cached --name-only > seen\nexit 1\n");
    #[cfg(target_os = "macos")]
    fs::set_permissions(s.0.path().join(".git/hooks/pre-commit"), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(commit(&now).is_err());
    assert_eq!(fs::read_to_string(s.0.path().join("seen")).unwrap(), "file\n");
    let after = s.1.status().unwrap();
    assert_eq!(after.head, now.head);
    assert_eq!(after.staged, now.staged);
}

#[test]
fn changelist_handles_initial_commit_deletions_and_literal_paths() {
    let s = Fixture::new();
    let name = if cfg!(windows) { "特殊 [a] & name" } else { "odd\nname\t*" };
    s.write(name, "new");
    s.write("later", "later");
    s.git(&["add", "-A"]);
    let selected = BTreeSet::from([name.into()]);
    s.1.commit_review(&s.1.status().unwrap(), "first", false, Some(&selected)).unwrap();
    assert_eq!(s.git(&["show", &format!("HEAD:{name}")]), "new");
    s.git(&["update-index", "--force-remove", "--", name]);
    s.1.commit_review(&s.1.status().unwrap(), "remove", false, Some(&selected)).unwrap();
    assert_eq!(s.git(&["ls-tree", "--name-only", "HEAD"]), "");
    assert_eq!(s.git(&["show", ":later"]), "later");
}

#[test]
fn changelist_stages_only_visible_tracked_files() {
    let s = Fixture::base();
    s.write("other", "before");
    s.git(&["add", "other"]);
    s.git(&["commit", "-m", "other"]);
    s.write("other", "after");
    s.write("file", "edited");
    let selected = BTreeSet::from(["file".into()]);
    s.1.stage_tracked(&s.1.status().unwrap(), Some(&selected)).unwrap();
    assert_eq!(s.git(&["diff", "--cached", "--name-only"]), "file\n");
    assert_eq!(s.git(&["diff", "--name-only"]), "other\n");
}

#[test]
fn unstage_hunk_does_not_change_working_file_or_other_staged_edits() {
    let s = Fixture::base();
    s.write("file", "A\nb\nC\n");
    s.write("other", "keep");
    s.git(&["add", "file", "other"]);
    let f = s.1.status().unwrap().staged.remove(0);
    let patch = s.1.diff(&f, false).unwrap();
    assert!(s.1.diff_options(&f, false, true).unwrap().snap.is_none());
    s.write("file", "later edits\n");
    let selected = patch
        .rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| (r.hunk == 1).then_some(i))
        .collect();
    s.1.partial(&patch, &selected).unwrap();
    assert_eq!(s.git(&["show", ":file"]), "a\nb\nC\n");
    assert_eq!(s.git(&["show", ":other"]), "keep");
    assert_eq!(fs::read_to_string(s.0.path().join("file")).unwrap(), "later edits\n");
    assert!(s.1.partial(&patch, &selected).is_err());
}

#[test]
fn unstage_single_line_checks_head_and_preserves_missing_newline() {
    let s = Fixture::base();
    s.write("file", "a\nadd\nb\nlast");
    s.git(&["add", "file"]);
    let patch = s.1.diff(&s.1.status().unwrap().staged[0], false).unwrap();
    s.1.partial(&patch, &BTreeSet::from([1])).unwrap();
    assert_eq!(s.git(&["show", ":file"]), "a\nb\nlast");
    let patch = s.1.diff(&s.1.status().unwrap().staged[0], false).unwrap();
    s.git(&["commit", "-m", "external"]);
    assert!(s.1.partial(&patch, &BTreeSet::from([2, 3])).is_err());
    assert_eq!(s.git(&["show", ":file"]), "a\nb\nlast");
}

#[test]
fn changelist_amend_with_empty_list_keeps_staged_files() {
    let s = Fixture::base();
    s.write("file", "separate");
    s.git(&["add", "file"]);
    let review = s.1.status().unwrap();
    let empty = BTreeSet::new();
    assert!(s.1.commit_review(&review, "empty", false, Some(&empty)).is_err());
    s.1.commit_review(&review, "new message", true, Some(&empty)).unwrap();
    assert_eq!(s.git(&["show", "HEAD:file"]), "a\nb\nc\n");
    assert_eq!(s.git(&["show", ":file"]), "separate");
    assert_eq!(s.git(&["log", "-1", "--format=%s"]).trim(), "new message");
}

#[test]
fn changelist_refuses_partial_merge_and_external_index_lock() {
    let s = Fixture::conflict();
    assert!(!s.run(&["merge", "topic"]).status.success());
    s.write("file", "resolved");
    s.git(&["add", "file"]);
    let selected = BTreeSet::from(["file".into()]);
    let state = s.1.status().unwrap();
    assert_eq!(
        s.1.commit_review(&state, "merge", false, Some(&selected)).unwrap_err().to_string(),
        msg!(list_operation)
    );
    s.git(&["merge", "--quit"]);
    s.write(".git/index.lock", "external");
    let state = s.1.status().unwrap();
    assert_eq!(
        s.1.commit_review(&state, "blocked", false, Some(&selected))
            .unwrap_err()
            .to_string(),
        msg!(index_locked)
    );
    assert_eq!(fs::read_to_string(s.0.path().join(".git/index.lock")).unwrap(), "external");
}

fn packaged_editor() -> std::path::PathBuf {
    std::env::var_os("ZGIT_TEST_EXE").map(std::path::PathBuf::from).unwrap_or_else(|| {
        std::env::current_dir().unwrap().join(if cfg!(windows) {
            "dist/windows/ZGit.exe"
        } else {
            "dist/ZGit.app/Contents/MacOS/ZGit"
        })
    })
}

fn local_series() -> Fixture {
    let s = Fixture::base();
    s.git(&["switch", "-c", "feature"]);
    for name in ["one", "two", "three"] {
        s.write(name, name);
        s.git(&["add", name]);
        s.git(&["commit", "-m", name]);
    }
    s
}

#[test]
fn history_rebase_rejects_protected_dirty_published_and_stale_ranges() {
    use crate::actions::Position;
    let s = local_series();
    let pos = Position::from(&s.1.status().unwrap());
    assert!(s.1.rebase_command(&pos, "main", true).is_err());
    assert!(s.1.rebase_command(&pos, "HEAD~2", true).is_ok());
    s.write("file", "edited");
    assert_eq!(s.1.rebase_command(&pos, "HEAD", true).unwrap_err().to_string(), msg!(log_clean));
    s.git(&["commit", "-am", "later"]);
    assert!(s.1.rebase_command(&pos, "HEAD", true).is_err());
    s.git(&["update-ref", "refs/remotes/origin/feature", "HEAD~1"]);
    let updated = Position::from(&s.1.status().unwrap());
    assert_eq!(
        s.1.rebase_command(&updated, "HEAD~1", true).unwrap_err().to_string(),
        msg!(undo_published)
    );
    assert!(s.1.rebase_command(&updated, "HEAD", true).is_ok());
    s.git(&["switch", "main"]);
    let protected = Position::from(&s.1.status().unwrap());
    assert_eq!(
        s.1.rebase_command(&protected, "HEAD", false).unwrap_err().to_string(),
        msg!(branch_protected)
    );
}

fn replay(s: &Fixture, cmd: tokio::process::Command, changes: Vec<(usize, usize)>) -> anyhow::Result<()> {
    let exe = packaged_editor();
    let (tx, rx) = async_channel::bounded::<crate::ipc::Prompt>(1);
    let driver = std::thread::spawn(move || {
        let mut requested = false;
        while let Ok(prompt) = rx.recv_blocking() {
            let reply = if prompt.role == 1 {
                requested = true;
                if changes.is_empty() {
                    None
                } else {
                    Some(crate::rebase::Plan::parse(&prompt.contents).unwrap().render(&changes).unwrap())
                }
            } else {
                assert_eq!(prompt.role, 2);
                Some("Reviewed message\n".to_owned())
            };
            prompt.reply.send(reply).unwrap();
        }
        requested
    });
    let result = s.1.serial(true, || s.1.interactive(cmd, false, tx, &exe));
    let requested = driver.join().unwrap();
    if result.is_ok() {
        assert!(requested)
    }
    result
}

#[test]
#[ignore = "Use the packaged editor."]
fn history_rebase_reorders_fixes_and_rewords_real_commits() {
    let s = local_series();
    let tree = s.git(&["rev-parse", "HEAD^{tree}"]);
    s.git(&["config", "rebase.abbreviateCommands", "true"]);
    let pos = crate::actions::Position::from(&s.1.status().unwrap());
    let cmd = s.1.rebase_command(&pos, "HEAD~2", true).unwrap();
    replay(&s, cmd, vec![(2, 1), (1, 4), (0, 0)]).unwrap();
    assert_eq!(s.git(&["rev-parse", "HEAD^{tree}"]), tree);
    assert_eq!(s.git(&["log", "--reverse", "--format=%s", "main..HEAD"]), "Reviewed message\none\n");
    assert_eq!(s.git(&["ls-tree", "--name-only", "HEAD~1"]), "file\nthree\ntwo\n");
}

#[test]
#[ignore = "Use the packaged editor."]
fn history_rebase_pauses_edits_remaining_steps_and_continues() {
    let s = local_series();
    let pos = crate::actions::Position::from(&s.1.status().unwrap());
    let cmd = s.1.rebase_command(&pos, "HEAD~2", true).unwrap();
    replay(&s, cmd, vec![(0, 2), (1, 0), (2, 0)]).unwrap();
    let now = s.1.status().unwrap();
    assert_eq!(now.operation, msg!(rebase));
    assert!(now.can_edit_plan);
    assert_eq!(now.progress, "1 / 3 · edit");
    replay(&s, s.1.cmd(&["rebase", "--edit-todo"]).unwrap(), vec![(0, 0), (1, 5)]).unwrap();
    s.git(&["rebase", "--continue"]);
    assert!(s.1.status().unwrap().operation.is_empty());
    assert_eq!(s.git(&["log", "--reverse", "--format=%s", "main..HEAD"]), "one\ntwo\n");
    assert_eq!(s.git(&["ls-tree", "--name-only", "HEAD"]), "file\none\ntwo\n");
}

#[test]
#[ignore = "Use the packaged editor."]
fn history_rebase_cancellation_preserves_branch_and_working_tree() {
    let s = local_series();
    let before = s.1.status().unwrap();
    let cmd =
        s.1.rebase_command(&crate::actions::Position::from(&before), "HEAD~2", true)
            .unwrap();
    assert!(replay(&s, cmd, Vec::new()).is_err());
    assert_eq!(s.1.status().unwrap(), before);
}

#[test]
#[ignore = "Use the packaged editor."]
fn history_rebase_squashes_and_keeps_other_branch_tips() {
    let s = local_series();
    s.git(&["branch", "other", "HEAD~1"]);
    s.git(&["config", "rebase.updateRefs", "true"]);
    let original = s.git(&["rev-parse", "other"]);
    let pos = crate::actions::Position::from(&s.1.status().unwrap());
    let cmd = s.1.rebase_command(&pos, "HEAD~2", true).unwrap();
    replay(&s, cmd, vec![(0, 0), (1, 3), (2, 0)]).unwrap();
    assert_eq!(s.git(&["rev-parse", "other"]), original);
    assert_eq!(
        s.git(&["log", "--reverse", "--format=%s", "main..HEAD"]),
        "Reviewed message\nthree\n"
    );
}

#[test]
fn history_containing_branches_use_reachability_instead_of_tip_equality() {
    let s = local_series();
    s.git(&["update-ref", "refs/remotes/origin/feature", "HEAD~1"]);
    s.git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/feature"]);
    let id = s.git(&["rev-parse", "HEAD~2"]);
    let rows = s.1.branches_containing(Some(id.trim())).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].name, "feature");
    assert!(rows[0].current);
    assert_eq!(rows[1].name, "origin/feature");
    assert!(rows[1].remote);
    assert!(s.1.branches_containing(Some("--all")).is_err());
}

#[test]
#[ignore = "Use the packaged editor."]
fn history_rebase_rejects_a_branch_move_while_the_editor_is_open() {
    let s = local_series();
    let pos = crate::actions::Position::from(&s.1.status().unwrap());
    let cmd = s.1.rebase_command(&pos, "HEAD~2", true).unwrap();
    let exe = packaged_editor();
    let (tx, rx) = async_channel::bounded::<crate::ipc::Prompt>(1);
    let original = s.git(&["rev-parse", "HEAD~1"]);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let prompt = rx.recv_blocking().unwrap();
            assert_eq!(prompt.role, 1);
            s.git(&["update-ref", "refs/heads/feature", original.trim(), &pos.head]);
            prompt.reply.send(Some(prompt.contents)).unwrap();
        });
        let error = s.1.interactive(cmd, false, tx, &exe).unwrap_err();
        assert_eq!(error.to_string(), msg!(repository_state_changed_refresh_first));
    });
    assert_eq!(s.git(&["rev-parse", "HEAD"]), original);
}

#[test]
#[ignore = "Use the packaged editor."]
fn history_rebase_preserves_merges_in_the_full_git_plan() {
    let s = local_series();
    s.git(&["switch", "-c", "side", "HEAD~1"]);
    s.write("side", "change");
    s.git(&["add", "side"]);
    s.git(&["commit", "-m", "side"]);
    s.git(&["switch", "feature"]);
    s.git(&["merge", "--no-ff", "side", "-m", "combine"]);
    let tree = s.git(&["rev-parse", "HEAD^{tree}"]);
    let pos = crate::actions::Position::from(&s.1.status().unwrap());
    assert_eq!(s.1.rebase_command(&pos, "HEAD~2", true).unwrap_err().to_string(), msg!(plan_range));
    let cmd = s.1.rebase_command(&pos, "main", false).unwrap();
    let exe = packaged_editor();
    let (tx, rx) = async_channel::bounded::<crate::ipc::Prompt>(1);
    let driver = std::thread::spawn(move || {
        let p = rx.recv_blocking().unwrap();
        assert_eq!(p.role, 1);
        assert!(p.contents.lines().any(|s| s.starts_with("merge ") || s.starts_with("m ")));
        assert!(crate::rebase::Plan::parse(&p.contents).is_none());
        p.reply.send(Some(p.contents)).unwrap();
    });
    s.1.interactive(cmd, false, tx, &exe).unwrap();
    driver.join().unwrap();
    assert_eq!(s.git(&["rev-parse", "HEAD^{tree}"]), tree);
    assert_eq!(s.git(&["rev-list", "--count", "--merges", "main..HEAD"]).trim(), "1");
}

fn workspace_request(op: crate::batch::Operation, value: &str) -> crate::batch::Request {
    crate::batch::Request {
        op,
        value: value.to_owned(),
    }
}

#[test]
fn workspace_config_only_saves_paths_and_never_overwrites_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("test.zgit");
    let roots = vec![dir.path().join("first"), dir.path().join("second ω")];
    crate::batch::save(&file, &roots).unwrap();
    assert_eq!(crate::batch::load(&file).unwrap(), roots);
    assert!(crate::batch::save(&file, &roots[..1]).is_err());
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved, serde_json::json!({"version":1,"roots":roots}));
    for bad in [
        r#"{"version":2,"roots":["/a"]}"#,
        r#"{"version":1,"roots":["a"]}"#,
        r#"{"version":1,"roots":["/a","/a"]}"#,
    ] {
        fs::write(&file, bad).unwrap();
        assert!(crate::batch::load(&file).is_err());
    }
    fs::write(&file, vec![b' '; 512 * 1024 + 1]).unwrap();
    assert!(crate::batch::load(&file).is_err());
    let paths = (0..65).map(|i| dir.path().join(i.to_string())).collect::<Vec<_>>();
    assert!(crate::batch::save(&dir.path().join("too-many"), &paths).is_err());
}

#[test]
fn workspace_status_distinguishes_missing_tracking_from_zero_and_counts_both_sides() {
    let parse = |data: &[u8]| crate::batch::Summary::from(&crate::git::parse(data).unwrap());
    assert_eq!(parse(b"# branch.head main\0").tracking, None);
    assert_eq!(parse(b"# branch.ab +0 -0\0").tracking, Some((0, 0)));
    assert_eq!(parse(b"# branch.ab +2 -4\0").tracking, Some((2, 4)));
    let s = Fixture::base();
    s.write("file", "staged");
    s.git(&["add", "file"]);
    s.write("file", "unstaged");
    s.write("new", "untracked");
    let summary = crate::batch::Summary::from(&s.1.status().unwrap());
    assert_eq!(summary.counts, [1, 2, 0]);
    assert!(s.1.trusted().unwrap().objects.get().is_none());
}

#[test]
fn workspace_commit_rejects_a_changed_index_and_keeps_other_results() {
    use crate::batch::Operation;
    let a = Fixture::base();
    let b = Fixture::base();
    for s in [&a, &b] {
        s.write("file", "staged");
        s.git(&["add", "file"]);
        s.write("file", "unstaged");
    }
    let commit = workspace_request(Operation::Commit(false), "two roots");
    let (tx, _) = async_channel::bounded(1);
    let ap = commit.prepare(&a.1, None).unwrap();
    let bp = commit.prepare(&b.1, None).unwrap();
    assert!(ap.text.contains("file"));
    assert!(commit.apply(&b.1, &ap, tx.clone()).is_err());
    b.git(&["add", "file"]);
    assert!(commit.apply(&b.1, &bp, tx.clone()).is_err());
    assert_eq!(b.git(&["rev-list", "--count", "HEAD"]).trim(), "1");
    assert_eq!(b.git(&["show", ":file"]), "unstaged");
    let id = commit.apply(&a.1, &ap, tx.clone()).unwrap().commit.unwrap();
    assert_eq!(a.git(&["rev-parse", "HEAD"]).trim(), id);
    assert_eq!(a.git(&["show", "HEAD:file"]), "staged");
    assert_eq!(fs::read_to_string(a.0.path().join("file")).unwrap(), "unstaged");
    assert!(commit.apply(&a.1, &ap, tx).is_err());
}

#[test]
fn workspace_branch_checks_dirty_files_and_target_tip() {
    use crate::batch::Operation;
    let s = Fixture::base();
    let create = workspace_request(Operation::Create, "dev/test");
    let switch = workspace_request(Operation::Switch, "main");
    let (tx, _) = async_channel::bounded(1);
    let plan = create.prepare(&s.1, None).unwrap();
    s.write("file", "dirty");
    assert!(create.apply(&s.1, &plan, tx.clone()).is_err());
    s.write("file", "a\nb\nc\n");
    create.apply(&s.1, &plan, tx.clone()).unwrap();
    assert_eq!(s.1.status().unwrap().branch, "dev/test");
    assert!(create.prepare(&s.1, None).is_err());
    let plan = switch.prepare(&s.1, None).unwrap();
    switch.apply(&s.1, &plan, tx.clone()).unwrap();
    s.git(&["commit", "--allow-empty", "-m", "next"]);
    s.git(&["switch", "dev/test"]);
    assert!(switch.apply(&s.1, &plan, tx).is_err());
    assert_eq!(s.1.status().unwrap().branch, "dev/test");
    for name in ["--force", "@{-1}", "bad..name", "HEAD", ""] {
        assert!(workspace_request(Operation::Create, name).prepare(&s.1, None).is_err());
    }
}

#[test]
fn workspace_ignores_untrusted_repositories_and_blocks_conflicts() {
    use crate::batch::Operation;
    let s = Fixture::conflict();
    assert!(!s.run(&["merge", "topic"]).status.success());
    assert_eq!(s.1.status().unwrap().conflicts.len(), 1);
    let restricted = Repo::restricted(s.0.path().into(), default_git());
    for op in [Operation::Switch, Operation::Create, Operation::Commit(true), Operation::Push] {
        let action = workspace_request(op, "topic");
        assert!(action.prepare(&restricted, None).is_err());
        assert!(action.prepare(&s.1, None).is_err());
    }
    assert!(workspace_request(Operation::Fetch, "").prepare(&restricted, None).is_err());
}

#[test]
fn workspace_push_requires_the_reviewed_commit_and_remote() {
    use crate::batch::Operation;
    let s = Fixture::base();
    let dest = local_destination(&s);
    let push = workspace_request(Operation::Push, "");
    let fetch = workspace_request(Operation::Fetch, "");
    let (tx, _) = async_channel::bounded(1);
    assert!(push.prepare(&s.1, None).is_err());
    s.1.push_review(&s.1.plan(None).unwrap(), tx.clone()).unwrap();
    fetch.apply(&s.1, &fetch.prepare(&s.1, None).unwrap(), tx.clone()).unwrap();
    let old = s.1.status().unwrap().head;
    s.write("file", "local");
    s.git(&["add", "file"]);
    let commit = workspace_request(Operation::Commit(true), "local commit");
    let id = commit
        .apply(&s.1, &commit.prepare(&s.1, None).unwrap(), tx.clone())
        .unwrap()
        .commit
        .unwrap();
    assert!(push.prepare(&s.1, Some(&old)).is_err());
    let preview = push.prepare(&s.1, Some(&id)).unwrap();
    assert!(preview.text.contains("origin/main") && preview.text.contains("local commit"));
    let other = tempfile::tempdir().unwrap();
    s.git(&["remote", "set-url", "--push", "origin", other.path().to_str().unwrap()]);
    assert!(push.apply(&s.1, &preview, tx.clone()).is_err());
    let remote_head = || fs::read_to_string(dest.path().join("refs/heads/main")).unwrap().trim().to_owned();
    assert_eq!(remote_head(), old);
    s.git(&["remote", "set-url", "--push", "origin", dest.path().to_str().unwrap()]);
    let outcome = push.apply(&s.1, &preview, tx).unwrap();
    assert!(outcome.message.contains("origin/main") && outcome.message.contains("1 commit"));
    assert_eq!(remote_head(), id);
    assert_eq!(s.1.status().unwrap().tracking, Some((0, 0)));
}

#[test]
fn workspace_retry_commits_only_the_root_that_failed_its_hook() {
    let a = Fixture::base();
    let b = Fixture::base();
    for repo in [&a, &b] {
        repo.write("file", "change");
        repo.git(&["add", "file"]);
    }
    b.write(".git/hooks/pre-commit", "#!/bin/sh\nexit 1\n");
    #[cfg(target_os = "macos")]
    fs::set_permissions(b.0.path().join(".git/hooks/pre-commit"), fs::Permissions::from_mode(0o755)).unwrap();
    let req = workspace_request(crate::batch::Operation::Commit(false), "batch");
    let (tx, _) = async_channel::bounded(1);
    let a_id = req
        .apply(&a.1, &req.prepare(&a.1, None).unwrap(), tx.clone())
        .unwrap()
        .commit
        .unwrap();
    let b_tree = b.1.index_tree().unwrap();
    assert!(req.apply(&b.1, &req.prepare(&b.1, None).unwrap(), tx.clone()).is_err());
    assert_eq!(b.1.index_tree().unwrap(), b_tree);
    assert_eq!(b.1.status().unwrap().staged.len(), 1);
    b.write(".git/hooks/pre-commit", "#!/bin/sh\nexit 0\n");
    req.apply(&b.1, &req.prepare(&b.1, None).unwrap(), tx).unwrap();
    assert_eq!(a.1.status().unwrap().head, a_id);
    for repo in [&a, &b] {
        assert_eq!(repo.git(&["rev-list", "--count", "HEAD"]).trim(), "2");
        assert!(repo.1.status().unwrap().staged.is_empty());
    }
}

#[test]
fn crlf_partial_stage_unstage_rollback_and_restore_round_trip() {
    let s = Fixture::new();
    let file = "含 空格 [1].txt";
    let before = "\u{feff}头\nold\nmiddle\nlast";
    let work = "\u{feff}头\r\nnew\r\nmiddle\r\ntail";
    s.write(file, before);
    s.git(&["add", "--", file]);
    s.git(&["commit", "-m", "base"]);
    s.git(&["config", "core.autocrlf", "true"]);
    s.write(file, work);
    let now = s.1.status().unwrap();
    let patch = s.1.diff(&now.work[0], true).unwrap();
    assert_eq!(patch.layout.added, 2);
    let select = patch
        .rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| matches!(r.content.as_str(), "old\n" | "new\n").then_some(i))
        .collect();
    s.1.partial(&patch, &select).unwrap();
    assert_eq!(s.git(&["show", &format!(":{file}")]), "\u{feff}头\nnew\nmiddle\nlast");
    assert_eq!(fs::read(s.0.path().join(file)).unwrap(), work.as_bytes());
    let state = s.1.status().unwrap();
    let staged = s.1.diff(&state.staged[0], false).unwrap();
    s.1.partial(&staged, &(0..staged.rows.len()).collect()).unwrap();
    assert_eq!(s.git(&["show", &format!(":{file}")]), before);
    let restore = s.1.historical_file((&now).into(), Path::new(file), &now.work[0].old).unwrap();
    assert_eq!(restore.next, before.replace('\n', "\r\n"));
    let plan = s.1.rollback((&now).into(), &patch, &select).unwrap();
    assert_eq!(plan.next, "\u{feff}头\r\nold\r\nmiddle\r\ntail");
    let undo = s.1.replace_reviewed(&plan).unwrap();
    s.1.replace_reviewed(&undo).unwrap();
    assert_eq!(fs::read(s.0.path().join(file)).unwrap(), work.as_bytes());
}

#[test]
fn attributes_eol_and_filters_are_checked_again_before_partial_writes() {
    let s = Fixture::base();
    s.write(".gitattributes", "file text eol=crlf\n");
    s.write("file", "a\r\nchanged\r\nc\r\n");
    let patch = s.1.diff(&s.1.status_paths(&[Path::new("file")]).unwrap().work[0], true).unwrap();
    assert!(patch.snap.is_some());
    assert_eq!(patch.layout.added, 1);
    s.write(".gitattributes", "file text eol=lf filter=other\n");
    assert!(s.1.partial(&patch, &(0..patch.rows.len()).collect()).is_err());
    assert_eq!(s.git(&["show", ":file"]), "a\nb\nc\n");
    s.write(".gitattributes", "file text\n");
    s.git(&["config", "core.eol", "crlf"]);
    s.write("file", "a\r\nmixed\nc\r\n");
    let f = s.1.status_paths(&[Path::new("file")]).unwrap().work.remove(0);
    assert!(s.1.diff(&f, true).unwrap().snap.is_none());
}

#[test]
fn worktree_uses_its_own_index_and_shared_reference_queue() {
    let s = Fixture::base();
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("work tree 中文");
    s.git(&["worktree", "add", "-b", "second", other.to_str().unwrap()]);
    let r = Repo::restricted(other.clone(), default_git()).trust().unwrap();
    let (a, b) = (s.1.trusted().unwrap(), r.trusted().unwrap());
    assert_ne!(a.index, b.index);
    assert!(std::sync::Arc::ptr_eq(&a.refs, &b.refs));
    fs::write(other.join("file"), "linked\n").unwrap();
    r.stage(Path::new("file"), false).unwrap();
    assert_eq!(r.status().unwrap().staged.len(), 1);
    assert!(s.1.status().unwrap().staged.is_empty());
}

#[test]
fn same_content_replacement_after_preview_invalidates_file_identity() {
    let s = Fixture::base();
    s.write("file", "edited");
    let state = s.1.status().unwrap();
    let patch = s.1.diff(&state.work[0], true).unwrap();
    let plan = s.1.rollback((&state).into(), &patch, &BTreeSet::new()).unwrap();
    fs::rename(s.0.path().join("file"), s.0.path().join("before")).unwrap();
    s.write("file", "edited");
    assert!(s.1.replace_reviewed(&plan).is_err());
    assert_eq!(fs::read(s.0.path().join("file")).unwrap(), b"edited");
}

#[test]
#[ignore = "Use the packaged helper with a synthetic prompt."]
fn askpass_helper_returns_the_reply_only_on_stdout() {
    use crate::platform::{Endpoint, ipc};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    crate::git::IO.block_on(async {
        let mut server = ipc::Listener::bind().unwrap();
        let token = crate::ipc::nonce().unwrap();
        let child = tokio::process::Command::new(packaged_editor())
            .arg("Test prompt")
            .env("ZGIT_SESSION", &token)
            .env("ZGIT_SOCKET", server.address())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(15), async {
            let mut stream = server.accept().await.unwrap();
            let mut hello = [0; 65];
            stream.read_exact(&mut hello).await.unwrap();
            assert!(hello[..64] == *token.as_bytes());
            assert_eq!(hello[64], 3);
            let tag = [3, 0, 0, 0, 0, 0, 0, 0, 1];
            stream.write_all(&tag).await.unwrap();
            let mut id = [0; 9];
            stream.read_exact(&mut id).await.unwrap();
            assert_eq!(tag, id);
            let mut prompt = [0; 11];
            assert_eq!(stream.read_u32().await.unwrap(), 11);
            stream.read_exact(&mut prompt).await.unwrap();
            assert_eq!(&prompt, b"Test prompt");
            stream.write_all(&id).await.unwrap();
            stream.write_u32(7).await.unwrap();
            stream.write_all(b"fixture").await.unwrap();
            stream.read_exact(&mut id).await.unwrap();
            let result = child.wait_with_output().await.unwrap();
            assert!(result.status.success() && result.stderr.is_empty());
            assert_eq!(result.stdout, b"fixture\n");
        })
        .await
        .unwrap();
    })
}

#[test]
fn git_version_check_accepts_windows_and_apple_builds() {
    for version in [
        "git version 2.38.0.windows.1",
        "git version 2.39.5 (Apple Git-154)",
        "git version 3.0.0",
    ] {
        assert!(crate::git::supported_git(version));
    }
    for version in [
        "git version 2.37.9.windows.1",
        "git version 3",
        "unknown version 9.2",
        "git version 2.x",
    ] {
        assert!(!crate::git::supported_git(version));
    }
}

#[test]
fn git_diagnostics_hide_remote_credentials() {
    for data in [
        "fatal: https://user:sample@invalid",
        "Authorization: Basic sample",
        "access_token=sample",
        "PASSWORD=sample",
    ] {
        assert_eq!(crate::git::diagnostic(data.as_bytes()), msg!(operation_failed));
    }
    assert_eq!(crate::git::diagnostic(b"index.lock exists\n"), "index.lock exists");
}
