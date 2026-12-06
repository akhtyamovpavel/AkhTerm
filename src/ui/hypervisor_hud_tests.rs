//! Unit, CTL policy CLI, Remote API v2, headless GTK HUD, and MI gate tests for M4.

use super::*;
use crate::policy_report::{build_policy_status_json, handle_policy_ctl, handle_v2_policy_override};
use crate::remote::auth::TokenScope;
use crate::remote::http::{HttpRequest, RemoteBridgeRequest, RemoteBridgeResponse};
use crate::remote_api_v2::{check_token_scope, parse_v2_bridge_request, V2BridgeRequest};
use crate::sys::ctl_cli::{parse_cli_args, CliCommand};
use crate::sys::ctl_protocol::{decode_request, encode_request, CtlRequest};
use crate::sys::json_lite::parse_json;

#[test]
fn formats_hud_pill_and_bilingual_summary_and_palette_item() {
    assert_eq!(format_pill_label(0, 0, 0, 0), "🛡");
    assert_eq!(format_pill_label(0, 0, 0, 2), "🛡 2L");
    assert_eq!(format_pill_label(2, 1, 3, 1), "🛡 6");

    let ru = format_hud_body(UiLocale::Ru);
    let en = format_hud_body(UiLocale::En);
    assert!(ru.contains("Политики:") && ru.contains("Автопилот:"));
    assert!(en.contains("Policy:") && en.contains("Autopilot:"));

    let p_ru = build_palette_hud_item(UiLocale::Ru);
    let p_en = build_palette_hud_item(UiLocale::En);
    assert_eq!((p_ru.action, p_en.action), (PaletteAction::OpenHypervisorHud, PaletteAction::OpenHypervisorHud));
    assert!(p_ru.title.contains("Гипервизор") && p_en.title.contains("Hypervisor"));
}

#[test]
fn parses_and_round_trips_ctl_policy_subcommands() {
    let args: Vec<String> = ["ctl", "policy", "override", "--pane", "42", "--secs", "90"].into_iter().map(str::to_owned).collect();
    let parsed = parse_cli_args(&args, None, None).expect("parse policy override");
    let CliCommand::Request { request, .. } = parsed else { panic!("expected ctl request") };
    assert_eq!(request, CtlRequest::Policy { action: "override".into(), pane_id: Some("42".into()), secs: 90 });

    let wire = encode_request(&request);
    assert_eq!(decode_request(&wire).unwrap(), request);

    let ok_ov = handle_policy_ctl("override", Some(42), 90).unwrap();
    assert!(ok_ov.contains("pane #42") && ok_ov.contains("90s"));
    assert!(handle_policy_ctl("status", None, 120).unwrap().contains("policy:"));
    assert!(handle_policy_ctl("leases", None, 120).is_ok());
    assert!(handle_policy_ctl("audit", None, 120).is_ok());
    assert!(handle_policy_ctl("bogus", None, 120).is_err());
}

#[test]
fn routes_remote_v2_policy_status_and_override_with_approve_scope() {
    assert!(check_token_scope(TokenScope::ReadOnly, "GET", "/api/v2/policy/status").is_ok());
    assert!(check_token_scope(TokenScope::ReadOnly, "POST", "/api/v2/policy/override").is_err());
    assert!(check_token_scope(TokenScope::Approve, "POST", "/api/v2/policy/override").is_ok());

    let req_get = HttpRequest { method: "GET".into(), path: "/api/v2/policy/status".into(), query: String::new(), headers: vec![], body: vec![] };
    assert!(matches!(parse_v2_bridge_request(&req_get), Some(Ok(RemoteBridgeRequest::V2(V2BridgeRequest::PolicyStatus)))));

    let req_post = HttpRequest {
        method: "POST".into(), path: "/api/v2/policy/override".into(), query: String::new(), headers: vec![],
        body: b"{\"pane_id\":77,\"secs\":180}".to_vec(),
    };
    assert!(matches!(
        parse_v2_bridge_request(&req_post),
        Some(Ok(RemoteBridgeRequest::V2(V2BridgeRequest::PolicyOverride { pane_id, secs }))) if pane_id == "77" && secs == 180
    ));

    let json = build_policy_status_json();
    let val = parse_json(&json).expect("valid policy json");
    assert_eq!(val.get("ok").and_then(|v| v.as_bool()), Some(true));
    assert!(matches!(handle_v2_policy_override("77", 180), RemoteBridgeResponse::OkJson(s) if s.contains("\"override_secs\":180")));
}

#[test]
fn m4_hypervisor_modules_meet_grade_b_maintainability_index_target() {
    for (name, src) in [
        ("policy_report.rs", include_str!("../telemetry/policy_report.rs")),
        ("hypervisor_hud.rs", include_str!("hypervisor_hud.rs")),
    ] {
        let (_, _, mi) = crate::mi::compute_file_mi(src);
        assert!(mi >= 60.0, "{name} MI {mi:.2} must be >= 60.0");
    }
}
