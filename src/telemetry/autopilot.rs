//! M3 Zero-Babysitting Loop: Escalation Filter (Hypervisor-Handled vs Needs-Human) & opt-in Autopilot.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::agent_handoff::ContextHealth;
use crate::i18n::{current_locale, UiLocale};
use crate::policy_config::{load_policy_for_cwd, AutopilotConfig};
use crate::pr_ci::PrCiInfo;
use crate::session::WorkState;

const MAX_AUTOPILOT_EVENTS: usize = 128;
const TICK_INTERVAL: Duration = Duration::from_secs(5);
static GLOBAL_AUTOPILOT: OnceLock<Mutex<AutopilotRuntime>> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventBucket {
    HandledByHypervisor,
    NeedsHuman,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EscalationTrigger {
    Approval,
    Error,
    BudgetCeiling,
    Done,
    PolicyBlocked,
    AutoCiFix,
    AutoCheckpoint,
}

impl EscalationTrigger {
    #[allow(dead_code)]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approval => "approval",
            Self::Error => "error",
            Self::BudgetCeiling => "budget",
            Self::Done => "done",
            Self::PolicyBlocked => "policy-block",
            Self::AutoCiFix => "auto-ci-fix",
            Self::AutoCheckpoint => "auto-checkpoint",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutopilotEvent {
    pub ts_secs: u64,
    pub sid: usize,
    pub pane_id: u64,
    pub trigger: EscalationTrigger,
    pub bucket: EventBucket,
    pub summary: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AutopilotStats {
    pub handled_by_hypervisor: u64,
    pub escalated_to_human: u64,
    pub auto_ci_injections: u64,
    pub auto_checkpoints: u64,
    pub suppressed_alerts: u64,
}

#[derive(Clone, Debug, Default)]
pub struct AutopilotRuntime {
    cooldowns: HashMap<(u64, EscalationTrigger), Instant>,
    ci_signatures: HashMap<u64, String>,
    events: VecDeque<AutopilotEvent>,
    stats: AutopilotStats,
    last_tick: Option<Instant>,
}

pub fn classify_event(trigger: EscalationTrigger, only_human: bool) -> EventBucket {
    match trigger {
        EscalationTrigger::Approval | EscalationTrigger::Error | EscalationTrigger::BudgetCeiling => {
            EventBucket::NeedsHuman
        }
        EscalationTrigger::Done if !only_human => EventBucket::NeedsHuman,
        EscalationTrigger::Done
        | EscalationTrigger::PolicyBlocked
        | EscalationTrigger::AutoCiFix
        | EscalationTrigger::AutoCheckpoint => EventBucket::HandledByHypervisor,
    }
}

pub fn trigger_from_remote_state(state: &str) -> EscalationTrigger {
    match state {
        "waiting" => EscalationTrigger::Approval,
        "error" => EscalationTrigger::Error,
        _ => EscalationTrigger::Done,
    }
}

fn now_unix_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl AutopilotRuntime {
    pub fn cooldown_ready(&self, pane_id: u64, trigger: EscalationTrigger, now: Instant, secs: u64) -> bool {
        let min_gap = Duration::from_secs(secs.max(1));
        self.cooldowns
            .get(&(pane_id, trigger))
            .is_none_or(|prev| now.saturating_duration_since(*prev) >= min_gap)
    }

    pub fn mark_fired(&mut self, pane_id: u64, trigger: EscalationTrigger, now: Instant) {
        self.cooldowns.insert((pane_id, trigger), now);
    }

    pub fn is_new_ci_failure(&mut self, pane_id: u64, sig: &str) -> bool {
        if self.ci_signatures.get(&pane_id).map(String::as_str) == Some(sig) {
            return false;
        }
        self.ci_signatures.insert(pane_id, sig.to_owned());
        true
    }

    fn bump_counters(&mut self, trigger: EscalationTrigger, bucket: EventBucket) {
        match bucket {
            EventBucket::HandledByHypervisor => self.stats.handled_by_hypervisor += 1,
            EventBucket::NeedsHuman => self.stats.escalated_to_human += 1,
        }
        if trigger == EscalationTrigger::AutoCiFix { self.stats.auto_ci_injections += 1; }
        if trigger == EscalationTrigger::AutoCheckpoint { self.stats.auto_checkpoints += 1; }
    }

    pub fn record_event(
        &mut self, sid: usize, pane_id: u64, trigger: EscalationTrigger, bucket: EventBucket, summary: String,
    ) {
        if self.events.len() >= MAX_AUTOPILOT_EVENTS {
            self.events.pop_front();
        }
        self.bump_counters(trigger, bucket);
        self.events.push_back(AutopilotEvent { ts_secs: now_unix_secs(), sid, pane_id, trigger, bucket, summary });
    }

    pub fn record_suppressed(&mut self) {
        self.stats.suppressed_alerts = self.stats.suppressed_alerts.saturating_add(1);
    }

    pub fn stats(&self) -> AutopilotStats {
        self.stats
    }

    pub fn events(&self) -> Vec<AutopilotEvent> {
        self.events.iter().cloned().collect()
    }
}

fn global_autopilot() -> &'static Mutex<AutopilotRuntime> {
    GLOBAL_AUTOPILOT.get_or_init(|| Mutex::new(AutopilotRuntime::default()))
}

fn session_pane_cwd(s: &crate::session::TermSession, pid: crate::pane_registry::PaneId) -> Option<PathBuf> {
    let p = s.pane_registry.get(pid)?;
    let d = if p.cwd.is_empty() { &s.cwd } else { &p.cwd };
    (!d.is_empty()).then(|| PathBuf::from(crate::paths::expand_home(d)))
}

fn lookup_pane_cwd(pane_id: &str) -> Option<PathBuf> {
    let pid = crate::pane_registry::PaneId::new(pane_id.parse::<u64>().ok()?);
    crate::app_state::with_app(|app| app.sessions.iter().find_map(|s| session_pane_cwd(s, pid))).flatten()
}

pub fn should_escalate_pane_alert(pane_id: &str, state: &str) -> bool {
    let cwd = lookup_pane_cwd(pane_id);
    should_escalate_remote_alert(state, cwd.as_deref())
}

pub fn should_escalate_remote_alert(state: &str, cwd: Option<&Path>) -> bool {
    let trigger = trigger_from_remote_state(state);
    let only_human = cwd.is_some_and(|dir| load_policy_for_cwd(dir).autopilot.escalation_only_human);
    let bucket = classify_event(trigger, only_human);
    if bucket == EventBucket::HandledByHypervisor {
        global_autopilot().lock().unwrap_or_else(|e| e.into_inner()).record_suppressed();
        return false;
    }
    true
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutopilotDecision {
    None,
    StageRotCheckpoint,
    InjectFailedCi(String),
}

pub fn ci_failure_signature(pr: &PrCiInfo) -> String {
    let names: Vec<&str> = pr.failed_checks.iter().map(|c| c.name.as_str()).collect();
    format!("pr#{}:{}", pr.number, names.join(","))
}

fn try_rot_trigger(
    rt: &mut AutopilotRuntime, cfg: &AutopilotConfig, pane_id: u64, health: ContextHealth, now: Instant,
) -> bool {
    if !cfg.auto_checkpoint_rot || !(health.is_critical() || health.has_cache_drop()) {
        return false;
    }
    if !rt.cooldown_ready(pane_id, EscalationTrigger::AutoCheckpoint, now, cfg.cooldown_secs) {
        return false;
    }
    rt.mark_fired(pane_id, EscalationTrigger::AutoCheckpoint, now);
    true
}

fn try_ci_trigger(
    rt: &mut AutopilotRuntime, cfg: &AutopilotConfig, pane_id: u64,
    state: WorkState, failed_pr: Option<&PrCiInfo>, now: Instant,
) -> Option<String> {
    if !cfg.auto_ci_fix || !matches!(state, WorkState::Idle | WorkState::Ready) {
        return None;
    }
    let pr = failed_pr.filter(|p| p.failed > 0 && !p.failed_checks.is_empty())?;
    let sig = ci_failure_signature(pr);
    if !rt.cooldown_ready(pane_id, EscalationTrigger::AutoCiFix, now, cfg.cooldown_secs) || !rt.is_new_ci_failure(pane_id, &sig) {
        return None;
    }
    rt.mark_fired(pane_id, EscalationTrigger::AutoCiFix, now);
    Some(sig)
}

pub fn evaluate_pane_triggers(
    rt: &mut AutopilotRuntime, cfg: &AutopilotConfig, pane_id: u64,
    health: ContextHealth, state: WorkState, failed_pr: Option<&PrCiInfo>, now: Instant,
) -> AutopilotDecision {
    if try_rot_trigger(rt, cfg, pane_id, health, now) {
        return AutopilotDecision::StageRotCheckpoint;
    }
    try_ci_trigger(rt, cfg, pane_id, state, failed_pr, now)
        .map_or(AutopilotDecision::None, AutopilotDecision::InjectFailedCi)
}

fn handle_rot_decision(
    rt: &mut AutopilotRuntime, s: &crate::session::TermSession, p: &crate::pane_registry::PaneRecord,
    cwd: &Path, briefs_dir: Option<&Path>, locale: UiLocale,
) {
    if let Some(path) = crate::session_migrate::stage_pane_auto_checkpoint(s, p, cwd, briefs_dir, locale) {
        let msg = format!("🛡 Auto-checkpoint: {} (Ctrl+Shift+M)", crate::paths::shorten_home(&path.to_string_lossy()));
        rt.record_event(s.id, p.id.raw(), EscalationTrigger::AutoCheckpoint, EventBucket::HandledByHypervisor, msg.clone());
        crate::app_state::set_footer_message(&msg);
    }
}

fn handle_ci_decision(
    rt: &mut AutopilotRuntime, sid: usize, pane_id: u64, sig: String,
    repo_root: Option<String>, failed_pr: Option<PrCiInfo>,
) {
    if let (Some(root), Some(pr)) = (repo_root, failed_pr) {
        rt.record_event(sid, pane_id, EscalationTrigger::AutoCiFix, EventBucket::HandledByHypervisor, sig);
        crate::pr_ci_ui::inject_failed_ci_for_session(sid, root, pr);
    }
}

fn apply_autopilot_decision(
    rt: &mut AutopilotRuntime, s: &crate::session::TermSession, p: &crate::pane_registry::PaneRecord,
    cwd: &Path, briefs_dir: Option<&Path>, locale: UiLocale,
    repo_root: Option<String>, failed_pr: Option<PrCiInfo>, decision: AutopilotDecision,
) {
    match decision {
        AutopilotDecision::StageRotCheckpoint => handle_rot_decision(rt, s, p, cwd, briefs_dir, locale),
        AutopilotDecision::InjectFailedCi(sig) => handle_ci_decision(rt, s.id, p.id.raw(), sig, repo_root, failed_pr),
        AutopilotDecision::None => {}
    }
}

fn pane_repo_and_pr(cwd: &Path, home: &str) -> (Option<String>, Option<PrCiInfo>) {
    let info = crate::git_status::resolve_git_repo(&cwd.to_string_lossy(), home);
    let pr = info.as_ref().and_then(|(root, head)| crate::pr_ci::global_scheduler().lookup(root, &head.head));
    (info.map(|(r, _)| r), pr)
}

fn check_single_pane_autopilot(
    rt: &mut AutopilotRuntime, s: &crate::session::TermSession, p: &crate::pane_registry::PaneRecord,
    home: &str, briefs_dir: Option<&Path>, locale: UiLocale, now: Instant,
) {
    if !p.is_active_agent() || s.remote().is_some() || s.is_dynamic_ssh() { return; }
    let raw_cwd = if p.cwd.is_empty() { &s.cwd } else { &p.cwd };
    if raw_cwd.is_empty() { return; }
    let cwd = PathBuf::from(crate::paths::expand_home(raw_cwd));
    let cfg = load_policy_for_cwd(&cwd).autopilot;
    if !cfg.auto_checkpoint_rot && !cfg.auto_ci_fix { return; }
    let (repo_root, failed_pr) = pane_repo_and_pr(&cwd, home);
    let health = ContextHealth::from_snapshot(p.telemetry.snapshot());
    let decision = evaluate_pane_triggers(rt, &cfg, p.id.raw(), health, p.state, failed_pr.as_ref(), now);
    apply_autopilot_decision(rt, s, p, &cwd, briefs_dir, locale, repo_root, failed_pr, decision);
}

pub(crate) fn tick_app_autopilot(app: &crate::app_state::AppState, now: Instant) {
    let mut rt = global_autopilot().lock().unwrap_or_else(|e| e.into_inner());
    if rt.last_tick.is_some_and(|prev| now.saturating_duration_since(prev) < TICK_INTERVAL) {
        return;
    }
    rt.last_tick = Some(now);
    let home = crate::paths::home_dir();
    let locale = current_locale();
    let briefs = app.config.briefs_dir.as_deref();
    for s in &app.sessions {
        for p in s.pane_registry.panes() {
            check_single_pane_autopilot(&mut rt, s, p, &home, briefs, locale, now);
        }
    }
}

#[allow(dead_code)]
pub fn stats_snapshot() -> AutopilotStats {
    global_autopilot().lock().unwrap_or_else(|e| e.into_inner()).stats()
}

#[allow(dead_code)]
pub fn events_snapshot() -> Vec<AutopilotEvent> {
    global_autopilot().lock().unwrap_or_else(|e| e.into_inner()).events()
}

#[cfg(test)]
#[path = "autopilot_tests.rs"]
mod tests;
