//! Topbar Shield pill and Hypervisor audit/override popover for Ring-0 Agent Hypervisor (M4).

use std::cell::RefCell;
use std::ffi::{c_void, CString};
use std::ptr;
use std::time::Duration;

use crate::autopilot;
use crate::ffi::*;
use crate::i18n::{current_locale, UiLocale};
use crate::palette::{PaletteAction, PaletteItem, PaletteKind};
use crate::paths::shorten_home;
use crate::policy_engine::{self, PolicyAction};
use crate::{app_state, session_migrate};

#[derive(Clone, Copy)]
struct HudWidgets {
    btn: *mut GtkWidget,
    pop: *mut GtkWidget,
    body_lbl: *mut GtkWidget,
    override_btn: *mut GtkWidget,
    migrate_btn: *mut GtkWidget,
}

thread_local! {
    static HUD: RefCell<Option<HudWidgets>> = const { RefCell::new(None) };
}

pub fn format_pill_label(blocked: u64, warned: u64, handled: u64, leases: usize) -> String {
    let total = blocked.saturating_add(warned).saturating_add(handled);
    if total > 0 {
        format!("🛡 {total}")
    } else if leases > 0 {
        format!("🛡 {leases}L")
    } else {
        "🛡".to_owned()
    }
}

fn hud_tooltip(locale: UiLocale) -> &'static str {
    if locale == UiLocale::Ru {
        "Гипервизор агентов: политики, лизы файлов, автопилот и аудит"
    } else {
        "Agent Hypervisor: policies, file leases, autopilot, and audit"
    }
}

fn format_hud_summary_lines(locale: UiLocale) -> Vec<String> {
    let p = policy_engine::stats_snapshot();
    let a = autopilot::stats_snapshot();
    let m = session_migrate::lineage_snapshot().len();
    if locale == UiLocale::Ru {
        vec![
            format!("Политики: проверок {} · блоков {} · предупр. {} · лизов {}", p.checked, p.blocked, p.warned, p.active_leases),
            format!("Автопилот: обработано {} · авто-CI {} · авто-чекп. {} · тихих {}", a.handled_by_hypervisor, a.auto_ci_injections, a.auto_checkpoints, a.suppressed_alerts),
            format!("Миграций сессий (Ctrl+Shift+M): {m}"),
        ]
    } else {
        vec![
            format!("Policy: checked {} · blocked {} · warned {} · leases {}", p.checked, p.blocked, p.warned, p.active_leases),
            format!("Autopilot: handled {} · auto-CI {} · auto-cp {} · muted {}", a.handled_by_hypervisor, a.auto_ci_injections, a.auto_checkpoints, a.suppressed_alerts),
            format!("Session migrations (Ctrl+Shift+M): {m}"),
        ]
    }
}

fn append_leases_section(lines: &mut Vec<String>, locale: UiLocale) {
    let leases = policy_engine::leases_snapshot();
    if leases.is_empty() {
        return;
    }
    lines.push(if locale == UiLocale::Ru { "\nАктивные лизы файлов:".into() } else { "\nActive file leases:".into() });
    for (path, lease) in leases.iter().take(6) {
        lines.push(format!("· {} · {} (#{})", shorten_home(&path.to_string_lossy()), lease.agent, lease.pane_id));
    }
}

fn append_audit_section(lines: &mut Vec<String>, locale: UiLocale) {
    let audit = policy_engine::audit_snapshot();
    if audit.is_empty() {
        lines.push(if locale == UiLocale::Ru { "\nСрабатываний пока нет.".into() } else { "\nNo interventions recorded yet.".into() });
        return;
    }
    lines.push(if locale == UiLocale::Ru { "\nПоследние события:".into() } else { "\nRecent interventions:".into() });
    for e in audit.iter().rev().take(6) {
        let tag = if e.action == PolicyAction::Block { "🛡" } else { "⚠" };
        let short: String = e.reason.chars().take(72).collect();
        lines.push(format!("{tag} [{}] #{} {short}", e.gate.as_str(), e.pane_id));
    }
}

pub fn format_hud_body(locale: UiLocale) -> String {
    let mut lines = format_hud_summary_lines(locale);
    append_leases_section(&mut lines, locale);
    append_audit_section(&mut lines, locale);
    lines.join("\n")
}

fn active_pane_raw_id() -> Option<u64> {
    app_state::with_app(|app| {
        let s = app.sessions.iter().find(|s| s.id == app.active_id)?;
        s.pane_registry.by_vte(s.active_vte()).map(|p| p.id.raw())
    })
    .flatten()
}

fn close_hud_popover() {
    HUD.with(|cell| {
        if let Some(w) = *cell.borrow() {
            if !w.pop.is_null() {
                unsafe { gtk_popover_popdown(w.pop) };
            }
        }
    });
}

extern "C" fn on_override_clicked(_btn: *mut GtkWidget, _data: *mut c_void) {
    close_hud_popover();
    let locale = current_locale();
    if let Some(pid) = active_pane_raw_id() {
        policy_engine::record_pane_override(pid, Duration::from_secs(120));
        let msg = if locale == UiLocale::Ru {
            format!("🛡 Override для панели #{pid} на 2 мин")
        } else {
            format!("🛡 Policy override granted for pane #{pid} (2m)")
        };
        app_state::set_footer_message(&msg);
    }
    sync_topbar_pill();
}

extern "C" fn on_migrate_clicked(_btn: *mut GtkWidget, _data: *mut c_void) {
    close_hud_popover();
    session_migrate::open_for_active();
}

extern "C" fn on_hud_btn_clicked(_btn: *mut GtkWidget, _data: *mut c_void) {
    open_hud_popover();
}

pub fn open_hud_popover() {
    refresh_hud_contents();
    HUD.with(|cell| {
        if let Some(w) = *cell.borrow() {
            if !w.pop.is_null() {
                unsafe { gtk_popover_popup(w.pop) };
            }
        }
    });
}

pub fn refresh_hud_contents() {
    let locale = current_locale();
    let body = format_hud_body(locale);
    let ov_lbl = if locale == UiLocale::Ru { "Override активной панели (2 мин)" } else { "Override active pane (2m)" };
    let mig_lbl = if locale == UiLocale::Ru { "Миграция сессии (Ctrl+Shift+M)" } else { "Migrate session (Ctrl+Shift+M)" };
    HUD.with(|cell| {
        if let Some(w) = *cell.borrow() {
            set_label_text(w.body_lbl, &body);
            set_button_str(w.override_btn, ov_lbl);
            set_button_str(w.migrate_btn, mig_lbl);
        }
    });
}

fn set_button_str(btn: *mut GtkWidget, text_s: &str) {
    if btn.is_null() { return; }
    if let Ok(c) = CString::new(text_s) {
        unsafe { gtk_button_set_label(btn, c.as_ptr()) };
    }
}

pub fn sync_topbar_pill() {
    let p = policy_engine::stats_snapshot();
    let a = autopilot::stats_snapshot();
    let label = format_pill_label(p.blocked, p.warned, a.handled_by_hypervisor, p.active_leases);
    let tip = hud_tooltip(current_locale());
    HUD.with(|cell| {
        if let Some(w) = *cell.borrow() {
            set_button_str(w.btn, &label);
            set_tooltip(w.btn, tip);
        }
    });
}

fn build_hud_actions() -> (*mut GtkWidget, *mut GtkWidget, *mut GtkWidget) {
    unsafe {
        let row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
        add_class(row, "ctx-handoff-row");
        let ov = gtk_button_new_with_label(c"Override (2m)".as_ptr());
        add_class(ov, "ctx-handoff-btn");
        app_state::connect_click(ov, on_override_clicked, ptr::null_mut());
        let mig = gtk_button_new_with_label(c"Migrate (Ctrl+Shift+M)".as_ptr());
        add_class(mig, "ctx-handoff-btn");
        app_state::connect_click(mig, on_migrate_clicked, ptr::null_mut());
        gtk_box_pack_start(row, ov, 1, 1, 0);
        gtk_box_pack_start(row, mig, 1, 1, 0);
        (row, ov, mig)
    }
}

pub fn install_topbar_pill(toolbar: *mut GtkWidget) {
    unsafe {
        let btn = gtk_button_new_with_label(c"🛡".as_ptr());
        set_tooltip(btn, hud_tooltip(current_locale()));
        gtk_box_pack_end(toolbar, btn, 0, 0, 0);
        let pop = gtk_popover_new(btn);
        let vbox = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
        add_class(vbox, "popover-box");
        let body_lbl = gtk_label_new(c"".as_ptr());
        gtk_label_set_xalign(body_lbl, 0.0);
        gtk_label_set_line_wrap(body_lbl, 1);
        gtk_label_set_max_width_chars(body_lbl.cast(), 62);
        let (row, override_btn, migrate_btn) = build_hud_actions();
        gtk_box_pack_start(vbox, body_lbl, 0, 1, 0);
        gtk_box_pack_start(vbox, row, 0, 1, 0);
        gtk_container_add(pop.cast(), vbox);
        gtk_widget_show_all(vbox);
        app_state::connect_click(btn, on_hud_btn_clicked, ptr::null_mut());
        HUD.with(|cell| *cell.borrow_mut() = Some(HudWidgets { btn, pop, body_lbl, override_btn, migrate_btn }));
    }
    sync_topbar_pill();
}

pub fn build_palette_hud_item(locale: UiLocale) -> PaletteItem {
    let (title, detail) = if locale == UiLocale::Ru {
        ("Гипервизор: политики, лизы и аудит", "Открыть панель гипервизора, активные лизы и override")
    } else {
        ("Hypervisor: policy, leases & audit HUD", "Open Hypervisor panel, active file leases, and override")
    };
    PaletteItem {
        kind: PaletteKind::Handoff,
        title: title.to_owned(),
        detail: detail.to_owned(),
        keywords: "hypervisor policy audit lease override guard щит гипервизор политики лизы аудит".into(),
        action: PaletteAction::OpenHypervisorHud,
    }
}

#[cfg(test)]
#[path = "hypervisor_hud_tests.rs"]
mod tests;
