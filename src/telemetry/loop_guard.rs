//! Sliding-window runaway-loop detection and PreToolUse throttle logic for agent panes.

use std::{collections::{HashMap, VecDeque}, sync::{Mutex, OnceLock}, time::{Duration, Instant}};
use crate::sys::json_lite::{parse_json, JsonVal};

const WINDOW: Duration = Duration::from_secs(60);
const MAX_HISTORY_PER_PANE: usize = 256;
static GLOBAL_TRACKER: OnceLock<Mutex<LoopGuardTracker>> = OnceLock::new();

#[derive(Clone, Debug, PartialEq, Eq)]
struct ToolCallSample { at: Instant, tool: String, target: String }
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoopVerdict { Allow { count: u32, limit: u32 }, Throttle { count: u32, limit: u32, throttle_secs: u64, reason: String } }
#[derive(Clone, Debug, Default)]
pub struct LoopGuardTracker { panes: HashMap<u64, VecDeque<ToolCallSample>> }

fn normalize_tool_key(tool: &str, target: &str) -> (String, String) {
    let raw = tool.trim().to_ascii_lowercase();
    let clean_tool = if raw.is_empty() { "tool".to_owned() } else { raw };
    let words: Vec<&str> = target.split_whitespace().collect();
    let clipped: String = words.join(" ").chars().take(160).collect();
    (clean_tool, clipped)
}

fn prune_stale(q: &mut VecDeque<ToolCallSample>, now: Instant) {
    while q.front().is_some_and(|s| now.saturating_duration_since(s.at) > WINDOW) {
        q.pop_front();
    }
    while q.len() >= MAX_HISTORY_PER_PANE {
        q.pop_front();
    }
}

fn evaluate_counts(tool: &str, same: u32, total: u32, limit: u32, secs: u64) -> LoopVerdict {
    if same >= limit {
        let reason = format!("runaway retry loop: {same}x {tool} in 60s");
        return LoopVerdict::Throttle { count: same, limit, throttle_secs: secs, reason };
    }
    let burst = limit.saturating_mul(2);
    if total >= burst {
        let reason = format!("runaway tool burst: {total} calls in 60s");
        return LoopVerdict::Throttle { count: total, limit: burst, throttle_secs: secs, reason };
    }
    LoopVerdict::Allow { count: same, limit }
}

fn count_matching_samples(q: &VecDeque<ToolCallSample>, tool: &str, target: &str) -> u32 {
    let mut same = 0u32;
    for s in q {
        if s.tool == tool && s.target == target {
            same += 1;
        }
    }
    same
}

impl LoopGuardTracker {
    pub fn reset(&mut self, pane_id: u64) {
        if let Some(q) = self.panes.get_mut(&pane_id) {
            q.clear();
        } else {
            self.panes.remove(&pane_id);
        }
    }

    pub fn record_and_check(
        &mut self, pane_id: u64, tool: &str, target: &str, now: Instant, limit: u32, secs: u64,
    ) -> LoopVerdict {
        if limit == 0 {
            return LoopVerdict::Allow { count: 0, limit: 0 };
        }
        let (norm_tool, norm_target) = normalize_tool_key(tool, target);
        let q = self.panes.entry(pane_id).or_default();
        prune_stale(q, now);
        q.push_back(ToolCallSample { at: now, tool: norm_tool.clone(), target: norm_target.clone() });
        let same = count_matching_samples(q, &norm_tool, &norm_target);
        evaluate_counts(&norm_tool, same, q.len() as u32, limit, secs)
    }
}

fn extract_tool_target(input_val: Option<&JsonVal>) -> Option<String> {
    let val = input_val?;
    for key in ["command", "file_path", "path", "pattern", "query", "url"] {
        if let Some(s) = val.get(key).and_then(JsonVal::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            return Some(s.chars().take(160).collect());
        }
    }
    None
}

pub fn parse_pre_tool_use_json(raw: &str) -> Option<(String, Option<String>)> {
    let val = parse_json(raw.trim()).ok()?;
    let tool = val.get("tool_name").or_else(|| val.get("tool"))?.as_str()?.trim();
    if tool.is_empty() {
        return None;
    }
    let fallback_tgt = val.get("target").and_then(JsonVal::as_str).map(|s| s.trim().to_owned());
    let target = extract_tool_target(val.get("tool_input")).or(fallback_tgt);
    Some((tool.to_owned(), target))
}

#[allow(dead_code)]
pub fn claude_pre_tool_use_hook_command(bin: &str) -> String {
    let env_guard = "[ -n \"$AKHTERM_PANE_ID\" ]";
    let ctl = format!("\"{bin}\" ctl guard-check");
    let flags = "--pane \"$AKHTERM_PANE_ID\" --stdin --cost-check";
    let full = format!("{env_guard} && {ctl} {flags}");
    full
}

fn reset_guard_pane(tracker: &mut LoopGuardTracker, pane_id: u64) -> Result<String, String> {
    tracker.reset(pane_id);
    let msg = format!("guard reset for pane {pane_id}");
    Ok(msg)
}

fn format_guard_verdict(verdict: LoopVerdict) -> Result<String, String> {
    match verdict {
        LoopVerdict::Allow { count, limit } => Ok(format!("allow ({count}/{limit})")),
        LoopVerdict::Throttle { throttle_secs, reason, .. } => Err(format!("throttle:{throttle_secs}:{reason}")),
    }
}

fn check_cost_block(pane_id: u64, cost_check: bool) -> Result<(), String> {
    if cost_check {
        if let Some(reason) = crate::budget_guard::check_pane_budget_block(pane_id) {
            return Err(format!("throttle:0:{reason}"));
        }
    }
    Ok(())
}

fn effective_limits(limit_ov: Option<u32>, secs_ov: Option<u64>) -> (u32, u64) {
    let cfg = crate::budget_guard::current_config();
    (limit_ov.unwrap_or(cfg.loop_burst_limit), secs_ov.unwrap_or(cfg.loop_throttle_secs))
}

pub fn evaluate_ctl_guard(
    pane_id: u64, tool: &str, target: Option<&str>, reset: bool, cost_check: bool,
) -> Result<String, String> {
    evaluate_ctl_guard_with_limits(pane_id, tool, target, reset, cost_check, None, None)
}

pub fn evaluate_ctl_guard_with_limits(
    pane_id: u64, tool: &str, target: Option<&str>, reset: bool, cost_check: bool,
    limit_ov: Option<u32>, secs_ov: Option<u64>,
) -> Result<String, String> {
    let cell = GLOBAL_TRACKER.get_or_init(|| Mutex::new(LoopGuardTracker::default()));
    let mut tracker = cell.lock().unwrap_or_else(|e| e.into_inner());
    if reset { return reset_guard_pane(&mut tracker, pane_id); }
    check_cost_block(pane_id, cost_check)?;
    let (limit, secs) = effective_limits(limit_ov, secs_ov);
    let verdict = tracker.record_and_check(pane_id, tool, target.unwrap_or(""), Instant::now(), limit, secs);
    format_guard_verdict(verdict)
}

#[cfg(test)]
#[path = "loop_guard_tests.rs"]
mod tests;
