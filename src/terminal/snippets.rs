//! Parameterized `.akhterm-snippets` loader (`{{var:default}}`), GTK prompt, and palette actions.

use std::{collections::{HashMap, HashSet}, ffi::{c_int, c_uint, CStr, CString}, fs, path::{Path, PathBuf}, ptr};
use crate::{app_state, ffi::*, i18n::{current_locale, UiLocale}, palette::{PaletteAction, PaletteItem, PaletteKind, PaletteSource}, paths::{config_path, home_dir}, session::TermSession, session_ops};

const GTK_WIN_POS_CENTER_ON_PARENT: c_int = 4;

unsafe extern "C" {
    fn gtk_dialog_new() -> *mut GtkWidget;
    fn gtk_dialog_get_content_area(dialog: *mut GtkWidget) -> *mut GtkWidget;
    fn gtk_dialog_set_default_response(dialog: *mut GtkWidget, response_id: c_int);
    fn gtk_entry_set_activates_default(entry: *mut GtkWidget, setting: c_int);
    fn gtk_window_set_transient_for(window: *mut GtkWidget, parent: *mut GtkWidget);
    fn gtk_window_set_modal(window: *mut GtkWidget, modal: c_int);
    fn gtk_window_set_position(window: *mut GtkWidget, position: c_int);
    fn gtk_container_set_border_width(container: *mut GtkWidget, border_width: c_uint);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateVar { pub name: String, pub default: Option<String> }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnippetItem { pub title: String, pub command: String, pub description: String, pub source_label: String }

fn parse_snippet_line(raw: &str, source_label: &str) -> Option<SnippetItem> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') { return None; }
    let cols: Vec<&str> = trimmed.split('|').map(str::trim).collect();
    let (t, c, d) = match cols.as_slice() { [t, c] => (*t, *c, ""), [t, c, d, ..] => (*t, *c, *d), _ => return None };
    (!t.is_empty() && !c.is_empty()).then(|| SnippetItem { title: t.into(), command: c.into(), description: d.into(), source_label: source_label.into() })
}

pub fn parse_snippets_file(content: &str, source_label: &str) -> Vec<SnippetItem> {
    let mut items = Vec::new();
    for line in content.lines() {
        if let Some(item) = parse_snippet_line(line, source_label) { items.push(item); }
    }
    items
}

fn parse_var_spec(raw: &str) -> Option<TemplateVar> {
    let inner = raw.trim();
    if inner.is_empty() { return None; }
    let (name, default) = match inner.split_once(':') { Some((n, d)) => (n.trim(), Some(d.trim().to_owned())), None => (inner, None) };
    (!name.is_empty()).then(|| TemplateVar { name: name.to_owned(), default })
}

pub fn extract_template_vars(cmd: &str) -> Vec<TemplateVar> {
    let (mut vars, mut seen, mut cursor) = (Vec::new(), HashSet::new(), 0usize);
    while let Some(rel) = cmd[cursor..].find("{{") {
        let start = cursor + rel + 2;
        let Some(end_rel) = cmd[start..].find("}}") else { break; };
        if let Some(var) = parse_var_spec(&cmd[start..start + end_rel]) {
            if seen.insert(var.name.to_ascii_lowercase()) { vars.push(var); }
        }
        cursor = start + end_rel + 2;
    }
    vars
}

fn resolve_var_value<'a>(spec: &'a str, values: &'a HashMap<String, String>) -> &'a str {
    let (name, default) = match spec.trim().split_once(':') { Some((n, d)) => (n.trim(), d.trim()), None => (spec.trim(), "") };
    let val = values.get(name).map(String::as_str);
    val.filter(|s| !s.is_empty()).unwrap_or(default)
}

pub fn render_template(cmd: &str, values: &HashMap<String, String>) -> String {
    let (mut out, mut cursor) = (String::with_capacity(cmd.len()), 0usize);
    while let Some(rel) = cmd[cursor..].find("{{") {
        let start = cursor + rel;
        out.push_str(&cmd[cursor..start]);
        let Some(end_rel) = cmd[start + 2..].find("}}") else { out.push_str(&cmd[start..]); return out; };
        out.push_str(resolve_var_value(&cmd[start + 2..start + 2 + end_rel], values));
        cursor = start + 2 + end_rel + 2;
    }
    out.push_str(&cmd[cursor..]);
    out
}

fn collect_from_file(path: &Path, label: &str, seen: &mut HashSet<String>, out: &mut Vec<SnippetItem>) {
    let Ok(raw) = fs::read_to_string(path) else { return; };
    for item in parse_snippets_file(&raw, label) {
        if seen.insert(item.title.to_ascii_lowercase()) { out.push(item); }
    }
}

pub fn discover_snippets(local_dirs: &[PathBuf], config_dir: &Path, home_dir: &Path) -> Vec<SnippetItem> {
    let (mut out, mut seen) = (Vec::new(), HashSet::new());
    for dir in local_dirs {
        collect_from_file(&dir.join(".akhterm-snippets"), "repo", &mut seen, &mut out);
        collect_from_file(&dir.join(".akhterm").join("snippets.conf"), "repo", &mut seen, &mut out);
    }
    collect_from_file(&config_dir.join("snippets.conf"), "global", &mut seen, &mut out);
    collect_from_file(&home_dir.join(".akhterm-snippets"), "home", &mut seen, &mut out);
    out
}

fn make_lbl(text: &str, cls: &str) -> *mut GtkWidget {
    unsafe {
        let lbl = gtk_label_new(CString::new(text).unwrap_or_default().as_ptr());
        gtk_label_set_xalign(lbl, 0.0);
        gtk_label_set_line_wrap(lbl, 1);
        gtk_label_set_line_wrap_mode(lbl, PANGO_WRAP_WORD_CHAR);
        gtk_label_set_max_width_chars(lbl.cast(), 64);
        add_class(lbl, cls);
        lbl
    }
}

fn make_var_entry(var: &TemplateVar) -> *mut GtkWidget {
    unsafe {
        let entry = gtk_entry_new();
        gtk_entry_set_activates_default(entry, 1);
        if let Some(def) = &var.default {
            let c = CString::new(def.as_str()).unwrap_or_default();
            gtk_entry_set_text(entry, c.as_ptr());
            gtk_entry_set_placeholder_text(entry, c.as_ptr());
        }
        entry
    }
}

fn add_snippet_dialog_buttons(dlg: *mut GtkWidget, locale: UiLocale) {
    let (cancel, run) = if locale == UiLocale::Ru { ("Отмена", "Выполнить") } else { ("Cancel", "Run") };
    unsafe {
        let c_btn = gtk_dialog_add_button(dlg, CString::new(cancel).unwrap_or_default().as_ptr(), GTK_RESPONSE_CANCEL);
        let r_btn = gtk_dialog_add_button(dlg, CString::new(run).unwrap_or_default().as_ptr(), GTK_RESPONSE_ACCEPT);
        add_class(c_btn, "settings-preset-btn");
        add_class(r_btn, "btn-ready");
        gtk_dialog_set_default_response(dlg, GTK_RESPONSE_ACCEPT);
    }
}

fn configure_snippet_dialog(dlg: *mut GtkWidget, parent: *mut GtkWidget, title: &str, locale: UiLocale) {
    unsafe {
        gtk_window_set_title(dlg as *mut GtkWindow, CString::new(title).unwrap_or_default().as_ptr());
        gtk_window_set_default_size(dlg as *mut GtkWindow, 460, 180);
        add_class(dlg, "settings-dialog");
        if !parent.is_null() { gtk_window_set_transient_for(dlg, parent); gtk_window_set_position(dlg, GTK_WIN_POS_CENTER_ON_PARENT); }
        gtk_window_set_modal(dlg, 1);
    }
    add_snippet_dialog_buttons(dlg, locale);
}

fn append_snippet_inputs(card: *mut GtkWidget, vars: &[TemplateVar]) -> Vec<(String, *mut GtkWidget)> {
    let mut inputs = Vec::with_capacity(vars.len());
    for var in vars {
        unsafe { gtk_box_pack_start(card, make_lbl(&var.name, "settings-row-title"), 0, 0, 0); }
        let entry = make_var_entry(var);
        unsafe { gtk_box_pack_start(card, entry, 0, 0, 0); }
        inputs.push((var.name.clone(), entry));
    }
    inputs
}

pub fn build_snippet_prompt_dialog(
    parent: *mut GtkWidget, title: &str, command: &str, vars: &[TemplateVar], locale: UiLocale,
) -> (*mut GtkWidget, Vec<(String, *mut GtkWidget)>) {
    unsafe {
        let dlg = gtk_dialog_new();
        configure_snippet_dialog(dlg, parent, title, locale);
        let card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
        add_class(card, "dialog-card");
        gtk_container_set_border_width(card, 12);
        gtk_box_pack_start(card, make_lbl(command, "dialog-subtitle"), 0, 0, 0);
        let inputs = append_snippet_inputs(card, vars);
        gtk_box_pack_start(gtk_dialog_get_content_area(dlg), card, 1, 1, 0);
        gtk_widget_show_all(dlg);
        (dlg, inputs)
    }
}

fn read_prompt_values(inputs: &[(String, *mut GtkWidget)]) -> HashMap<String, String> {
    let mut values = HashMap::new();
    for (name, entry) in inputs {
        let ptr = unsafe { gtk_entry_get_text(*entry) };
        if !ptr.is_null() { values.insert(name.clone(), unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() }); }
    }
    values
}

pub fn run_snippet_for_active(title: &str, command: &str) {
    let vars = extract_template_vars(command);
    if vars.is_empty() { session_ops::send_to_active(command); return; }
    let parent = app_state::with_app(|a| a.win).unwrap_or(ptr::null_mut());
    let (dlg, inputs) = build_snippet_prompt_dialog(parent, title, command, &vars, current_locale());
    let resp = unsafe { gtk_dialog_run(dlg) };
    let values = read_prompt_values(&inputs);
    unsafe { gtk_widget_destroy(dlg) };
    if resp == GTK_RESPONSE_ACCEPT { session_ops::send_to_active(&render_template(command, &values)); }
}

fn any_pane_recording(sessions: &[TermSession]) -> bool {
    let mut vtes = Vec::new();
    for s in sessions {
        s.panes.collect_vtes(s.vte, &mut vtes);
    }
    vtes.into_iter().any(|w| crate::cast_recorder::is_recording(w as usize))
}

fn collect_snippet_dirs(src: &PaletteSource<'_>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(git) = src.active_git { dirs.push(PathBuf::from(&git.root)); }
    for dir in src.sessions.iter().filter_map(TermSession::active_local_cwd).map(PathBuf::from) {
        if !dirs.contains(&dir) { dirs.push(dir); }
    }
    dirs
}

fn push_snippet_entries(src: &PaletteSource<'_>, out: &mut Vec<PaletteItem>) {
    let cfg_path = config_path();
    let cfg_dir = cfg_path.parent().unwrap_or_else(|| Path::new("."));
    for sn in discover_snippets(&collect_snippet_dirs(src), cfg_dir, Path::new(&home_dir())) {
        let detail = if sn.description.is_empty() { format!("[{}] {}", sn.source_label, sn.command) } else { format!("[{}] {} · {}", sn.source_label, sn.description, sn.command) };
        let keywords = format!("snippet шаблон {} {}", sn.title, sn.command);
        let action = PaletteAction::RunSnippet { title: sn.title.clone(), command: sn.command };
        out.push(PaletteItem { kind: PaletteKind::Profile, title: sn.title, detail, keywords, action });
    }
}

fn recording_palette_item(sessions: &[TermSession], ru: bool) -> PaletteItem {
    let rec_title = match (any_pane_recording(sessions), ru) {
        (true, true) => "⏹ Остановить запись сессии (.cast)", (true, false) => "⏹ Stop session recording (.cast)",
        (false, true) => "⏺ Запись сессии (.cast)", (false, false) => "⏺ Record session (.cast)",
    };
    PaletteItem { kind: PaletteKind::Settings, title: rec_title.into(), detail: "asciicast v2".into(), keywords: "record cast asciinema asciicast запись видео".into(), action: PaletteAction::ToggleCastRecording }
}

pub fn push_palette_items(src: &PaletteSource<'_>, locale: UiLocale, out: &mut Vec<PaletteItem>) {
    let ru = locale == UiLocale::Ru;
    out.push(recording_palette_item(src.sessions, ru));
    let sync_title = if ru { "⇄ Синхронный ввод в сплитах (Ctrl+Shift+I)" } else { "⇄ Synchronized split input (Ctrl+Shift+I)" };
    out.push(PaletteItem { kind: PaletteKind::Settings, title: sync_title.into(), detail: "Ctrl+Shift+I".into(), keywords: "sync mirror broadcast split input ввод сплит".into(), action: PaletteAction::ToggleSyncInput });
    push_snippet_entries(src, out);
}

pub fn try_execute_palette_action(action: &PaletteAction) -> bool {
    match action {
        PaletteAction::ToggleCastRecording => { crate::cast_recorder::toggle_for_active(); true }
        PaletteAction::ToggleSyncInput => { crate::sync_input::toggle_for_active(); true }
        PaletteAction::RunSnippet { title, command } => { run_snippet_for_active(title, command); true }
        _ => false,
    }
}

#[cfg(test)]
#[path = "snippets_tests.rs"]
mod tests;
