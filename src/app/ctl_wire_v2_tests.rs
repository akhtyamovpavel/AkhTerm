use crate::app::app_state;
use crate::app::app_tests::{cleanup_test_window, install_test_window};
use crate::app::ctl_wire::dispatch_request;
use crate::ctl_protocol::{CtlRequest, CtlResponse};
use crate::pane_radar;
use crate::proc_radar::tests::{pump_gtk_events, with_headless_gtk};
use std::path::{Path, PathBuf};
use std::process::Command;

fn git_cmd(dir: &Path, args: &[&str]) {
    let out = Command::new("git").args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "git {:?} failed", args);
}

fn init_temp_git_repo(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("akhterm_ctl_v2_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    git_cmd(&dir, &["init"]);
    git_cmd(&dir, &["config", "user.email", "t@example.com"]);
    git_cmd(&dir, &["config", "user.name", "Tester"]);
    std::fs::write(dir.join("a.txt"), "init\n").unwrap();
    git_cmd(&dir, &["add", "."]);
    git_cmd(&dir, &["commit", "-m", "init"]);
    std::fs::write(dir.join("a.txt"), "dirty\n").unwrap();
    dir
}

fn verify_badge_and_radar(pane_id: &str) {
    assert!(matches!(dispatch_request(CtlRequest::SetBadge { pane_id: pane_id.into(), text: Some("QA ✓".into()) }), CtlResponse::Ok { .. }));
    let CtlResponse::Status { panes, .. } = dispatch_request(CtlRequest::Status) else { panic!("expected status") };
    assert!(panes.iter().any(|p| p.pane_id == pane_id && p.badge.as_deref() == Some("QA ✓")));
    app_state::with_app(|app| {
        let updates = pane_radar::collect_pane_header_updates(&app.sessions, app.active_id);
        assert!(updates.iter().any(|(_, st, _)| st.ctx_badge.contains("QA ✓")));
    });
}

fn verify_broadcast_and_tail(p2: &str) {
    assert!(matches!(dispatch_request(CtlRequest::Broadcast { text: "echo v2".into(), enter: false, panes: None, all_tabs: false }), CtlResponse::Ok { .. }));
    assert!(matches!(dispatch_request(CtlRequest::Tail { pane_id: p2.into(), lines: 20 }), CtlResponse::Capture { .. }));
}

fn verify_preview_and_checkpoint(p2: &str) {
    let prev = dispatch_request(CtlRequest::Preview { pane_id: Some(p2.into()), path: None, content: Some("# Stdin\n".into()), title: Some("ctl".into()) });
    assert!(matches!(prev, CtlResponse::Ok { .. }));
    let cp = dispatch_request(CtlRequest::Checkpoint { pane_id: Some(p2.into()), label: Some("v2-cp".into()) });
    assert!(matches!(cp, CtlResponse::Ok { message: Some(ref m) } if m.contains("refs/akhterm/checkpoints")));
}

fn latest_pane_id() -> String {
    app_state::with_app(|app| app.sessions.last().and_then(|s| s.pane_registry.panes().last().map(|p| p.id.raw().to_string())))
        .flatten()
        .unwrap()
}

fn run_ctl_v2_broadway() {
    with_headless_gtk(|| {
        let repo = init_temp_git_repo("git");
        let (win, _) = install_test_window();
        let req = CtlRequest::NewTab { cwd: Some(repo.to_string_lossy().into()), ssh: None, tmux: None, title: Some("V2".into()), cmd: None };
        assert!(matches!(dispatch_request(req), CtlResponse::Ok { .. }));
        assert!(matches!(dispatch_request(CtlRequest::Split { pane_id: None, vertical: true }), CtlResponse::Ok { .. }));
        pump_gtk_events();
        let p2 = latest_pane_id();
        verify_badge_and_radar(&p2);
        verify_broadcast_and_tail(&p2);
        verify_preview_and_checkpoint(&p2);
        assert!(matches!(dispatch_request(CtlRequest::Close { pane_id: Some(p2), tab_id: None }), CtlResponse::Ok { .. }));
        pump_gtk_events();
        let sids: Vec<usize> = app_state::with_app(|a| a.sessions.iter().map(|s| s.id).collect()).unwrap_or_default();
        cleanup_test_window(win, &sids);
        let _ = std::fs::remove_dir_all(&repo);
    });
}

#[test]
fn headless_broadway_ctl_v2_commands_end_to_end() {
    if std::env::var_os("AKHTERM_CTL_V2_BWAY_CHILD").is_some() {
        return run_ctl_v2_broadway();
    }
    let exe = std::env::current_exe().expect("test binary path");
    let test_name = "app::ctl_wire_v2::tests::headless_broadway_ctl_v2_commands_end_to_end";
    let status = Command::new(exe).args(["--exact", test_name]).env("AKHTERM_CTL_V2_BWAY_CHILD", "1").status().unwrap();
    assert!(status.success());
}
