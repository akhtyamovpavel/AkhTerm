//! Unit, escalation filter, cooldown/dedup, and MI gate tests for M3 Zero-Babysitting Autopilot.

use super::*;
use crate::agent_handoff::ContextSeverity;
use crate::policy_config::{parse_policy_toml, POLICY_FILE_NAME};
use crate::pr_ci::FailedCheck;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

static AP_SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = AP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("akhterm-ap-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn sample_failed_pr(num: u64, check_name: &str) -> PrCiInfo {
    PrCiInfo {
        number: num,
        title: "Fix".into(),
        url: format!("https://github.com/o/r/pull/{num}"),
        head_branch: "feature/x".into(),
        is_draft: false,
        state: "OPEN".into(),
        passed: 1,
        failed: 1,
        pending: 0,
        failed_checks: vec![FailedCheck { name: check_name.into(), details_url: String::new(), run_id: None, job_id: None }],
    }
}

#[test]
fn parses_opt_in_autopilot_policy_section_and_defaults_disabled() {
    let def = AutopilotConfig::default();
    assert!(!def.auto_ci_fix && !def.auto_checkpoint_rot && !def.escalation_only_human);
    assert_eq!(def.cooldown_secs, 300);

    let raw = "[autopilot]\nauto_ci_fix = true\nauto_checkpoint_rot = true\nescalation_only_human = true\ncooldown_secs = 60\n";
    let cfg = parse_policy_toml(raw, None);
    assert!(cfg.autopilot.auto_ci_fix && cfg.autopilot.auto_checkpoint_rot && cfg.autopilot.escalation_only_human);
    assert_eq!(cfg.autopilot.cooldown_secs, 60);
}

#[test]
fn escalation_filter_separates_hypervisor_handled_from_needs_human() {
    assert_eq!(classify_event(EscalationTrigger::Approval, true), EventBucket::NeedsHuman);
    assert_eq!(classify_event(EscalationTrigger::Error, true), EventBucket::NeedsHuman);
    assert_eq!(classify_event(EscalationTrigger::BudgetCeiling, true), EventBucket::NeedsHuman);
    assert_eq!(classify_event(EscalationTrigger::PolicyBlocked, false), EventBucket::HandledByHypervisor);
    assert_eq!(classify_event(EscalationTrigger::AutoCiFix, false), EventBucket::HandledByHypervisor);
    assert_eq!(classify_event(EscalationTrigger::Done, false), EventBucket::NeedsHuman);
    assert_eq!(classify_event(EscalationTrigger::Done, true), EventBucket::HandledByHypervisor);

    let dir = temp_dir("esc");
    fs::write(dir.join(POLICY_FILE_NAME), "[autopilot]\nescalation_only_human = true\n").unwrap();
    assert!(should_escalate_remote_alert("waiting", Some(&dir)));
    assert!(should_escalate_remote_alert("error", Some(&dir)));
    assert!(!should_escalate_remote_alert("done", Some(&dir)));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn autopilot_triggers_checkpoint_on_context_rot_and_ci_fix_with_cooldown_dedup() {
    let mut rt = AutopilotRuntime::default();
    let cfg = AutopilotConfig { auto_ci_fix: true, auto_checkpoint_rot: true, escalation_only_human: true, cooldown_secs: 60 };
    let crit = ContextHealth { severity: ContextSeverity::Critical, fill_pct: Some(90), cache_drop: false, cache_prev_pct: None, cache_curr_pct: None };
    let healthy = ContextHealth::default();
    let pr1 = sample_failed_pr(160, "build-deb");
    let t0 = Instant::now();

    assert_eq!(evaluate_pane_triggers(&mut rt, &cfg, 5, crit, WorkState::Working, None, t0), AutopilotDecision::StageRotCheckpoint);
    assert_eq!(evaluate_pane_triggers(&mut rt, &cfg, 5, crit, WorkState::Working, None, t0 + Duration::from_secs(10)), AutopilotDecision::None);

    assert_eq!(evaluate_pane_triggers(&mut rt, &cfg, 5, healthy, WorkState::Working, Some(&pr1), t0), AutopilotDecision::None);
    assert_eq!(evaluate_pane_triggers(&mut rt, &cfg, 5, healthy, WorkState::Ready, Some(&pr1), t0), AutopilotDecision::InjectFailedCi("pr#160:build-deb".into()));
    assert_eq!(evaluate_pane_triggers(&mut rt, &cfg, 5, healthy, WorkState::Ready, Some(&pr1), t0 + Duration::from_secs(120)), AutopilotDecision::None);

    let pr2 = sample_failed_pr(160, "build-rpm");
    assert_eq!(evaluate_pane_triggers(&mut rt, &cfg, 5, healthy, WorkState::Idle, Some(&pr2), t0 + Duration::from_secs(120)), AutopilotDecision::InjectFailedCi("pr#160:build-rpm".into()));
}

#[test]
fn autopilot_module_meets_grade_b_maintainability_index_target() {
    for (name, src) in [
        ("autopilot.rs", include_str!("autopilot.rs")),
        ("policy_config.rs", include_str!("policy_config.rs")),
    ] {
        let (_, _, mi) = crate::mi::compute_file_mi(src);
        assert!(mi >= 60.0, "{name} MI {mi:.2} must be >= 60.0");
    }
}
