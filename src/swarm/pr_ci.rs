//! Opt-in GitHub PR and CI check polling via `gh` plus failed job log tailing.

use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::ptr;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::ffi::g_idle_add;
use crate::i18n::UiLocale;
use crate::sys::json_lite::{parse_json, JsonVal};

pub const DEFAULT_PR_CI_TTL: Duration = Duration::from_secs(60);
pub const DEFAULT_LOG_TAIL_LINES: usize = 120;
pub const MAX_LOG_TAIL_BYTES: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CiStatusKind {
    Pass,
    Fail,
    Pending,
    Neutral,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailedCheck {
    pub name: String,
    pub run_id: Option<String>,
    pub job_id: Option<String>,
    pub details_url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrCiInfo {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub head_branch: String,
    pub state: String,
    pub is_draft: bool,
    pub passed: usize,
    pub failed: usize,
    pub pending: usize,
    pub failed_checks: Vec<FailedCheck>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrPillState {
    pub label: String,
    pub tooltip: String,
    pub kind: CiStatusKind,
}

impl PrCiInfo {
    pub fn ci_kind(&self) -> CiStatusKind {
        match (self.failed > 0, self.pending > 0, self.passed > 0) {
            (true, _, _) => CiStatusKind::Fail,
            (false, true, _) => CiStatusKind::Pending,
            (false, false, true) => CiStatusKind::Pass,
            _ => CiStatusKind::Neutral,
        }
    }

    pub fn pill_label(&self) -> String {
        match self.ci_kind() {
            CiStatusKind::Pass => format!("PR #{} ✓", self.number),
            CiStatusKind::Fail if self.failed > 1 => format!("PR #{} ✗{}", self.number, self.failed),
            CiStatusKind::Fail => format!("PR #{} ✗", self.number),
            CiStatusKind::Pending => format!("PR #{} …", self.number),
            CiStatusKind::Neutral => format!("PR #{}", self.number),
        }
    }

    pub fn summary_line(&self, locale: UiLocale) -> String {
        let counts = format!("✓ {}  ✗ {}  … {}", self.passed, self.failed, self.pending);
        if !self.is_draft {
            return counts;
        }
        let tag = if is_ru(locale) { "Черновик" } else { "Draft" };
        format!("{tag} · {counts}")
    }

    pub fn to_pill_state(&self, locale: UiLocale) -> PrPillState {
        let mut tip = format!("PR #{} · {}\n{}", self.number, self.title, self.summary_line(locale));
        let names: Vec<&str> = self.failed_checks.iter().take(3).map(|c| c.name.as_str()).collect();
        if !names.is_empty() {
            let lbl = if is_ru(locale) { "Упали проверки" } else { "Failing checks" };
            tip.push_str(&format!("\n{lbl}: {}", names.join(", ")));
        }
        PrPillState { label: self.pill_label(), tooltip: tip, kind: self.ci_kind() }
    }
}

pub(crate) fn is_ru(locale: UiLocale) -> bool {
    locale == UiLocale::Ru || (locale == UiLocale::Auto && crate::ui_text::locale_is_ru())
}

pub fn is_pollable_branch(branch: &str) -> bool {
    let trimmed = branch.trim();
    let default = trimmed.is_empty() || matches!(trimmed, "main" | "master" | "HEAD");
    let detached = (7..=40).contains(&trimmed.len()) && trimmed.bytes().all(|b| b.is_ascii_hexdigit());
    !(default || detached)
}

pub fn extract_actions_run_job(url: &str) -> (Option<String>, Option<String>) {
    let Some((_, after_runs)) = url.split_once("/actions/runs/") else {
        return (None, None);
    };
    let take_digits = |s: &str| {
        let d: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
        (!d.is_empty()).then_some(d)
    };
    let run_id = take_digits(after_runs);
    let job_id = after_runs.split_once("/job/").and_then(|(_, rest)| take_digits(rest));
    (run_id, job_id)
}

fn classify_check_status_text(raw: &str) -> Option<CiStatusKind> {
    match raw.to_ascii_uppercase().as_str() {
        "SUCCESS" | "NEUTRAL" | "SKIPPED" | "PASS" | "SKIPPING" => Some(CiStatusKind::Pass),
        "FAILURE" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE" | "STALE" | "ERROR" | "FAIL" => {
            Some(CiStatusKind::Fail)
        }
        "PENDING" | "EXPECTED" | "QUEUED" | "IN_PROGRESS" | "WAITING" | "REQUESTED" => Some(CiStatusKind::Pending),
        _ => None,
    }
}

fn classify_item_fields(item: &JsonVal, state_keys: &[&str]) -> (CiStatusKind, FailedCheck) {
    let pick = |ks: &[&str], fb: &str| ks.iter().find_map(|k| item.get(k).and_then(JsonVal::as_str)).unwrap_or(fb).to_owned();
    let name = pick(&["name", "context"], "CI");
    let details_url = pick(&["detailsUrl", "targetUrl", "link"], "");
    let kind = state_keys.iter().find_map(|k| item.get(k).and_then(JsonVal::as_str).and_then(classify_check_status_text)).unwrap_or(CiStatusKind::Pending);
    let (run_id, job_id) = extract_actions_run_job(&details_url);
    (kind, FailedCheck { name, run_id, job_id, details_url })
}

fn apply_classified_checks(info: &mut PrCiInfo, items: Vec<(CiStatusKind, FailedCheck)>) {
    for (kind, check) in items {
        match kind {
            CiStatusKind::Pass | CiStatusKind::Neutral => info.passed += 1,
            CiStatusKind::Pending => info.pending += 1,
            CiStatusKind::Fail => { info.failed += 1; info.failed_checks.push(check); }
        }
    }
}

pub fn parse_gh_pr_checks_json(raw: &str) -> Vec<(CiStatusKind, FailedCheck)> {
    let Ok(JsonVal::Array(arr)) = parse_json(raw) else { return Vec::new() };
    arr.iter().map(|it| classify_item_fields(it, &["bucket", "state"])).collect()
}

pub fn parse_gh_pr_view_json(raw: &str) -> Option<PrCiInfo> {
    let root = parse_json(raw).ok()?;
    let number = root.get("number").and_then(JsonVal::as_u64)?;
    let state = root.get("state").and_then(JsonVal::as_str).unwrap_or("OPEN").to_owned();
    if !state.is_empty() && !state.eq_ignore_ascii_case("OPEN") {
        return None;
    }
    let field = |k: &str| root.get(k).and_then(JsonVal::as_str).unwrap_or("").to_owned();
    let mut info = PrCiInfo {
        number, state, title: field("title"), url: field("url"), head_branch: field("headRefName"),
        is_draft: root.get("isDraft").and_then(JsonVal::as_bool).unwrap_or(false), ..PrCiInfo::default()
    };
    if let Some(rollup) = root.get("statusCheckRollup").and_then(JsonVal::as_array) {
        apply_classified_checks(&mut info, rollup.iter().map(|it| classify_item_fields(it, &["conclusion", "state", "status"])).collect());
    }
    Some(info)
}

fn skip_osc_seq(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    chars.next();
    while let Some(c) = chars.next() {
        if c == '\x07' || (c == '\x1b' && chars.peek() == Some(&'\\')) {
            if c == '\x1b' { chars.next(); }
            break;
        }
    }
}

fn skip_escape_seq(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    match chars.peek().copied() {
        Some('[') => { chars.next(); if chars.find(|c| ('@'..='~').contains(c)).is_none() {} }
        Some(']') => skip_osc_seq(chars),
        Some(_) => { chars.next(); }
        None => {}
    }
}

fn strip_ansi_text(raw: &str) -> String {
    let (mut cleaned, mut chars) = (String::with_capacity(raw.len()), raw.chars().peekable());
    while let Some(ch) = chars.next() {
        if ch == '\x1b' { skip_escape_seq(&mut chars); } else if ch != '\r' { cleaned.push(ch); }
    }
    cleaned
}

pub fn strip_ansi_and_tail_log(raw: &str, max_lines: usize, max_bytes: usize) -> String {
    let cleaned = strip_ansi_text(raw);
    let mut lines: Vec<&str> = cleaned.lines().collect();
    while lines.last().is_some_and(|l| l.trim().is_empty()) { lines.pop(); }
    let text = lines[lines.len().saturating_sub(max_lines.max(1))..].join("\n");
    if text.len() <= max_bytes { return text; }
    let mut start = text.len().saturating_sub(max_bytes);
    while start < text.len() && !text.is_char_boundary(start) { start += 1; }
    text[start..].to_owned()
}

pub fn format_failed_ci_prompt(pr: &PrCiInfo, check: Option<&FailedCheck>, log_tail: &str, locale: UiLocale) -> String {
    let ru = is_ru(locale);
    let check_name = check.map_or("CI", |c| c.name.as_str());
    let link = check.map(|c| c.details_url.as_str()).filter(|u| !u.is_empty()).unwrap_or(pr.url.as_str());
    let (head, sub) = if ru {
        (format!("Исправь падение CI в PR #{} ({}) на проверке `{check_name}`.\nСсылка: {link}", pr.number, pr.title), "Хвост лога упавшего шага:")
    } else {
        (format!("Fix failing CI on PR #{} ({}) in check `{check_name}`.\nURL: {link}", pr.number, pr.title), "Failed CI step log tail:")
    };
    let scrubbed = crate::secret_redact::scrub_for_export(log_tail.trim_end());
    format!("{head}\n\n{sub}\n```text\n{scrubbed}\n```\n")
}

fn run_gh_cmd(repo_root: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new("gh").args(args).current_dir(repo_root).stdin(Stdio::null()).output().map_err(|e| format!("gh unavailable: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if msg.is_empty() { "gh command failed".to_owned() } else { msg });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn fetch_pr_ci_for_repo(repo_root: &str, branch: &str) -> Option<PrCiInfo> {
    if !is_pollable_branch(branch) { return None; }
    let raw = run_gh_cmd(repo_root, &["pr", "view", "--json", "number,title,url,state,isDraft,headRefName,statusCheckRollup"]).ok()?;
    let mut info = parse_gh_pr_view_json(&raw)?;
    if info.passed == 0 && info.failed == 0 && info.pending == 0 {
        let num = info.number.to_string();
        if let Ok(c) = run_gh_cmd(repo_root, &["pr", "checks", &num, "--json", "name,state,bucket,link"]) {
            apply_classified_checks(&mut info, parse_gh_pr_checks_json(&c));
        }
    }
    Some(info)
}

pub fn fetch_failed_ci_log_tail(repo_root: &str, pr: &PrCiInfo, max_lines: usize, max_bytes: usize) -> Result<String, String> {
    let num = pr.number.to_string();
    let raw = match pr.failed_checks.first() {
        Some(c) if c.job_id.is_some() => run_gh_cmd(repo_root, &["run", "view", "--job", c.job_id.as_deref().unwrap_or(""), "--log-failed"]),
        Some(c) if c.run_id.is_some() => run_gh_cmd(repo_root, &["run", "view", c.run_id.as_deref().unwrap_or(""), "--log-failed"]),
        _ => run_gh_cmd(repo_root, &["pr", "checks", &num]),
    }?;
    Ok(strip_ansi_and_tail_log(&raw, max_lines, max_bytes))
}

struct PrCiSchedulerState {
    enabled: bool,
    ttl: Duration,
    targets: Vec<(String, String)>,
    force_due: Vec<(String, String)>,
    entries: HashMap<(String, String), (Instant, Option<PrCiInfo>)>,
}

impl PrCiSchedulerState {
    fn new(ttl: Duration) -> Self {
        Self { enabled: false, ttl, targets: Vec::new(), force_due: Vec::new(), entries: HashMap::new() }
    }

    fn due_targets(&self, now: Instant) -> Vec<(String, String)> {
        if !self.enabled { return Vec::new(); }
        self.targets.iter().filter(|k| self.force_due.contains(k) || self.entries.get(*k).is_none_or(|(ts, _)| now.saturating_duration_since(*ts) >= self.ttl)).cloned().collect()
    }
}

#[derive(Clone)]
pub struct PrCiScheduler {
    shared: Arc<(Mutex<PrCiSchedulerState>, Condvar)>,
}

impl PrCiScheduler {
    pub fn new(ttl: Duration) -> Self {
        Self { shared: Arc::new((Mutex::new(PrCiSchedulerState::new(ttl)), Condvar::new())) }
    }

    pub fn is_enabled(&self) -> bool {
        self.shared.0.lock().ok().is_some_and(|s| s.enabled)
    }

    pub fn set_enabled(&self, enabled: bool) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut state) = lock.lock() {
            state.enabled = enabled;
            if !enabled { state.force_due.clear(); } else if !state.targets.is_empty() { cvar.notify_one(); }
        }
    }

    pub fn sync_targets(&self, targets: Vec<(String, String)>) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut state) = lock.lock() {
            state.targets = targets;
            if state.enabled && !state.due_targets(Instant::now()).is_empty() { cvar.notify_one(); }
        }
    }

    pub fn request_refresh(&self, repo_root: &str, branch: &str) {
        if repo_root.is_empty() || !is_pollable_branch(branch) { return; }
        let key = (repo_root.to_owned(), branch.to_owned());
        let (lock, cvar) = &*self.shared;
        if let Ok(mut state) = lock.lock() {
            if state.enabled && !state.force_due.contains(&key) { state.force_due.push(key); cvar.notify_one(); }
        }
    }

    pub fn lookup(&self, repo_root: &str, branch: &str) -> Option<PrCiInfo> {
        let state = self.shared.0.lock().ok()?;
        state.enabled.then(|| state.entries.get(&(repo_root.to_owned(), branch.to_owned())).and_then(|(_, v)| v.clone())).flatten()
    }

    pub fn refresh_due(&self, now: Instant) -> usize {
        self.refresh_due_with(now, fetch_pr_ci_for_repo)
    }

    pub fn refresh_due_with<F: FnMut(&str, &str) -> Option<PrCiInfo>>(&self, now: Instant, mut fetch: F) -> usize {
        let due = self.take_due(now);
        if due.is_empty() { return 0; }
        let batch: Vec<_> = due.into_iter().map(|(r, b)| ((r.clone(), b.clone()), fetch(&r, &b))).collect();
        let count = batch.len();
        self.store_batch(now, batch);
        count
    }

    fn take_due(&self, now: Instant) -> Vec<(String, String)> {
        let Ok(mut state) = self.shared.0.lock() else { return Vec::new() };
        let due = state.due_targets(now);
        state.force_due.retain(|k| !due.contains(k));
        due
    }

    fn store_batch(&self, now: Instant, batch: Vec<((String, String), Option<PrCiInfo>)>) {
        if let Ok(mut state) = self.shared.0.lock() {
            if !state.enabled { return; }
            for (k, val) in batch { state.entries.insert(k, (now, val)); }
        }
    }

    pub fn wait_for_turn(&self, max_wait: Duration) {
        let (lock, cvar) = &*self.shared;
        if let Ok(state) = lock.lock() {
            if state.due_targets(Instant::now()).is_empty() { let _ = cvar.wait_timeout(state, max_wait); }
        }
    }
}

static GLOBAL_PR_CI: OnceLock<PrCiScheduler> = OnceLock::new();

pub fn global_scheduler() -> &'static PrCiScheduler {
    GLOBAL_PR_CI.get_or_init(|| PrCiScheduler::new(DEFAULT_PR_CI_TTL))
}

pub fn sync_from_cwds(local_cwds: &[String], home: &str) {
    let mut next = Vec::new();
    for cwd in local_cwds {
        if let Some((root, head)) = crate::git_status::resolve_git_repo(cwd, home) {
            let key = (root, head.head);
            if is_pollable_branch(&key.1) && !next.contains(&key) { next.push(key); }
        }
    }
    global_scheduler().sync_targets(next);
}

pub fn pill_for_local_dir(local_dir: Option<&str>, home: &str, locale: UiLocale) -> Option<PrPillState> {
    if !is_global_enabled() { return None; }
    let (root, head) = crate::git_status::resolve_git_repo(local_dir?, home)?;
    is_pollable_branch(&head.head).then_some(())?;
    lookup_for_repo_branch(&root, &head.head).map(|pr| pr.to_pill_state(locale))
}

pub fn spawn_worker() {
    let sched = global_scheduler();
    std::thread::spawn(move || loop {
        if sched.refresh_due(Instant::now()) > 0 {
            unsafe { g_idle_add(crate::pane_actions::git_status_ready_cb(), ptr::null_mut()) };
        }
        sched.wait_for_turn(Duration::from_secs(10));
    });
}

pub fn apply_global_pref(enabled: bool) { global_scheduler().set_enabled(enabled); }
pub fn is_global_enabled() -> bool { global_scheduler().is_enabled() }
pub fn lookup_for_repo_branch(repo_root: &str, branch: &str) -> Option<PrCiInfo> { global_scheduler().lookup(repo_root, branch) }

#[cfg(test)]
#[path = "pr_ci_tests.rs"]
mod tests;
