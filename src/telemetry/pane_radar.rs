//! Per-pane process, approval snippet, turn timer, and token telemetry radar.

use std::{collections::HashMap, path::Path, time::{Duration, Instant}};
#[cfg(test)]
use std::collections::HashSet;
use crate::approval::{
    classify_terminal_text_with_snippet, maybe_notify_background_event_for_pane,
    read_vte_visible_text, QUIET_SETTLE_DELAY,
};
use crate::ctl_protocol::HookState;
use crate::ffi::GtkWidget;
use crate::i18n::{current_locale, UiLocale, UiText};
use crate::pane_registry::{PaneId, PaneRecord, PaneRegistry};
use crate::paths::expand_home;
#[cfg(test)]
use crate::paths::shorten_home;
use crate::proc_radar::{inspect_proc_tree, ProcInfo};
use crate::remote_telemetry::RemoteTailer;
use crate::session::{TermSession, WorkState};
use crate::telemetry::{build_tokens_view_with_keys, run_poll_job_with_remote, SessionPollJob, SessionTelemetry, TabTokenRow, TokensViewData};
#[cfg(test)]
use crate::telemetry::{format_turn_duration, ContextAlert, TelemetrySource, TokenSnapshot};
use crate::theme_mode::ThemeMode;

#[cfg(test)]
pub const BADGE_APPROVE: UiText = UiText::new(c"Апрув", c"Approve");
#[cfg(test)]
pub const BADGE_WORKING: UiText = UiText::new(c"В работе", c"Working");
#[cfg(test)]
pub const BADGE_READY: UiText = UiText::new(c"Готово", c"Ready");
#[cfg(test)]
pub const BADGE_SHELL: UiText = UiText::new(c"оболочка", c"shell");
#[cfg(test)]
pub const BADGE_EXITED: UiText = UiText::new(c"завершена", c"exited");
const AGENT_SINGULAR: UiText = UiText::new(c"агент", c"agent");
const AGENT_FEW: UiText = UiText::new(c"агента", c"agents");
const AGENT_MANY: UiText = UiText::new(c"агентов", c"agents");

pub fn format_agents_badge_for(count: usize, locale: UiLocale) -> Option<String> {
    if count < 2 {
        return None;
    }
    let word = match (count % 100, count % 10) {
        (11..=14, _) => AGENT_MANY,
        (_, 1) => AGENT_SINGULAR,
        (_, 2..=4) => AGENT_FEW,
        _ => AGENT_MANY,
    };
    Some(format!("{count} {}", word.for_locale(locale).to_str().unwrap_or("")))
}

pub fn format_agents_badge(count: usize) -> Option<String> {
    format_agents_badge_for(count, current_locale())
}

pub fn sync_pane_proc(
    pane: &mut PaneRecord,
    mut proc_info: ProcInfo,
    remote_tmux: Option<(String, String, String, String)>,
) {
    pane.sync_connection(&proc_info);
    crate::tmux_local::clear_stale_pane_osc(pane, &proc_info);
    if !proc_info.cwd.is_empty() && proc_info.ssh_host.is_empty() {
        pane.cwd = expand_home(&proc_info.cwd);
    }
    if let Some(tmux) = remote_tmux {
        pane.remote_tmux = Some(tmux);
    }
    pane.sync_agent(&mut proc_info);
    pane.proc_info = proc_info;
}

pub fn sync_registry_procs(reg: &mut PaneRegistry) {
    for pane in reg.panes_mut() {
        if pane.child_pid > 0 {
            sync_pane_proc(pane, inspect_proc_tree(pane.child_pid), None);
        }
    }
}

pub fn apply_pane_vte_title(pane: &mut PaneRecord, raw_title: &str, host: &str) {
    if let Some(rest) = raw_title.strip_prefix("AKHTERM_TMUX:") {
        crate::tmux_local::apply_pane_tmux_title(pane, rest);
        return;
    }
    let clean = raw_title.trim();
    if clean.is_empty() || clean == host || matches!(clean, "zsh" | "bash" | "sh") {
        pane.osc_title.clear();
        return;
    }
    pane.osc_title = clean.chars().take(28).collect();
}

pub fn settle_pane_with_text(
    pane: &mut PaneRecord,
    visible_text: &str,
    now: Instant,
    is_focused_active: bool,
    is_daemon: bool,
) -> Option<(WorkState, Duration)> {
    pane.expire_hook_state(now);
    if pane.active_hook_state(now).is_some_and(|h| h.state == HookState::Working) {
        return None;
    }
    if is_daemon || pane.state != WorkState::Working {
        return None;
    }
    if now.saturating_duration_since(pane.last_output) <= QUIET_SETTLE_DELAY {
        return None;
    }
    let started = pane.work_started_at.unwrap_or(pane.work_started);
    let span = pane.last_output.saturating_duration_since(started);
    let (classified, snippet) = classify_terminal_text_with_snippet(visible_text);
    apply_settled_pane_state(pane, classified, snippet, is_focused_active, now);
    ensure_min_settled_secs(pane, span);
    Some((classified, span))
}

fn apply_settled_pane_state(
    pane: &mut PaneRecord,
    classified: WorkState,
    snippet: Option<String>,
    focused: bool,
    now: Instant,
) {
    if classified == WorkState::NeedsApproval {
        pane.set_approval(snippet, !focused, now);
    } else if !focused {
        pane.set_state(WorkState::Ready, now);
        pane.unread = true;
    } else {
        pane.set_state(WorkState::Idle, now);
        pane.unread = false;
    }
}

fn ensure_min_settled_secs(pane: &mut PaneRecord, work_span: Duration) {
    let secs = work_span.as_secs();
    if secs >= 1 {
        pane.last_turn_secs = Some(secs);
    } else if matches!(pane.state, WorkState::Ready | WorkState::NeedsApproval) && pane.last_turn_secs.is_none() {
        pane.last_turn_secs = Some(1);
    }
}

pub struct SettleContext {
    pub is_active_tab: bool,
    pub focused_vte: *mut GtkWidget,
    pub is_daemon: bool,
    pub tab_title: String,
    pub now: Instant,
    pub win: *mut GtkWidget,
    pub window_active: bool,
}

pub fn settle_registry_panes_with<F>(reg: &mut PaneRegistry, ctx: &SettleContext, mut read_text: F) -> usize
where
    F: FnMut(&PaneRecord) -> String,
{
    let mut settled = 0usize;
    for pane in reg.panes_mut() {
        let focused = ctx.is_active_tab && !ctx.focused_vte.is_null() && pane.vte == ctx.focused_vte;
        let text = read_text(pane);
        if let Some((cls, span)) = settle_pane_with_text(pane, &text, ctx.now, focused, ctx.is_daemon) {
            settled += 1;
            let pid = pane.id.raw().to_string();
            maybe_notify_background_event_for_pane(
                cls, span, &ctx.tab_title, &mut pane.last_notified, ctx.now, ctx.win, ctx.window_active, Some(&pid),
            );
        }
    }
    settled
}

pub fn settle_registry_panes(reg: &mut PaneRegistry, ctx: &SettleContext) -> usize {
    settle_registry_panes_with(reg, ctx, |pane| read_vte_visible_text(pane.vte))
}

#[derive(Clone)]
pub struct PanePollJob {
    pub sid: usize,
    pub pane_id: PaneId,
    pub probe_id: usize,
    pub root_pid: i32,
    pub vte: *mut GtkWidget,
    pub local_cwd: Option<String>,
    pub has_ssh: bool,
    pub has_tmux: bool,
    pub tmux_window: Option<String>,
    pub agent: String,
    pub is_daemon: bool,
    pub telemetry: SessionTelemetry,
}

impl PanePollJob {
    pub fn from_pane(sid: usize, pane: &PaneRecord, is_daemon: bool, is_remote: bool) -> Self {
        crate::tmux_local::pane_poll_job_from_pane(sid, pane, is_daemon, is_remote)
    }

    fn into_session_job(self) -> SessionPollJob {
        crate::tmux_local::pane_into_session_job(self)
    }
}

pub fn collect_pane_poll_jobs(sid: usize, reg: &PaneRegistry, is_daemon: bool, is_remote: bool) -> Vec<PanePollJob> {
    reg.panes().iter().filter(|p| p.should_poll_usage(is_remote))
        .map(|p| PanePollJob::from_pane(sid, p, is_daemon, is_remote)).collect()
}

pub struct PaneTokenSource<'a> {
    pub title: &'a str,
    pub is_active_tab: bool,
    pub focused_vte: *mut GtkWidget,
    pub session_fallback: &'a TermSession,
    pub registry: Option<&'a PaneRegistry>,
}

pub fn run_pane_poll_job(
    job: PanePollJob,
    remote_tailer: Option<RemoteTailer>,
    home: &Path,
    now: Instant,
) -> (PaneId, SessionTelemetry) {
    let pane_id = job.pane_id;
    let (_, telem) = run_poll_job_with_remote(job.into_session_job(), remote_tailer, home, now);
    (pane_id, telem)
}

pub fn apply_pane_telemetry(reg: &mut PaneRegistry, updates: Vec<(PaneId, SessionTelemetry)>) {
    for (pane_id, telem) in updates {
        if let Some(pane) = reg.get_mut(pane_id) {
            pane.apply_telemetry(telem);
        }
    }
}

#[cfg(test)]
pub fn aggregate_registry_tokens(reg: &PaneRegistry) -> TokenSnapshot {
    let mut out = TokenSnapshot::default();
    let mut seen = HashSet::new();
    for pane in reg.panes() {
        let fresh = pane.telemetry.transcript_key().map_or(true, |k| seen.insert(k));
        if fresh {
            merge_snapshot(&mut out, pane.telemetry.snapshot());
        }
    }
    out
}

#[cfg(test)]
fn merge_snapshot(acc: &mut TokenSnapshot, snap: &TokenSnapshot) {
    if !snap.has_data() {
        return;
    }
    if acc.source == TelemetrySource::None {
        acc.source = snap.source;
    }
    acc.input_tokens = acc.input_tokens.saturating_add(snap.input_tokens);
    acc.cache_tokens = acc.cache_tokens.saturating_add(snap.cache_tokens);
    acc.cache_write_tokens = acc.cache_write_tokens.saturating_add(snap.cache_write_tokens);
    acc.output_tokens = acc.output_tokens.saturating_add(snap.output_tokens);
    acc.context_tokens = acc.context_tokens.saturating_add(snap.context_tokens);
    merge_snapshot_extras(acc, snap);
}

#[cfg(test)]
fn merge_snapshot_extras(acc: &mut TokenSnapshot, snap: &TokenSnapshot) {
    acc.context_pct = match (acc.context_pct, snap.context_pct) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    if let Some(c) = snap.cost_usd {
        acc.cost_usd = Some(acc.cost_usd.unwrap_or(0.0) + c);
    }
}

fn append_source_token_rows(src: &PaneTokenSource<'_>, now: Instant, out: &mut Vec<(TabTokenRow, Option<String>)>) {
    let Some(reg) = src.registry.filter(|r| !r.is_empty()) else {
        let active_id = if src.is_active_tab { src.session_fallback.id } else { 0 };
        let row = TabTokenRow::from_session(src.session_fallback, active_id, now);
        out.push((row, src.session_fallback.telemetry.transcript_key()));
        return;
    };
    let multi = reg.len() > 1;
    for (idx, pane) in reg.panes().iter().enumerate() {
        out.push(pane_to_token_row(src, pane, idx, multi, now));
    }
}

fn pane_to_token_row(src: &PaneTokenSource<'_>, pane: &PaneRecord, idx: usize, multi: bool, now: Instant) -> (TabTokenRow, Option<String>) {
    let title = if multi { format!("{} · #{}", src.title, idx + 1) } else { src.title.to_owned() };
    let is_active = src.is_active_tab && (pane.vte == src.focused_vte || (!multi && src.focused_vte.is_null()));
    let row = TabTokenRow {
        title, agent: pane.effective_agent(), is_active,
        working_secs: pane.live_turn_secs(now), last_turn_secs: pane.last_turn_secs,
        snap: pane.telemetry.snapshot().clone(),
    };
    (row, pane.telemetry.transcript_key())
}

pub fn build_panes_tokens_view(sources: &[PaneTokenSource<'_>], mode: ThemeMode, now: Instant) -> TokensViewData {
    let mut rows = Vec::new();
    for src in sources {
        append_source_token_rows(src, now, &mut rows);
    }
    build_tokens_view_with_keys(&rows, mode)
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub struct TabRadarSummary {
    pub state: WorkState,
    pub unread: bool,
    pub active_agents: usize,
    pub agents_badge: Option<String>,
    pub live_turn_secs: Option<u64>,
    pub last_turn_secs: Option<u64>,
    pub tokens: TokenSnapshot,
    pub primary_agent: String,
    pub approval_snippet: Option<String>,
}

#[cfg(test)]
pub fn summarize_registry_for(reg: &PaneRegistry, now: Instant, locale: UiLocale) -> TabRadarSummary {
    let active_agents = reg.active_agent_count();
    TabRadarSummary {
        state: reg.aggregated_state(), unread: reg.has_unread(), active_agents,
        agents_badge: format_agents_badge_for(active_agents, locale),
        live_turn_secs: reg.live_turn_secs(now), last_turn_secs: reg.last_turn_secs(),
        tokens: aggregate_registry_tokens(reg), primary_agent: pick_primary_agent(reg),
        approval_snippet: pick_approval_snippet(reg),
    }
}

#[cfg(test)]
fn pick_primary_agent(reg: &PaneRegistry) -> String {
    let order = [WorkState::NeedsApproval, WorkState::Working, WorkState::Ready, WorkState::Idle];
    for target in order {
        if let Some(a) = reg.panes().iter().filter(|p| p.state == target).map(PaneRecord::effective_agent).find(|a| !a.is_empty()) {
            return a;
        }
    }
    String::new()
}

#[cfg(test)]
fn pick_approval_snippet(reg: &PaneRegistry) -> Option<String> {
    reg.panes().iter().filter(|p| p.state == WorkState::NeedsApproval).find_map(|p| p.approval_snippet.clone())
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneHeaderSummary {
    pub pane_id: PaneId,
    pub agent_or_proc: String,
    pub short_cwd: String,
    pub state: WorkState,
    pub state_badge: String,
    pub ctx_badge: Option<String>,
    pub alert: ContextAlert,
    pub approval_snippet: Option<String>,
    pub header_line: String,
}

#[cfg(test)]
pub fn format_pane_header_summary_for(pane: &PaneRecord, now: Instant, locale: UiLocale) -> PaneHeaderSummary {
    let agent_or_proc = pane_actor_label(pane, locale);
    let short_cwd = pane_short_cwd(pane);
    let state_badge = pane_state_badge(pane, now, locale);
    let snap = pane.telemetry.snapshot();
    let ctx_badge = snap.compact_context_badge();
    let header_line = join_header_parts(&agent_or_proc, &short_cwd, &state_badge, ctx_badge.as_deref());
    PaneHeaderSummary {
        pane_id: pane.id, agent_or_proc, short_cwd, state: pane.state, state_badge,
        ctx_badge, alert: snap.alert_level(), approval_snippet: pane.approval_snippet.clone(), header_line,
    }
}

#[cfg(test)]
fn loc_str(text: UiText, locale: UiLocale) -> &'static str {
    text.for_locale(locale).to_str().unwrap_or("")
}

#[cfg(test)]
fn pane_actor_label(pane: &PaneRecord, locale: UiLocale) -> String {
    let agent = pane.effective_agent();
    if !agent.is_empty() {
        return agent;
    }
    if pane.child_pid <= 0 {
        return loc_str(BADGE_EXITED, locale).to_owned();
    }
    if !pane.proc_info.fg_cmd.is_empty() {
        return pane.proc_info.fg_cmd.clone();
    }
    loc_str(BADGE_SHELL, locale).to_owned()
}

#[cfg(test)]
fn pane_state_badge(pane: &PaneRecord, now: Instant, locale: UiLocale) -> String {
    match pane.state {
        WorkState::NeedsApproval => loc_str(BADGE_APPROVE, locale).to_owned(),
        WorkState::Working => pane.live_turn_secs(now)
            .map_or_else(|| loc_str(BADGE_WORKING, locale).to_owned(), |s| format!("⏱ {}", format_turn_duration(s))),
        WorkState::Ready => pane.last_turn_secs
            .map_or_else(|| loc_str(BADGE_READY, locale).to_owned(), |s| format!("{} · ⏱ {}", loc_str(BADGE_READY, locale), format_turn_duration(s))),
        WorkState::Idle => pane.last_turn_secs.map_or_else(String::new, |s| format!("⏱ {}", format_turn_duration(s))),
    }
}

#[cfg(test)]
fn pane_short_cwd(pane: &PaneRecord) -> String {
    let raw = if !pane.cwd.is_empty() {
        pane.cwd.as_str()
    } else {
        pane.remote_tmux.as_ref().map_or("", |t| t.3.as_str())
    };
    shorten_home(raw)
}

#[cfg(test)]
fn join_header_parts(actor: &str, cwd: &str, state: &str, ctx: Option<&str>) -> String {
    let mut parts: Vec<&str> = Vec::with_capacity(4);
    for item in [actor, cwd, state] {
        if !item.is_empty() {
            parts.push(item);
        }
    }
    if let Some(c) = ctx.filter(|s| !s.is_empty()) {
        parts.push(c);
    }
    parts.join(" · ")
}

#[cfg(test)]
pub fn summarize_registry_headers_for(reg: &PaneRegistry, now: Instant, locale: UiLocale) -> Vec<PaneHeaderSummary> {
    reg.panes().iter().map(|p| format_pane_header_summary_for(p, now, locale)).collect()
}

fn sync_session_aggregate(s: &mut TermSession) {
    s.state = s.pane_registry.aggregated_state();
    s.unread = s.pane_registry.has_unread();
    s.last_turn_secs = s.pane_registry.last_turn_secs().or(s.last_turn_secs);
}

pub fn apply_pane_hook_notification(
    s: &mut TermSession,
    pane_id: PaneId,
    state: HookState,
    title: Option<String>,
    message: Option<String>,
    is_focused: bool,
    now: Instant,
) -> bool {
    let Some(pane) = s.pane_registry.get_mut(pane_id) else { return false };
    pane.apply_hook_state(state, title, message, is_focused, now);
    sync_session_aggregate(s);
    true
}

pub fn sync_and_settle_session(
    s: &mut TermSession,
    now: Instant,
    is_active_tab: bool,
    win: *mut GtkWidget,
    window_active: bool,
) {
    if s.pane_registry.is_empty() {
        return;
    }
    sync_registry_procs(&mut s.pane_registry);
    let ctx = SettleContext {
        is_active_tab, focused_vte: s.active_vte(), is_daemon: s.category == crate::session::SessionCategory::Daemon,
        tab_title: s.title.clone(), now, win, window_active,
    };
    settle_registry_panes(&mut s.pane_registry, &ctx);
    s.state = s.pane_registry.aggregated_state();
    s.unread = s.pane_registry.has_unread();
    s.last_turn_secs = s.pane_registry.last_turn_secs().or(s.last_turn_secs);
}

pub fn collect_sessions_pane_jobs(sessions: &[TermSession]) -> Vec<PanePollJob> {
    let mut out = Vec::new();
    for s in sessions {
        let is_daemon = s.category == crate::session::SessionCategory::Daemon;
        let is_remote = s.remote().is_some();
        out.extend(collect_pane_poll_jobs(s.id, &s.pane_registry, is_daemon, is_remote));
    }
    out
}

pub fn run_pane_poll_jobs(
    jobs: Vec<PanePollJob>,
    remote_map: &HashMap<usize, RemoteTailer>,
    home: &Path,
    now: Instant,
) -> Vec<(usize, PaneId, SessionTelemetry)> {
    jobs.into_iter().map(|job| {
        let sid = job.sid;
        let rt = crate::tmux_local::matching_remote_tailer(remote_map, job.probe_id, &job.tmux_window);
        let (pane_id, telem) = run_pane_poll_job(job, rt, home, now);
        (sid, pane_id, telem)
    }).collect()
}

pub fn apply_sessions_pane_telemetry(sessions: &mut [TermSession], updates: Vec<(usize, PaneId, SessionTelemetry)>) {
    for (sid, pane_id, telem) in updates {
        if let Some(s) = sessions.iter_mut().find(|s| s.id == sid) {
            apply_pane_telemetry(&mut s.pane_registry, vec![(pane_id, telem)]);
        }
    }
    for s in sessions {
        s.sync_focused_telemetry();
    }
}

fn pane_primary_actor(s: &TermSession) -> Option<String> {
    let agent = s.effective_agent();
    if !agent.is_empty() {
        return Some(agent);
    }
    (!s.proc_info.fg_cmd.is_empty()).then(|| s.proc_info.fg_cmd.clone())
}

fn pane_agent_fallback(s: &TermSession, idx: usize, vte: *mut GtkWidget) -> String {
    if idx == 0 {
        if let Some(actor) = pane_primary_actor(s) {
            return actor;
        }
    }
    s.panes.remote_for_vte(vte, s.scroll_wrap, s.vte)
        .or_else(|| s.remote()).map(crate::tabs::RemoteConnection::title).unwrap_or_default()
}

fn pane_vte_and_cwd(s: &TermSession, idx: usize) -> (*mut GtkWidget, &str) {
    if idx == 0 { (s.vte, s.cwd.as_str()) } else {
        let p = &s.panes.extra[idx - 1];
        (p.vte, p.cwd.as_str())
    }
}

fn pane_header_actor(s: &TermSession, idx: usize, vte: *mut GtkWidget) -> String {
    if let Some(p) = s.pane_registry.by_vte(vte) {
        let agent = p.effective_agent();
        if !agent.is_empty() {
            return agent;
        }
        if !p.proc_info.fg_cmd.is_empty() {
            return p.proc_info.fg_cmd.clone();
        }
    }
    pane_agent_fallback(s, idx, vte)
}

fn pane_elapsed(s: &TermSession, idx: usize, active: bool, reg: Option<&PaneRecord>, now: Instant) -> Option<u64> {
    reg.and_then(|p| p.live_turn_secs(now).or(p.last_turn_secs))
        .or_else(|| (idx == 0 || active).then(|| s.live_turn_secs(now).or_else(|| s.settled_turn_secs())).flatten())
}

fn pane_ctx_text(s: &TermSession, idx: usize, reg: Option<&PaneRecord>) -> String {
    let usage = reg.map(|p| p.telemetry.snapshot()).or_else(|| (idx == 0).then(|| s.telemetry.snapshot()))
        .and_then(|snap| snap.usage_badge()).unwrap_or_default();
    PaneRecord::format_opt_ctx_badge(reg, usage)
}

fn hook_dot_class(state: HookState) -> &'static str {
    match state {
        HookState::Working => "pane-dot-working",
        HookState::Waiting => "pane-dot-waiting",
        HookState::Done => "pane-dot-done",
        HookState::Error => "pane-dot-error",
    }
}

fn work_dot_class(state: WorkState) -> Option<&'static str> {
    match state {
        WorkState::Working => Some("pane-dot-working"),
        WorkState::NeedsApproval => Some("pane-dot-waiting"),
        WorkState::Ready => Some("pane-dot-done"),
        WorkState::Idle => None,
    }
}

fn pane_status_dot_class(reg: Option<&PaneRecord>, now: Instant) -> Option<&'static str> {
    let pane = reg?;
    pane.active_hook_state(now).map(|h| hook_dot_class(h.state)).or_else(|| work_dot_class(pane.state))
}

fn build_pane_header_state(s: &TermSession, idx: usize, is_act: bool, active_vte: *mut GtkWidget, now: Instant) -> crate::pane_header::PaneHeaderState {
    let (vte, cwd) = pane_vte_and_cwd(s, idx);
    let reg = s.pane_registry.by_vte(vte);
    crate::pane_header::PaneHeaderState {
        agent_or_proc: pane_header_actor(s, idx, vte),
        cwd: cwd.to_owned(),
        exit_code: reg.and_then(|p| p.last_exit_code),
        elapsed_secs: pane_elapsed(s, idx, is_act && vte == active_vte, reg, now),
        ctx_badge: pane_ctx_text(s, idx, reg),
        active: is_act && vte == active_vte,
        zoomed: s.panes.zoomed_vte(s.scroll_wrap, s.vte) == Some(vte),
        status_dot: pane_status_dot_class(reg, now),
    }
}

fn append_session_pane_headers(
    s: &TermSession,
    is_active: bool,
    now: Instant,
    out: &mut Vec<(crate::pane_header::PaneHeader, crate::pane_header::PaneHeaderState, bool)>,
) {
    let visible = s.panes.header_visible();
    let active_vte = s.active_vte();
    for (idx, hdr) in s.panes.all_headers().into_iter().enumerate() {
        if visible || hdr.is_visible() {
            out.push((hdr, build_pane_header_state(s, idx, is_active, active_vte, now), visible));
        }
    }
}

pub(crate) fn collect_pane_header_updates(sessions: &[TermSession], active_id: usize) -> Vec<(crate::pane_header::PaneHeader, crate::pane_header::PaneHeaderState, bool)> {
    let now = Instant::now();
    let mut out = Vec::new();
    for s in sessions {
        append_session_pane_headers(s, s.id == active_id, now, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{approval::{find_next_pane_attention, PaneAttention}, ffi::*, i18n::UiLocale};
    use crate::{proc_radar::tests::{pump_gtk_events, with_headless_gtk}, sidebar::Sidebar};
    use crate::{split_pane::{finish_split, wrap_vte_scroll, TabPanes}, tab_strip::{TabHandlers, TabStrip}};
    use crate::{session::SessionCategory, tabs::Tab, telemetry::{encode_claude_cwd, TokensMenu}};
    use std::{ffi::c_char, fs, path::PathBuf, ptr};

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("akhterm_prad_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_widget(tag: usize) -> *mut GtkWidget {
        tag as *mut GtkWidget
    }

    fn make_agent_pane(reg: &mut PaneRegistry, vte: *mut GtkWidget, cwd: &str, agent: &str, t0: Instant, focus: bool) -> PaneId {
        let id = reg.register(vte, ptr::null_mut(), 1001, cwd.to_owned());
        let pane = reg.get_mut(id).unwrap();
        pane.proc_info.agent = agent.to_owned();
        pane.mark_output(t0, focus);
        id
    }

    fn seed_claude_jsonl(home: &Path, repo: &Path) -> PathBuf {
        let dir = home.join(".claude/projects").join(encode_claude_cwd(&repo.to_string_lossy()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("claude-s1.jsonl");
        let line = "{\"type\":\"assistant\",\"message\":{\"id\":\"m1\",\"usage\":{\"input_tokens\":4000,\"cache_creation_input_tokens\":0,\"cache_read_input_tokens\":30000,\"output_tokens\":500}}}\n";
        fs::write(&file, line).unwrap();
        file
    }

    fn seed_codex_jsonl(home: &Path, repo: &Path) -> PathBuf {
        let day = home.join(".codex/sessions/2026/11/12");
        fs::create_dir_all(&day).unwrap();
        let file = day.join("rollout-1.jsonl");
        let hdr = format!("{{\"type\":\"session_meta\",\"payload\":{{\"cwd\":\"{}\",\"source\":\"cli\"}}}}\n", repo.display());
        let tok = "{\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\",\"info\":{\"total_token_usage\":{\"input_tokens\":80000,\"cached_input_tokens\":50000,\"output_tokens\":1000,\"total_tokens\":81000},\"last_token_usage\":{\"input_tokens\":80000,\"cached_input_tokens\":50000,\"output_tokens\":1000,\"total_tokens\":81000},\"model_context_window\":200000}}}\n";
        fs::write(&file, format!("{hdr}{tok}")).unwrap();
        file
    }

    fn poll_test_panes(reg: &mut PaneRegistry, home: &Path, now: Instant, probe_vte: bool) {
        let updates = collect_pane_poll_jobs(1, reg, false, false)
            .into_iter()
            .map(|mut j| {
                if !probe_vte {
                    j.vte = ptr::null_mut();
                }
                run_pane_poll_job(j, None, home, now)
            })
            .collect();
        apply_pane_telemetry(reg, updates);
    }

    fn settle_claude_and_keep_codex(reg: &mut PaneRegistry, t0: Instant) -> usize {
        reg.panes_mut()[0].last_output = t0 + Duration::from_secs(5);
        reg.panes_mut()[1].last_output = t0 + Duration::from_secs(14);
        let ctx = SettleContext {
            is_active_tab: true, focused_vte: fake_widget(2), is_daemon: false,
            tab_title: "Work".into(), now: t0 + Duration::from_secs(15), win: ptr::null_mut(), window_active: true,
        };
        settle_registry_panes_with(reg, &ctx, |p| {
            if p.vte == fake_widget(1) { "Allow Bash(cargo test)?".into() } else { "compiling...".into() }
        })
    }

    fn assert_pane_states(reg: &PaneRegistry, p1: PaneId, p2: PaneId, now: Instant) {
        let (r1, r2) = (reg.get(p1).unwrap(), reg.get(p2).unwrap());
        assert_eq!(r1.state, WorkState::NeedsApproval);
        assert_eq!(r1.last_turn_secs, Some(5));
        assert_eq!(r1.approval_snippet.as_deref(), Some("Allow Bash(cargo test)?"));
        assert_eq!(r2.state, WorkState::Working);
        assert_eq!(r2.live_turn_secs(now), Some(5));
    }

    fn assert_ru_summary_and_headers(reg: &PaneRegistry, now: Instant) {
        let sum = summarize_registry_for(reg, now, UiLocale::Ru);
        assert_eq!(sum.state, WorkState::NeedsApproval);
        assert_eq!(sum.active_agents, 2);
        assert_eq!(sum.agents_badge.as_deref(), Some("2 агента"));
        assert_eq!(sum.tokens.context_tokens, 34_000 + 80_000);
        let hdrs = summarize_registry_headers_for(reg, now, UiLocale::Ru);
        assert!(hdrs[0].header_line.contains("Claude") && hdrs[0].header_line.contains("Апрув"));
        assert!(hdrs[1].header_line.contains("Codex") && hdrs[1].header_line.contains("⏱ 5s"));
    }

    #[test]
    fn two_split_panes_track_independent_agents_timers_tokens_and_snippet() {
        let base = temp_dir("split_panes");
        let (home, r1, r2) = (base.join("home"), base.join("home/repo1"), base.join("home/repo2"));
        let _ = (fs::create_dir_all(&r1), fs::create_dir_all(&r2));
        let _ = (seed_claude_jsonl(&home, &r1), seed_codex_jsonl(&home, &r2));
        let (t0, mut reg) = (Instant::now(), PaneRegistry::default());
        let p1 = make_agent_pane(&mut reg, fake_widget(1), &r1.to_string_lossy(), "Claude", t0, false);
        let p2 = make_agent_pane(&mut reg, fake_widget(2), &r2.to_string_lossy(), "Codex", t0 + Duration::from_secs(10), true);
        poll_test_panes(&mut reg, &home, t0, false);
        assert_eq!(settle_claude_and_keep_codex(&mut reg, t0), 1);
        assert_pane_states(&reg, p1, p2, t0 + Duration::from_secs(15));
        assert_ru_summary_and_headers(&reg, t0 + Duration::from_secs(15));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn deduplicates_shared_transcript_files_across_panes_and_formats_en_badges() {
        let base = temp_dir("dedup");
        let (home, repo) = (base.join("home"), base.join("home/proj"));
        fs::create_dir_all(&repo).unwrap();
        seed_claude_jsonl(&home, &repo);
        let (t0, mut reg) = (Instant::now(), PaneRegistry::default());
        make_agent_pane(&mut reg, fake_widget(10), &repo.to_string_lossy(), "Claude", t0, false);
        make_agent_pane(&mut reg, fake_widget(11), &repo.to_string_lossy(), "Claude", t0, false);
        poll_test_panes(&mut reg, &home, t0, false);
        let sum = summarize_registry_for(&reg, t0, UiLocale::En);
        assert_eq!(sum.agents_badge.as_deref(), Some("2 agents"));
        assert_eq!((sum.tokens.context_tokens, sum.tokens.input_tokens), (34_000, 4_000));
        assert_eq!((format_agents_badge_for(1, UiLocale::En), format_agents_badge_for(5, UiLocale::En).as_deref()), (None, Some("5 agents")));
        let _ = fs::remove_dir_all(&base);
    }

    extern "C" fn noop_click(_w: *mut GtkWidget, _d: *mut std::ffi::c_void) {}
    extern "C" fn noop_evt(_w: *mut GtkWidget, _e: *const GdkEvent, _d: *mut std::ffi::c_void) -> std::ffi::c_int { 0 }

    fn feed_vte_line(vte: *mut GtkWidget, text: &str) {
        unsafe { vte_terminal_feed(vte, text.as_ptr() as *const c_char, text.len() as isize) };
        std::thread::sleep(Duration::from_millis(35));
        pump_gtk_events();
    }

    fn dummy_handlers() -> TabHandlers {
        TabHandlers { on_select: noop_click, on_close: noop_click, on_press: noop_evt, on_motion: noop_evt, on_release: noop_evt }
    }

    fn make_dummy_session(root: *mut GtkWidget, panes: TabPanes, vte: *mut GtkWidget, scroll_wrap: *mut GtkWidget) -> TermSession {
        let (sidebar, strip, now) = (Sidebar::new(root, noop_click), TabStrip::new(root, noop_click), Instant::now());
        TermSession {
            id: 7, base_title: "Work".into(), profile_cwd: "/tmp".into(), title: "Work".into(),
            osc_title: String::new(), pinned_title: None, cwd: "/tmp".into(), category: SessionCategory::Project,
            vte, scroll_wrap, panes, sidebar_row: sidebar.append_tab(SessionCategory::Project, 7, noop_click, noop_evt),
            top_tab: strip.append(7, SessionCategory::Project, dummy_handlers()), child_pid: 1001, state: WorkState::Idle,
            unread: false, last_output: now, work_started: now, work_started_at: None, last_turn_secs: None,
            last_notified: None, proc_info: ProcInfo::default(), tab: Tab::local("shell"), remote_tmux: None,
            tmux_title_from_vte: false, telemetry: SessionTelemetry::default(),
            pane_registry: PaneRegistry::default(),
        }
    }

    fn setup_split_gtk_panes(root: *mut GtkWidget) -> (TabPanes, *mut GtkWidget, *mut GtkWidget, *mut GtkWidget) {
        unsafe {
            let (v1, v2) = (vte_terminal_new(), vte_terminal_new());
            let (s1, s2) = (wrap_vte_scroll(v1), wrap_vte_scroll(v2));
            let mut panes = TabPanes::new(s1, v1);
            gtk_box_pack_start(root, panes.root, 1, 1, 0);
            let op = panes.prepare_split_vte(v1, s1, v1, s2, v2, 1002, "/tmp".into(), GTK_ORIENTATION_HORIZONTAL);
            finish_split(Some(op), s2, v2);
            (panes, v1, s1, v2)
        }
    }

    fn verify_headless_tokens(session: &TermSession, reg: &PaneRegistry, v2: *mut GtkWidget, menu: TokensMenu, now: Instant) {
        let src = PaneTokenSource { title: "Work", is_active_tab: true, focused_vte: v2, session_fallback: session, registry: Some(reg) };
        let view = build_panes_tokens_view(&[src], ThemeMode::Dark, now);
        menu.apply(&view);
        let markup = view.markup.as_deref().unwrap_or("");
        assert!(markup.contains("Work · #1") && markup.contains("Work · #2"));
        let prefix = crate::ui_text::tokens_summary_prefix();
        assert!(markup.contains(&format!("{prefix} (2): <b>input 4k · cache 30k · output 500</b>  ·  Σ ctx 34k")));
    }

    fn verify_headless_jump_focus(win: *mut GtkWidget, session: &TermSession, reg: &PaneRegistry, v1: *mut GtkWidget, v2: *mut GtkWidget) {
        unsafe { gtk_widget_grab_focus(v2) };
        pump_gtk_events();
        assert_eq!(unsafe { gtk_window_get_focus(win) }, v2);
        let target = find_next_pane_attention(&[(session, Some(reg))], session.id, v2).expect("jump to pane 1");
        assert_eq!((target.session_id, target.vte), (session.id, v1));
        unsafe { gtk_widget_grab_focus(target.vte) };
        pump_gtk_events();
        assert_eq!(unsafe { gtk_window_get_focus(win) }, v1);
    }

    fn prepare_headless_split_reg(win: *mut GtkWidget, v1: *mut GtkWidget, v2: *mut GtkWidget, home: &Path, repo: &Path) -> (PaneRegistry, Instant) {
        let (t0, mut reg) = (Instant::now(), PaneRegistry::default());
        make_agent_pane(&mut reg, v1, &repo.to_string_lossy(), "Claude", t0, false);
        make_agent_pane(&mut reg, v2, &repo.to_string_lossy(), "Codex", t0, false);
        poll_test_panes(&mut reg, home, t0, true);
        reg.panes_mut()[0].last_output = t0 + Duration::from_secs(4);
        reg.panes_mut()[1].last_output = t0 + Duration::from_secs(11);
        let ctx = SettleContext { is_active_tab: true, focused_vte: v2, is_daemon: false, tab_title: "Work".into(), now: t0 + Duration::from_secs(12), win, window_active: true };
        assert_eq!(settle_registry_panes(&mut reg, &ctx), 1);
        assert_eq!(reg.panes()[0].approval_snippet.as_deref(), Some("Allow Bash(cargo test --offline)?"));
        (reg, ctx.now)
    }

    fn run_headless_split_scenario(win: *mut GtkWidget, root: *mut GtkWidget, home: &Path, repo: &Path) {
        let menu = TokensMenu::new(root, noop_click);
        let (panes, v1, s1, v2) = setup_split_gtk_panes(root);
        unsafe { gtk_widget_show_all(win) };
        pump_gtk_events();
        feed_vte_line(v1, "Allow Bash(cargo test --offline)?\r\n");
        feed_vte_line(v2, "Running cargo test...\r\n");
        let (reg, now) = prepare_headless_split_reg(win, v1, v2, home, repo);
        let session = make_dummy_session(root, panes, v1, s1);
        verify_headless_tokens(&session, &reg, v2, menu, now);
        verify_headless_jump_focus(win, &session, &reg, v1, v2);
        let _ = PaneAttention { session_id: 7, pane_id: reg.panes()[0].id, vte: v1, state: WorkState::NeedsApproval, unread: true };
    }

    #[test]
    fn headless_broadway_split_panes_approval_tokens_dedup_and_ctrl_shift_u_focus() {
        let base = temp_dir("bway_split");
        let (home, repo) = (base.join("home"), base.join("home/shared"));
        fs::create_dir_all(&repo).unwrap();
        seed_claude_jsonl(&home, &repo);
        with_headless_gtk(|| unsafe {
            let (win, root) = (gtk_window_new(GTK_WINDOW_TOPLEVEL), gtk_box_new(GTK_ORIENTATION_VERTICAL, 0));
            gtk_window_set_default_size(win, 900, 480);
            gtk_container_add(win, root);
            run_headless_split_scenario(win, root, &home, &repo);
            gtk_widget_destroy(win);
            pump_gtk_events();
        });
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn session_live_turn_secs_delegates_to_pane_registry_not_stale_tab_age() {
        with_headless_gtk(|| unsafe {
            let (win, root) = (gtk_window_new(GTK_WINDOW_TOPLEVEL), gtk_box_new(GTK_ORIENTATION_VERTICAL, 0));
            let vte = vte_terminal_new();
            let scroll = wrap_vte_scroll(vte);
            let mut session = make_dummy_session(root, TabPanes::new(scroll, vte), vte, scroll);
            let created = Instant::now();
            let turn_start = created + Duration::from_secs(32_400);
            let now = turn_start + Duration::from_secs(15);
            session.work_started = created;
            session.work_started_at = None;
            session.state = WorkState::Working;
            assert_eq!(session.live_turn_secs(now), None);

            let id = session.pane_registry.allocate_id();
            let mut pane = PaneRecord::new(id, vte, scroll, 1001, "/tmp".into());
            pane.set_state(WorkState::Working, turn_start);
            session.pane_registry.insert(pane);
            sync_session_aggregate(&mut session);
            assert_eq!(session.live_turn_secs(now), Some(15));
            gtk_widget_destroy(win);
            pump_gtk_events();
        });
    }

    #[test]
    fn pane_radar_maintains_grade_b_mi_target() {
        let (_, _, score) = crate::mi::compute_file_mi(include_str!("pane_radar.rs"));
        assert!(score >= 60.0, "pane_radar.rs MI {score:.2} < 60.0");
    }
}
