use crate::sys::ctl_cli::{parse_cli_args, parse_cli_with_stdin, CliCommand};
use crate::sys::ctl_protocol::{decode_request, decode_response, encode_request, encode_response, CtlRequest, CtlResponse, PaneStatusItem};
use std::path::Path;

fn sv(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn sample_v2_requests() -> [CtlRequest; 8] {
    [
        CtlRequest::NewTab { cwd: Some("/work/проект".into()), ssh: None, tmux: None, title: Some("Агент".into()), cmd: Some("ls".into()) },
        CtlRequest::Split { pane_id: Some("4".into()), vertical: true },
        CtlRequest::Close { pane_id: None, tab_id: Some(2) },
        CtlRequest::Tail { pane_id: "7".into(), lines: 250 },
        CtlRequest::Broadcast { text: "git status".into(), enter: true, panes: Some(sv(&["1", "2"])), all_tabs: false },
        CtlRequest::Checkpoint { pane_id: Some("3".into()), label: Some("snap".into()) },
        CtlRequest::SetBadge { pane_id: "5".into(), text: Some("QA ✓".into()) },
        CtlRequest::Preview { pane_id: Some("5".into()), path: None, content: Some("# Hi\n".into()), title: Some("in".into()) },
    ]
}

#[test]
fn protocol_round_trips_all_eight_v2_requests() {
    for req in sample_v2_requests() {
        let wire = encode_request(&req);
        assert!(!wire.contains('\n'));
        assert_eq!(decode_request(&wire).unwrap(), req);
    }
}

#[test]
fn protocol_round_trips_badge_in_status_response() {
    let item = PaneStatusItem {
        pane_id: "5".into(), tab_id: 1, tab_title: "Work".into(), active_tab: true, focused_pane: true,
        agent: "Claude".into(), state: "ready".into(), hook_state: None, hook_title: None, hook_message: None,
        badge: Some("QA ✓".into()), cwd: "/tmp".into(), pid: 42, ssh_host: None, unread: false,
    };
    let st = CtlResponse::Status { version: "1.6.1".into(), pid: 77, socket: "s.sock".into(), active_tab: 1, panes: vec![item] };
    assert_eq!(decode_response(&encode_response(&st)).unwrap(), st);
}

#[test]
fn cli_parses_v2_tab_split_and_broadcast_commands() {
    let tab = parse_cli_args(&sv(&["ctl", "new-tab", "--cwd", "src", "--title", "Srv"]), None, Some(Path::new("/repo"))).unwrap();
    assert_eq!(tab, CliCommand::Request {
        socket: None, json_output: false,
        request: CtlRequest::NewTab { cwd: Some("/repo/src".into()), ssh: None, tmux: None, title: Some("Srv".into()), cmd: None },
    });
    let sp = parse_cli_args(&sv(&["split", "--dir", "vertical"]), Some("9"), None).unwrap();
    assert_eq!(sp, CliCommand::Request { socket: None, request: CtlRequest::Split { pane_id: Some("9".into()), vertical: true }, json_output: false });
    let bc = parse_cli_args(&sv(&["broadcast", "echo ok", "--enter", "--panes", "all"]), None, None).unwrap();
    assert_eq!(bc, CliCommand::Request { socket: None, request: CtlRequest::Broadcast { text: "echo ok".into(), enter: true, panes: None, all_tabs: true }, json_output: false });
}

#[test]
fn cli_parses_v2_stdin_preview_and_badge_commands() {
    let prev = parse_cli_with_stdin(&sv(&["preview", "--stdin", "--title", "CI"]), Some("3"), None, &mut || Ok("## Fail\n".into())).unwrap();
    assert_eq!(prev, CliCommand::Request {
        socket: None, json_output: false,
        request: CtlRequest::Preview { pane_id: Some("3".into()), path: None, content: Some("## Fail\n".into()), title: Some("CI".into()) },
    });
    let badge = parse_cli_args(&sv(&["set-badge", "5", "--text", "API"]), None, None).unwrap();
    assert_eq!(badge, CliCommand::Request { socket: None, request: CtlRequest::SetBadge { pane_id: "5".into(), text: Some("API".into()) }, json_output: false });
}

#[test]
fn ctl_v2_modules_meet_maintainability_index_gates() {
    for (name, src) in [
        ("sys/ctl_protocol_v2.rs", include_str!("ctl_protocol_v2.rs")),
        ("sys/ctl_cli_v2.rs", include_str!("ctl_cli_v2.rs")),
        ("app/ctl_wire_v2.rs", include_str!("../app/ctl_wire_v2.rs")),
    ] {
        let (_, _, mi) = crate::mi::compute_file_mi(src);
        assert!(mi >= 62.0, "{name} MI {mi:.2} < 62.0");
    }
}
