//! Custom shortcut action parsing and GTK dispatch routing.

use std::ffi::c_uint;

use crate::custom_prefs::match_custom_action;
use crate::ffi::{GTK_ORIENTATION_HORIZONTAL, GTK_ORIENTATION_VERTICAL};
use crate::{app_state, session_ops, shortcuts, topbar};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShortcutAction {
    NewTab, ClosePane, Reconnect, SplitHoriz, SplitVert, ZoomPane,
    ToggleFiles, ToggleSwarm, OpenDispatch, OpenDiff, ToggleSync,
    Settings, JumpAttention, Fullscreen,
}

fn parse_tab_action(needle: &str) -> Option<ShortcutAction> {
    match needle {
        "new-tab" => Some(ShortcutAction::NewTab),
        "close-pane" => Some(ShortcutAction::ClosePane),
        "reconnect" => Some(ShortcutAction::Reconnect),
        "split-horiz" => Some(ShortcutAction::SplitHoriz),
        "split-vert" => Some(ShortcutAction::SplitVert),
        "zoom-pane" => Some(ShortcutAction::ZoomPane),
        _ => None,
    }
}

fn parse_panel_action(needle: &str) -> Option<ShortcutAction> {
    match needle {
        "toggle-files" => Some(ShortcutAction::ToggleFiles),
        "toggle-swarm" => Some(ShortcutAction::ToggleSwarm),
        "open-dispatch" => Some(ShortcutAction::OpenDispatch),
        "open-diff" => Some(ShortcutAction::OpenDiff),
        "toggle-sync" => Some(ShortcutAction::ToggleSync),
        "settings" => Some(ShortcutAction::Settings),
        "jump-attention" => Some(ShortcutAction::JumpAttention),
        "fullscreen" => Some(ShortcutAction::Fullscreen),
        _ => None,
    }
}

impl ShortcutAction {
    pub fn parse_name(raw: &str) -> Option<Self> {
        let needle = raw.trim().to_ascii_lowercase();
        parse_tab_action(&needle).or_else(|| parse_panel_action(&needle))
    }
}

fn run_tab_action(action: ShortcutAction) -> bool {
    match action {
        ShortcutAction::NewTab => session_ops::open_default_tab(),
        ShortcutAction::ClosePane => session_ops::close_active_pane_or_tab(),
        ShortcutAction::Reconnect => session_ops::reconnect_session(app_state::active_session_id()),
        ShortcutAction::SplitHoriz => session_ops::split_active_tab(GTK_ORIENTATION_HORIZONTAL),
        ShortcutAction::SplitVert => session_ops::split_active_tab(GTK_ORIENTATION_VERTICAL),
        ShortcutAction::ZoomPane => session_ops::toggle_active_pane_zoom(),
        _ => return false,
    }
    true
}

fn run_panel_action(action: ShortcutAction) {
    match action {
        ShortcutAction::ToggleFiles => crate::files::drawer::toggle(),
        ShortcutAction::ToggleSwarm => topbar::toggle_swarm_view(),
        ShortcutAction::OpenDispatch => crate::task_dispatch::open_for_app(),
        ShortcutAction::OpenDiff => crate::diff_review::open_for_active(),
        ShortcutAction::ToggleSync => crate::sync_input::toggle_for_active(),
        ShortcutAction::Settings => topbar::open_settings_for_app(),
        ShortcutAction::JumpAttention => shortcuts::jump_next_attention(),
        ShortcutAction::Fullscreen => topbar::toggle_window_square(),
        _ => {}
    }
}

pub fn run_shortcut_action(action: ShortcutAction) {
    if !run_tab_action(action) {
        run_panel_action(action);
    }
}

pub fn try_dispatch_custom(keyval: c_uint, state: c_uint) -> bool {
    let Some(action) = match_custom_action(keyval, state) else { return false };
    run_shortcut_action(action);
    true
}
