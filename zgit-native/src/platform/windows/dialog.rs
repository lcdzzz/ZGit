use super::{
    dark,
    editor::{Font, colors, set, text},
    wide,
};
use crate::blocks;
use serde_json::Value;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        Controls::*,
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::*,
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const COMMAND: u32 = WM_APP + 41;
const SCALE: u32 = WM_APP + 42;
const EDIT: usize = 10;
const LEFT: usize = 11;
const RIGHT: usize = 12;
const CHOICE: usize = 13;
const LIST: usize = 14;
const HINT: usize = 15;
const UP: usize = 16;
const DOWN: usize = 17;
const RESET: usize = 18;
const PREV: usize = 20;
const NEXT: usize = 21;
const TAKE_LEFT: usize = 22;
const TAKE_RIGHT: usize = 23;
const TAKE_BOTH: usize = 24;
const ALL_LEFT: usize = 25;
const ALL_RIGHT: usize = 26;
const AUTO: usize = 27;
const APPLY: usize = 1;
const CANCEL: usize = 2;
const OPS: [&str; 6] = [
    msg!(plan_pick),
    msg!(plan_reword),
    msg!(plan_stop),
    msg!(plan_squash),
    msg!(plan_fixup),
    msg!(plan_remove),
];
const HELP: [&str; 6] = [
    msg!(plan_pick_help),
    msg!(plan_reword_help),
    msg!(plan_stop_help),
    msg!(plan_squash_help),
    msg!(plan_fixup_help),
    msg!(plan_remove_help),
];

unsafe extern "system" fn procedure(h: HWND, msg: u32, w: usize, l: isize, _id: usize, _data: usize) -> isize {
    // Defer control notifications. The modal loop owns the state and never re-enters it.
    unsafe {
        match msg {
            WM_CLOSE => {
                PostMessageW(h, COMMAND, CANCEL, 0);
                0
            }
            WM_COMMAND => {
                let id = w & 0xffff;
                let code = (w >> 16) as u32;
                if code == BN_CLICKED
                    || (id == LIST && code == LBN_SELCHANGE)
                    || (id == CHOICE && code == CBN_SELCHANGE)
                    || (id == EDIT && code == EN_CHANGE)
                {
                    PostMessageW(h, COMMAND, id, 0);
                }
                0
            }
            WM_DPICHANGED => {
                let r = *(l as *const RECT);
                SetWindowPos(
                    h,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                PostMessageW(h, SCALE, w & 0xffff, 0);
                0
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX => colors(w),
            WM_ERASEBKGND | WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = if msg == WM_PAINT { BeginPaint(h, &mut ps) } else { w as HDC };
                let mut rect = RECT::default();
                GetClientRect(h, &mut rect);
                colors(dc as usize);
                FillRect(dc, &rect, GetStockObject(DC_BRUSH));
                if msg == WM_PAINT {
                    EndPaint(h, &ps);
                }
                1
            }
            _ => DefSubclassProc(h, msg, w, l),
        }
    }
}

struct Dialog<'a> {
    spec: &'a Value,
    owner: HWND,
    h: HWND,
    controls: Vec<(HWND, [i32; 4], bool)>,
    fonts: [Font; 2],
    steps: Vec<(usize, usize)>,
    width: i32,
    height: i32,
}
impl Drop for Dialog<'_> {
    fn drop(&mut self) {
        // Restore the owner on cancellation, errors and normal completion.
        unsafe {
            EnableWindow(self.owner, 1);
            DestroyWindow(self.h);
            SetActiveWindow(self.owner);
        }
    }
}
fn field<'a>(spec: &'a Value, key: &str) -> &'a str {
    spec[key].as_str().unwrap_or_default()
}

pub(crate) fn show(spec: Value) -> Option<String> {
    let kind = field(&spec, "kind");
    let merge = kind == "merge";
    if merge && crate::platform::mixed_endings(field(&spec, "value")) {
        show(serde_json::json!({"kind":"notice","title":field(&spec,"title"),"detail":msg!(unsafe_text)}));
        return None;
    }
    let small = matches!(kind, "short" | "secret" | "") || (kind == "notice" && spec["value"].is_null());
    // The GPUI foreground task owns the active window. All child controls use the same thread.
    unsafe {
        let owner = GetActiveWindow();
        if owner.is_null() {
            return None;
        }
        let dpi = GetDpiForWindow(owner).max(96);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut info) == 0 {
            return None;
        }
        let r = info.rcWork;
        let width = (if merge {
            1230
        } else if small {
            580
        } else {
            810
        })
        .min((r.right - r.left) * 96 / dpi as i32 - 24);
        let height = (if merge {
            718
        } else if small {
            260
        } else {
            540
        })
        .min((r.bottom - r.top) * 96 / dpi as i32 - 24);
        let (w, h) = (width * dpi as i32 / 96, height * dpi as i32 / 96);
        let handle = CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            wide("STATIC").as_ptr(),
            wide(field(&spec, "title")).as_ptr(),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN,
            r.left + (r.right - r.left - w) / 2,
            r.top + (r.bottom - r.top - h) / 2,
            w,
            h,
            owner,
            null_mut(),
            null_mut(),
            null(),
        );
        if handle.is_null() {
            return None;
        }
        let mut d = Dialog {
            spec: &spec,
            owner,
            h: handle,
            controls: vec![],
            fonts: [Font::new(dpi, false), Font::new(dpi, true)],
            steps: vec![],
            width: width - 22,
            height: height - 52,
        };
        if SetWindowSubclass(handle, Some(procedure), 1, 0) == 0 {
            return None;
        }
        dark(handle);
        EnableWindow(owner, 0);
        let first = d.build(kind)?;
        d.scale(dpi);
        ShowWindow(handle, SW_SHOW);
        SetFocus(d.item(first));
        d.run(kind)
    }
}
impl Dialog<'_> {
    fn item(&self, id: usize) -> HWND {
        unsafe { GetDlgItem(self.h, id as i32) }
    }
    fn send(&self, id: usize, msg: u32, w: usize, l: isize) -> isize {
        // The controls and any strings passed by callers live until SendMessage returns.
        unsafe { SendMessageW(self.item(id), msg, w, l) }
    }
    fn enable(&self, id: usize, enabled: bool) {
        unsafe {
            EnableWindow(self.item(id), enabled.into());
        }
    }
    fn scale(&mut self, dpi: u32) {
        let fonts = [Font::new(dpi, false), Font::new(dpi, true)];
        for &(h, rect, mono) in &self.controls {
            let [x, y, w, height] = rect.map(|n| n * dpi as i32 / 96);
            unsafe {
                SendMessageW(h, WM_SETFONT, fonts[mono as usize].0 as usize, 1);
                MoveWindow(h, x, y, w, height, 1);
            }
        }
        self.fonts = fonts;
    }
    fn add(&mut self, id: usize, class: &str, style: u32, value: &str, rect: [i32; 4]) -> Option<()> {
        // The parent window owns the controls. Never retain a pointer to the input string.
        unsafe {
            let child = CreateWindowExW(
                0,
                wide(class).as_ptr(),
                null(),
                WS_CHILD | WS_VISIBLE | style,
                0,
                0,
                1,
                1,
                self.h,
                id as HMENU,
                null_mut(),
                null(),
            );
            if child.is_null() {
                return None;
            }
            SetWindowTheme(child, wide("DarkMode_Explorer").as_ptr(), null());
            if class == "EDIT" {
                SendMessageW(child, EM_SETLIMITTEXT, 2 << 20, 0);
            }
            if !value.is_empty() && !set(child, value) {
                return None;
            }
            self.controls.push((
                child,
                rect,
                class == "LISTBOX" || (class == "EDIT" && style & ES_MULTILINE as u32 != 0),
            ));
        }
        Some(())
    }
    fn label(&mut self, id: usize, title: &str, rect: [i32; 4]) -> Option<()> {
        self.add(id, "STATIC", 0x80, title, rect)
    }
    fn button(&mut self, id: usize, title: &str, x: i32, y: i32, w: i32) -> Option<()> {
        self.add(
            id,
            "BUTTON",
            WS_TABSTOP | if id == APPLY { BS_DEFPUSHBUTTON as u32 } else { 0 },
            title,
            [x, y, w, 30],
        )
    }
    fn multiline(&mut self, id: usize, key: &str, read_only: bool, rect: [i32; 4]) -> Option<()> {
        let flags = ES_MULTILINE | ES_AUTOVSCROLL | ES_AUTOHSCROLL | ES_NOHIDESEL | ES_WANTRETURN | if read_only { ES_READONLY } else { 0 };
        self.add(
            id,
            "EDIT",
            WS_BORDER | WS_HSCROLL | WS_VSCROLL | WS_TABSTOP | flags as u32,
            field(self.spec, key),
            rect,
        )
    }
    fn choices(&mut self, items: &[&str], rect: [i32; 4]) -> Option<()> {
        self.add(CHOICE, "COMBOBOX", WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32, "", rect)?;
        for item in items {
            if self.send(CHOICE, CB_ADDSTRING, 0, wide(item).as_ptr() as isize) < 0 {
                return None;
            }
        }
        self.send(CHOICE, CB_SETCURSEL, 0, 0);
        Some(())
    }
    fn build(&mut self, kind: &str) -> Option<usize> {
        let (w, h) = (self.width, self.height);
        let bottom = h - 38;
        let spec = self.spec;
        let first = match kind {
            "merge" => {
                self.label(31, field(spec, "detail"), [12, 8, w - 24, 38])?;
                let col = (w - 40) / 3;
                for (i, (id, caption, key)) in [(LEFT, "left", "a"), (EDIT, "label", "value"), (RIGHT, "right", "b")]
                    .into_iter()
                    .enumerate()
                {
                    let x = 12 + i as i32 * (col + 8);
                    self.label(32 + i, field(spec, caption), [x, 48, col, 22])?;
                    self.multiline(id, key, id != EDIT, [x, 72, col, bottom - 160])?;
                }
                let step = (w - 24) / 5;
                for (i, label) in [
                    msg!(block_previous),
                    msg!(block_next),
                    msg!(block_left),
                    msg!(block_right),
                    msg!(block_both),
                ]
                .iter()
                .enumerate()
                {
                    self.button(PREV + i, label, 12 + i as i32 * step, bottom - 80, step - 4)?;
                }
                for (i, label) in [msg!(whole_left), msg!(whole_right), msg!(auto_merge)].iter().enumerate() {
                    self.button(ALL_LEFT + i, label, 12 + i as i32 * step, bottom - 44, step - 4)?;
                }
                self.enable(AUTO, spec["magic"].is_string());
                self.label(HINT, "", [12 + 3 * step, bottom - 42, 2 * step, 38])?;
                EDIT
            }
            "plan" => {
                self.label(31, msg!(plan_help), [12, 10, w - 24, 38])?;
                self.add(
                    LIST,
                    "LISTBOX",
                    WS_BORDER | WS_TABSTOP | WS_VSCROLL | WS_HSCROLL | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32,
                    "",
                    [12, 50, w - 24, bottom - 146],
                )?;
                self.choices(&OPS, [12, bottom - 84, 130, 240])?;
                for (i, name) in [msg!(plan_move_up), msg!(plan_move_down), msg!(plan_restore)].iter().enumerate() {
                    self.button(UP + i, name, 156 + i as i32 * 126, bottom - 86, 122)?;
                }
                self.label(HINT, "", [12, bottom - 46, w - 24, 42])?;
                self.plan(RESET)?;
                LIST
            }
            _ => {
                let value = spec["value"].is_string();
                let detail = field(spec, "detail");
                let short = matches!(kind, "short" | "secret");
                let inline = !value || short;
                let info = if inline { bottom - if short { 55 } else { 12 } } else { 66 };
                self.add(
                    31,
                    "EDIT",
                    WS_VSCROLL | WS_TABSTOP | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
                    detail,
                    [12, 8, w - 24, info],
                )?;
                if short {
                    let style = ES_AUTOHSCROLL | if kind == "secret" { ES_PASSWORD } else { 0 };
                    self.add(
                        EDIT,
                        "EDIT",
                        WS_BORDER | WS_TABSTOP | style as u32,
                        field(spec, "value"),
                        [12, bottom - 42, w - 24, 29],
                    )?;
                    EDIT
                } else if value {
                    self.label(32, field(spec, "label"), [12, 76, w - 24, 23])?;
                    let review = kind == "review";
                    self.multiline(
                        EDIT,
                        "value",
                        kind != "edit",
                        [12, 101, w - 24, bottom - 110 - if review { 42 } else { 0 }],
                    )?;
                    if review {
                        let options = spec["choices"].as_array()?.iter().map(Value::as_str).collect::<Option<Vec<_>>>()?;
                        self.choices(&options, [12, bottom - 40, w - 24, 260])?;
                        CHOICE
                    } else {
                        EDIT
                    }
                } else {
                    APPLY
                }
            }
        };
        self.button(APPLY, spec["ok"].as_str().unwrap_or(msg!(heading_ok)), w - 190, bottom, 178)?;
        if kind != "notice" {
            self.button(CANCEL, msg!(cancel), w - 310, bottom, 112)?;
        }
        if kind == "merge" {
            self.merge(0)?;
        }
        if kind == "plan" {
            self.plan(LIST)?;
        }
        Some(first)
    }

    fn plan(&mut self, command: usize) -> Option<()> {
        let rows = self.spec["rows"].as_array()?;
        let mut i = self.send(LIST, LB_GETCURSEL, 0, 0).max(0) as usize;
        match command {
            RESET => {
                self.steps = rows
                    .iter()
                    .enumerate()
                    .map(|(id, row)| Some((id, row["op"].as_u64()? as usize)))
                    .collect::<Option<_>>()?;
                i = 0;
            }
            UP | DOWN => {
                let dest = if command == UP {
                    i.saturating_sub(1)
                } else {
                    (i + 1).min(rows.len() - 1)
                };
                self.steps.swap(i, dest);
                i = dest;
            }
            CHOICE => self.steps.get_mut(i)?.1 = usize::try_from(self.send(CHOICE, CB_GETCURSEL, 0, 0)).ok()?,
            _ => {}
        }
        let op = self.steps.get(i)?.1;
        if command != LIST {
            self.send(LIST, WM_SETREDRAW, 0, 0);
            self.send(LIST, LB_RESETCONTENT, 0, 0);
            for &(id, action) in &self.steps {
                let line = format!(
                    "{:<8}  {:<12}  {}",
                    OPS.get(action)?,
                    field(&rows[id], "hash"),
                    field(&rows[id], "subject")
                );
                if self.send(LIST, LB_ADDSTRING, 0, wide(&line).as_ptr() as isize) < 0 {
                    return None;
                }
            }
            self.send(LIST, LB_SETHORIZONTALEXTENT, 4096, 0);
            self.send(LIST, LB_SETCURSEL, i, 0);
            self.send(LIST, WM_SETREDRAW, 1, 0);
            unsafe {
                InvalidateRect(self.item(LIST), null(), 1);
            }
        }
        self.send(CHOICE, CB_SETCURSEL, op, 0);
        self.enable(UP, i > 0);
        self.enable(DOWN, i + 1 < rows.len());
        let valid = self.steps.iter().find(|s| s.1 != 5).is_some_and(|s| !matches!(s.1, 3 | 4));
        self.enable(APPLY, valid);
        set(self.item(HINT), if valid { HELP.get(op)? } else { msg!(plan_invalid) });
        Some(())
    }
    fn highlight(&self, id: usize, snippet: &[u16]) {
        let Some(source) = text(self.item(id)) else { return };
        let needle = String::from_utf16(snippet).unwrap_or_default();
        if !needle.is_empty()
            && let Some((before, after)) = source.split_once(&needle)
            && !after.contains(&needle)
        {
            let start = before.encode_utf16().count();
            self.send(id, EM_SETSEL, start, (start + snippet.len()) as isize);
            self.send(id, EM_SCROLLCARET, 0, 0);
        } else {
            self.send(id, EM_SETSEL, 0, 0);
        }
    }
    fn merge(&self, command: usize) -> Option<()> {
        let input = text(self.item(EDIT))?;
        let mut start = 0u32;
        self.send(EDIT, EM_GETSEL, (&raw mut start) as usize, 0);
        let step = match command {
            PREV => -1,
            NEXT => 1,
            _ => 0,
        };
        let selection = blocks::selection(&input, self.spec["width"].as_u64()? as usize, start as usize, step);
        let block = selection.block;
        let units = input.encode_utf16().collect::<Vec<_>>();
        let left = &units[block.left..block.left_end];
        let right = &units[block.right..block.right_end];
        if (TAKE_LEFT..=AUTO).contains(&command) {
            let mut buffer = match command {
                ALL_LEFT | ALL_RIGHT | AUTO => {
                    let key = match command {
                        ALL_LEFT => "a",
                        ALL_RIGHT => "b",
                        _ => "magic",
                    };
                    self.spec[key]
                        .as_str()?
                        .replace("\r\n", "\n")
                        .replace('\n', "\r\n")
                        .encode_utf16()
                        .collect()
                }
                _ if selection.count == 0 => return Some(()),
                TAKE_LEFT => left.to_vec(),
                TAKE_RIGHT => right.to_vec(),
                _ => [left, right].concat(),
            };
            let (begin, end) = if command >= ALL_LEFT {
                (0, units.len())
            } else {
                (block.start, block.end)
            };
            if units.len() - (end - begin) + buffer.len() > 2 << 20 {
                return Some(());
            }
            buffer.push(0);
            self.send(EDIT, EM_SETSEL, begin, end as isize);
            self.send(EDIT, EM_REPLACESEL, 1, buffer.as_ptr() as isize);
            unsafe {
                SetFocus(self.item(EDIT));
            }
            return self.merge(0);
        }
        let valid = selection.invalid == 0 && crate::diff::text(input.replace("\r\n", "\n").as_bytes()).is_ok();
        self.enable(APPLY, valid && selection.count == 0);
        for id in PREV..=TAKE_BOTH {
            self.enable(id, selection.count > 0);
        }
        let hint = if !valid {
            msg!(block_invalid).into()
        } else if selection.count == 0 {
            msg!(block_done).into()
        } else {
            format!(msg!(windows_block_progress), selection.index, selection.count)
        };
        set(self.item(HINT), &hint);
        if command != EDIT && selection.count > 0 {
            self.send(EDIT, EM_SETSEL, block.start, block.end as isize);
            self.send(EDIT, EM_SCROLLCARET, 0, 0);
            self.highlight(LEFT, left);
            self.highlight(RIGHT, right);
        }
        Some(())
    }

    fn answer(&self, kind: &str) -> Option<String> {
        if unsafe { IsWindowEnabled(self.item(APPLY)) } == 0 {
            return None;
        }
        match kind {
            "plan" => serde_json::to_string(&self.steps).ok(),
            "review" => Some(usize::try_from(self.send(CHOICE, CB_GETCURSEL, 0, 0)).ok()?.to_string()),
            "edit" | "merge" => {
                let value = text(self.item(EDIT))?;
                let source = field(self.spec, "value");
                crate::platform::edited_text(source, &value, kind == "merge")
            }
            "secret" | "short" => text(self.item(EDIT)),
            _ => Some(String::new()),
        }
    }

    fn run(&mut self, kind: &str) -> Option<String> {
        let mut msg = MSG::default();
        let mut ime = false;
        // Dispatch ordinary window messages so that caret, IME, scrolling and paint keep working.
        unsafe {
            loop {
                let result = GetMessageW(&mut msg, null_mut(), 0, 0);
                if result <= 0 {
                    if result == 0 {
                        PostQuitMessage(msg.wParam as i32);
                    }
                    return None;
                }
                if msg.hwnd == self.h && msg.message == SCALE {
                    self.scale(msg.wParam as u32);
                    continue;
                }
                if msg.hwnd == self.h && msg.message == COMMAND {
                    let id = msg.wParam;
                    match id {
                        CANCEL => return None,
                        APPLY => {
                            if IsWindowEnabled(self.item(APPLY)) != 0 {
                                return self.answer(kind);
                            }
                        }
                        LIST | UP | DOWN | CHOICE | RESET if kind == "plan" => self.plan(id)?,
                        EDIT | PREV..=AUTO if kind == "merge" => self.merge(id)?,
                        _ => {}
                    }
                    continue;
                }
                if IsChild(self.h, msg.hwnd) != 0 || msg.hwnd == self.h {
                    if msg.message == WM_IME_STARTCOMPOSITION {
                        ime = true;
                    }
                    if msg.message == WM_IME_ENDCOMPOSITION {
                        ime = false;
                    }
                    if msg.message == WM_KEYDOWN && !ime {
                        let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
                        match msg.wParam as u16 {
                            VK_ESCAPE => return None,
                            VK_A if ctrl => {
                                SendMessageW(msg.hwnd, EM_SETSEL, 0, -1);
                                continue;
                            }
                            VK_RETURN if ctrl || matches!(kind, "short" | "secret" | "notice") => {
                                if IsWindowEnabled(self.item(APPLY)) != 0 {
                                    return self.answer(kind);
                                }
                                continue;
                            }
                            VK_RETURN if msg.hwnd == self.item(EDIT) && matches!(kind, "edit" | "merge") => {
                                TranslateMessage(&msg);
                                DispatchMessageW(&msg);
                                continue;
                            }
                            _ => {}
                        }
                    }
                    if !ime && IsDialogMessageW(self.h, &msg) != 0 {
                        continue;
                    }
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
