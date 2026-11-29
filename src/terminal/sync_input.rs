//! Live keystroke mirroring across split panes (`Ctrl+Shift+I`) with header/border indicators.

use std::{cell::Cell, collections::HashSet, ffi::{c_char, c_uint, c_void, CStr, CString}, ptr, sync::{atomic::{AtomicUsize, Ordering}, Mutex, OnceLock}};
use crate::{app_state::{self, AppState}, ffi::*, i18n::{current_locale, UiLocale}, session::TermSession};

static SYNCED_COUNT: AtomicUsize = AtomicUsize::new(0);
static SYNC_STATE: OnceLock<Mutex<SyncState>> = OnceLock::new();
thread_local! { static MIRROR_ACTIVE: Cell<bool> = const { Cell::new(false) }; }

#[derive(Default)]
struct SyncState { sessions: HashSet<usize>, vtes: HashSet<usize> }

fn sync_lock() -> &'static Mutex<SyncState> {
    let cell = &SYNC_STATE;
    let init = || Mutex::new(SyncState::default());
    cell.get_or_init(init)
}

pub fn is_sync_input_shortcut(keyval: c_uint, state: c_uint, keycode: u16) -> bool {
    let mods = GDK_CONTROL_MASK | GDK_SHIFT_MASK | GDK_MOD1_MASK;
    if (state & mods) != (GDK_CONTROL_MASK | GDK_SHIFT_MASK) {
        return false;
    }
    matches!(keyval, 0x49 | 0x69 | 0x06db | 0x06fb) || keycode == 31
}

pub fn is_vte_synced(vte_addr: usize) -> bool {
    if SYNCED_COUNT.load(Ordering::Relaxed) == 0 || vte_addr == 0 {
        return false;
    }
    sync_lock().lock().is_ok_and(|g| g.vtes.contains(&vte_addr))
}

#[cfg(test)]
pub fn is_session_synced(sid: usize) -> bool {
    if SYNCED_COUNT.load(Ordering::Relaxed) == 0 || sid == 0 {
        return false;
    }
    sync_lock().lock().is_ok_and(|g| g.sessions.contains(&sid))
}

fn collect_synced_vtes(sessions: &[TermSession], synced_sids: &HashSet<usize>) -> (HashSet<usize>, HashSet<usize>) {
    let (mut keep_sids, mut vtes) = (HashSet::new(), HashSet::new());
    for s in sessions {
        if !synced_sids.contains(&s.id) || s.panes.extra.is_empty() {
            continue;
        }
        keep_sids.insert(s.id);
        let mut pane_vtes = Vec::new();
        s.panes.collect_vtes(s.vte, &mut pane_vtes);
        for w in pane_vtes { if !w.is_null() { vtes.insert(w as usize); } }
    }
    (keep_sids, vtes)
}

pub fn rebuild_vte_set(app: &AppState) {
    let Ok(mut st) = sync_lock().lock() else {
        return;
    };
    if st.sessions.is_empty() {
        st.vtes.clear();
        SYNCED_COUNT.store(0, Ordering::Relaxed);
        return;
    }
    let (keep_sids, vtes) = collect_synced_vtes(&app.sessions, &st.sessions);
    st.sessions = keep_sids;
    st.vtes = vtes;
    SYNCED_COUNT.store(st.vtes.len(), Ordering::Relaxed);
}

fn toggle_session_entry(sid: usize, app: &AppState) -> (bool, usize) {
    let mut pane_vtes = Vec::new();
    if let Some(s) = app.sessions.iter().find(|s| s.id == sid) {
        s.panes.collect_vtes(s.vte, &mut pane_vtes);
    }
    let Ok(mut st) = sync_lock().lock() else { return (false, 0); };
    let enabled = if st.sessions.remove(&sid) { false } else { st.sessions.insert(sid); true };
    let (keep_sids, vtes) = collect_synced_vtes(&app.sessions, &st.sessions);
    st.sessions = keep_sids;
    st.vtes = vtes;
    SYNCED_COUNT.store(st.vtes.len(), Ordering::Relaxed);
    (enabled, pane_vtes.len())
}

fn format_sync_toggle_status(enabled: bool, count: usize, locale: UiLocale) -> String {
    match (enabled, locale == UiLocale::Ru) {
        (true, true) => format!("⇄ Синхронный ввод включён ({count} панелей)"),
        (true, false) => format!("⇄ Synchronized input ON ({count} panes)"),
        (false, true) => "⇄ Синхронный ввод отключён".to_owned(),
        (false, false) => "⇄ Synchronized input OFF".to_owned(),
    }
}

fn eval_sync_toggle(app: &AppState, locale: UiLocale) -> Option<String> {
    let s = app.sessions.iter().find(|s| s.id == app.active_id)?;
    if s.panes.extra.is_empty() {
        return Some(if locale == UiLocale::Ru { "Разделите вкладку (Ctrl+Shift+D/E) для синхронного ввода".into() } else { "Split this tab first (Ctrl+Shift+D/E) to sync input".into() });
    }
    let (enabled, count) = toggle_session_entry(s.id, app);
    Some(format_sync_toggle_status(enabled, count, locale))
}

pub fn toggle_for_active() {
    let locale = current_locale();
    let msg = app_state::with_app(|app| eval_sync_toggle(app, locale)).flatten();
    if let Some(text) = msg {
        app_state::set_footer_message(&text);
        crate::topbar::refresh_ui();
    }
}

fn sibling_vtes_for(source_vte: *mut GtkWidget) -> Vec<*mut GtkWidget> {
    app_state::with_app(|app| {
        let Some(s) = app.sessions.iter().find(|s| s.has_vte(source_vte)) else {
            return Vec::new();
        };
        let mut all = Vec::new();
        s.panes.collect_vtes(s.vte, &mut all);
        all.into_iter().filter(|&w| !w.is_null() && w != source_vte).collect()
    })
    .unwrap_or_default()
}

pub(crate) fn mirror_commit_bytes(source_vte: *mut GtkWidget, text: *const c_char, size: c_uint) {
    if SYNCED_COUNT.load(Ordering::Relaxed) == 0 || source_vte.is_null() || text.is_null() || size == 0 {
        return;
    }
    if !is_vte_synced(source_vte as usize) {
        return;
    }
    let already = MIRROR_ACTIVE.with(|c| c.replace(true));
    if !already {
        for sib in sibling_vtes_for(source_vte) {
            unsafe { vte_terminal_feed_child(sib, text, size as isize) };
        }
        MIRROR_ACTIVE.with(|c| c.set(false));
    }
}

extern "C" fn on_vte_commit(vte: *mut GtkWidget, text: *const c_char, size: c_uint, _data: *mut c_void) {
    if SYNCED_COUNT.load(Ordering::Relaxed) == 0 || vte.is_null() {
        return;
    }
    mirror_commit_bytes(vte, text, size);
}

pub fn attach_vte_commit(vte: *mut GtkWidget) {
    if vte.is_null() {
        return;
    }
    let cb = on_vte_commit as *const c_void;
    unsafe { g_signal_connect_data(vte, c"commit".as_ptr(), cb, ptr::null_mut(), ptr::null(), 0); }
}

fn append_badge_tag(agent_label: *mut GtkWidget, synced: bool, rec: bool) {
    if agent_label.is_null() || (!synced && !rec) {
        return;
    }
    let cur = unsafe { CStr::from_ptr(gtk_label_get_text(agent_label as *mut GtkLabel)).to_string_lossy().into_owned() };
    let mut next = cur;
    if synced && !next.contains("SYNC") { next.push_str(" · ⇄ SYNC"); }
    if rec && !next.contains("REC") { next.push_str(" · ⏺ REC"); }
    if let Ok(c) = CString::new(next) { unsafe { gtk_label_set_text(agent_label as *mut GtkLabel, c.as_ptr()) }; }
}

pub fn decorate_pane_header(container: *mut GtkWidget, bar: *mut GtkWidget, agent_label: *mut GtkWidget, vte_addr: usize) {
    let synced = is_vte_synced(vte_addr);
    let rec = crate::cast_recorder::is_recording(vte_addr);
    if !bar.is_null() { set_class(bar, "pane-header-sync", synced); }
    if !container.is_null() { set_class(container, "sync-input-frame", synced); }
    append_badge_tag(agent_label, synced, rec);
}

#[cfg(test)]
#[path = "sync_input_tests.rs"]
mod tests;
