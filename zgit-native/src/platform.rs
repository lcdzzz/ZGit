use anyhow::Result;
use std::path::{Path, PathBuf};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    process::{Child, Command},
};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as native;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as native;

pub(crate) mod panel;
pub(crate) const RECONCILE: Option<std::time::Duration> = if cfg!(windows) {
    Some(std::time::Duration::from_secs(60))
} else {
    None
};
pub(crate) const NATIVE_CRLF: bool = cfg!(windows);
pub(crate) use native::{MONO, application, filesystem, ipc, memory, primary, process, setup_window};
pub(crate) trait ProcessTree: Sized {
    fn spawn(cmd: &mut Command) -> Result<(Child, Self)>;
    async fn terminate(&self);
}

pub(crate) trait Endpoint: Sized + Send {
    type Connection: AsyncRead + AsyncWrite + Unpin + Send;
    fn bind() -> Result<Self>;
    fn address(&self) -> &Path;
    async fn accept(&mut self) -> Result<Self::Connection>;
}

pub(crate) enum Picker {
    Folder,
    Workspace,
    Save,
}
pub(crate) fn pick(cx: &gpui::App, kind: Picker) -> impl Future<Output = Result<Option<PathBuf>>> + use<> {
    let folder = matches!(kind, Picker::Folder);
    let save = matches!(kind, Picker::Save);
    let open = (!save).then(|| {
        cx.prompt_for_paths(gpui::PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: false,
            prompt: None,
        })
    });
    let create = save.then(|| cx.prompt_for_new_path(&std::env::home_dir().unwrap_or_default(), Some("Workspace.zgit")));
    async move {
        if let Some(rx) = open {
            return Ok(rx.await??.and_then(|mut paths| paths.pop()));
        }
        create.unwrap().await?
    }
}

macro_rules! shortcut {
    ("9") => {
        $crate::platform::HISTORY
    };
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}
pub(crate) use native::HISTORY;
pub(crate) use shortcut;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    pub volume: u64,
    pub id: u64,
    pub mode: u32,
}

#[cfg(any(test, target_os = "windows"))]
fn windows_relative(name: &str) -> bool {
    name.split('/').all(|part| {
        let stem = part.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
        let device = matches!(stem.as_str(), "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$")
            || stem
                .strip_prefix("COM")
                .or_else(|| stem.strip_prefix("LPT"))
                .is_some_and(|s| matches!(s, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
        !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !device
            && !part.eq_ignore_ascii_case(".git")
            && !part.eq_ignore_ascii_case("git~1")
            && !part.chars().any(|c| c < ' ' || r#"<>:"\|?*"#.contains(c))
    })
}

#[cfg(test)]
mod tests;

#[cfg(any(test, target_os = "windows"))]
fn mixed_endings(source: &str) -> bool {
    let rest = source.replace("\r\n", "");
    rest.contains('\r') || (source.contains("\r\n") && rest.contains('\n'))
}
#[cfg(any(test, target_os = "windows"))]
fn edited_text(source: &str, control: &str, merge: bool) -> Option<String> {
    let lf = source.replace("\r\n", "\n");
    let value = control.replace("\r\n", "\n");
    if value == lf {
        return Some(source.into());
    }
    if merge && mixed_endings(source) {
        return None;
    }
    if source.contains("\r\n") && !source.replace("\r\n", "").contains('\n') {
        Some(value.replace('\n', "\r\n"))
    } else {
        Some(value)
    }
}
