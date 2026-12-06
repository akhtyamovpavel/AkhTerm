//! Unified Ring-0 Policy Engine, audit ring buffer, and PreToolUse verdict coordinator.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::policy_config::{load_policy_for_cwd, PolicyConfig, PolicyMode};
use crate::policy_gates::{
    check_command_deny, check_file_lease, check_mi_commit_gate, is_file_write_tool,
    is_git_commit_command, is_shell_tool, resolve_target_path, FileLease, LeaseTable, SiblingEdit,
};

const MAX_AUDIT_ENTRIES: usize = 256;
static GLOBAL_POLICY: OnceLock<Mutex<PolicyRuntime>> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyGateKind {
    Budget,
    Command,
    FileLease,
    MiQuality,
    Loop,
}

impl PolicyGateKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Budget => "budget",
            Self::Command => "command",
            Self::FileLease => "file-lease",
            Self::MiQuality => "mi",
            Self::Loop => "loop",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyAction {
    Warn,
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyAuditEntry {
    pub ts_secs: u64,
    pub pane_id: u64,
    pub gate: PolicyGateKind,
    pub action: PolicyAction,
    pub tool: String,
    pub target: String,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PolicyStats {
    pub checked: u64,
    pub warned: u64,
    pub blocked: u64,
    pub active_leases: usize,
}

#[derive(Clone, Debug, Default)]
pub struct GuardContext {
    pub pane_id: u64,
    pub agent: String,
    pub branch: String,
    pub title: String,
    pub cwd: Option<PathBuf>,
    pub siblings: Vec<SiblingEdit>,
}

#[derive(Clone, Debug, Default)]
pub struct PolicyRuntime {
    pub leases: LeaseTable,
    audit: VecDeque<PolicyAuditEntry>,
    overrides: HashMap<u64, Instant>,
    checked: u64,
    warned: u64,
    blocked: u64,
}

fn unix_secs_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn make_audit_entry(
    pane_id: u64, gate: PolicyGateKind, action: PolicyAction, tool: &str, target: &str, reason: &str,
) -> PolicyAuditEntry {
    PolicyAuditEntry {
        ts_secs: unix_secs_now(),
        pane_id,
        gate,
        action,
        tool: tool.to_owned(),
        target: target.chars().take(160).collect(),
        reason: reason.to_owned(),
    }
}

impl PolicyRuntime {
    fn has_active_override(&mut self, pane_id: u64, now: Instant) -> bool {
        self.overrides.retain(|_, exp| *exp > now);
        self.overrides.contains_key(&pane_id)
    }

    pub fn set_override(&mut self, pane_id: u64, ttl: Duration, now: Instant) {
        self.overrides.insert(pane_id, now + ttl);
    }

    fn record_audit(
        &mut self, pane_id: u64, gate: PolicyGateKind, action: PolicyAction, tool: &str, target: &str, reason: &str,
    ) {
        if self.audit.len() >= MAX_AUDIT_ENTRIES {
            self.audit.pop_front();
        }
        match action {
            PolicyAction::Warn => self.warned = self.warned.saturating_add(1),
            PolicyAction::Block => self.blocked = self.blocked.saturating_add(1),
        }
        self.audit.push_back(make_audit_entry(pane_id, gate, action, tool, target, reason));
    }

    pub fn stats(&self) -> PolicyStats {
        PolicyStats {
            checked: self.checked,
            warned: self.warned,
            blocked: self.blocked,
            active_leases: self.leases.len(),
        }
    }

    pub fn audit_entries(&self) -> Vec<PolicyAuditEntry> {
        self.audit.iter().cloned().collect()
    }
}

fn make_file_lease(ctx: &GuardContext, now: Instant) -> FileLease {
    FileLease {
        pane_id: ctx.pane_id,
        agent: ctx.agent.clone(),
        branch: ctx.branch.clone(),
        title: ctx.title.clone(),
        acquired_at: now,
    }
}

fn update_leases_after_pass(rt: &mut PolicyRuntime, ctx: &GuardContext, tool: &str, target: &str, now: Instant) {
    let Some(cwd) = ctx.cwd.as_deref() else { return };
    if is_shell_tool(tool) && is_git_commit_command(target) {
        rt.leases.release_pane(ctx.pane_id);
    } else if is_file_write_tool(tool) {
        if let Some(resolved) = resolve_target_path(cwd, target) {
            rt.leases.acquire(resolved, make_file_lease(ctx, now));
        }
    }
}

fn find_policy_violation(
    rt: &PolicyRuntime, cfg: &PolicyConfig, ctx: &GuardContext, tool: &str, target: &str,
) -> Option<(PolicyGateKind, String)> {
    if let Some(reason) = check_command_deny(tool, target, &cfg.deny_commands) {
        return Some((PolicyGateKind::Command, reason));
    }
    let cwd = ctx.cwd.as_deref()?;
    if cfg.leases.enabled {
        if let Some(reason) = check_file_lease(tool, target, cwd, ctx.pane_id, &rt.leases, &ctx.siblings) {
            return Some((PolicyGateKind::FileLease, reason));
        }
    }
    check_mi_commit_gate(tool, target, cwd, &cfg.mi).map(|r| (PolicyGateKind::MiQuality, r))
}

fn resolve_violation(
    rt: &mut PolicyRuntime, mode: PolicyMode, pane_id: u64, gate: PolicyGateKind,
    tool: &str, target: &str, reason: &str, now: Instant,
) -> Result<Option<String>, String> {
    let enforce = mode == PolicyMode::Enforce && !rt.has_active_override(pane_id, now);
    let action = if enforce { PolicyAction::Block } else { PolicyAction::Warn };
    rt.record_audit(pane_id, gate, action, tool, target, reason);
    let formatted = format!("[policy:{}] {reason}", gate.as_str());
    if enforce { Err(format!("throttle:0:{formatted}")) } else { Ok(Some(format!("warn:{formatted}"))) }
}

pub fn evaluate_with_config(
    rt: &mut PolicyRuntime, cfg: &PolicyConfig, ctx: &GuardContext, tool: &str, target: &str, now: Instant,
) -> Result<Option<String>, String> {
    rt.checked = rt.checked.saturating_add(1);
    rt.leases.prune(now, Duration::from_secs(cfg.leases.ttl_secs));
    if cfg.mode == PolicyMode::Off {
        return Ok(None);
    }
    if let Some((gate, reason)) = find_policy_violation(rt, cfg, ctx, tool, target) {
        return resolve_violation(rt, cfg.mode, ctx.pane_id, gate, tool, target, &reason, now);
    }
    if cfg.leases.enabled {
        update_leases_after_pass(rt, ctx, tool, target, now);
    }
    Ok(None)
}

fn load_effective_config(cwd: Option<&Path>) -> PolicyConfig {
    cwd.map(load_policy_for_cwd).unwrap_or_else(PolicyConfig::default_warn)
}

fn run_loop_and_record(
    rt: &mut PolicyRuntime, cfg: &PolicyConfig, ctx: &GuardContext,
    tool: &str, target: Option<&str>, cost_check: bool, warn_note: Option<String>,
) -> Result<String, String> {
    let res = crate::loop_guard::evaluate_ctl_guard_with_limits(
        ctx.pane_id, tool, target, false, cost_check, cfg.loop_burst_limit, cfg.loop_throttle_secs,
    );
    match res {
        Ok(msg) => Ok(warn_note.unwrap_or(msg)),
        Err(err) => {
            let gate = if err.contains("budget") { PolicyGateKind::Budget } else { PolicyGateKind::Loop };
            rt.record_audit(ctx.pane_id, gate, PolicyAction::Block, tool, target.unwrap_or(""), &err);
            Err(err)
        }
    }
}

pub fn evaluate_policy_guard(
    ctx: &GuardContext, tool: &str, target: Option<&str>, reset: bool, cost_check: bool,
) -> Result<String, String> {
    let mut rt = global_policy().lock().unwrap_or_else(|e| e.into_inner());
    if reset {
        rt.leases.release_pane(ctx.pane_id);
        return crate::loop_guard::evaluate_ctl_guard(ctx.pane_id, tool, target, true, cost_check);
    }
    let cfg = load_effective_config(ctx.cwd.as_deref());
    let warn_note = evaluate_with_config(&mut rt, &cfg, ctx, tool, target.unwrap_or(""), Instant::now())?;
    run_loop_and_record(&mut rt, &cfg, ctx, tool, target, cost_check, warn_note)
}

fn pane_local_cwd(s: &crate::session::TermSession, p: &crate::pane_registry::PaneRecord) -> Option<PathBuf> {
    let is_local = s.remote().is_none() && p.proc_info.ssh_host.is_empty() && !s.is_dynamic_ssh();
    let raw = if p.cwd.is_empty() { &s.cwd } else { &p.cwd };
    (is_local && !raw.is_empty()).then(|| PathBuf::from(crate::paths::expand_home(raw)))
}

fn branch_for_cwd(cwd: Option<&Path>, home: &str) -> String {
    cwd.and_then(|d| crate::git_status::resolve_git_repo(&d.to_string_lossy(), home))
        .map(|(_, head)| head.head)
        .unwrap_or_default()
}

fn find_pane_meta(app: &crate::app_state::AppState, pid: u64, home: &str) -> GuardContext {
    let target = crate::pane_registry::PaneId::new(pid);
    for s in &app.sessions {
        if let Some(p) = s.pane_registry.get(target) {
            let cwd = pane_local_cwd(s, p);
            let branch = branch_for_cwd(cwd.as_deref(), home);
            return GuardContext { pane_id: pid, agent: p.effective_agent(), branch, title: s.title.clone(), cwd, siblings: Vec::new() };
        }
    }
    GuardContext { pane_id: pid, ..Default::default() }
}

fn map_sibling_status(
    self_wt: &str, other_id: u64, agent: &str, branch: &str, title: &str,
    status: &crate::git_status::GitRepoStatus, out: &mut Vec<SiblingEdit>,
) {
    let root = Path::new(self_wt);
    for f in &status.files {
        if let Some(file_path) = resolve_target_path(root, &f.path) {
            out.push(SiblingEdit { pane_id: other_id, agent: agent.into(), branch: branch.into(), title: title.into(), file_path });
        }
    }
}

fn same_family_other_wt(raw_cwd: &str, self_wt: &str, self_family: &Path, home: &str) -> Option<String> {
    let (other_wt, head) = crate::git_status::resolve_git_repo(raw_cwd, home)?;
    if other_wt == self_wt {
        return None;
    }
    let (other_family, ..) = crate::conflict_radar::resolve_git_dirs(Path::new(&other_wt))?;
    (other_family == self_family).then_some(head.head)
}

fn append_worktree_siblings(
    app: &crate::app_state::AppState, ctx: &mut GuardContext, self_wt: &str, home: &str,
) {
    let Some((self_family, ..)) = crate::conflict_radar::resolve_git_dirs(Path::new(self_wt)) else { return };
    let git_map = app.git_scheduler.snapshot();
    for s in app.sessions.iter().filter(|s| s.remote().is_none() && !s.is_dynamic_ssh()) {
        for p in s.pane_registry.panes().iter().filter(|p| p.id.raw() != ctx.pane_id) {
            let raw_cwd = if p.cwd.is_empty() { &s.cwd } else { &p.cwd };
            let Some(branch) = same_family_other_wt(raw_cwd, self_wt, &self_family, home) else { continue };
            if let Some(st) = crate::git_status::lookup_git_status(&git_map, raw_cwd, home) {
                map_sibling_status(self_wt, p.id.raw(), &p.effective_agent(), &branch, &s.title, st, &mut ctx.siblings);
            }
        }
    }
}

pub(crate) fn collect_guard_context(app: &crate::app_state::AppState, pid: u64) -> GuardContext {
    let home = crate::paths::home_dir();
    let mut ctx = find_pane_meta(app, pid, &home);
    if let Some(cwd) = ctx.cwd.as_deref() {
        if let Some((self_wt, _)) = crate::git_status::resolve_git_repo(&cwd.to_string_lossy(), &home) {
            append_worktree_siblings(app, &mut ctx, &self_wt, &home);
        }
    }
    ctx
}

fn global_policy() -> &'static Mutex<PolicyRuntime> {
    GLOBAL_POLICY.get_or_init(|| Mutex::new(PolicyRuntime::default()))
}

#[allow(dead_code)]
pub fn record_pane_override(pane_id: u64, ttl: Duration) {
    global_policy().lock().unwrap_or_else(|e| e.into_inner()).set_override(pane_id, ttl, Instant::now());
}

#[allow(dead_code)]
pub fn audit_snapshot() -> Vec<PolicyAuditEntry> {
    global_policy().lock().unwrap_or_else(|e| e.into_inner()).audit_entries()
}

#[allow(dead_code)]
pub fn stats_snapshot() -> PolicyStats {
    global_policy().lock().unwrap_or_else(|e| e.into_inner()).stats()
}

#[allow(dead_code)]
pub fn leases_snapshot() -> Vec<(PathBuf, FileLease)> {
    global_policy().lock().unwrap_or_else(|e| e.into_inner()).leases.snapshot()
}

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
