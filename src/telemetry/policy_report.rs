//! Hypervisor Policy/Autopilot status formatter for `akhterm-ctl policy`, Remote API v2, and HUD.

use std::time::Duration;

use crate::autopilot::{self, AutopilotStats};
use crate::paths::shorten_home;
use crate::policy_engine::{self, PolicyAction, PolicyAuditEntry, PolicyStats};
use crate::policy_gates::FileLease;
use crate::remote::http::RemoteBridgeResponse;
use crate::sys::json_lite::{format_compact, JsonVal};

fn num_val(n: u64) -> JsonVal {
    JsonVal::Number(n.to_string())
}

fn policy_stats_json(s: PolicyStats) -> JsonVal {
    JsonVal::Object(vec![
        ("checked".into(), num_val(s.checked)),
        ("warned".into(), num_val(s.warned)),
        ("blocked".into(), num_val(s.blocked)),
        ("active_leases".into(), num_val(s.active_leases as u64)),
    ])
}

fn autopilot_stats_json(a: AutopilotStats) -> JsonVal {
    JsonVal::Object(vec![
        ("handled_by_hypervisor".into(), num_val(a.handled_by_hypervisor)),
        ("escalated_to_human".into(), num_val(a.escalated_to_human)),
        ("auto_ci_injections".into(), num_val(a.auto_ci_injections)),
        ("auto_checkpoints".into(), num_val(a.auto_checkpoints)),
        ("suppressed_alerts".into(), num_val(a.suppressed_alerts)),
    ])
}

fn lease_json(path: &std::path::Path, lease: &FileLease) -> JsonVal {
    JsonVal::Object(vec![
        ("path".into(), JsonVal::Str(shorten_home(&path.to_string_lossy()))),
        ("pane_id".into(), num_val(lease.pane_id)),
        ("agent".into(), JsonVal::Str(lease.agent.clone())),
        ("branch".into(), JsonVal::Str(lease.branch.clone())),
    ])
}

fn audit_json(e: &PolicyAuditEntry) -> JsonVal {
    let act = if e.action == PolicyAction::Block { "block" } else { "warn" };
    JsonVal::Object(vec![
        ("ts_secs".into(), num_val(e.ts_secs)),
        ("pane_id".into(), num_val(e.pane_id)),
        ("gate".into(), JsonVal::Str(e.gate.as_str().into())),
        ("action".into(), JsonVal::Str(act.into())),
        ("tool".into(), JsonVal::Str(e.tool.clone())),
        ("reason".into(), JsonVal::Str(e.reason.clone())),
    ])
}

pub fn build_policy_status_json() -> String {
    let p = policy_engine::stats_snapshot();
    let a = autopilot::stats_snapshot();
    let migrations = crate::session_migrate::lineage_snapshot().len() as u64;
    let leases: Vec<JsonVal> = policy_engine::leases_snapshot()
        .iter()
        .take(32)
        .map(|(path, l)| lease_json(path, l))
        .collect();
    let audit: Vec<JsonVal> = policy_engine::audit_snapshot()
        .iter()
        .rev()
        .take(24)
        .map(audit_json)
        .collect();
    let obj = JsonVal::Object(vec![
        ("ok".into(), JsonVal::Bool(true)),
        ("policy".into(), policy_stats_json(p)),
        ("autopilot".into(), autopilot_stats_json(a)),
        ("migrations".into(), num_val(migrations)),
        ("leases".into(), JsonVal::Array(leases)),
        ("audit".into(), JsonVal::Array(audit)),
    ]);
    format_compact(&obj)
}

fn format_leases_text() -> String {
    let leases = policy_engine::leases_snapshot();
    if leases.is_empty() {
        return "no active file leases".to_owned();
    }
    leases
        .iter()
        .map(|(p, l)| format!("{} <- pane #{} ({}, {})", shorten_home(&p.to_string_lossy()), l.pane_id, l.agent, l.branch))
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_audit_text() -> String {
    let entries = policy_engine::audit_snapshot();
    if entries.is_empty() {
        return "no policy interventions recorded".to_owned();
    }
    entries
        .iter()
        .rev()
        .take(20)
        .map(|e| {
            let tag = if e.action == PolicyAction::Block { "BLOCK" } else { "WARN" };
            format!("[{tag}][{}] pane #{} {}: {}", e.gate.as_str(), e.pane_id, e.tool, e.reason)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_status_text() -> String {
    let p = policy_engine::stats_snapshot();
    let a = autopilot::stats_snapshot();
    let m = crate::session_migrate::lineage_snapshot().len();
    format!(
        "policy: checked={} blocked={} warned={} leases={} | autopilot: handled={} auto_ci={} auto_cp={} suppressed={} | migrations={}",
        p.checked, p.blocked, p.warned, p.active_leases,
        a.handled_by_hypervisor, a.auto_ci_injections, a.auto_checkpoints, a.suppressed_alerts, m
    )
}

pub fn handle_policy_ctl(action: &str, pane_id: Option<u64>, secs: u64) -> Result<String, String> {
    match action.trim().to_ascii_lowercase().as_str() {
        "" | "status" => Ok(format_status_text()),
        "json" => Ok(build_policy_status_json()),
        "leases" => Ok(format_leases_text()),
        "audit" => Ok(format_audit_text()),
        "override" => {
            let pid = pane_id.filter(|&id| id > 0).ok_or_else(|| "policy override requires --pane <id>".to_owned())?;
            let clamped = secs.clamp(10, 600);
            policy_engine::record_pane_override(pid, Duration::from_secs(clamped));
            Ok(format!("policy override granted for pane #{pid} ({clamped}s)"))
        }
        other => Err(format!("unknown policy action '{other}' (expected status|leases|audit|override)")),
    }
}

pub fn handle_v2_policy_status() -> RemoteBridgeResponse {
    RemoteBridgeResponse::OkJson(build_policy_status_json())
}

pub fn handle_v2_policy_override(pane_id: &str, secs: u64) -> RemoteBridgeResponse {
    let Some(pid) = pane_id.trim().parse::<u64>().ok().filter(|&n| n > 0) else {
        return RemoteBridgeResponse::Error("invalid pane_id".into());
    };
    let clamped = secs.clamp(10, 600);
    policy_engine::record_pane_override(pid, Duration::from_secs(clamped));
    let body = format_compact(&JsonVal::Object(vec![
        ("ok".into(), JsonVal::Bool(true)),
        ("pane_id".into(), num_val(pid)),
        ("override_secs".into(), num_val(clamped)),
    ]));
    RemoteBridgeResponse::OkJson(body)
}
