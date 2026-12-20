//! 键盘快捷键路由（浏览/预览/输入焦点上下文）。

use rune::{KeyEvent, Tx};

use crate::app_state::AppState;

/// Window-level fallback key handler: global shortcuts that are not consumed
/// by focused inputs or pane handlers.
pub fn app_on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if tx.text_focused() {
        return false;
    }
    // The panes handle their own keys; the window fallback mainly handles
    // Escape closing transient overlays/messages.
    match &ev.key {
        rune::Key::Escape => {
            if s.browse.sort_popup_open {
                s.close_sort_popup();
                return true;
            }
            if s.browse.tag_filter_open {
                s.close_tag_filter_popup();
                return true;
            }
            if s.message.is_some() {
                s.cancel_message();
                return true;
            }
            if s.dialog.is_some() {
                s.close_dialog(tx);
                return true;
            }
            false
        }
        _ => false,
    }
}
