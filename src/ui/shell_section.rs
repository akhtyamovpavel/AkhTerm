//! Compact Shell Integration (OSC 7 / OSC 133) installer card in Settings.

use std::{ffi::{c_void, CString}, path::PathBuf, rc::Rc};
use crate::ffi::*;
use crate::shell_integration::{inspect_all_shells, install_all_shells, install_shell, uninstall_shell, ShellInstallStatus, ShellTarget};
use crate::ui_text;

struct ShellRowWidgets { target: ShellTarget, status_lbl: *mut GtkWidget, install_btn: *mut GtkWidget, remove_btn: *mut GtkWidget }
struct ShellSectionState { root: *mut GtkWidget, title_lbl: *mut GtkWidget, subtitle_lbl: *mut GtkWidget, install_all_btn: *mut GtkWidget, feedback_lbl: *mut GtkWidget, rows: Vec<ShellRowWidgets>, home_dir: PathBuf }

#[derive(Clone)]
pub(crate) struct ShellSection { state: Rc<ShellSectionState> }

impl ShellSection {
    pub(crate) fn widget(&self) -> *mut GtkWidget {
        self.state.root
    }

    pub(crate) fn refresh_labels(&self) {
        refresh_section(&self.state);
    }
}

fn pick<'a>(ru: &'a str, en: &'a str) -> &'a str {
    let loc = crate::i18n::current_locale();
    let use_ru = loc == crate::i18n::UiLocale::Ru || (loc == crate::i18n::UiLocale::Auto && ui_text::locale_is_ru());
    if use_ru { ru } else { en }
}

fn make_lbl(text: &str, class_name: &str, wrap: bool) -> *mut GtkWidget {
    unsafe {
        let lbl = gtk_label_new(c"".as_ptr());
        gtk_widget_set_halign(lbl, GTK_ALIGN_START);
        if wrap { gtk_label_set_line_wrap(lbl, 1); }
        add_class(lbl, class_name);
        set_label_text(lbl, text);
        lbl
    }
}

fn build_target_row(target: ShellTarget) -> (*mut GtkWidget, ShellRowWidgets) {
    let row = unsafe { gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8) };
    let name_lbl = make_lbl(target.label(), "settings-row-title", false);
    let status_lbl = make_lbl("", "settings-row-hint", false);
    let install_btn = make_preset_btn(pick("Установить", "Install"));
    let remove_btn = make_preset_btn(pick("Удалить", "Remove"));
    unsafe {
        gtk_box_pack_start(row, name_lbl, 0, 0, 0);
        gtk_box_pack_start(row, status_lbl, 1, 1, 4);
        gtk_box_pack_end(row, remove_btn, 0, 0, 0);
        gtk_box_pack_end(row, install_btn, 0, 0, 0);
    }
    (row, ShellRowWidgets { target, status_lbl, install_btn, remove_btn })
}

fn make_preset_btn(label: &str) -> *mut GtkWidget {
    let c = CString::new(label).unwrap_or_default();
    let btn = unsafe { gtk_button_new_with_label(c.as_ptr()) };
    add_class(btn, "settings-preset-btn");
    btn
}

fn build_header() -> (*mut GtkWidget, *mut GtkWidget, *mut GtkWidget) {
    let hdr = unsafe { gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8) };
    let title_lbl = make_lbl(pick("Интеграция с оболочкой", "Shell Integration"), "settings-row-title", false);
    let install_all_btn = make_preset_btn(pick("Установить все", "Install All"));
    unsafe {
        gtk_box_pack_start(hdr, title_lbl, 1, 1, 0);
        gtk_box_pack_end(hdr, install_all_btn, 0, 0, 0);
    }
    (hdr, title_lbl, install_all_btn)
}

fn build_all_rows(root: *mut GtkWidget) -> Vec<ShellRowWidgets> {
    let mut rows = Vec::with_capacity(3);
    for target in ShellTarget::ALL {
        let (row_box, rw) = build_target_row(target);
        unsafe { gtk_box_pack_start(root, row_box, 0, 0, 0) };
        rows.push(rw);
    }
    rows
}

pub(crate) fn build_shell_section(home_dir: PathBuf) -> ShellSection {
    let root = unsafe { gtk_box_new(GTK_ORIENTATION_VERTICAL, 6) };
    add_class(root, "settings-card");
    let (hdr, title_lbl, install_all_btn) = build_header();
    let subtitle_lbl = make_lbl("", "settings-row-hint", true);
    let feedback_lbl = make_lbl("", "settings-row-hint", true);
    unsafe { gtk_box_pack_start(root, hdr, 0, 0, 0); gtk_box_pack_start(root, subtitle_lbl, 0, 0, 0); }
    let rows = build_all_rows(root);
    unsafe { gtk_box_pack_start(root, feedback_lbl, 0, 0, 0) };
    let state = Rc::new(ShellSectionState { root, title_lbl, subtitle_lbl, install_all_btn, feedback_lbl, rows, home_dir });
    connect_signals(&state);
    refresh_section(&state);
    ShellSection { state }
}

fn refresh_row(row: &ShellRowWidgets, status: ShellInstallStatus) {
    let status_lbl = match status {
        ShellInstallStatus::Installed => ui_text::settings_hooks_installed(),
        ShellInstallStatus::NotInstalled => ui_text::settings_hooks_not_installed(),
        ShellInstallStatus::Outdated => ui_text::settings_hooks_outdated(),
    };
    let install_lbl = if status == ShellInstallStatus::Outdated { ui_text::settings_hooks_update() } else { ui_text::settings_hooks_install() };
    set_label_text(row.status_lbl, status_lbl.to_str().unwrap_or_default());
    unsafe {
        gtk_button_set_label(row.install_btn, install_lbl.as_ptr());
        gtk_button_set_label(row.remove_btn, ui_text::settings_hooks_remove().as_ptr());
        gtk_widget_set_sensitive(row.remove_btn, i32::from(status != ShellInstallStatus::NotInstalled));
    }
}

fn refresh_section(state: &ShellSectionState) {
    set_label_text(state.title_lbl, pick("Интеграция с оболочкой (OSC 7 / 133)", "Shell Integration (OSC 7 / 133)"));
    set_label_text(state.subtitle_lbl, pick("Скрипты Bash, Zsh и Fish для меток команд, каталога вкладки и уведомлений", "Bash, Zsh, and Fish snippets for command marks, cwd tracking, and alerts"));
    let all_c = CString::new(pick("Установить все", "Install All")).unwrap_or_default();
    unsafe { gtk_button_set_label(state.install_all_btn, all_c.as_ptr()) };
    for (row, (_, status)) in state.rows.iter().zip(inspect_all_shells(&state.home_dir)) {
        refresh_row(row, status);
    }
}

struct ShellPayload { state: Rc<ShellSectionState>, target: ShellTarget, install: bool }

fn connect_row_btn(btn: *mut GtkWidget, state: &Rc<ShellSectionState>, target: ShellTarget, install: bool) {
    let payload = Box::into_raw(Box::new(ShellPayload { state: Rc::clone(state), target, install }));
    unsafe {
        g_signal_connect_data(btn.cast(), c"clicked".as_ptr(), on_row_action as *const c_void, payload.cast(), drop_shell_payload as *const c_void, 0);
    }
}

fn connect_signals(state: &Rc<ShellSectionState>) {
    let all_ptr = Rc::into_raw(Rc::clone(state)) as *mut c_void;
    unsafe {
        g_signal_connect_data(state.install_all_btn.cast(), c"clicked".as_ptr(), on_install_all_clicked as *const c_void, all_ptr, drop_rc_state as *const c_void, 0);
    }
    for row in &state.rows {
        connect_row_btn(row.install_btn, state, row.target, true);
        connect_row_btn(row.remove_btn, state, row.target, false);
    }
}

extern "C" fn on_row_action(_btn: *mut GtkWidget, data: *mut c_void) {
    if data.is_null() { return; }
    let p = unsafe { &*(data as *const ShellPayload) };
    let res = if p.install { install_shell(&p.state.home_dir, p.target) } else { uninstall_shell(&p.state.home_dir, p.target) };
    set_label_text(p.state.feedback_lbl, &res.map_or_else(|e| e, |r| r.detail));
    refresh_section(&p.state);
}

extern "C" fn on_install_all_clicked(_btn: *mut GtkWidget, data: *mut c_void) {
    if data.is_null() { return; }
    let state = unsafe { &*(data as *const ShellSectionState) };
    let msg = match install_all_shells(&state.home_dir) {
        Ok(reports) => format!("{} ({}/3)", ui_text::settings_hooks_installed().to_str().unwrap_or_default(), reports.iter().filter(|r| r.changed).count()),
        Err(err) => err,
    };
    set_label_text(state.feedback_lbl, &msg);
    refresh_section(state);
}

extern "C" fn drop_shell_payload(data: *mut c_void, _closure: *mut c_void) {
    if !data.is_null() {
        unsafe { drop(Box::from_raw(data as *mut ShellPayload)) };
    }
}

extern "C" fn drop_rc_state(data: *mut c_void, _closure: *mut c_void) {
    if !data.is_null() {
        unsafe { drop(Rc::from_raw(data as *const ShellSectionState)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;
    use crate::i18n::{set_locale, with_locale_lock, UiLocale};
    use crate::proc_radar::tests::{pump_gtk_events, with_headless_gtk};

    fn lbl_text(lbl: *mut GtkWidget) -> String {
        unsafe { CStr::from_ptr(gtk_label_get_text(lbl)).to_string_lossy().into_owned() }
    }

    fn drive_shell_ui(sec: &ShellSection) {
        assert_eq!(lbl_text(sec.state.rows[0].status_lbl), "Not installed");
        unsafe { gtk_button_clicked(sec.state.install_all_btn) };
        pump_gtk_events();
        for row in &sec.state.rows {
            assert_eq!(lbl_text(row.status_lbl), "Installed");
        }
        unsafe { gtk_button_clicked(sec.state.rows[1].remove_btn) };
        pump_gtk_events();
        assert_eq!(lbl_text(sec.state.rows[1].status_lbl), "Not installed");
    }

    #[test]
    fn shell_section_installs_removes_and_switches_ru_en_in_headless_gtk() {
        with_locale_lock(|| {
            set_locale(UiLocale::En);
            let home = std::env::temp_dir().join(format!("akhterm-shell-ui-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            with_headless_gtk(|| {
                let sec = build_shell_section(home.clone());
                drive_shell_ui(&sec);
                set_locale(UiLocale::Ru);
                sec.refresh_labels();
                assert!(lbl_text(sec.state.title_lbl).contains("оболочкой"));
                unsafe { gtk_widget_destroy(sec.widget()) };
                pump_gtk_events();
            });
            set_locale(UiLocale::Auto);
            let _ = std::fs::remove_dir_all(&home);
        });
    }
}
