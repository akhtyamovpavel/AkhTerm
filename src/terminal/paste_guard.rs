//! Paste-Guard: detects dangerous multi-line / auto-executing clipboard pastes and prompts before VTE paste.

use std::{ffi::{c_int, CString}, ptr};
use crate::{app_state, clipboard_paste::take_glib_string, ffi::*, i18n::{current_locale, UiLocale}};

const GTK_WIN_POS_CENTER_ON_PARENT: c_int = 4;
const PREVIEW_MAX_LINES: usize = 8;
const PREVIEW_MAX_CHARS: usize = 600;

unsafe extern "C" {
    fn gtk_dialog_new() -> *mut GtkWidget;
    fn gtk_dialog_get_content_area(dialog: *mut GtkWidget) -> *mut GtkWidget;
    fn gtk_dialog_set_default_response(dialog: *mut GtkWidget, response_id: c_int);
    fn gtk_window_set_transient_for(window: *mut GtkWidget, parent: *mut GtkWidget);
    fn gtk_window_set_modal(window: *mut GtkWidget, modal: c_int);
    fn gtk_window_set_position(window: *mut GtkWidget, position: c_int);
    fn gtk_widget_set_margin_start(widget: *mut GtkWidget, margin: c_int);
    fn gtk_widget_set_margin_end(widget: *mut GtkWidget, margin: c_int);
    fn gtk_widget_set_margin_top(widget: *mut GtkWidget, margin: c_int);
    fn gtk_widget_set_margin_bottom(widget: *mut GtkWidget, margin: c_int);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteDangerKind { PrivilegeEscalation, DestructiveRemove, PipeToShell, DiskOrPermDanger, ForceGitOrEval }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasteRisk { pub reasons: Vec<PasteDangerKind>, pub line_count: usize, pub redacted_preview: String }
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasteAssessment { Safe, Dangerous(PasteRisk) }

impl PasteDangerKind {
    pub fn label(self, locale: UiLocale) -> &'static str {
        match (self, locale == UiLocale::Ru) {
            (Self::PrivilegeEscalation, true) => "Повышение привилегий (sudo/doas)",
            (Self::PrivilegeEscalation, false) => "Privilege escalation (sudo/doas)",
            (Self::DestructiveRemove, true) => "Удаление файлов (rm -rf)",
            (Self::DestructiveRemove, false) => "Destructive removal (rm -rf)",
            (Self::PipeToShell, true) => "Конвейер в оболочку (| sh/bash)",
            (Self::PipeToShell, false) => "Pipe into shell (| sh/bash)",
            (Self::DiskOrPermDanger, true) => "Опасная операция с диском/правами",
            (Self::DiskOrPermDanger, false) => "Disk or permission hazard",
            (Self::ForceGitOrEval, true) => "Force-операция git или eval",
            (Self::ForceGitOrEval, false) => "Force git operation or eval",
        }
    }
}

fn has_command_token(low: &str, token: &str) -> bool {
    let (bytes, mut start) = (low.as_bytes(), 0usize);
    while let Some(rel) = low[start..].find(token) {
        let pos = start + rel;
        if pos == 0 || matches!(bytes[pos - 1], b' ' | b'\t' | b';' | b'&' | b'|' | b'(') {
            return true;
        }
        start = pos + token.len();
    }
    false
}

fn pipe_target_is_shell(cmd: &str) -> bool {
    let first = cmd.split_whitespace().next().unwrap_or("");
    if matches!(first, "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish") {
        return true;
    }
    let Some(rest) = cmd.strip_prefix("sudo ") else { return false; };
    let second = rest.trim_start().split_whitespace().next().unwrap_or("");
    matches!(second, "sh" | "bash" | "zsh" | "dash")
}

fn is_pipe_to_shell(low: &str) -> bool {
    for part in low.split('|').skip(1) {
        if pipe_target_is_shell(part.trim_start()) {
            return true;
        }
    }
    false
}

fn push_reason(out: &mut Vec<PasteDangerKind>, kind: PasteDangerKind) {
    let present = out.contains(&kind);
    if !present {
        out.push(kind);
    }
}

fn is_destructive_rm(low: &str) -> bool {
    if !has_command_token(low, "rm ") {
        return false;
    }
    let flags = [" -rf", " -fr", "--no-preserve-root", "rm -r /"];
    flags.iter().any(|f| low.contains(f)) || (low.contains(" -r ") && low.contains(" -f "))
}

fn scan_exec_risks(low: &str, out: &mut Vec<PasteDangerKind>) {
    if ["sudo ", "doas ", "pkexec ", "su -"].iter().any(|t| has_command_token(low, t)) {
        push_reason(out, PasteDangerKind::PrivilegeEscalation);
    }
    if is_destructive_rm(low) {
        push_reason(out, PasteDangerKind::DestructiveRemove);
    }
    if is_pipe_to_shell(low) {
        push_reason(out, PasteDangerKind::PipeToShell);
    }
}

fn scan_system_risks(low: &str, out: &mut Vec<PasteDangerKind>) {
    let disk = ["mkfs.", "dd if=", "chmod -r 777", "chmod 777 /", "> /dev/sd", "> /dev/nvme", ":(){"];
    if disk.iter().any(|p| low.contains(p)) {
        push_reason(out, PasteDangerKind::DiskOrPermDanger);
    }
    let force = ["git push --force", "git push -f", "git reset --hard", "eval $(", "eval \""];
    if force.iter().any(|p| low.contains(p)) {
        push_reason(out, PasteDangerKind::ForceGitOrEval);
    }
}

fn build_redacted_preview(text: &str) -> String {
    let lines: Vec<&str> = text.lines().take(PREVIEW_MAX_LINES).collect();
    let scrubbed = crate::secret_redact::redact_secrets(&lines.join("\n")).text;
    if scrubbed.chars().count() <= PREVIEW_MAX_CHARS {
        return scrubbed;
    }
    let head: String = scrubbed.chars().take(PREVIEW_MAX_CHARS.saturating_sub(1)).collect();
    format!("{head}…")
}

pub fn assess_paste(text: &str) -> PasteAssessment {
    if !text.contains('\n') && !text.contains('\r') {
        return PasteAssessment::Safe;
    }
    let mut reasons = Vec::new();
    for trimmed in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let low = trimmed.to_ascii_lowercase();
        scan_exec_risks(&low, &mut reasons);
        scan_system_risks(&low, &mut reasons);
    }
    if reasons.is_empty() { return PasteAssessment::Safe; }
    PasteAssessment::Dangerous(PasteRisk { reasons, line_count: text.lines().count().max(1), redacted_preview: build_redacted_preview(text) })
}

pub fn format_risk_summary(risk: &PasteRisk, locale: UiLocale) -> String {
    let labels: Vec<&str> = risk.reasons.iter().map(|r| r.label(locale)).collect();
    let joined = labels.join(", ");
    let prefix = if locale == UiLocale::Ru { "Строк" } else { "Lines" };
    format!("{prefix}: {} · {joined}", risk.line_count)
}

fn make_wrapped_label(text: &str, class_name: &str, max_chars: c_int) -> *mut GtkWidget {
    let c = CString::new(text).unwrap_or_default();
    unsafe {
        let lbl = gtk_label_new(c.as_ptr());
        gtk_label_set_xalign(lbl, 0.0);
        gtk_label_set_line_wrap(lbl, 1);
        gtk_label_set_line_wrap_mode(lbl, PANGO_WRAP_WORD_CHAR);
        gtk_label_set_max_width_chars(lbl.cast(), max_chars);
        add_class(lbl, class_name);
        lbl
    }
}

fn configure_guard_dialog(dlg: *mut GtkWidget, parent: *mut GtkWidget, title: &str) {
    unsafe {
        gtk_window_set_title(dlg as *mut GtkWindow, CString::new(title).unwrap_or_default().as_ptr());
        gtk_window_set_default_size(dlg as *mut GtkWindow, 520, 260);
        add_class(dlg, "settings-dialog");
        if !parent.is_null() {
            gtk_window_set_transient_for(dlg, parent);
            gtk_window_set_position(dlg, GTK_WIN_POS_CENTER_ON_PARENT);
        }
        gtk_window_set_modal(dlg, 1);
    }
}

fn dialog_copy(locale: UiLocale) -> (&'static str, &'static str, &'static str, &'static str) {
    if locale == UiLocale::Ru {
        ("🛡 Paste-Guard: опасная вставка", "Буфер содержит потенциально опасные команды с переносом строки.", "Отмена", "Всё равно вставить")
    } else {
        ("🛡 Paste-Guard: dangerous paste", "Clipboard contains potentially risky commands with newlines.", "Cancel", "Paste anyway")
    }
}

fn add_guard_buttons(dlg: *mut GtkWidget, cancel_lbl: &str, paste_lbl: &str) -> (*mut GtkWidget, *mut GtkWidget) {
    unsafe {
        let cancel_btn = gtk_dialog_add_button(dlg, CString::new(cancel_lbl).unwrap_or_default().as_ptr(), GTK_RESPONSE_CANCEL);
        let accept_btn = gtk_dialog_add_button(dlg, CString::new(paste_lbl).unwrap_or_default().as_ptr(), GTK_RESPONSE_ACCEPT);
        add_class(cancel_btn, "settings-preset-btn");
        add_class(accept_btn, "btn-mi-c");
        gtk_dialog_set_default_response(dlg, GTK_RESPONSE_CANCEL);
        (cancel_btn, accept_btn)
    }
}

pub fn build_paste_guard_dialog(
    parent: *mut GtkWidget, risk: &PasteRisk, locale: UiLocale,
) -> (*mut GtkWidget, *mut GtkWidget, *mut GtkWidget) {
    let (title, subtitle, cancel_lbl, paste_lbl) = dialog_copy(locale);
    unsafe {
        let dlg = gtk_dialog_new();
        configure_guard_dialog(dlg, parent, title);
        let (cancel_btn, accept_btn) = add_guard_buttons(dlg, cancel_lbl, paste_lbl);
        populate_guard_body(gtk_dialog_get_content_area(dlg), subtitle, risk, locale);
        gtk_widget_show_all(dlg);
        (dlg, cancel_btn, accept_btn)
    }
}

fn make_preview_scroll(preview: *mut GtkWidget) -> *mut GtkWidget {
    unsafe {
        let scroll = gtk_scrolled_window_new(ptr::null_mut(), ptr::null_mut());
        gtk_scrolled_window_set_policy(scroll, GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
        gtk_scrolled_window_set_min_content_width(scroll, 460);
        gtk_scrolled_window_set_max_content_height(scroll, 180);
        gtk_scrolled_window_set_propagate_natural_height(scroll, 1);
        gtk_container_add(scroll, preview);
        scroll
    }
}

fn populate_guard_body(area: *mut GtkWidget, subtitle: &str, risk: &PasteRisk, locale: UiLocale) {
    unsafe {
        let card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
        add_class(card, "dialog-card");
        for side in [gtk_widget_set_margin_start, gtk_widget_set_margin_end, gtk_widget_set_margin_top, gtk_widget_set_margin_bottom] {
            side(card, 12);
        }
        gtk_box_pack_start(card, make_wrapped_label(subtitle, "dialog-subtitle", 68), 0, 0, 0);
        gtk_box_pack_start(card, make_wrapped_label(&format_risk_summary(risk, locale), "dialog-title", 68), 0, 0, 0);
        let preview = make_wrapped_label(&risk.redacted_preview, "settings-row-hint", 72);
        gtk_box_pack_start(card, make_preview_scroll(preview), 1, 1, 0);
        gtk_box_pack_start(area, card, 1, 1, 0);
    }
}

fn read_clipboard_text_sync() -> Option<String> {
    let clip = unsafe { gtk_clipboard_get(GDK_SELECTION_CLIPBOARD) };
    if clip.is_null() {
        return None;
    }
    let ptr = unsafe { gtk_clipboard_wait_for_text(clip) };
    take_glib_string(ptr)
}

pub fn paste_clipboard_guarded(vte: *mut GtkWidget, footer: *mut GtkWidget) {
    if vte.is_null() {
        return;
    }
    if crate::budget_guard::current_config().paste_guard_enabled {
        if let Some(PasteAssessment::Dangerous(risk)) = read_clipboard_text_sync().as_deref().map(assess_paste) {
            confirm_or_cancel_paste(vte, footer, &risk);
            return;
        }
    }
    unsafe { vte_terminal_paste_clipboard(vte) };
}

fn confirm_or_cancel_paste(vte: *mut GtkWidget, footer: *mut GtkWidget, risk: &PasteRisk) {
    let parent = app_state::with_app(|a| a.win).unwrap_or(ptr::null_mut());
    let locale = current_locale();
    let (dlg, _, _) = build_paste_guard_dialog(parent, risk, locale);
    let resp = unsafe { gtk_dialog_run(dlg) };
    unsafe { gtk_widget_destroy(dlg) };
    if resp == GTK_RESPONSE_ACCEPT {
        unsafe { vte_terminal_paste_clipboard(vte) };
    } else if !footer.is_null() {
        let msg = if locale == UiLocale::Ru { "🛡 Вставка отменена (Paste-Guard)" } else { "🛡 Paste cancelled (Paste-Guard)" };
        set_label_text(footer, msg);
    }
}

#[cfg(test)]
#[path = "paste_guard_tests.rs"]
mod tests;
