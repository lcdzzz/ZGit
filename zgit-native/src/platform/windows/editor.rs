use super::{hwnd, wide};
use crate::ui;
use gpui::{App, Div, FocusHandle, Focusable, IntoElement, Window, canvas, div, prelude::*};
use std::{
    cell::Cell,
    ptr::{null, null_mut},
    rc::Rc,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        Controls::*,
        Input::KeyboardAndMouse::*,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

pub(super) struct Font(pub HFONT);
impl Font {
    pub(super) fn new(dpi: u32, mono: bool) -> Self {
        let face = wide(if mono { super::MONO } else { "Segoe UI" });
        // CreateFont copies the family name. The owner outlives all uses in the controls.
        Self(unsafe {
            CreateFontW(
                -((14 * dpi / 96) as i32),
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.into(),
                0,
                0,
                CLEARTYPE_QUALITY.into(),
                0,
                face.as_ptr(),
            )
        })
    }
}
impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.0);
        }
    }
}

pub(super) fn text(control: HWND) -> Option<String> {
    // These controls belong to this UI thread. The capacity includes the terminator.
    unsafe {
        let len = GetWindowTextLengthW(control);
        if !(0..=2 << 20).contains(&len) {
            return None;
        }
        let mut data = vec![0; len as usize + 1];
        let n = GetWindowTextW(control, data.as_mut_ptr(), len + 1);
        if n != len {
            return None;
        }
        String::from_utf16(&data[..n as usize]).ok()
    }
}
pub(super) fn set(control: HWND, value: &str) -> bool {
    let value = wide(&value.replace("\r\n", "\n").replace('\n', "\r\n"));
    // The control copies the text during the call.
    unsafe { SetWindowTextW(control, value.as_ptr()) != 0 }
}
pub(super) fn colors(dc: usize) -> isize {
    // The caller passes the DC from WM_CTLCOLOR. Windows owns the stock brush.
    unsafe {
        SetTextColor(dc as HDC, 0xe5e1df);
        SetBkColor(dc as HDC, 0x221f1e);
        SetDCBrushColor(dc as HDC, 0x221f1e);
        GetStockObject(DC_BRUSH) as isize
    }
}
unsafe extern "system" fn parent_proc(h: HWND, msg: u32, w: usize, l: isize, _id: usize, _data: usize) -> isize {
    if msg == WM_CTLCOLOREDIT {
        return colors(w);
    }
    // Let a click outside the edit control return the keyboard to GPUI.
    unsafe {
        if msg == WM_LBUTTONDOWN && GetFocus() != h {
            SetFocus(h);
        }
        DefSubclassProc(h, msg, w, l)
    }
}

struct Events {
    alive: Rc<Cell<bool>>,
    keys: async_channel::Sender<Key>,
    search: bool,
    ime: Cell<bool>,
}
#[derive(Clone, Copy)]
enum Key {
    Focus,
    Action(u16, bool),
}
unsafe extern "system" fn edit_proc(h: HWND, msg: u32, w: usize, l: isize, id: usize, data: usize) -> isize {
    // This subclass owns one Box until WM_NCDESTROY. It never borrows GPUI in a window callback.
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(h, Some(edit_proc), id);
            let events = Box::from_raw(data as *mut Events);
            events.alive.set(false);
            return DefSubclassProc(h, msg, w, l);
        }
        let e = &*(data as *const Events);
        match msg {
            WM_IME_STARTCOMPOSITION => e.ime.set(true),
            WM_IME_ENDCOMPOSITION => e.ime.set(false),
            WM_SETFOCUS => {
                let _ = e.keys.try_send(Key::Focus);
            }
            WM_KEYDOWN | WM_SYSKEYDOWN if !e.ime.get() => {
                let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
                let alt = GetKeyState(VK_MENU as i32) < 0;
                let key = w as u16;
                if ctrl && !alt && key == VK_A {
                    SendMessageW(h, EM_SETSEL, 0, -1);
                    return 0;
                }
                if (ctrl && !alt && matches!(key, VK_O | VK_R | VK_K | VK_F | VK_D | VK_W | VK_N | VK_0 | VK_RETURN))
                    || (key == VK_RETURN && e.search)
                    || matches!(key, VK_ESCAPE | VK_F7)
                    || (alt && key == VK_9)
                {
                    let _ = e.keys.try_send(Key::Action(key, GetKeyState(VK_SHIFT as i32) < 0));
                    return 0;
                }
            }
            WM_CHAR
                if !e.ime.get()
                    && (w == 27
                        || (w == 13 && e.search)
                        || w == 1
                        || (w < 32 && GetKeyState(VK_CONTROL as i32) < 0 && !matches!(w, 3 | 22 | 24 | 26))) =>
            {
                return 0;
            }
            _ => {}
        }
        DefSubclassProc(h, msg, w, l)
    }
}
struct Control {
    alive: Rc<Cell<bool>>,
    handle: HWND,
    focus: FocusHandle,
    font: Cell<Option<Font>>,
    dpi: Cell<u32>,
}
impl Drop for Control {
    fn drop(&mut self) {
        // The parent can destroy all its children before GPUI releases this element.
        unsafe {
            if self.alive.get() {
                DestroyWindow(self.handle);
            }
        }
    }
}
#[derive(Clone)]
pub(crate) struct EditView(Rc<Control>);
impl Focusable for EditView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.0.focus.clone()
    }
}
impl EditView {
    fn new(window: &mut Window, cx: &mut App, search: bool) -> Self {
        let owner = hwnd(window);
        let alive = Rc::new(Cell::new(true));
        let focus = cx.focus_handle();
        let (tx, rx) = async_channel::bounded(16);
        let style = if search {
            ES_AUTOHSCROLL as u32
        } else {
            (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32 | WS_VSCROLL
        };
        // Only this UI thread creates, positions and destroys the child window.
        let handle = unsafe {
            let h = CreateWindowExW(
                0,
                wide("EDIT").as_ptr(),
                null(),
                style | WS_CHILD | WS_TABSTOP,
                0,
                0,
                1,
                1,
                owner,
                null_mut(),
                null_mut(),
                null(),
            );
            assert!(!h.is_null(), "{}", msg!(windows_init));
            SendMessageW(h, EM_SETLIMITTEXT, 1 << 20, 0);
            if search {
                SendMessageW(h, EM_SETCUEBANNER, 1, wide(msg!(log_search)).as_ptr() as isize);
            }
            SetWindowTheme(h, wide("DarkMode_Explorer").as_ptr(), null());
            let events = Box::new(Events {
                alive: alive.clone(),
                keys: tx,
                search,
                ime: Cell::new(false),
            });
            let data = Box::into_raw(events);
            if SetWindowSubclass(h, Some(edit_proc), 1, data as usize) == 0 {
                drop(Box::from_raw(data));
                DestroyWindow(h);
                panic!("{}", msg!(windows_init));
            }
            SetWindowSubclass(owner, Some(parent_proc), 1, 0);
            h
        };
        let control = Rc::new(Control {
            alive,
            handle,
            focus,
            font: Cell::new(None),
            dpi: Cell::new(0),
        });
        let weak = Rc::downgrade(&control);
        window
            .spawn(cx, async move |cx| {
                while let Ok(event) = rx.recv().await {
                    let Some(control) = weak.upgrade().filter(|c| c.alive.get()) else {
                        break;
                    };
                    if cx
                        .update(|w, cx| match event {
                            Key::Focus => w.focus(&control.focus, cx),
                            Key::Action(key, shift) => {
                                let action: Box<dyn gpui::Action> = match key {
                                    VK_RETURN if search => Box::new(ui::HistoryEnter),
                                    VK_RETURN if shift => Box::new(ui::SubmitPush),
                                    VK_RETURN => Box::new(ui::Submit),
                                    VK_K if shift => Box::new(ui::ShowPush),
                                    VK_K => Box::new(ui::CommitIndex),
                                    VK_9 => Box::new(ui::ShowHistory),
                                    VK_0 => Box::new(ui::ShowBoard),
                                    VK_F7 if shift => Box::new(ui::PrevChange),
                                    VK_F7 => Box::new(ui::NextChange),
                                    VK_D => Box::new(ui::ShowDiff),
                                    VK_F => Box::new(ui::Search),
                                    VK_R => Box::new(ui::Refresh),
                                    VK_O => Box::new(ui::Open),
                                    VK_N => Box::new(ui::NewWindow),
                                    VK_W => Box::new(ui::Close),
                                    _ => Box::new(ui::Back),
                                };
                                if key == VK_ESCAPE || (search && key == VK_RETURN) {
                                    unsafe {
                                        SetFocus(owner);
                                    }
                                }
                                w.dispatch_action(action, cx);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        Self(control)
    }
    pub(crate) fn hide(&self) {
        unsafe {
            let h = self.0.handle;
            if IsWindowVisible(h) != 0 {
                if GetFocus() == h {
                    SetFocus(GetParent(h));
                }
                ShowWindow(h, SW_HIDE);
            }
        }
    }
}
impl IntoElement for EditView {
    type Element = Div;
    fn into_element(self) -> Div {
        div().size_full().track_focus(&self.0.focus).child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let s = window.scale_factor();
                    let device = |p: gpui::Pixels| (f32::from(p) * s).round() as i32;
                    let dpi = (96. * s).round() as u32;
                    let h = self.0.handle;
                    // The canvas supplies logical bounds on each layout and monitor change.
                    unsafe {
                        if self.0.dpi.replace(dpi) != dpi {
                            let font = Font::new(dpi, false);
                            SendMessageW(h, WM_SETFONT, font.0 as usize, 1);
                            self.0.font.set(Some(font));
                        }
                        SetWindowPos(
                            h,
                            null_mut(),
                            device(bounds.origin.x),
                            device(bounds.origin.y),
                            device(bounds.size.width),
                            device(bounds.size.height),
                            SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
                        );
                    }
                },
            )
            .size_full(),
        )
    }
}
pub(crate) struct SearchField {
    pub view: EditView,
}
pub(crate) struct MessageEditor {
    pub view: EditView,
}
impl SearchField {
    pub(crate) fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            view: EditView::new(window, cx, true),
        }
    }
    pub(crate) fn value(&self) -> String {
        text(self.view.0.handle).unwrap_or_default().trim().into()
    }
    pub(crate) fn set(&self, s: &str) {
        set(self.view.0.handle, s);
    }
    pub(crate) fn clear(&self) {
        self.set("")
    }
    pub(crate) fn focus(&self) {
        unsafe {
            SetFocus(self.view.0.handle);
            SendMessageW(self.view.0.handle, EM_SETSEL, 0, -1);
        }
    }
}
impl MessageEditor {
    pub(crate) fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            view: EditView::new(window, cx, false),
        }
    }
    pub(crate) fn value(&self) -> String {
        text(self.view.0.handle).unwrap_or_default().replace("\r\n", "\n")
    }
    pub(crate) fn set(&self, s: &str) {
        let h = self.view.0.handle;
        set(h, s);
        unsafe {
            SendMessageW(h, EM_EMPTYUNDOBUFFER, 0, 0);
            SendMessageW(h, EM_SETSEL, usize::MAX, -1);
        }
    }
}
