use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;
use crate::telemetry::mi::compute_file_mi;

fn temp_file(tag: &str) -> PathBuf {
    let ns = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("akhterm-scrollback-{tag}-{ns}.json"))
}

#[test]
fn trims_lines_bytes_and_redacts_secrets() {
    let mut lines: Vec<String> = (1..=250).map(|i| format!("line-{i}")).collect();
    lines.push("ghp_1234567890abcdefghij1234567890abcdef".into());
    lines.push("   ".into());
    let cleaned = trim_and_redact_tail(&lines.join("\n"));
    let kept: Vec<&str> = cleaned.lines().collect();
    assert_eq!(kept.len(), MAX_TAIL_LINES);
    assert!(!cleaned.contains("line-1\n"));
    assert!(!cleaned.contains("ghp_1234567890abcdefghij1234567890abcdef"));
}

#[test]
fn writes_and_consumes_snapshots_one_shot() {
    let path = temp_file("roundtrip");
    let items = vec![(0, "hello\nworld".to_owned()), (2, "cargo ok".to_owned())];
    write_snapshots_to(&path, &items).unwrap();
    let loaded = load_and_consume_from(&path);
    assert_eq!(loaded.get(&0).map(String::as_str), Some("hello\nworld"));
    assert_eq!(loaded.get(&2).map(String::as_str), Some("cargo ok"));
    assert!(!path.exists(), "snapshot must be deleted after single consume");
    assert!(load_and_consume_from(&path).is_empty());
    let _ = fs::remove_file(&path);
}

fn cursor_pos(vte: *mut GtkWidget) -> (isize, isize) {
    let (mut col, mut row) = (0isize, 0isize);
    unsafe { vte_terminal_get_cursor_position(vte, &mut col, &mut row) };
    (col, row)
}

fn wait_for_vte_feed(vte: *mut GtkWidget, feed_fn: impl FnOnce()) {
    let before = cursor_pos(vte);
    feed_fn();
    for _ in 0..40 {
        crate::proc_radar::tests::pump_gtk_events();
        if cursor_pos(vte) != before {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn headless_vte_captures_and_replays_dimmed_scrollback() {
    crate::proc_radar::tests::with_headless_gtk(|| {
        let win = unsafe { crate::ffi::gtk_window_new(crate::ffi::GTK_WINDOW_TOPLEVEL) };
        let vte = unsafe { crate::ffi::vte_terminal_new() };
        unsafe {
            crate::ffi::gtk_container_add(win, vte);
            crate::ffi::gtk_widget_set_size_request(vte, 400, 200);
            crate::ffi::gtk_widget_show_all(win);
        }
        crate::proc_radar::tests::pump_gtk_events();
        let seed = "first line\r\nsecond line\r\n";
        wait_for_vte_feed(vte, || unsafe { vte_terminal_feed(vte, seed.as_ptr() as *const c_char, seed.len() as isize) });
        let captured = capture_tail_from_vte(vte);
        assert!(captured.contains("first line") && captured.contains("second line"), "captured={captured:?}");

        let win2 = unsafe { crate::ffi::gtk_window_new(crate::ffi::GTK_WINDOW_TOPLEVEL) };
        let target = unsafe { crate::ffi::vte_terminal_new() };
        unsafe {
            crate::ffi::gtk_container_add(win2, target);
            crate::ffi::gtk_widget_set_size_request(target, 400, 200);
            crate::ffi::gtk_widget_show_all(win2);
        }
        wait_for_vte_feed(target, || replay_into_vte(target, &captured));
        let replayed = capture_tail_from_vte(target);
        assert!(replayed.contains("restored scrollback") && replayed.contains("second line"), "replayed={replayed:?}");
        unsafe {
            crate::ffi::gtk_widget_destroy(win);
            crate::ffi::gtk_widget_destroy(win2);
        }
    });
}

#[test]
fn scrollback_restore_meets_grade_b_mi() {
    let raw = fs::read_to_string("src/terminal/scrollback_restore.rs").unwrap();
    let (sloc, cc, mi) = compute_file_mi(&raw);
    assert!(mi >= 60.0, "scrollback_restore.rs MI {mi:.2} < 60.0 (SLOC={sloc}, CC={cc})");
}
