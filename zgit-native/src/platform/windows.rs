mod dialog;
mod editor;
pub(crate) mod filesystem;
pub(crate) mod ipc;
pub(crate) mod memory;
pub(crate) mod panel;
pub(crate) mod process;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE},
    Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
};

pub(crate) const MONO: &str = "Consolas";
pub(crate) const HISTORY: &str = "alt-9";
pub(crate) fn primary(m: &gpui::Modifiers) -> bool {
    m.control
}

pub(crate) fn application() -> gpui::Application {
    let backend = gpui_platform_windows::WindowsPlatform::new(false).expect(msg!(windows_init));
    gpui::Application::with_platform(std::rc::Rc::new(backend))
}
fn hwnd(window: &gpui::Window) -> HWND {
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).expect(msg!(windows_init)).as_raw() else {
        unreachable!()
    };
    handle.hwnd.get() as HWND
}
fn dark(handle: HWND) {
    let enabled = 1i32;
    // The attribute reads a BOOL synchronously. Older builds can reject it.
    unsafe {
        DwmSetWindowAttribute(handle, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw const enabled).cast(), 4);
    }
}
pub(crate) fn setup_window(window: &mut gpui::Window) {
    window.set_window_title(concat!("ZGit ", env!("CARGO_PKG_VERSION")));
    dark(hwnd(window));
}
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

struct Handle(HANDLE);
impl Handle {
    fn new(value: HANDLE) -> std::io::Result<Self> {
        if value.is_null() || value == INVALID_HANDLE_VALUE {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(Self(value))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        // Only a successful kernel handle creation transfers ownership here.
        unsafe {
            CloseHandle(self.0);
        }
    }
}
fn check(ok: i32) -> std::io::Result<()> {
    if ok == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}
