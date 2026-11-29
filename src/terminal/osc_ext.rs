//! OSC 9;4 progress reporting, OSC 9/99/777 desktop notifications, and Unity dock badges.

use std::{collections::{HashMap, VecDeque}, ffi::{c_int, c_void}, process::{Command, Stdio}, ptr, sync::{Mutex, OnceLock}, time::{Duration, Instant}};
use crate::{app_state, ffi::*, osc_parser::OscEvent, platform::{invoke_focus_cli, run_clickable_notify}};

const MAX_OSC99_PENDING: usize = 8;
const NOTIFY_COOLDOWN: Duration = Duration::from_secs(1);
const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgressState { Hidden, Normal, Error, Indeterminate, Paused }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OscProgress { pub state: ProgressState, pub percent: Option<u8> }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OscNotification { pub title: String, pub body: String, pub urgency: u8 }
#[derive(Clone, Default)]
struct Osc99Partial { title: String, body: String, urgency: u8 }
#[derive(Clone, Default)]
pub struct Osc99Assembler { entries: Vec<(String, Osc99Partial)> }

static PANE_PROGRESS: OnceLock<Mutex<HashMap<usize, OscProgress>>> = OnceLock::new();
static PROGRESS_QUEUE: OnceLock<Mutex<VecDeque<(usize, OscProgress)>>> = OnceLock::new();
static NOTIFY_QUEUE: OnceLock<Mutex<VecDeque<(usize, OscNotification)>>> = OnceLock::new();
static LAST_DOCK: OnceLock<Mutex<Option<(bool, u8)>>> = OnceLock::new();
static LAST_NOTIFY_AT: OnceLock<Mutex<HashMap<usize, Instant>>> = OnceLock::new();

fn drain_queue<T>(cell: &OnceLock<Mutex<VecDeque<T>>>) -> Vec<T> {
    let lock = cell.get_or_init(|| Mutex::new(VecDeque::new()));
    let Ok(mut guard) = lock.lock() else {
        return Vec::new();
    };
    guard.drain(..).collect()
}

fn sanitize_text(raw: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_chars));
    for ch in raw.chars() {
        if (!ch.is_control() || ch == ' ') && out.chars().count() < max_chars {
            out.push(ch);
        }
    }
    out.trim().to_owned()
}

fn decode_b64_chunk(ch: &[u8], out: &mut Vec<u8>) -> Option<()> {
    let val = |b: u8| B64_ALPHABET.iter().position(|&x| x == b).map(|i| i as u8);
    let (a, b) = (val(ch[0])?, val(ch[1])?);
    out.push((a << 2) | (b >> 4));
    if ch[2] != b'=' {
        let c = val(ch[2])?;
        out.push((b << 4) | (c >> 2));
        if ch[3] != b'=' { out.push((c << 6) | val(ch[3])?); }
    }
    Some(())
}

fn decode_b64_bytes(raw: &str) -> Option<String> {
    let clean: Vec<u8> = raw.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() || clean.len() % 4 != 0 { return None; }
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for ch in clean.chunks_exact(4) { decode_b64_chunk(ch, &mut out)?; }
    String::from_utf8(out).ok()
}

fn parse_osc9_progress(rest: &str) -> Option<OscEvent> {
    let mut parts = rest.split(';');
    let code = parts.next()?.trim();
    let pct = parts.next().and_then(|s| s.trim().parse::<u16>().ok()).map(|n| n.min(100) as u8);
    let states = [("0", ProgressState::Hidden), ("1", ProgressState::Normal), ("2", ProgressState::Error), ("3", ProgressState::Indeterminate), ("4", ProgressState::Paused)];
    let state = states.iter().find(|&&(k, _)| k == code)?.1;
    let clamped = matches!(state, ProgressState::Normal | ProgressState::Error | ProgressState::Paused).then(|| pct.unwrap_or(0));
    Some(OscEvent::Progress(OscProgress { state, percent: clamped }))
}

pub fn parse_osc9_payload(payload: &str) -> Option<OscEvent> {
    if payload == "4" { return parse_osc9_progress("0"); }
    if let Some(rest) = payload.strip_prefix("4;") { return parse_osc9_progress(rest); }
    let body = sanitize_text(payload, 256);
    (!body.is_empty()).then_some(OscEvent::Notify(OscNotification { title: "AkhTerm".into(), body, urgency: 1 }))
}

pub fn parse_osc777_payload(payload: &str) -> Option<OscEvent> {
    let rest = payload.strip_prefix("notify;")?;
    let (raw_title, raw_body) = rest.split_once(';').unwrap_or((rest, ""));
    let (title, body) = (sanitize_text(raw_title, 128), sanitize_text(raw_body, 256));
    if title.is_empty() && body.is_empty() { return None; }
    let final_title = if title.is_empty() { "AkhTerm".to_owned() } else { title };
    Some(OscEvent::Notify(OscNotification { title: final_title, body, urgency: 1 }))
}

fn parse_osc99_meta(meta: &str) -> (&str, bool, &str, u8, bool) {
    let (mut id, mut done, mut part, mut urgency, mut b64) = ("", true, "title", 1u8, false);
    for (k, v) in meta.split(':').filter_map(|kv| kv.split_once('=')) {
        match k { "i" => id = v, "d" => done = v != "0", "p" => part = v, "u" => urgency = v.parse::<u8>().unwrap_or(1).min(2), "e" => b64 = v == "1", _ => {} }
    }
    (id, done, part, urgency, b64)
}

fn take_or_insert_partial<'a>(entries: &'a mut Vec<(String, Osc99Partial)>, key: &str) -> &'a mut Osc99Partial {
    if let Some(idx) = entries.iter().position(|(k, _)| k == key) { return &mut entries[idx].1; }
    if entries.len() >= MAX_OSC99_PENDING { entries.remove(0); }
    entries.push((key.to_owned(), Osc99Partial { urgency: 1, ..Osc99Partial::default() }));
    let last = entries.len() - 1;
    &mut entries[last].1
}

fn apply_osc99_chunk(entries: &mut Vec<(String, Osc99Partial)>, key: &str, part: &str, text: String, urgency: u8) {
    let entry = take_or_insert_partial(entries, key);
    entry.urgency = urgency;
    if part == "body" {
        entry.body = text;
    } else if !text.is_empty() {
        entry.title = text;
    }
}

pub fn parse_osc99_payload(payload: &str, pending: &mut Osc99Assembler) -> Option<OscEvent> {
    let (meta, raw_text) = payload.split_once(';').unwrap_or(("", payload));
    let (id, done, part, urgency, b64) = parse_osc99_meta(meta);
    let text = sanitize_text(&if b64 { decode_b64_bytes(raw_text).unwrap_or_default() } else { raw_text.to_owned() }, 256);
    let key = if id.is_empty() { "_default" } else { id };
    apply_osc99_chunk(&mut pending.entries, key, part, text, urgency);
    if !done { return None; }
    let finished = pending.entries.remove(pending.entries.iter().position(|(k, _)| k == key)?).1;
    let title = if finished.title.is_empty() { "AkhTerm".into() } else { finished.title };
    (!title.is_empty() || !finished.body.is_empty()).then_some(OscEvent::Notify(OscNotification { title, body: finished.body, urgency: finished.urgency }))
}

pub fn dispatch_ext_osc(code: &[u8], payload: &str, osc99: &mut Osc99Assembler) -> Option<OscEvent> {
    match code {
        b"9" => parse_osc9_payload(payload),
        b"99" => parse_osc99_payload(payload, osc99),
        b"777" => parse_osc777_payload(payload),
        _ => None,
    }
}

pub fn set_pane_progress(vte_addr: usize, progress: OscProgress) {
    if vte_addr == 0 {
        return;
    }
    let map = PANE_PROGRESS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut g) = map.lock() {
        if progress.state == ProgressState::Hidden { g.remove(&vte_addr); } else { g.insert(vte_addr, progress); }
    }
}

fn best_progress<I: Iterator<Item = OscProgress>>(iter: I) -> Option<OscProgress> {
    let rank = |p: OscProgress| ([0u8, 3, 4, 1, 2][p.state as usize], p.percent.unwrap_or(0));
    let mut best: Option<OscProgress> = None;
    for p in iter {
        if best.is_none_or(|cur| rank(p) > rank(cur)) {
            best = Some(p);
        }
    }
    best
}

pub fn pane_progress(vte_addr: usize) -> Option<OscProgress> {
    let map = PANE_PROGRESS.get()?;
    let guard = map.lock().ok()?;
    let item = guard.get(&vte_addr).copied();
    item
}

pub fn session_progress(vtes: &[usize]) -> Option<OscProgress> {
    let map = PANE_PROGRESS.get()?;
    let guard = map.lock().ok()?;
    let iter = vtes.iter().filter_map(|v| guard.get(v).copied());
    best_progress(iter)
}

pub fn aggregate_dock_progress() -> Option<OscProgress> {
    let map = PANE_PROGRESS.get()?;
    let guard = map.lock().ok()?;
    let iter = guard.values().copied();
    best_progress(iter)
}

fn progress_class(state: ProgressState) -> &'static str {
    match state {
        ProgressState::Hidden | ProgressState::Normal => "osc-progress-normal",
        ProgressState::Error => "osc-progress-error",
        ProgressState::Paused => "osc-progress-paused",
        ProgressState::Indeterminate => "osc-progress-indeterminate",
    }
}

pub fn apply_progress_bar(bar: *mut GtkWidget, progress: Option<OscProgress>) {
    if bar.is_null() {
        return;
    }
    let Some(p) = progress.filter(|p| p.state != ProgressState::Hidden) else {
        unsafe { gtk_widget_set_visible(bar, 0) };
        return;
    };
    let active = progress_class(p.state);
    for st in [ProgressState::Normal, ProgressState::Error, ProgressState::Paused, ProgressState::Indeterminate] {
        let cls = progress_class(st);
        set_class(bar, cls, cls == active);
    }
    set_progress_widget_value(bar, p);
}

fn set_progress_widget_value(bar: *mut GtkWidget, p: OscProgress) {
    unsafe {
        if p.state == ProgressState::Indeterminate {
            gtk_progress_bar_pulse(bar);
        } else {
            gtk_progress_bar_set_fraction(bar, f64::from(p.percent.unwrap_or(0)) / 100.0);
        }
        gtk_widget_set_visible(bar, 1);
    }
}

pub fn build_unity_launcher_args(progress: Option<OscProgress>) -> Vec<String> {
    let active = progress.filter(|p| p.state != ProgressState::Hidden);
    let visible = active.is_some();
    let frac = active.and_then(|p| p.percent).unwrap_or(0) as f64 / 100.0;
    let payload = format!("{{'progress': <{frac:.2}>, 'progress-visible': <{visible}>}}");
    vec![
        "emit".into(), "--session".into(), "--object-path".into(), "/org/akhterm/AkhTerm".into(),
        "--signal".into(), "com.canonical.Unity.LauncherEntry.Update".into(),
        "application://org.akhterm.AkhTerm.desktop".into(), payload,
    ]
}

fn sync_unity_launcher_async(progress: Option<OscProgress>) {
    let key = progress.filter(|p| p.state != ProgressState::Hidden).map(|p| (true, p.percent.unwrap_or(50)));
    if let Ok(mut last) = LAST_DOCK.get_or_init(|| Mutex::new(None)).lock() {
        if *last == key { return; }
        *last = key;
    }
    let args = build_unity_launcher_args(progress);
    std::thread::spawn(move || {
        let _ = Command::new("gdbus").args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    });
}

extern "C" fn on_progress_idle(_data: *mut c_void) -> c_int {
    let items = drain_queue(&PROGRESS_QUEUE);
    if !items.is_empty() {
        for (vte, prog) in items { set_pane_progress(vte, prog); }
        sync_unity_launcher_async(aggregate_dock_progress());
        crate::topbar::refresh_ui();
    }
    0
}

pub fn enqueue_progress(vte_addr: usize, progress: OscProgress) {
    if vte_addr == 0 {
        return;
    }
    let queue = PROGRESS_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()));
    if let Ok(mut q) = queue.lock() {
        q.push_back((vte_addr, progress));
    }
    unsafe { g_idle_add(on_progress_idle, ptr::null_mut()) };
}

fn resolve_notify_target(vte: *mut GtkWidget) -> (Option<String>, bool, String) {
    app_state::with_app(|app| {
        let win_active = app.win.is_null() || unsafe { gtk_window_is_active(app.win) } != 0;
        let sess = app.sessions.iter().find(|s| s.has_vte(vte))?;
        let pid = sess.pane_registry.by_vte(vte).map(|p| p.id.raw().to_string());
        Some((pid, win_active && sess.id == app.active_id && sess.active_vte() == vte, sess.title.clone()))
    })
    .flatten()
    .unwrap_or((None, false, String::new()))
}

fn notify_cooldown_ready(vte_addr: usize) -> bool {
    let now = Instant::now();
    let Ok(mut g) = LAST_NOTIFY_AT.get_or_init(|| Mutex::new(HashMap::new())).lock() else { return true };
    if g.get(&vte_addr).is_some_and(|t| now.saturating_duration_since(*t) < NOTIFY_COOLDOWN) { return false; }
    g.insert(vte_addr, now);
    true
}

fn spawn_desktop_note(tab_title: String, note: OscNotification, pane_id: Option<String>) {
    let summary = if tab_title.is_empty() {
        note.title
    } else {
        format!("{} · {tab_title}", note.title)
    };
    let body = if note.body.is_empty() { summary.clone() } else { note.body };
    let action_lbl = if crate::ui_text::locale_is_ru() { "Открыть" } else { "Focus" };
    std::thread::spawn(move || {
        let _ = run_clickable_notify("notify-send", &summary, &body, action_lbl, pane_id.as_deref(), |id| {
            let _ = invoke_focus_cli(id);
        });
    });
}

fn dispatch_single_notification(vte_addr: usize, note: OscNotification) {
    if !notify_cooldown_ready(vte_addr) { return; }
    let (pane_id, focused, tab_title) = resolve_notify_target(vte_addr as *mut GtkWidget);
    if focused && note.urgency < 2 {
        let msg = if note.body.is_empty() { note.title } else { format!("{}: {}", note.title, note.body) };
        app_state::set_footer_message(&msg);
        return;
    }
    spawn_desktop_note(tab_title, note, pane_id);
}

extern "C" fn on_notify_idle(_data: *mut c_void) -> c_int {
    let items = drain_queue(&NOTIFY_QUEUE);
    for (vte, note) in items {
        dispatch_single_notification(vte, note);
    }
    0
}

pub fn enqueue_notify(vte_addr: usize, note: OscNotification) {
    if vte_addr == 0 {
        return;
    }
    let queue = NOTIFY_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()));
    if let Ok(mut q) = queue.lock() {
        q.push_back((vte_addr, note));
    }
    unsafe { g_idle_add(on_notify_idle, ptr::null_mut()) };
}

#[cfg(test)]
pub fn clear_pane_progress(vte_addr: usize) {
    if let Some(map) = PANE_PROGRESS.get() {
        if let Ok(mut g) = map.lock() {
            g.remove(&vte_addr);
        }
    }
}

#[cfg(test)]
#[path = "osc_ext_tests.rs"]
mod tests;
