//! Zero-crate asciicast v2 (.cast) PTY session recorder with UTF-8 reassembly and secret redaction.

use std::{collections::HashMap, fs::{self, File, OpenOptions}, io::{BufWriter, Write}, os::unix::fs::OpenOptionsExt, path::{Path, PathBuf}, sync::{atomic::{AtomicUsize, Ordering}, Mutex, OnceLock}, time::{Instant, SystemTime, UNIX_EPOCH}};
use crate::{app_state, ffi::*, i18n::{current_locale, UiLocale}, paths::{shorten_home, state_dir}, sys::json_lite::quote_json};

static ACTIVE_COUNT: AtomicUsize = AtomicUsize::new(0);
static RECORDERS: OnceLock<Mutex<HashMap<usize, ActiveRecording>>> = OnceLock::new();

#[derive(Clone, Debug, PartialEq)]
pub struct RecordingSummary { pub path: PathBuf, pub events: u64, pub bytes: u64, pub duration_secs: f64 }
struct ActiveRecording { path: PathBuf, writer: BufWriter<File>, started_at: Instant, events: u64, bytes: u64, pending_utf8: Vec<u8> }

fn recorders_lock() -> &'static Mutex<HashMap<usize, ActiveRecording>> {
    let cell = &RECORDERS;
    let init = || Mutex::new(HashMap::new());
    let lock = cell.get_or_init(init);
    lock
}

pub fn is_recording(vte_addr: usize) -> bool {
    if ACTIVE_COUNT.load(Ordering::Relaxed) == 0 || vte_addr == 0 {
        return false;
    }
    recorders_lock().lock().is_ok_and(|g| g.contains_key(&vte_addr))
}

pub fn format_cast_header(cols: u16, rows: u16, unix_ts: u64, title: &str, shell: &str) -> String {
    let w = cols.max(1);
    let h = rows.max(1);
    let q_title = quote_json(title);
    let q_shell = quote_json(shell);
    format!("{{\"version\":2,\"width\":{w},\"height\":{h},\"timestamp\":{unix_ts},\"title\":{q_title},\"env\":{{\"TERM\":\"xterm-256color\",\"SHELL\":{q_shell}}}}}\n")
}

pub fn format_cast_event(elapsed_secs: f64, kind: &str, data: &str) -> String {
    let t = if elapsed_secs.is_finite() && elapsed_secs >= 0.0 { elapsed_secs } else { 0.0 };
    let q_kind = quote_json(kind);
    let q_data = quote_json(data);
    format!("[{t:.6},{q_kind},{q_data}]\n")
}

fn push_lossy_and_clear(pending: &mut Vec<u8>) -> String {
    let out = String::from_utf8_lossy(pending).into_owned();
    pending.clear();
    out
}

fn extract_valid_prefix(pending: &mut Vec<u8>, cut: usize) -> String {
    let valid = std::str::from_utf8(&pending[..cut]).unwrap_or("").to_owned();
    pending.drain(..cut);
    valid
}

pub fn decode_utf8_stream(pending: &mut Vec<u8>, chunk: &[u8]) -> String {
    if !chunk.is_empty() { pending.extend_from_slice(chunk); }
    if pending.is_empty() { return String::new(); }
    match std::str::from_utf8(pending) {
        Ok(valid) => { let s = valid.to_owned(); pending.clear(); s }
        Err(err) if err.error_len().is_none() => extract_valid_prefix(pending, err.valid_up_to()),
        Err(_) => push_lossy_and_clear(pending),
    }
}

fn slugify_title(raw: &str) -> String {
    let clean: String = raw.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let trimmed = clean.trim_matches('-');
    let clipped: String = trimmed.chars().take(24).collect();
    if clipped.is_empty() { "session".to_owned() } else { clipped }
}

fn create_unique_cast_file(dir: &Path, slug: &str, ts: u64) -> Result<(PathBuf, File), String> {
    fs::create_dir_all(dir).map_err(|e| format!("mkdir failed: {e}"))?;
    for seq in 0..100u32 {
        let name = if seq == 0 { format!("akhterm-{slug}-{ts}.cast") } else { format!("akhterm-{slug}-{ts}-{seq}.cast") };
        let candidate = dir.join(name);
        match OpenOptions::new().create_new(true).write(true).mode(0o600).open(&candidate) {
            Ok(f) => return Ok((candidate, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("open failed: {e}")),
        }
    }
    Err("could not allocate unique .cast file".to_owned())
}

pub fn start_recording_in(
    vte_addr: usize, cols: u16, rows: u16, title: &str, dir: &Path,
) -> Result<PathBuf, String> {
    if vte_addr == 0 { return Err("invalid VTE handle".into()); }
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (path, file) = create_unique_cast_file(dir, &slugify_title(title), ts)?;
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let header = format_cast_header(cols, rows, ts, title, &shell);
    let mut writer = BufWriter::new(file);
    writer.write_all(header.as_bytes()).map_err(|e| format!("write header failed: {e}"))?;
    let _ = writer.flush();
    insert_recorder(vte_addr, path.clone(), writer);
    Ok(path)
}

fn insert_recorder(vte_addr: usize, path: PathBuf, writer: BufWriter<File>) {
    if let Ok(mut guard) = recorders_lock().lock() {
        let rec = ActiveRecording { path, writer, started_at: Instant::now(), events: 0, bytes: 0, pending_utf8: Vec::new() };
        if guard.insert(vte_addr, rec).is_none() {
            ACTIVE_COUNT.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn write_rec_event(rec: &mut ActiveRecording, kind: &str, text: &str) {
    if text.is_empty() {
        return;
    }
    let elapsed = rec.started_at.elapsed().as_secs_f64();
    let line = format_cast_event(elapsed, kind, text);
    if rec.writer.write_all(line.as_bytes()).is_ok() {
        rec.events += 1;
        rec.bytes += text.len() as u64;
    }
}

pub fn record_output(vte_addr: usize, chunk: &[u8]) {
    if ACTIVE_COUNT.load(Ordering::Relaxed) == 0 || chunk.is_empty() {
        return;
    }
    if let Ok(mut guard) = recorders_lock().lock() {
        if let Some(rec) = guard.get_mut(&vte_addr) {
            let text = decode_utf8_stream(&mut rec.pending_utf8, chunk);
            let clean = crate::secret_redact::scrub_for_export(&text);
            write_rec_event(rec, "o", &clean);
        }
    }
}

pub fn record_resize(vte_addr: usize, cols: u16, rows: u16) {
    if ACTIVE_COUNT.load(Ordering::Relaxed) == 0 || cols == 0 || rows == 0 {
        return;
    }
    if let Ok(mut guard) = recorders_lock().lock() {
        if let Some(rec) = guard.get_mut(&vte_addr) {
            write_rec_event(rec, "r", &format!("{cols}x{rows}"));
        }
    }
}

pub fn stop_recording(vte_addr: usize) -> Option<RecordingSummary> {
    if ACTIVE_COUNT.load(Ordering::Relaxed) == 0 {
        return None;
    }
    let mut rec = recorders_lock().lock().ok()?.remove(&vte_addr)?;
    ACTIVE_COUNT.fetch_sub(1, Ordering::Relaxed);
    if !rec.pending_utf8.is_empty() {
        let tail = String::from_utf8_lossy(&rec.pending_utf8).into_owned();
        let clean = crate::secret_redact::scrub_for_export(&tail);
        write_rec_event(&mut rec, "o", &clean);
    }
    let _ = rec.writer.flush();
    Some(RecordingSummary { path: rec.path, events: rec.events, bytes: rec.bytes, duration_secs: rec.started_at.elapsed().as_secs_f64() })
}

fn active_vte_geometry() -> Option<(usize, u16, u16, String)> {
    app_state::with_app(|app| {
        let s = app.sessions.iter().find(|s| s.id == app.active_id)?;
        let vte = s.active_vte();
        if vte.is_null() { return None; }
        let (cols, rows) = unsafe { (vte_terminal_get_column_count(vte).clamp(1, 500) as u16, vte_terminal_get_row_count(vte).clamp(1, 200) as u16) };
        Some((vte as usize, cols, rows, s.title.clone()))
    })
    .flatten()
}

fn format_stop_status(summary: &RecordingSummary, locale: UiLocale) -> String {
    let shown = shorten_home(&summary.path.to_string_lossy());
    if locale == UiLocale::Ru {
        format!("⏹ Запись остановлена: {shown} ({} событий)", summary.events)
    } else {
        format!("⏹ Recording saved: {shown} ({} events)", summary.events)
    }
}

fn start_cast_status(vte_addr: usize, cols: u16, rows: u16, title: &str, locale: UiLocale) -> String {
    match start_recording_in(vte_addr, cols, rows, title, &state_dir().join("recordings")) {
        Ok(p) if locale == UiLocale::Ru => format!("⏺ Идёт запись сессии: {}", shorten_home(&p.to_string_lossy())),
        Ok(p) => format!("⏺ Recording session: {}", shorten_home(&p.to_string_lossy())),
        Err(e) => format!("⚠ {e}"),
    }
}

pub fn toggle_for_active() {
    let Some((vte_addr, cols, rows, title)) = active_vte_geometry() else { return; };
    let locale = current_locale();
    let msg = match stop_recording(vte_addr) {
        Some(summary) => format_stop_status(&summary, locale),
        None => start_cast_status(vte_addr, cols, rows, &title, locale),
    };
    app_state::set_footer_message(&msg);
    crate::topbar::refresh_ui();
}

#[cfg(test)]
#[path = "cast_recorder_tests.rs"]
mod tests;
