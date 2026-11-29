//! Cairo draw overlay painting OSC 133 prompt/exit-code gutter ticks along VTE left edge.

use std::{ffi::{c_int, c_void}, ptr};
use crate::{app_state, cmd_marks::{vte_top_row, CmdMark}, ffi::*, theme_mode::ThemeMode};

const GUTTER_X_PX: f64 = 1.0;
const GUTTER_WIDTH_PX: f64 = 3.0;
const G_CONNECT_AFTER: c_int = 1;
const DARK_TICKS: [(f64, f64, f64, f64); 4] = [(0.525, 0.851, 0.710, 0.85), (0.992, 0.643, 0.686, 0.92), (0.376, 0.647, 0.980, 0.85), (0.443, 0.443, 0.478, 0.45)];
const LIGHT_TICKS: [(f64, f64, f64, f64); 4] = [(0.016, 0.471, 0.341, 0.85), (0.745, 0.071, 0.235, 0.90), (0.145, 0.388, 0.922, 0.85), (0.545, 0.545, 0.588, 0.45)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickKind { Success, Error, Running, Prompt }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GutterTick { pub x: f64, pub y: f64, pub w: f64, pub h: f64, pub kind: TickKind }

pub fn classify_mark_tick(mark: &CmdMark) -> TickKind {
    match (mark.exit_code, mark.output_start_row.is_some()) {
        (Some(0), _) => TickKind::Success,
        (Some(_), _) => TickKind::Error,
        (None, true) => TickKind::Running,
        (None, false) => TickKind::Prompt,
    }
}

pub fn tick_rgba(kind: TickKind, theme: ThemeMode) -> (f64, f64, f64, f64) {
    let table = if theme == ThemeMode::Dark { &DARK_TICKS } else { &LIGHT_TICKS };
    table[kind as usize]
}

fn project_mark(mark: &CmdMark, top_row: i64, end_row: i64, char_h: f64, h: f64) -> Option<GutterTick> {
    if mark.prompt_row < top_row || mark.prompt_row >= end_row {
        return None;
    }
    let y = ((mark.prompt_row - top_row) as f64) * char_h + 2.0;
    Some(GutterTick { x: GUTTER_X_PX, y, w: GUTTER_WIDTH_PX, h, kind: classify_mark_tick(mark) })
}

pub fn compute_visible_ticks<'a, I>(marks: I, top_row: i64, visible_rows: i64, char_height: f64) -> Vec<GutterTick>
where
    I: IntoIterator<Item = &'a CmdMark>,
{
    if visible_rows <= 0 || char_height <= 0.0 {
        return Vec::new();
    }
    let end_row = top_row.saturating_add(visible_rows);
    let h = (char_height - 4.0).max(4.0);
    marks.into_iter().filter_map(|m| project_mark(m, top_row, end_row, char_height, h)).collect()
}

pub fn paint_gutter_ticks(cr: *mut cairo_t, ticks: &[GutterTick], theme: ThemeMode) {
    if cr.is_null() || ticks.is_empty() {
        return;
    }
    unsafe {
        cairo_save(cr);
        for t in ticks {
            let (r, g, b, a) = tick_rgba(t.kind, theme);
            cairo_set_source_rgba(cr, r, g, b, a);
            cairo_rectangle(cr, t.x, t.y, t.w, t.h);
            cairo_fill(cr);
        }
        cairo_restore(cr);
    }
}

extern "C" fn on_vte_gutter_draw(vte: *mut GtkWidget, cr: *mut cairo_t, _data: *mut c_void) -> c_int {
    if vte.is_null() || cr.is_null() {
        return 0;
    }
    let top_row = vte_top_row(vte).unwrap_or(0);
    let rows = unsafe { vte_terminal_get_row_count(vte) }.max(1) as i64;
    let char_h = unsafe { vte_terminal_get_char_height(vte) }.max(1) as f64;
    let (ticks, theme) = app_state::with_app(|app| {
        let pane = app.sessions.iter().find_map(|s| s.pane_registry.by_vte(vte))?;
        Some((compute_visible_ticks(pane.cmd_marks.marks(), top_row, rows, char_h), app.theme_mode))
    })
    .flatten()
    .unwrap_or((Vec::new(), ThemeMode::Dark));
    paint_gutter_ticks(cr, &ticks, theme);
    0
}

pub fn attach_vte_draw(vte: *mut GtkWidget) {
    if vte.is_null() {
        return;
    }
    let cb = on_vte_gutter_draw as *const c_void;
    unsafe {
        g_signal_connect_data(vte.cast(), c"draw".as_ptr(), cb, ptr::null_mut(), ptr::null(), G_CONNECT_AFTER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cmd_marks::CmdMarkHistory;

    #[test]
    fn computes_visible_viewport_ticks_and_classifies_statuses() {
        let mut hist = CmdMarkHistory::default();
        hist.on_prompt_start(5, 0, 5);
        hist.on_command_executed(5, 5, "echo ok".into());
        hist.on_command_finish(6, 6, Some(0));
        hist.on_prompt_start(12, 0, 12);
        hist.on_command_executed(12, 12, "false".into());
        hist.on_command_finish(13, 13, Some(2));
        hist.on_prompt_start(20, 0, 20);
        hist.on_command_executed(20, 20, "sleep 9".into());
        hist.on_prompt_start(28, 0, 28);

        let ticks = compute_visible_ticks(hist.marks(), 10, 20, 18.0);
        assert_eq!(ticks.len(), 3);
        assert_eq!((ticks[0].kind, ticks[1].kind, ticks[2].kind), (TickKind::Error, TickKind::Running, TickKind::Prompt));
        assert!((ticks[0].y - 38.0).abs() < 1e-6 && (ticks[0].h - 14.0).abs() < 1e-6);
    }

    #[test]
    fn dark_and_light_rgba_palettes_stay_distinct_and_opaque_enough() {
        for theme in [ThemeMode::Dark, ThemeMode::Light] {
            let ok = tick_rgba(TickKind::Success, theme);
            let err = tick_rgba(TickKind::Error, theme);
            assert_ne!(ok, err);
            assert!(ok.3 > 0.5 && err.3 > 0.5);
        }
    }

    #[test]
    fn headless_broadway_attaches_gutter_draw_signal_and_queues_draw() {
        crate::proc_radar::tests::with_headless_gtk(|| unsafe {
            let win = gtk_window_new(GTK_WINDOW_TOPLEVEL);
            let vte = vte_terminal_new();
            attach_vte_draw(vte);
            gtk_container_add(win, vte);
            gtk_widget_show_all(win);
            gtk_widget_queue_draw(vte);
            crate::proc_radar::tests::pump_gtk_events();
            gtk_widget_destroy(win);
            crate::proc_radar::tests::pump_gtk_events();
        });
    }

    #[test]
    fn gutter_ticks_module_meets_grade_b_mi_gate() {
        let (sloc, cc, mi) = crate::mi::compute_file_mi(include_str!("gutter_ticks.rs"));
        assert!(mi >= 60.0, "gutter_ticks.rs MI {mi:.2} < 60.0 (sloc={sloc}, cc={cc})");
    }
}
