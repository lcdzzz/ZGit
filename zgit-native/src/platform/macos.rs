pub(crate) mod filesystem;
pub(crate) mod ipc;
pub(crate) mod memory;
pub(crate) mod panel;
pub(crate) mod process;
pub(crate) use gpui_platform::application;
pub(crate) const MONO: &str = "Menlo";
pub(crate) const HISTORY: &str = "cmd-9";
pub(crate) fn primary(modifiers: &gpui::Modifiers) -> bool {
    modifiers.platform
}
pub(crate) fn setup_window(window: &mut gpui::Window) {
    window.set_window_title(concat!("ZGit ", env!("CARGO_PKG_VERSION")));
}
