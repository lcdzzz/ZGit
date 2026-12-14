use serde_json::Value;
use std::ffi::{CStr, CString, c_char};
unsafe extern "C" {
    fn zgit_panel(data: *const c_char) -> *mut c_char;
}
pub(crate) fn show(spec: Value) -> Option<String> {
    let request = CString::new(spec.to_string()).ok()?;
    // AppKit runs on the main thread. The caller owns the returned copy.
    unsafe {
        let result = zgit_panel(request.as_ptr());
        if result.is_null() {
            return None;
        }
        let text = CStr::from_ptr(result).to_str().ok().map(String::from);
        libc::free(result.cast());
        text
    }
}
use gpui::{App, NativeView, Window};
use std::{ffi::c_void, ptr::NonNull};
unsafe extern "C" {
    fn zgit_message_create() -> *mut c_void;
    fn zgit_message_release(ptr: *mut c_void);
    fn zgit_message_get(ptr: *mut c_void) -> *mut c_char;
    fn zgit_message_set(ptr: *mut c_void, value: *const c_char);
}

pub(crate) struct MessageEditor {
    ptr: NonNull<c_void>,
    pub view: NativeView,
}
impl MessageEditor {
    pub(crate) fn new(window: &mut Window, cx: &mut App) -> Self {
        // AppKit returns a retained scroll view. GPUI retains it until the native view detaches.
        unsafe {
            let ptr = NonNull::new(zgit_message_create()).unwrap();
            let view = NativeView::new(ptr, window, cx).expect("Cannot attach the macOS text view");
            view.reserve_action::<crate::ui::Submit>();
            view.reserve_action::<crate::ui::SubmitPush>();
            view.reserve_action::<crate::ui::ShowPush>();
            view.reserve_action::<crate::ui::CommitIndex>();
            view.reserve_action::<crate::ui::ShowHistory>();
            zgit_message_release(ptr.as_ptr());
            Self { ptr, view }
        }
    }
    pub(crate) fn value(&self) -> String {
        // The attached view stays alive during the call. The caller owns the returned copy.
        unsafe {
            let data = zgit_message_get(self.ptr.as_ptr());
            if data.is_null() {
                return String::new();
            }
            let value = CStr::from_ptr(data).to_string_lossy().into_owned();
            libc::free(data.cast());
            value
        }
    }
    pub(crate) fn set(&self, message: &str) {
        if let Ok(value) = CString::new(message) {
            // The view copies the string on the main thread.
            unsafe { zgit_message_set(self.ptr.as_ptr(), value.as_ptr()) }
        }
    }
}

unsafe extern "C" {
    fn zgit_search_create() -> *mut c_void;
    fn zgit_search_focus(ptr: *mut c_void);
    fn zgit_log_menu(trusted: bool, merge: bool, comparing: bool) -> isize;
}

pub(crate) fn log_menu(trusted: bool, merge: bool, comparing: bool) -> isize {
    // The menu runs synchronously on the main thread.
    unsafe { zgit_log_menu(trusted, merge, comparing) }
}

pub(crate) struct SearchField {
    ptr: NonNull<c_void>,
    pub view: NativeView,
}
impl SearchField {
    pub(crate) fn new(window: &mut Window, cx: &mut App) -> Self {
        // GPUI retains the field until it detaches the native view.
        unsafe {
            let ptr = NonNull::new(zgit_search_create()).unwrap();
            let view = NativeView::new(ptr, window, cx).expect("Cannot attach the search field");
            view.reserve_action::<crate::ui::HistoryEnter>();
            view.reserve_action::<crate::ui::Search>();
            view.reserve_action::<crate::ui::Back>();
            view.reserve_action::<crate::ui::CommitIndex>();
            zgit_message_release(ptr.as_ptr());
            Self { ptr, view }
        }
    }
    pub(crate) fn value(&self) -> String {
        // AppKit returns an owned copy of the field text.
        unsafe {
            let data = zgit_message_get(self.ptr.as_ptr());
            if data.is_null() {
                return String::new();
            }
            let value = CStr::from_ptr(data).to_string_lossy().trim().to_owned();
            libc::free(data.cast());
            value
        }
    }
    pub(crate) fn set(&self, value: &str) {
        if let Ok(v) = CString::new(value) {
            // The native field copies the string before the call returns.
            unsafe { zgit_message_set(self.ptr.as_ptr(), v.as_ptr()) }
        }
    }
    pub(crate) fn clear(&self) {
        // The field copies the empty string.
        unsafe { zgit_message_set(self.ptr.as_ptr(), c"".as_ptr()) }
    }
    pub(crate) fn focus(&self) {
        // The native view owns the field.
        unsafe { zgit_search_focus(self.ptr.as_ptr()) }
    }
}

pub(crate) fn choices(labels: &[String]) -> Option<usize> {
    unsafe extern "C" {
        fn zgit_choices(json: *const c_char) -> isize;
    }
    let data = CString::new(serde_json::to_vec(labels).ok()?).ok()?;
    // AppKit reads the labels synchronously on the main thread.
    let choice = unsafe { zgit_choices(data.as_ptr()) };
    usize::try_from(choice - 1).ok().filter(|&i| i < labels.len())
}
