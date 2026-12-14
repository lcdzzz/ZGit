use super::wide;
pub(crate) use super::{
    dialog::show,
    editor::{MessageEditor, SearchField},
};
use windows_sys::Win32::{
    Foundation::POINT,
    UI::{Input::KeyboardAndMouse::GetActiveWindow, WindowsAndMessaging::*},
};

fn menu(labels: &[&str]) -> Option<usize> {
    // TrackPopupMenu runs on the foreground thread. The menu owns a copy of every label.
    unsafe {
        let owner = GetActiveWindow();
        let mut pos = POINT::default();
        if owner.is_null() || GetCursorPos(&mut pos) == 0 {
            return None;
        }
        let popup = CreatePopupMenu();
        if popup.is_null() {
            return None;
        }
        let result = (|| {
            for (i, label) in labels.iter().enumerate() {
                let flags = if label.is_empty() { MF_SEPARATOR } else { MF_STRING };
                if AppendMenuW(popup, flags, i + 1, wide(&label.replace('&', "&&")).as_ptr()) == 0 {
                    return None;
                }
            }
            let item = TrackPopupMenu(
                popup,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                pos.x,
                pos.y,
                0,
                owner,
                std::ptr::null(),
            );
            usize::try_from(item - 1).ok().filter(|&i| i < labels.len())
        })();
        DestroyMenu(popup);
        result
    }
}
pub(crate) fn choices(labels: &[String]) -> Option<usize> {
    menu(&labels.iter().map(String::as_str).collect::<Vec<_>>())
}
pub(crate) fn log_menu(trusted: bool, merge: bool, comparing: bool) -> isize {
    let all = [
        msg!(log_copy),
        if comparing { msg!(log_stop) } else { msg!(log_base) },
        msg!(log_filter_author),
        msg!(log_branch_from),
        msg!(log_pick),
        msg!(log_revert),
        msg!(reset_staged),
        msg!(log_rebase_from),
        msg!(log_reword),
        msg!(log_containing),
    ];
    let indices = (0..if trusted { 10 } else { 2 })
        .filter(|i| !merge || !matches!(*i, 4 | 5 | 7 | 8))
        .collect::<Vec<_>>();
    menu(&indices.iter().map(|&i| all[i]).collect::<Vec<_>>()).map_or(0, |i| indices[i] as isize + 1)
}
