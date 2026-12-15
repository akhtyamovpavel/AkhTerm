use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use super::*;
use crate::remote::auth::{is_tailscale_ipv4, preferred_qr_host_from, BindCandidate, RemoteAuthStore};
use crate::remote::http::{route_request, HttpRequest, RemoteBridgeResponse, RouteOutcome};
use crate::sys::json_lite::parse_json;
use crate::telemetry::mi::compute_file_mi;

fn req(method: &str, path: &str, headers: Vec<(&str, &str)>, body: &str) -> HttpRequest {
    let (p, q) = path.split_once('?').unwrap_or((path, ""));
    HttpRequest {
        method: method.into(), path: p.into(), query: q.into(),
        headers: headers.into_iter().map(|(k, v)| (k.into(), v.into())).collect(),
        body: body.as_bytes().to_vec(),
    }
}

fn temp_store(tag: &str) -> PathBuf {
    let path = PathBuf::from(format!("/tmp/akhterm-apiv2-{tag}-{}.json", std::process::id()));
    let _ = fs::remove_file(&path);
    path
}

fn route_status(r: &HttpRequest, auth: &mut RemoteAuthStore) -> u16 {
    match route_request(r, auth, "h", "1.6.1", |_| {}, |_| RemoteBridgeResponse::OkJson("{\"ok\":true}".into())) {
        RouteOutcome::Response(resp) => resp.status,
        RouteOutcome::SseSubscribe { .. } => 200,
    }
}

fn pair_with_scope(auth: &mut RemoteAuthStore, scope: &str, name: &str) -> (String, String) {
    let code = auth.start_pairing(Instant::now()).unwrap();
    let body = format!("{{\"code\":\"{code}\",\"device_name\":\"{name}\",\"scope\":\"{scope}\"}}");
    let r = req("POST", "/api/v2/pair", vec![("Host", "127.0.0.1:7474")], &body);
    let RouteOutcome::Response(resp) = route_request(&r, auth, "h", "1.6.1", |_| {}, |_| unreachable!()) else { panic!() };
    let json = parse_json(std::str::from_utf8(&resp.body).unwrap()).unwrap();
    (json.get("device_id").unwrap().as_str().unwrap().into(), json.get("token").unwrap().as_str().unwrap().into())
}

#[test]
fn v2_health_and_last_event_id_work() {
    let path = temp_store("health");
    let mut auth = RemoteAuthStore::load(path.clone());
    let RouteOutcome::Response(hr) = route_request(&req("GET", "/api/v2/health", vec![], ""), &mut auth, "h", "1.6.1", |_| {}, |_| unreachable!()) else { panic!() };
    assert_eq!(parse_json(std::str::from_utf8(&hr.body).unwrap()).unwrap().get("api_version").and_then(JsonVal::as_u64), Some(2));
    let (_, tok) = pair_with_scope(&mut auth, "readonly", "Watcher");
    let sse = req("GET", "/api/v2/events", vec![("Authorization", &format!("Bearer {tok}")), ("Last-Event-ID", "42")], "");
    assert!(matches!(route_request(&sse, &mut auth, "h", "1.6.1", |_| {}, |_| unreachable!()), RouteOutcome::SseSubscribe { last_event_id: Some(42), .. }));
    let _ = fs::remove_file(&path);
}

#[test]
fn v2_token_scopes_enforce_access_levels() {
    let path = temp_store("scopes");
    let mut auth = RemoteAuthStore::load(path.clone());
    let (_, ro) = pair_with_scope(&mut auth, "readonly", "Watcher");
    let (_, ap) = pair_with_scope(&mut auth, "approve", "Approver");
    assert_eq!(route_status(&req("GET", "/api/v2/status", vec![("Authorization", &format!("Bearer {ro}"))], ""), &mut auth), 200);
    assert_eq!(route_status(&req("POST", "/api/v1/panes/1/approve", vec![("Authorization", &format!("Bearer {ro}"))], "{\"action\":\"yes\"}"), &mut auth), 403);
    assert_eq!(route_status(&req("POST", "/api/v1/panes/1/approve", vec![("Authorization", &format!("Bearer {ap}"))], "{\"action\":\"yes\"}"), &mut auth), 200);
    assert_eq!(route_status(&req("POST", "/api/v2/dispatch", vec![("Authorization", &format!("Bearer {ap}"))], "{\"prompt\":\"hi\"}"), &mut auth), 403);
    let _ = fs::remove_file(&path);
}

#[test]
fn v2_devices_lists_and_revokes_without_token_hash() {
    let path = temp_store("devices");
    let mut auth = RemoteAuthStore::load(path.clone());
    let (id_a, tok_a) = pair_with_scope(&mut auth, "full", "Pixel");
    let (id_b, tok_b) = pair_with_scope(&mut auth, "readonly", "Tablet");
    let RouteOutcome::Response(list_resp) = route_request(&req("GET", "/api/v2/devices", vec![("Authorization", &format!("Bearer {tok_a}"))], ""), &mut auth, "h", "1.6.1", |_| {}, |_| unreachable!()) else { panic!() };
    let raw = std::str::from_utf8(&list_resp.body).unwrap();
    assert!(!raw.contains("token_hash") && raw.contains(&id_a) && raw.contains(&id_b));
    let mut cb = String::new();
    assert!(matches!(route_request(&req("POST", &format!("/api/v2/devices/{id_b}/revoke"), vec![("Authorization", &format!("Bearer {tok_a}"))], ""), &mut auth, "h", "1.6.1", |d| cb = d.into(), |_| unreachable!()), RouteOutcome::Response(r) if r.status == 200));
    assert!(cb == id_b && auth.verify_token(&tok_b).is_none());
    let _ = fs::remove_file(&path);
}

#[test]
fn tailscale_cgnat_and_wireguard_qr_host_selection() {
    assert!(is_tailscale_ipv4("100.64.0.1".parse().unwrap()) && is_tailscale_ipv4("100.127.255.254".parse().unwrap()));
    assert!(!is_tailscale_ipv4("100.63.255.254".parse().unwrap()) && !is_tailscale_ipv4("192.168.1.50".parse().unwrap()));
    let cands = vec![
        BindCandidate { iface: "lo".into(), ip: "127.0.0.1".into(), is_vpn: false },
        BindCandidate { iface: "wlan0".into(), ip: "192.168.1.50".into(), is_vpn: false },
        BindCandidate { iface: "wg0".into(), ip: "10.8.0.2".into(), is_vpn: true },
        BindCandidate { iface: "utun4".into(), ip: "100.100.12.34".into(), is_vpn: true },
    ];
    assert_eq!(preferred_qr_host_from("0.0.0.0", &cands), "100.100.12.34");
    assert_eq!(preferred_qr_host_from("192.168.1.50", &cands), "192.168.1.50");
}

#[test]
fn parses_v2_dispatch_broadcast_diff_and_checkpoint_routes() {
    let d = req("POST", "/api/v2/dispatch", vec![], "{\"agent\":\"codex\",\"prompt\":\"fix bug\",\"worktree\":false}");
    assert!(matches!(parse_v2_bridge_request(&d), Some(Ok(RemoteBridgeRequest::V2(V2BridgeRequest::Dispatch { worktree: false, .. })))));
    let b = req("POST", "/api/v2/broadcast", vec![], "{\"prompt\":\"stop\",\"agent\":\"claude\"}");
    assert!(matches!(parse_v2_bridge_request(&b), Some(Ok(RemoteBridgeRequest::V2(V2BridgeRequest::Broadcast { filter_agent: Some(_), .. })))));
    let df = req("GET", "/api/v2/panes/9/diff", vec![], "");
    assert!(matches!(parse_v2_bridge_request(&df), Some(Ok(RemoteBridgeRequest::V2(V2BridgeRequest::PaneDiff { pane_id }))) if pane_id == "9"));
    let cp = req("GET", "/api/v2/panes/9/checkpoints", vec![], "");
    assert!(matches!(parse_v2_bridge_request(&cp), Some(Ok(RemoteBridgeRequest::V2(V2BridgeRequest::PaneCheckpoints { pane_id }))) if pane_id == "9"));
    let un = req("POST", "/api/v2/panes/9/checkpoints/undo", vec![], "");
    assert!(matches!(parse_v2_bridge_request(&un), Some(Ok(RemoteBridgeRequest::V2(V2BridgeRequest::UndoCheckpoint { pane_id }))) if pane_id == "9"));
}

#[test]
fn collect_redacted_git_diff_scrubs_secrets() {
    let dir = PathBuf::from(format!("/tmp/akhterm-diff-v2-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let s = dir.to_str().unwrap();
    for args in [vec!["init"], vec!["config", "user.email", "t@a.l"], vec!["config", "user.name", "T"]] {
        assert!(Command::new("git").args(["-C", s]).args(&args).status().unwrap().success());
    }
    fs::write(dir.join("cfg.txt"), "token=empty\n").unwrap();
    assert!(Command::new("git").args(["-C", s, "add", "cfg.txt"]).status().unwrap().success());
    assert!(Command::new("git").args(["-C", s, "commit", "-m", "init"]).status().unwrap().success());
    let fake_secret = "ghp_1234567890abcdefghij1234567890abcdef";
    fs::write(dir.join("cfg.txt"), format!("token={fake_secret}\n")).unwrap();
    let (diff, truncated, files) = collect_redacted_git_diff(s).unwrap();
    assert!(!truncated && !diff.contains(fake_secret) && !files.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn api_v2_and_remote_modules_preserve_mi_gates() {
    let checks = [
        ("src/remote/api_v2.rs", 60.0), ("src/remote/api_v2_handlers.rs", 60.0),
        ("src/remote/api_v2_dispatch.rs", 60.0), ("src/remote/api_v2_git.rs", 60.0),
        ("src/remote/api_v2_cp.rs", 60.0), ("src/remote/api_v2_upload.rs", 60.0),
        ("src/remote/api_v2_upload_io.rs", 60.0), ("src/remote/api_v2_tests.rs", 58.0),
        ("src/remote/sse.rs", 60.0), ("src/remote/auth.rs", 58.0),
        ("src/remote/http.rs", 60.0), ("src/remote/server.rs", 60.0),
    ];
    let mut failures = Vec::new();
    for (path, min_mi) in checks {
        let (sloc, cc, mi) = compute_file_mi(&fs::read_to_string(Path::new(path)).unwrap());
        if mi < min_mi { failures.push(format!("{path} MI {mi:.2} < {min_mi:.1} (SLOC={sloc}, CC={cc})")); }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn upload_sanitizes_saves_0600_and_quotes_paths() {
    use std::os::unix::fs::PermissionsExt;
    use super::upload::{sanitize_upload_filename, save_uploaded_file, shell_quote_path};

    assert_eq!(sanitize_upload_filename("../../etc/passwd", None), "passwd");
    assert_eq!(sanitize_upload_filename("...secret.png", Some("image/png")), "secret.png");
    assert_eq!(sanitize_upload_filename("", Some("image/jpeg")), "upload.jpg");
    assert_eq!(sanitize_upload_filename("photo", Some("image/png")), "photo.png");
    assert_eq!(sanitize_upload_filename("%D0%A4%D0%BE%D1%82%D0%BE%201.jpg", Some("image/jpeg")), "Фото_1.jpg");
    assert_eq!(shell_quote_path("/tmp/akhterm-uploads/123-photo.jpg"), "/tmp/akhterm-uploads/123-photo.jpg");
    assert_eq!(shell_quote_path("/tmp/my photo's.png"), "'/tmp/my photo'\\''s.png'");

    let dir = std::env::temp_dir().join(format!("akhterm-upload-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let p1 = save_uploaded_file(&dir, "snap.png", b"\x89PNG\r\n").unwrap();
    let p2 = save_uploaded_file(&dir, "snap.png", b"\x89PNG\r\n").unwrap();
    assert_ne!(p1, p2);
    assert_eq!(fs::read(&p1).unwrap(), b"\x89PNG\r\n");
    assert_eq!(fs::metadata(&p1).unwrap().permissions().mode() & 0o777, 0o600);
    let _ = fs::remove_dir_all(&dir);
}
