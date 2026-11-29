use super::*;
use std::os::unix::fs::PermissionsExt;

#[test]
fn parses_budget_and_guard_config_fields() {
    let mut cfg = GuardConfig::default();
    assert!(apply_guard_config_field(&mut cfg, "session-budget-usd", "$4.50"));
    assert!(apply_guard_config_field(&mut cfg, "daily-budget-usd", "25"));
    assert!(apply_guard_config_field(&mut cfg, "loop-burst-limit", "12"));
    assert!(apply_guard_config_field(&mut cfg, "loop-throttle-secs", "9"));
    assert!(apply_guard_config_field(&mut cfg, "paste-guard", "off"));
    assert!(apply_guard_config_field(&mut cfg, "redact-secrets", "true"));
    assert_eq!(cfg.session_cap_usd, Some(4.5));
    assert_eq!(cfg.daily_cap_usd, Some(25.0));
    assert_eq!(cfg.loop_burst_limit, 12);
    assert_eq!(cfg.loop_throttle_secs, 9);
    assert!(!cfg.paste_guard_enabled && cfg.redact_secrets_enabled);
    assert!(apply_guard_config_field(&mut cfg, "session-budget-usd", "off"));
    assert_eq!(cfg.session_cap_usd, None);
    assert!(!apply_guard_config_field(&mut cfg, "daily-budget-usd", "-5"));
}

#[test]
fn estimates_costs_from_snapshot_cost_or_model_rates() {
    let mut snap = TokenSnapshot { source: TelemetrySource::Claude, input_tokens: 1_000_000, output_tokens: 100_000, ..Default::default() };
    let est = estimate_snapshot_cost_usd(&snap, "Claude");
    assert!((est - 4.5).abs() < 0.01, "expected ~$4.50, got {est}");
    snap.cost_usd = Some(1.23);
    assert!((estimate_snapshot_cost_usd(&snap, "Claude") - 1.23).abs() < 1e-6);
}

#[test]
fn ledger_tracks_hwm_deltas_resets_on_new_day_and_saves_with_0600() {
    let dir = std::env::temp_dir().join(format!("akhterm_budget_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let path = dir.join("ledger.tsv");
    let mut ledger = BudgetLedger::for_day("2026-11-29".into());
    let cfg = GuardConfig { session_cap_usd: Some(2.0), daily_cap_usd: Some(5.0), ..Default::default() };
    let samples = vec![SessionCostSample { key: "k1".into(), pane_ids: vec![1], project: "~/proj".into(), model: "Claude".into(), cost_usd: 1.65, is_active: true }];
    let snap1 = evaluate_ledger_and_caps("2026-11-29", &samples, &cfg, &mut ledger);
    let snap2 = evaluate_ledger_and_caps("2026-11-29", &samples, &cfg, &mut ledger);
    assert!((snap1.daily_total_usd - 1.65).abs() < 1e-6);
    assert!((snap2.daily_total_usd - 1.65).abs() < 1e-6);
    assert!(snap2.session_warn && !snap2.session_exceeded);
    save_ledger(&path, &mut ledger);
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let reloaded = load_ledger(&path, "2026-11-29");
    assert!((reloaded.daily_total() - 1.65).abs() < 1e-5);
    assert_eq!(load_ledger(&path, "2026-11-30").daily_total(), 0.0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn budget_escalation_sets_alert_and_bilingual_markup_without_arrows() {
    let mut ledger = BudgetLedger::for_day("2026-11-29".into());
    let cfg = GuardConfig { session_cap_usd: Some(1.0), daily_cap_usd: Some(2.0), ..Default::default() };
    let samples = vec![SessionCostSample { key: "k1".into(), pane_ids: vec![7], project: "~/app".into(), model: "Codex".into(), cost_usd: 1.25, is_active: true }];
    let snap = evaluate_ledger_and_caps("2026-11-29", &samples, &cfg, &mut ledger);
    assert!(snap.session_exceeded);
    let mut view = TokensViewData { button_label: Some("Tokens · ctx 10k ▾".into()), alert: ContextAlert::Normal, health: Default::default(), markup: None };
    escalate_budget_view(&snap, &mut view, UiLocale::Ru);
    assert_eq!(view.alert, ContextAlert::High);
    assert!(view.button_label.as_deref().unwrap_or("").contains("Лимит"));
    let body = view.markup.unwrap();
    assert!(body.contains("Бюджеты расхода") && !body.contains("->") && !body.contains('→'));
}

#[test]
fn budget_guard_modules_meet_grade_b_mi_gate() {
    let (_, _, mi) = crate::mi::compute_file_mi(include_str!("budget_guard.rs"));
    let (_, _, test_mi) = crate::mi::compute_file_mi(include_str!("budget_guard_tests.rs"));
    assert!(mi >= 62.0, "budget_guard.rs MI {mi:.2} < 62.0");
    assert!(test_mi >= 58.0, "budget_guard_tests.rs MI {test_mi:.2} < 58.0");
}
