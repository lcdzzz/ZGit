use super::*;

#[test]
fn a_walk_limits_growth_independently_of_the_initial_footprint() {
    for start in [1, TARGET, 220_000_000, 650_000_000] {
        let walk = WalkMemory(start);
        assert!(!walk.grew_too_much(0));
        assert!(!walk.grew_too_much(start - 1));
        assert!(!walk.grew_too_much(start + WALK_GROWTH_LIMIT - 1));
        assert!(walk.grew_too_much(start + WALK_GROWTH_LIMIT));
    }
    assert!(!WalkMemory(0).grew_too_much(650_000_000));
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "Open the packaged app on a Mac with a display."]
fn packaged_history_stays_within_target() {
    let exe = std::env::var_os("ZGIT_TEST_EXE").unwrap_or_else(|| "dist/ZGit.app/Contents/MacOS/ZGit".into());
    let root = std::env::current_dir().unwrap().parent().unwrap().to_owned();
    let mut app = std::process::Command::new(exe).arg(root).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(5));
    let measure = crate::platform::memory::usage(app.id() as i32);
    let exited = app.try_wait().unwrap();
    if exited.is_none() {
        app.kill().unwrap();
        app.wait().unwrap();
    }
    assert!(exited.is_none(), "The app exited early: {exited:?}");
    let peak = measure.unwrap().ri_lifetime_max_phys_footprint;
    eprintln!("Packaged history peak {peak} bytes. Target {TARGET} bytes.");
    assert!((1..=TARGET).contains(&peak));
}

#[cfg(target_os = "macos")]
#[test]
fn include_the_footprint_of_a_direct_child() {
    let mut process = std::process::Command::new("/bin/cat")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(40));
    let used = child_footprint(process.id()).unwrap();
    drop(process.stdin.take());
    process.wait().unwrap();
    assert!(used > 0);
}
