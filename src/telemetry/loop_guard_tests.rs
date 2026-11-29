use super::*;
use crate::sys::ctl_cli::{parse_cli_args, CliCommand};
use crate::sys::ctl_protocol::{decode_request, encode_request, CtlRequest};

#[test]
fn detects_identical_retry_loop_burst_and_allows_after_window_or_reset() {
    let mut tracker = LoopGuardTracker::default();
    let t0 = Instant::now();
    for step in 0..3 {
        let v = tracker.record_and_check(9, "Bash", "cargo test", t0 + Duration::from_secs(step), 4, 5);
        assert!(matches!(v, LoopVerdict::Allow { .. }));
    }
    let blocked = tracker.record_and_check(9, "Bash", "cargo test", t0 + Duration::from_secs(3), 4, 5);
    assert!(matches!(blocked, LoopVerdict::Throttle { count: 4, limit: 4, throttle_secs: 5, .. }));

    let aged = tracker.record_and_check(9, "Bash", "cargo test", t0 + Duration::from_secs(65), 4, 5);
    assert!(matches!(aged, LoopVerdict::Allow { count: 1, .. }));

    tracker.reset(9);
    let after_reset = tracker.record_and_check(9, "Bash", "cargo test", t0 + Duration::from_secs(66), 4, 5);
    assert!(matches!(after_reset, LoopVerdict::Allow { count: 1, .. }));
}

#[test]
fn detects_total_tool_burst_and_respects_disabled_limit() {
    let mut tracker = LoopGuardTracker::default();
    let t0 = Instant::now();
    for idx in 0..5 {
        let v = tracker.record_and_check(2, "Read", &format!("file_{idx}.rs"), t0, 3, 7);
        assert!(matches!(v, LoopVerdict::Allow { .. }));
    }
    let burst = tracker.record_and_check(2, "Read", "file_5.rs", t0, 3, 7);
    assert!(matches!(burst, LoopVerdict::Throttle { count: 6, limit: 6, throttle_secs: 7, .. }));
    assert!(matches!(tracker.record_and_check(2, "Read", "x", t0, 0, 5), LoopVerdict::Allow { count: 0, limit: 0 }));
}

#[test]
fn parses_claude_pre_tool_use_stdin_and_formats_hook_snippet() {
    let raw = r#"{"tool_name":"Edit","tool_input":{"file_path":"src/main.rs","old_string":"a"}}"#;
    let (tool, target) = parse_pre_tool_use_json(raw).expect("parse hook stdin");
    assert_eq!(tool, "Edit");
    assert_eq!(target.as_deref(), Some("src/main.rs"));
    let cmd = claude_pre_tool_use_hook_command("/usr/bin/akhterm");
    assert!(cmd.contains("guard-check") && cmd.contains("--stdin") && cmd.contains("--cost-check"));
}

#[test]
fn round_trips_guard_check_protocol_and_parses_cli() {
    let req = CtlRequest::GuardCheck { pane_id: Some("12".into()), tool: "Bash".into(), target: Some("rm".into()), reset: false, cost_check: true };
    let wire = encode_request(&req);
    assert_eq!(decode_request(&wire), Ok(req.clone()));

    let args: Vec<String> = ["ctl", "guard-check", "--pane", "12", "--tool", "Bash", "--target", "rm", "--cost-check"]
        .iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(parse_cli_args(&args, None, None).unwrap(), CliCommand::Request { socket: None, request: req, json_output: false });

    assert!(crate::ctl_cli::v2::exit_code_for_error("throttle:5:runaway retry loop").is_some());
    assert!(crate::ctl_cli::v2::exit_code_for_error("plain error").is_none());
}

#[test]
fn loop_guard_modules_meet_grade_b_mi_gate() {
    let (_, _, mi) = crate::mi::compute_file_mi(include_str!("loop_guard.rs"));
    let (_, _, test_mi) = crate::mi::compute_file_mi(include_str!("loop_guard_tests.rs"));
    assert!(mi >= 62.0, "loop_guard.rs MI {mi:.2} < 62.0");
    assert!(test_mi >= 58.0, "loop_guard_tests.rs MI {test_mi:.2} < 58.0");
}
