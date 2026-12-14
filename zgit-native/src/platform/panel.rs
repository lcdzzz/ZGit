pub(crate) use super::native::panel::{MessageEditor, SearchField, choices, log_menu, show};
use serde_json::json;
pub(crate) fn confirm(title: &str, detail: &str, ok: &str) -> bool {
    show(json!({"title":title,"detail":detail,"ok":ok})).is_some()
}
pub(crate) fn input(title: &str, detail: &str, value: &str, short: bool, ok: &str) -> Option<String> {
    show(json!({"title":title,"detail":detail,"value":value,"kind":if short{"short"}else{"edit"},"ok":ok}))
}

macro_rules! sync_editors {
    ($search:expr, $show_search:expr, $editor:expr, $show_editor:expr) => {
        #[cfg(target_os = "windows")]
        {
            if !$show_search {
                $search.hide();
            }
            if !$show_editor {
                $editor.hide();
            }
        }
    };
}
pub(crate) use sync_editors;
