//! Graceful-exit scrollback tail capture and one-shot dimmed replay across restarts.

#[cfg(test)]
#[path = "scrollback_restore_tests.rs"]
mod tests;

use std::collections::HashMap;
use std::ffi::c_char;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::app_state;
use crate::cmd_marks::read_vte_range;
use crate::ffi::{vte_terminal_feed, vte_terminal_get_cursor_position, GtkWidget};
use crate::paths::state_dir;
use crate::secret_redact::scrub_for_export;
use crate::sys::json_lite::{format_compact, parse_json, JsonVal};

pub const MAX_TAIL_LINES: usize = 200;
pub const MAX_TAIL_BYTES: usize = 32 * 1024;
static RESTORE_ENABLED: AtomicBool = AtomicBool::new(true);

pub fn set_enabled(enabled: bool) {
    RESTORE_ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn is_enabled() -> bool {
    RESTORE_ENABLED.load(Ordering::Relaxed)
}

pub fn snapshot_path() -> PathBuf {
    state_dir().join("scrollback-tail-v1.json")
}

pub fn trim_and_redact_tail(raw: &str) -> String {
    let scrubbed = scrub_for_export(raw);
    let mut lines: Vec<&str> = scrubbed.lines().collect();
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    if lines.len() > MAX_TAIL_LINES {
        lines.drain(0..(lines.len() - MAX_TAIL_LINES));
    }
    let joined = lines.join("\n");
    if joined.len() <= MAX_TAIL_BYTES {
        return joined;
    }
    let mut start = joined.len() - MAX_TAIL_BYTES;
    while !joined.is_char_boundary(start) {
        start += 1;
    }
    joined[start..].to_owned()
}

pub fn capture_tail_from_vte(vte: *mut GtkWidget) -> String {
    if vte.is_null() {
        return String::new();
    }
    let (mut col, mut row) = (0isize, 0isize);
    unsafe { vte_terminal_get_cursor_position(vte, &mut col, &mut row) };
    let raw = if row > 0 {
        let end_row = row as i64;
        let start_row = end_row.saturating_sub(MAX_TAIL_LINES as i64);
        read_vte_range(vte, start_row, 0, end_row)
    } else {
        crate::approval::read_vte_visible_text(vte)
    };
    trim_and_redact_tail(&raw)
}

fn encode_snapshots_json(items: &[(usize, String)]) -> String {
    let mut arr = Vec::with_capacity(items.len());
    for (idx, text) in items {
        let obj = vec![("tab_index".into(), JsonVal::Number(idx.to_string())), ("text".into(), JsonVal::Str(text.clone()))];
        arr.push(JsonVal::Object(obj));
    }
    format_compact(&JsonVal::Array(arr))
}

pub fn write_snapshots_to(path: &Path, items: &[(usize, String)]) -> std::io::Result<()> {
    if items.is_empty() {
        let _ = fs::remove_file(path);
        return Ok(());
    }
    if let Some(parent) = path.parent() { fs::create_dir_all(parent)?; }
    let payload = encode_snapshots_json(items);
    let tmp = path.with_extension("json.tmp");
    let mut f = OpenOptions::new().create(true).truncate(true).write(true).mode(0o600).open(&tmp)?;
    f.write_all(payload.as_bytes())?;
    fs::rename(&tmp, path)
}

pub fn load_and_consume_from(path: &Path) -> HashMap<usize, String> {
    let Ok(raw) = fs::read_to_string(path) else { return HashMap::new(); };
    let _ = fs::remove_file(path);
    let Ok(JsonVal::Array(items)) = parse_json(&raw) else { return HashMap::new(); };
    let mut map = HashMap::new();
    for item in items {
        if let (Some(idx), Some(text)) = (item.get("tab_index").and_then(JsonVal::as_u64), item.get("text").and_then(JsonVal::as_str)) {
            if !text.is_empty() {
                map.insert(idx as usize, text.to_owned());
            }
        }
    }
    map
}

pub fn format_restore_payload(raw: &str) -> String {
    let crlf = raw.replace("\r\n", "\n").replace('\n', "\r\n");
    format!("\x1b[2m{crlf}\r\n─── restored scrollback ───\x1b[0m\r\n")
}

pub fn replay_into_vte(vte: *mut GtkWidget, raw: &str) {
    if vte.is_null() || raw.trim().is_empty() {
        return;
    }
    let payload = format_restore_payload(raw);
    unsafe { vte_terminal_feed(vte, payload.as_ptr() as *const c_char, payload.len() as isize) };
}

pub fn save_for_app() {
    if !is_enabled() {
        return;
    }
    let items = app_state::with_app(|app| {
        app.sessions.iter().enumerate().filter_map(|(i, s)| {
            let text = capture_tail_from_vte(s.active_vte());
            (!text.is_empty()).then_some((i, text))
        }).collect::<Vec<_>>()
    });
    if let Some(entries) = items {
        let _ = write_snapshots_to(&snapshot_path(), &entries);
    }
}

pub fn load_and_consume_snapshots() -> HashMap<usize, String> {
    if !is_enabled() {
        return HashMap::new();
    }
    load_and_consume_from(&snapshot_path())
}

pub fn replay_for_session(sid: usize, tail: &str) {
    let vte = app_state::with_app(|app| {
        app.sessions.iter().find(|s| s.id == sid).map(|s| s.vte)
    }).flatten();
    if let Some(widget) = vte {
        replay_into_vte(widget, tail);
    }
}
