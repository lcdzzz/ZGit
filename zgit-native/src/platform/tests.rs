use super::*;
#[test]
fn windows_git_names_preserve_text_and_reject_aliases() {
    for name in ["项目 甲/src/文件 [1] & 2.rs", "a/.gitignore", "a/b.c", "auxiliary.txt", "foo/#😀"] {
        assert!(windows_relative(name), "{name}");
    }
    for name in [
        "",
        "../a",
        "/a",
        "C:/x",
        "a/more:stream",
        "a\\b",
        "a/NUL.txt",
        "x/COM1",
        "A/.GIT/config",
        "git~1/hooks",
        "b.",
        "a//b",
        "a. ",
        "con .tmp",
    ] {
        assert!(!windows_relative(name), "{name}");
    }
}
#[test]
fn native_shortcuts_match_the_platform() {
    assert_eq!(shortcut!("9"), if cfg!(windows) { "alt-9" } else { "cmd-9" });
    assert_eq!(
        shortcut!("shift-enter"),
        if cfg!(windows) { "ctrl-shift-enter" } else { "cmd-shift-enter" }
    );
}

#[test]
fn native_control_round_trips_unicode_bom_and_terminators() {
    for (src, edit, expected) in [
        ("\u{feff}中\nold", "\u{feff}中\r\nnew", "\u{feff}中\nnew"),
        ("abc\r\nx\r\n", "xyz\r\nx\r\n", "xyz\r\nx\r\n"),
        ("a\r\nb\n", "a\r\nb\r\n", "a\r\nb\n"),
    ] {
        assert_eq!(edited_text(src, edit, true).as_deref(), Some(expected));
    }
    assert!(edited_text("a\r\nb\n", "a\r\nz\r\n", true).is_none());
}

#[test]
fn private_endpoints_are_distinct_and_close_with_their_owner() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    crate::git::IO.block_on(async {
        let mut a = ipc::Listener::bind().unwrap();
        let b = ipc::Listener::bind().unwrap();
        assert_ne!(a.address(), b.address());
        let path = a.address().to_owned();
        let mut client = ipc::connect(&path).await.unwrap();
        let mut server = a.accept().await.unwrap();
        client.write_u32(42).await.unwrap();
        assert_eq!(server.read_u32().await.unwrap(), 42);
        drop((server, client, a));
        assert!(ipc::connect(&path).await.is_err());
    });
}

#[test]
fn cancellation_reaps_a_waiting_git_process() {
    use std::process::Stdio;
    crate::git::IO.block_on(async {
        let mut cmd = Command::new(process::default_git());
        cmd.args(["hash-object", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .kill_on_drop(true);
        let (mut child, tree) = process::Tree::spawn(&mut cmd).unwrap();
        let _input = child.stdin.take().unwrap();
        assert!(child.try_wait().unwrap().is_none());
        #[cfg(windows)]
        let child_memory = {
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            memory::child_footprint(child.id().unwrap()).unwrap()
        };
        tree.terminate().await;
        let exit = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(!exit.success());
        #[cfg(windows)]
        assert!(child_memory > 0);
    })
}

#[cfg(windows)]
#[test]
fn windows_path_and_executable_checks() {
    assert!(!process::valid_git(Path::new("git.exe")));
    assert!(process::valid_git(&process::default_git()));
    assert_eq!(
        filesystem::editor_path(Path::new(r"\\?\UNC\host\share\测试 Git\ZGit.exe")).unwrap(),
        "//host/share/测试 Git/ZGit.exe"
    );
    assert_eq!(
        filesystem::git_bytes(Path::new(r"目录\测试 [1]")).unwrap().as_ref(),
        "目录/测试 [1]".as_bytes()
    );
    assert!(filesystem::decode(&[0xff]).is_err());
    assert!(memory::footprint() > 0);
}

#[cfg(windows)]
#[test]
fn sharing_violation_preserves_the_original() {
    use std::{fs, io::Write, os::windows::fs::OpenOptionsExt};
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("中文 file.txt");
    fs::write(&target, b"original").unwrap();
    let mut tmp = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    tmp.write_all(b"edited").unwrap();
    let locked = fs::OpenOptions::new().read(true).share_mode(0).open(&target).unwrap();
    assert!(filesystem::replace(tmp, &target, b"original").is_err());
    drop(locked);
    assert_eq!(fs::read(target).unwrap(), b"original");
}
