use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn main() {
    println!("cargo:rerun-if-changed=ZGit.properties");
    let target = env::var("CARGO_CFG_TARGET_OS").unwrap();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut rust = String::from("macro_rules! msg {\n");
    let mut objc = String::new();
    for line in fs::read_to_string("ZGit.properties")
        .unwrap()
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let (key, raw) = line.split_once('=').unwrap();
        let mut value = raw.replace("\\n", "\n");
        if target == "windows" {
            value = value
                .replace("⌘9", "Alt+9")
                .replace("⌘↩", "Ctrl+Enter")
                .replace("⌘-click", "Ctrl-click")
                .replace("⌘", "Ctrl+")
                .replace("Command-O", "Ctrl+O");
        }
        rust.push_str(&format!("({key})=>{{{value:?}}};\n"));
        objc.push_str(&format!("#define ZG_{key} @{value:?}\n"));
    }
    rust.push_str("}\n");
    fs::write(out.join("messages.rs"), rust).unwrap();
    println!("cargo:rerun-if-changed=native/{target}");
    match target.as_str() {
        "macos" => {
            println!("cargo:rustc-link-lib=framework=AppKit");
            fs::write(out.join("messages.h"), objc).unwrap();
            cc::Build::new()
                .file("native/macos/panel.m")
                .file("native/macos/plan.m")
                .include(out)
                .flag("-fobjc-arc")
                .compile("panel");
        }
        "windows" => windows_resources(&out),
        _ => panic!("Unsupported target {target}"),
    }
}

fn windows_resources(out: &Path) {
    let target = env::var("TARGET").unwrap();
    let mut rc = cc::windows_registry::find(&target, "rc.exe").unwrap_or_else(|| std::process::Command::new("rc.exe"));
    let resource = out.join("zgit.res");
    let version = env!("CARGO_PKG_VERSION");
    let script = fs::read_to_string("native/windows/ZGit.rc")
        .unwrap()
        .replace("@VERSION@", version)
        .replace("@NUMBERS@", &version.replace('.', ","));
    let input = out.join("ZGit.rc");
    fs::write(&input, script).unwrap();
    let status = rc
        .args(["/nologo", "/I", "native/windows", "/fo"])
        .arg(&resource)
        .arg(input)
        .status()
        .expect("Run rc.exe from the Windows SDK");
    assert!(status.success(), "Cannot compile the Windows resources");
    println!("cargo:rustc-link-arg=/MANIFEST:NO");
    println!("cargo:rustc-link-arg={}", resource.display());
}
