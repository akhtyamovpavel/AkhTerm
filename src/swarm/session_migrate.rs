//! Cross-Vendor Live Migration (Ctrl+Shift+M): session teleport across AGY, Claude, Codex, and OpenCode.

use std::collections::VecDeque;
use std::ffi::{c_char, c_uint, c_void, CString};

extern "C" {
    fn gtk_container_set_border_width(container: *mut GtkWidget, border_width: c_uint);
    fn gtk_check_button_new_with_label(label: *const c_char) -> *mut GtkWidget;
}
use std::io;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Mutex, OnceLock};

use crate::agent_handoff::{
    collect_git_context, copy_pack_to_clipboard, find_active_brief, ContextHealth,
};
use crate::app_state::{self, AppState, APP};
use crate::ffi::*;
use crate::handoff::{current_unix_secs, extract_vte_text};
use crate::i18n::{current_locale, UiLocale};
use crate::migrate_extract::{
    build_migration_checkpoint, build_warm_start_prompt, extract_transcript_digest,
    MigrationPackInput,
};
use crate::palette::{PaletteAction, PaletteItem, PaletteKind};
use crate::paths::{shorten_home, state_dir, write_state_file};
use crate::session_ops;
use crate::tabs::Tab;
use crate::ui_text as text;

const MAX_LINEAGE_RECORDS: usize = 128;
const KEYCODE_M: u16 = 58;
static LINEAGE_LEDGER: OnceLock<Mutex<VecDeque<MigrationRecord>>> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrateTarget {
    Agy,
    Claude,
    Codex,
    OpenCode,
}

pub const MIGRATE_TARGETS: [MigrateTarget; 4] = [
    MigrateTarget::Agy,
    MigrateTarget::Claude,
    MigrateTarget::Codex,
    MigrateTarget::OpenCode,
];

impl MigrateTarget {
    pub fn from_code(code: usize) -> Option<Self> {
        MIGRATE_TARGETS.get(code).copied()
    }

    pub fn code(self) -> usize {
        match self {
            Self::Agy => 0,
            Self::Claude => 1,
            Self::Codex => 2,
            Self::OpenCode => 3,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Agy => "AGY",
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
        }
    }

    pub fn command(self) -> &'static str {
        let idx = match self {
            Self::Agy => 0,
            Self::Codex => 1,
            Self::Claude => 2,
            Self::OpenCode => 5,
        };
        text::AGENT_ACTIONS[idx].1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigratePlacement {
    NewTab,
    SplitRight,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationRecord {
    pub parent_sid: usize,
    pub child_sid: usize,
    pub source_agent: String,
    pub target_agent: String,
    pub source_ctx_tokens: u64,
    pub checkpoint_path: PathBuf,
    pub ts_secs: u64,
}

fn ledger() -> &'static Mutex<VecDeque<MigrationRecord>> {
    LINEAGE_LEDGER.get_or_init(|| Mutex::new(VecDeque::new()))
}

pub fn record_migration(entry: MigrationRecord) {
    let mut guard = ledger().lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() >= MAX_LINEAGE_RECORDS {
        guard.pop_front();
    }
    guard.push_back(entry);
}

#[allow(dead_code)]
pub fn lineage_snapshot() -> Vec<MigrationRecord> {
    ledger().lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect()
}

#[allow(dead_code)]
pub fn children_of(parent_sid: usize) -> Vec<MigrationRecord> {
    ledger()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|r| r.parent_sid == parent_sid)
        .cloned()
        .collect()
}

pub fn is_migrate_shortcut(keyval: c_uint, state: c_uint, keycode: u16) -> bool {
    let mods = GDK_CONTROL_MASK | GDK_SHIFT_MASK | GDK_MOD1_MASK;
    if (state & mods) != (GDK_CONTROL_MASK | GDK_SHIFT_MASK) {
        return false;
    }
    matches!(char::from_u32(keyval), Some('M' | 'm')) || keycode == KEYCODE_M
}

pub fn migrations_dir() -> PathBuf {
    state_dir().join("migrations")
}

fn clean_slug(raw: &str) -> String {
    let s: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .map(|c| c.to_ascii_lowercase())
        .take(24)
        .collect();
    if s.is_empty() { "term".to_owned() } else { s }
}

pub fn stage_migration_checkpoint(
    dir: &Path, src_agent: &str, target: MigrateTarget, content: &str, ts: u64,
) -> io::Result<PathBuf> {
    let name = format!("migrate_{}_to_{}_{ts}.md", clean_slug(src_agent), target.slug());
    let path = dir.join(name);
    write_state_file(&path, content)?;
    Ok(path)
}

struct ActiveMigrateSource {
    sid: usize,
    profile: String,
    cwd: String,
    title: String,
    agent: String,
    vte: *mut GtkWidget,
    ctx_tokens: u64,
    health: ContextHealth,
    transcript_path: Option<PathBuf>,
    briefs_dir: Option<PathBuf>,
}

fn resolve_profile(app: &AppState, profile: &str) -> String {
    if app.config.profile(profile).monitor {
        app.config.profile("shell").key
    } else {
        profile.to_owned()
    }
}

fn extract_active_source(app: &AppState, locale: UiLocale) -> Result<ActiveMigrateSource, String> {
    let err = || text::CTX_HANDOFF_LOCAL_ONLY.for_locale(locale).to_string_lossy().into_owned();
    let s = app.sessions.iter().find(|s| s.id == app.active_id).ok_or_else(err)?;
    let Tab::Local { ref profile, .. } = s.tab else { return Err(err()) };
    let cwd = s.active_local_cwd().filter(|c| !c.is_empty()).unwrap_or_else(|| s.cwd.clone());
    let snap = s.telemetry.snapshot();
    Ok(ActiveMigrateSource {
        sid: s.id, profile: resolve_profile(app, profile), cwd, title: s.title.clone(),
        agent: s.effective_agent(), vte: s.active_vte(), ctx_tokens: snap.context_tokens,
        health: ContextHealth::from_snapshot(snap), transcript_path: s.telemetry.tailer.path.clone(),
        briefs_dir: app.config.briefs_dir.clone(),
    })
}

fn read_active_source(locale: UiLocale) -> Result<ActiveMigrateSource, String> {
    APP.with(|cell| {
        let state = cell.borrow();
        let app = state.as_ref().ok_or_else(String::new)?;
        extract_active_source(app, locale)
    })
}

fn compile_source_checkpoint(src: &ActiveMigrateSource, target: MigrateTarget, locale: UiLocale) -> String {
    let cwd_path = Path::new(&src.cwd);
    let terminal_raw = if src.vte.is_null() { String::new() } else { extract_vte_text(src.vte) };
    let (git_branch, git_diff_stat) = collect_git_context(cwd_path);
    let active_brief = find_active_brief(cwd_path, &terminal_raw, src.briefs_dir.as_deref());
    let digest = src.transcript_path.as_deref().and_then(|p| extract_transcript_digest(p, &src.agent));
    build_migration_checkpoint(&MigrationPackInput {
        parent_sid: src.sid,
        session_title: src.title.clone(),
        source_agent: src.agent.clone(),
        target_label: target.label().to_owned(),
        source_ctx_tokens: src.ctx_tokens,
        cwd: src.cwd.clone(),
        git_branch,
        git_diff_stat,
        active_brief,
        health: src.health,
        digest,
        terminal_tail: terminal_raw,
        locale,
    })
}

fn spawn_destination(src: &ActiveMigrateSource, placement: MigratePlacement) -> (usize, *mut GtkWidget) {
    let child_sid = match placement {
        MigratePlacement::NewTab => session_ops::open_local_tab(src.profile.clone(), &src.cwd),
        MigratePlacement::SplitRight => {
            session_ops::split_active_tab(GTK_ORIENTATION_HORIZONTAL);
            src.sid
        }
    };
    let vte = app_state::with_app(|app| {
        app.sessions.iter().find(|s| s.id == child_sid).map(|s| s.active_vte())
    })
    .flatten()
    .unwrap_or(ptr::null_mut());
    (child_sid, vte)
}

fn format_migrate_footer(target: MigrateTarget, path: &Path, locale: UiLocale) -> String {
    let short = shorten_home(&path.to_string_lossy());
    if locale == UiLocale::Ru {
        format!("Миграция в {}: чекпоинт {short} (в буфере и в новом агенте)", target.label())
    } else {
        format!("Migrated to {}: checkpoint {short} (copied and queued in agent)", target.label())
    }
}

fn schedule_and_record(
    src: &ActiveMigrateSource, target: MigrateTarget, placement: MigratePlacement,
    cp_path: PathBuf, ts: u64, locale: UiLocale,
) -> usize {
    let (child_sid, vte) = spawn_destination(src, placement);
    let prompt = build_warm_start_prompt(&cp_path, &src.agent, locale);
    if !vte.is_null() {
        crate::task_dispatch::schedule_agent_delivery(
            child_sid, vte, target.command().to_owned(), target.slug().to_owned(), prompt,
        );
    }
    record_migration(MigrationRecord {
        parent_sid: src.sid, child_sid, source_agent: src.agent.clone(),
        target_agent: target.label().to_owned(), source_ctx_tokens: src.ctx_tokens,
        checkpoint_path: cp_path.clone(), ts_secs: ts,
    });
    app_state::set_footer_message(&format_migrate_footer(target, &cp_path, locale));
    child_sid
}

fn read_or_report_source(locale: UiLocale) -> Option<ActiveMigrateSource> {
    match read_active_source(locale) {
        Ok(s) => Some(s),
        Err(msg) => {
            if !msg.is_empty() {
                app_state::set_footer_message(&msg);
            }
            None
        }
    }
}

fn target_from_agent_name(agent: &str) -> MigrateTarget {
    match agent.to_ascii_lowercase().as_str() {
        "claude" => MigrateTarget::Claude,
        "codex" => MigrateTarget::Codex,
        "opencode" => MigrateTarget::OpenCode,
        _ => MigrateTarget::Agy,
    }
}

fn pane_auto_pack_input(
    s: &crate::session::TermSession, p: &crate::pane_registry::PaneRecord,
    cwd: &Path, briefs_dir: Option<&Path>, locale: UiLocale, target: MigrateTarget,
) -> MigrationPackInput {
    let agent = p.effective_agent();
    let vte_tail = if p.vte.is_null() { String::new() } else { extract_vte_text(p.vte) };
    let (git_branch, git_diff_stat) = collect_git_context(cwd);
    let active_brief = find_active_brief(cwd, &vte_tail, briefs_dir);
    let digest = p.telemetry.tailer.path.as_deref().and_then(|tp| extract_transcript_digest(tp, &agent));
    let snap = p.telemetry.snapshot();
    MigrationPackInput {
        parent_sid: s.id, session_title: s.title.clone(), source_agent: agent,
        target_label: target.label().to_owned(), source_ctx_tokens: snap.context_tokens,
        cwd: cwd.to_string_lossy().into_owned(), git_branch, git_diff_stat, active_brief,
        health: ContextHealth::from_snapshot(snap), digest, terminal_tail: vte_tail, locale,
    }
}

pub fn stage_pane_auto_checkpoint(
    s: &crate::session::TermSession, p: &crate::pane_registry::PaneRecord,
    cwd: &Path, briefs_dir: Option<&Path>, locale: UiLocale,
) -> Option<PathBuf> {
    let agent = p.effective_agent();
    let target = target_from_agent_name(&agent);
    let pack = build_migration_checkpoint(&pane_auto_pack_input(s, p, cwd, briefs_dir, locale, target));
    stage_migration_checkpoint(&migrations_dir(), &agent, target, &pack, current_unix_secs()).ok()
}

pub fn execute_migration(target: MigrateTarget, placement: MigratePlacement) -> Option<usize> {
    let locale = current_locale();
    let src = read_or_report_source(locale)?;
    let pack = compile_source_checkpoint(&src, target, locale);
    let ts = current_unix_secs();
    let cp_path = stage_migration_checkpoint(&migrations_dir(), &src.agent, target, &pack, ts).ok()?;
    copy_pack_to_clipboard(&pack);
    Some(schedule_and_record(&src, target, placement, cp_path, ts, locale))
}

pub fn trigger_migrate_by_code(code: usize) {
    if let Some(target) = MigrateTarget::from_code(code) {
        let _ = execute_migration(target, MigratePlacement::NewTab);
    }
}

struct MigrateBtnCtx {
    popover: *mut GtkWidget,
    split_check: *mut GtkWidget,
    target: MigrateTarget,
}

extern "C" fn on_migrate_target_clicked(_btn: *mut GtkWidget, data: *mut c_void) {
    let (popover, split, target) = {
        let ctx = unsafe { &*(data as *const MigrateBtnCtx) };
        let split = !ctx.split_check.is_null()
            && unsafe { gtk_toggle_button_get_active(ctx.split_check.cast()) != 0 };
        (ctx.popover, split, ctx.target)
    };
    let placement = if split { MigratePlacement::SplitRight } else { MigratePlacement::NewTab };
    if !popover.is_null() {
        unsafe { gtk_popover_popdown(popover) };
    }
    let _ = execute_migration(target, placement);
}

extern "C" fn drop_migrate_btn_ctx(data: *mut c_void, _closure: *mut c_void) {
    unsafe { drop(Box::from_raw(data as *mut MigrateBtnCtx)) };
}

extern "C" fn on_migrate_popover_closed(pop: *mut GtkWidget, _data: *mut c_void) {
    unsafe { gtk_widget_destroy(pop) };
    app_state::focus_active_vte();
}

fn target_button_caption(target: MigrateTarget, current_agent: &str) -> String {
    if target.label().eq_ignore_ascii_case(current_agent) {
        format!("{} (fresh)", target.label())
    } else {
        target.label().to_owned()
    }
}

fn make_target_button(
    popover: *mut GtkWidget, split_check: *mut GtkWidget, target: MigrateTarget, current_agent: &str,
) -> *mut GtkWidget {
    unsafe {
        let cap = CString::new(target_button_caption(target, current_agent)).unwrap();
        let btn = gtk_button_new_with_label(cap.as_ptr());
        add_class(btn, "ctx-handoff-btn");
        let data = Box::into_raw(Box::new(MigrateBtnCtx { popover, split_check, target })) as *mut c_void;
        g_signal_connect_data(btn, c"clicked".as_ptr(), on_migrate_target_clicked as *const c_void, data, drop_migrate_btn_ctx as *const c_void, 0);
        btn
    }
}

fn build_migrate_target_row(
    popover: *mut GtkWidget, split_check: *mut GtkWidget, current_agent: &str,
) -> *mut GtkWidget {
    unsafe {
        let row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
        add_class(row, "ctx-handoff-row");
        for target in MIGRATE_TARGETS {
            gtk_box_pack_start(row, make_target_button(popover, split_check, target, current_agent), 1, 1, 0);
        }
        row
    }
}

fn make_left_label(text_s: &str, class: Option<&str>) -> *mut GtkWidget {
    unsafe {
        let lbl = gtk_label_new(CString::new(text_s).unwrap().as_ptr());
        gtk_label_set_xalign(lbl, 0.0);
        if let Some(cls) = class {
            add_class(lbl, cls);
        }
        lbl
    }
}

fn build_migrate_popover_body(popover: *mut GtkWidget, src: &ActiveMigrateSource, locale: UiLocale) -> *mut GtkWidget {
    let hdr_s = if locale == UiLocale::Ru { "МИГРАЦИЯ СЕССИИ (CTRL+SHIFT+M)" } else { "LIVE SESSION MIGRATION (CTRL+SHIFT+M)" };
    let agent_s = if src.agent.is_empty() { "Terminal" } else { &src.agent };
    let sub_s = format!("{} · {agent_s} · ctx {}k", src.title, src.ctx_tokens / 1000);
    let split_s = if locale == UiLocale::Ru { "Открыть в сплите рядом" } else { "Open in split pane beside" };
    unsafe {
        let vbox = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
        gtk_container_set_border_width(vbox.cast(), 12);
        let split_check = gtk_check_button_new_with_label(CString::new(split_s).unwrap().as_ptr());
        gtk_box_pack_start(vbox, make_left_label(hdr_s, Some("section-header")), 0, 0, 0);
        gtk_box_pack_start(vbox, make_left_label(&sub_s, None), 0, 0, 0);
        gtk_box_pack_start(vbox, split_check, 0, 0, 0);
        gtk_box_pack_start(vbox, build_migrate_target_row(popover, split_check, &src.agent), 0, 0, 0);
        vbox
    }
}

pub fn open_for_active() {
    let locale = current_locale();
    let Some(src) = read_or_report_source(locale) else { return };
    let anchor = app_state::with_app(|app| if !app.handoff_btn.is_null() { app.handoff_btn } else { app.win })
        .unwrap_or(ptr::null_mut());
    if anchor.is_null() {
        return;
    }
    unsafe {
        let pop = gtk_popover_new(anchor);
        gtk_container_add(pop.cast(), build_migrate_popover_body(pop, &src, locale));
        g_signal_connect_data(pop, c"closed".as_ptr(), on_migrate_popover_closed as *const c_void, ptr::null_mut(), ptr::null(), 0);
        gtk_widget_show_all(pop);
        gtk_popover_popup(pop);
    }
}

pub fn build_palette_migrate_items(locale: UiLocale) -> Vec<PaletteItem> {
    let prefix = if locale == UiLocale::Ru { "Телепорт сессии" } else { "Migrate session" };
    let detail = if locale == UiLocale::Ru {
        "Собрать чекпоинт из transcript.jsonl + git diff и перенести в агента (Ctrl+Shift+M)"
    } else {
        "Compile checkpoint from transcript.jsonl + git diff and teleport to agent (Ctrl+Shift+M)"
    };
    MIGRATE_TARGETS
        .iter()
        .map(|&target| PaletteItem {
            kind: PaletteKind::Handoff,
            title: format!("{prefix}: {}", target.label()),
            detail: detail.to_owned(),
            keywords: format!("migrate teleport session перенос миграция телепорт ctrl shift m {} {}", target.slug(), target.label()),
            action: PaletteAction::MigrateAgent(target.code()),
        })
        .collect()
}

#[cfg(test)]
#[path = "session_migrate_tests.rs"]
mod tests;
