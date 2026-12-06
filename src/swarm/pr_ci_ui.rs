//! GTK UI for sidebar PR/CI status pills, Git popover PR card, and 1-click CI log injection.

use std::{cell::RefCell, collections::VecDeque, ffi::{c_int, c_void, CString}, ptr, sync::{Mutex, OnceLock}};
use crate::{app_state, ffi::*, i18n::{self, UiLocale}};
use crate::pr_ci::{self, CiStatusKind, PrCiInfo, PrPillState, DEFAULT_LOG_TAIL_LINES, MAX_LOG_TAIL_BYTES};

#[derive(Clone)]
struct PrCiPopoverCtx { popover: *mut GtkWidget, repo_root: String, branch: String, pr: Option<PrCiInfo> }
struct PendingCiInjection { sid: usize, result: Result<String, String>, pr_number: u64, ru: bool }

thread_local! {
    static PR_CI_UI: RefCell<Option<PrCiPopoverCtx>> = const { RefCell::new(None) };
}
static PENDING_INJECTIONS: OnceLock<Mutex<VecDeque<PendingCiInjection>>> = OnceLock::new();

fn pill_class(kind: CiStatusKind) -> &'static str {
    match kind {
        CiStatusKind::Pass => "sidebar-pr-pass",
        CiStatusKind::Fail => "sidebar-pr-fail",
        CiStatusKind::Pending => "sidebar-pr-pending",
        CiStatusKind::Neutral => "sidebar-pr-muted",
    }
}

fn apply_pill_classes(lbl: *mut GtkWidget, kind: CiStatusKind) {
    let active = pill_class(kind);
    let classes = ["sidebar-pr-pass", "sidebar-pr-fail", "sidebar-pr-pending", "sidebar-pr-muted"];
    for cls in classes {
        set_class(lbl, cls, cls == active);
    }
}

fn show_sidebar_pr_pill(lbl: *mut GtkWidget, p: &PrPillState) {
    apply_pill_classes(lbl, p.kind);
    set_label_text(lbl, &p.label);
    set_tooltip(lbl, &p.tooltip);
    unsafe { gtk_widget_set_visible(lbl, 1) };
}

pub fn apply_sidebar_pr_pill(lbl: *mut GtkWidget, pill: Option<&PrPillState>) {
    if lbl.is_null() { return; }
    match pill {
        Some(p) => show_sidebar_pr_pill(lbl, p),
        None => { unsafe { gtk_widget_set_visible(lbl, 0) }; set_label_text(lbl, ""); }
    }
}

fn make_lbl(text: &str, class: &str, ellipsize: bool) -> *mut GtkWidget {
    unsafe {
        let lbl = gtk_label_new(c"".as_ptr());
        gtk_label_set_xalign(lbl, 0.0);
        if ellipsize {
            gtk_label_set_ellipsize(lbl, PANGO_ELLIPSIZE_END);
            gtk_label_set_max_width_chars(lbl, 44);
        }
        add_class(lbl, class);
        set_label_text(lbl, text);
        lbl
    }
}

fn make_btn(label: &str, tip: &str, cb: extern "C" fn(*mut GtkWidget, *mut c_void)) -> *mut GtkWidget {
    let lbl = CString::new(label).unwrap_or_default();
    unsafe {
        let btn = gtk_button_new_with_label(lbl.as_ptr());
        set_tooltip(btn, tip);
        crate::connect_click(btn, cb, ptr::null_mut());
        btn
    }
}

fn take_and_dismiss_popover() -> Option<PrCiPopoverCtx> {
    let ctx = PR_CI_UI.with(|cell| cell.borrow().clone());
    if let Some(ref c) = ctx {
        if !c.popover.is_null() {
            unsafe { gtk_popover_popdown(c.popover) };
        }
    }
    crate::pane_actions::dismiss_git_popover();
    ctx
}

extern "C" fn on_open_pr_clicked(_btn: *mut GtkWidget, _data: *mut c_void) {
    let Some(c) = take_and_dismiss_popover() else {
        return;
    };
    if let Some(url) = c.pr.map(|p| p.url).filter(|u| !u.is_empty()) {
        let _ = crate::platform::spawn_desktop_opener(&url);
    }
}

extern "C" fn on_refresh_ci_clicked(_btn: *mut GtkWidget, _data: *mut c_void) {
    let Some(c) = take_and_dismiss_popover() else {
        return;
    };
    pr_ci::global_scheduler().request_refresh(&c.repo_root, &c.branch);
    let ru = pr_ci::is_ru(i18n::current_locale());
    let msg = if ru { "⏳ Обновляю статус PR и CI…" } else { "⏳ Refreshing PR and CI checks…" };
    app_state::set_footer_message(msg);
}

fn apply_pending_ci(item: PendingCiInjection) {
    let msg = match item.result {
        Ok(prompt) => {
            crate::session_ops::send_to_session(item.sid, &prompt);
            let head = if item.ru { "Отправлен лог CI PR" } else { "Sent CI log for PR" };
            format!("{head} #{}", item.pr_number)
        }
        Err(err) => format!("⚠ PR #{}: {err}", item.pr_number),
    };
    app_state::set_footer_message(&msg);
}

extern "C" fn on_ci_log_ready_idle(_data: *mut c_void) -> c_int {
    let q = PENDING_INJECTIONS.get_or_init(|| Mutex::new(VecDeque::new()));
    let items: Vec<_> = q.lock().ok().map(|mut g| g.drain(..).collect()).unwrap_or_default();
    for item in items {
        apply_pending_ci(item);
    }
    0
}

pub fn inject_failed_ci_for_session(sid: usize, repo_root: String, pr: PrCiInfo) {
    let locale = i18n::current_locale();
    app_state::set_footer_message(&format!("⏳ PR #{} CI…", pr.number));
    std::thread::spawn(move || {
        let result = pr_ci::fetch_failed_ci_log_tail(&repo_root, &pr, DEFAULT_LOG_TAIL_LINES, MAX_LOG_TAIL_BYTES)
            .map(|tail| pr_ci::format_failed_ci_prompt(&pr, pr.failed_checks.first(), &tail, locale));
        let q = PENDING_INJECTIONS.get_or_init(|| Mutex::new(VecDeque::new()));
        if let Ok(mut g) = q.lock() {
            g.push_back(PendingCiInjection { sid, result, pr_number: pr.number, ru: pr_ci::is_ru(locale) });
        }
        unsafe { g_idle_add(on_ci_log_ready_idle, ptr::null_mut()) };
    });
}

fn spawn_ci_log_fetch(repo_root: String, pr: PrCiInfo) {
    inject_failed_ci_for_session(app_state::active_session_id(), repo_root, pr);
}

extern "C" fn on_inject_ci_log_clicked(_btn: *mut GtkWidget, _data: *mut c_void) {
    let Some(c) = take_and_dismiss_popover() else {
        return;
    };
    if let Some(pr) = c.pr {
        spawn_ci_log_fetch(c.repo_root, pr);
    }
}

fn build_pr_header_row(pr: &PrCiInfo, locale: UiLocale) -> *mut GtkWidget {
    let pill = pr.to_pill_state(locale);
    unsafe {
        let row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
        let badge = make_lbl(&pill.label, "sidebar-pr-pill", false);
        add_class(badge, pill_class(pill.kind));
        gtk_box_pack_start(row, badge, 0, 0, 0);
        gtk_box_pack_start(row, make_lbl(&pr.title, "section-header", true), 1, 1, 0);
        row
    }
}

fn build_pr_actions_row(ru: bool) -> *mut GtkWidget {
    let open = make_btn(if ru { "Открыть PR" } else { "Open PR" }, if ru { "Открыть страницу PR" } else { "Open PR page" }, on_open_pr_clicked);
    let refresh = make_btn(if ru { "Обновить CI" } else { "Refresh CI" }, if ru { "Опросить gh" } else { "Poll gh" }, on_refresh_ci_clicked);
    unsafe {
        let row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
        gtk_box_pack_start(row, open, 0, 0, 0);
        gtk_box_pack_start(row, refresh, 0, 0, 0);
        row
    }
}

fn build_failed_ci_btn(ru: bool) -> *mut GtkWidget {
    let title = if ru { "Отправить лог CI агенту" } else { "Send failed CI log to agent" };
    let tip = if ru { "Вставить хвост упавшего CI в активную панель" } else { "Inject failed CI log tail into active pane" };
    let btn = make_btn(title, tip, on_inject_ci_log_clicked);
    add_class(btn, "btn-pr-ci-fix");
    btn
}

fn pack_failed_ci_controls(card: *mut GtkWidget, pr: &PrCiInfo, ru: bool) {
    if pr.failed == 0 {
        return;
    }
    let names: Vec<&str> = pr.failed_checks.iter().take(3).map(|c| c.name.as_str()).collect();
    if !names.is_empty() {
        let prefix = if ru { "Упало" } else { "Failed" };
        let lbl = make_lbl(&format!("{prefix}: {}", names.join(", ")), "conflict-badge", true);
        unsafe { gtk_box_pack_start(card, lbl, 0, 0, 0) };
    }
    unsafe { gtk_box_pack_start(card, build_failed_ci_btn(ru), 0, 1, 0) };
}

fn pack_existing_pr_card(card: *mut GtkWidget, pr: &PrCiInfo, locale: UiLocale, ru: bool) {
    let summary = make_lbl(&pr.summary_line(locale), "ssh-count", true);
    unsafe {
        gtk_box_pack_start(card, build_pr_header_row(pr, locale), 0, 1, 0);
        gtk_box_pack_start(card, summary, 0, 1, 0);
        gtk_box_pack_start(card, build_pr_actions_row(ru), 0, 1, 0);
    }
    pack_failed_ci_controls(card, pr, ru);
}

fn pack_missing_pr_card(card: *mut GtkWidget, branch: &str, ru: bool) {
    let msg = format!("PR/CI ({branch}): {}", if ru { "нет открытого PR" } else { "no open PR" });
    let btn = make_btn(if ru { "Проверить PR" } else { "Check PR" }, if ru { "Опросить gh" } else { "Poll gh" }, on_refresh_ci_clicked);
    unsafe {
        let row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
        gtk_box_pack_start(row, make_lbl(&msg, "ssh-count", true), 1, 1, 0);
        gtk_box_pack_end(row, btn, 0, 0, 0);
        gtk_box_pack_start(card, row, 0, 1, 0);
    }
}

fn store_ci_ctx(popover: *mut GtkWidget, repo_root: &str, branch: &str, info: Option<&PrCiInfo>) -> *mut GtkWidget {
    let ctx = PrCiPopoverCtx { popover, repo_root: repo_root.to_owned(), branch: branch.to_owned(), pr: info.cloned() };
    PR_CI_UI.with(|cell| *cell.borrow_mut() = Some(ctx));
    let card = unsafe { gtk_box_new(GTK_ORIENTATION_VERTICAL, 5) };
    add_class(card, "pr-ci-card");
    card
}

pub(crate) fn pack_pr_ci_card(vbox: *mut GtkWidget, popover: *mut GtkWidget, repo_root: &str, branch: &str, info: Option<&PrCiInfo>, locale: UiLocale) {
    if vbox.is_null() { return; }
    let (card, ru) = (store_ci_ctx(popover, repo_root, branch, info), pr_ci::is_ru(locale));
    match info {
        Some(pr) => pack_existing_pr_card(card, pr, locale, ru),
        None => pack_missing_pr_card(card, branch, ru),
    }
    unsafe { gtk_box_pack_start(vbox, card, 0, 1, 2) };
}

pub fn pack_git_popover_section(vbox: *mut GtkWidget, popover: *mut GtkWidget, repo_root: &str, branch: &str) {
    if !pr_ci::is_global_enabled() || !pr_ci::is_pollable_branch(branch) {
        return;
    }
    let info = pr_ci::lookup_for_repo_branch(repo_root, branch);
    pack_pr_ci_card(vbox, popover, repo_root, branch, info.as_ref(), i18n::current_locale());
}
