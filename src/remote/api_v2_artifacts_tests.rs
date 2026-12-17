//! Unit tests for reverse pane artifacts and atomic camera-action uploads.

use std::{fs, os::unix::fs::PermissionsExt, path::Path};
use super::{artifacts::{collect_pane_artifacts, fs_guard::{is_sensitive_path, validate_artifact_file}}, parse_v2_bridge_request, upload::{sanitize_upload_filename, sanitize_upload_prompt, save_uploaded_file, shell_quote_path}, V2BridgeRequest};
use crate::remote::http::{HttpRequest, HttpResponse, RemoteBridgeRequest};

fn make_req(method: &str, path: &str, body: &str) -> HttpRequest {
    let (p, q) = path.split_once('?').unwrap_or((path, ""));
    HttpRequest { method: method.into(), path: p.into(), query: q.into(), headers: Vec::new(), body: body.as_bytes().to_vec() }
}

#[test]
fn upload_sanitizes_filenames() {
    assert_eq!(sanitize_upload_filename("../../etc/passwd", None, true), "passwd");
    assert_eq!(sanitize_upload_filename("...secret.png", Some("image/png"), true), "secret.png");
    assert_eq!(sanitize_upload_filename("", Some("image/jpeg"), true), "upload.jpg");
    assert_eq!(sanitize_upload_filename("%D0%A4%D0%BE%D1%82%D0%BE%201.jpg", Some("image/jpeg"), true), "Фото_1.jpg");
    assert!(sanitize_upload_filename(&format!("2026.12.16_{}.jpg", "a".repeat(120)), Some("image/jpeg"), false).ends_with(".jpg"));
}

#[test]
fn upload_quotes_paths_and_sanitizes_prompts() {
    assert_eq!(shell_quote_path("~/photo.png"), "'~/photo.png'");
    assert_eq!(shell_quote_path("/tmp/my photo's.png"), "'/tmp/my photo'\\''s.png'");
    assert_eq!(sanitize_upload_prompt("Fix C++ 2+2=4\nline2\t\u{202E}ok", 1024, false), Ok(Some("Fix C++ 2+2=4 line2 ok".into())));
    assert!(sanitize_upload_prompt(&"a".repeat(200), 100, false).is_err());
    let up = make_req("POST", "/api/v2/panes/7/upload?filename=shot.png&prompt=Fix%20C%2B%2B%0Aline2", "PNG");
    let parsed = parse_v2_bridge_request(&up);
    assert!(matches!(parsed, Some(Ok(RemoteBridgeRequest::V2(V2BridgeRequest::PaneUpload { enter: true, prompt: Some(ref p), .. }))) if p == "Fix C++ line2"));
}

#[test]
fn upload_saves_with_0600_permissions() {
    let dir = std::env::temp_dir().join(format!("akhterm-upload-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let p1 = save_uploaded_file(&dir, "snap.png", b"\x89PNG\r\n").unwrap();
    let p2 = save_uploaded_file(&dir, "snap.png", b"\x89PNG\r\n").unwrap();
    assert_ne!(p1, p2);
    assert_eq!(fs::read(&p1).unwrap(), b"\x89PNG\r\n");
    assert_eq!(fs::metadata(&p1).unwrap().permissions().mode() & 0o777, 0o600);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reverse_artifacts_discovers_nested_and_quoted_media() {
    let root = std::env::temp_dir().join(format!("akhterm-art-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("a/b/c")).unwrap();
    let (img, deep) = (root.join("my chart.png"), root.join("a/b/c/nested.PNG"));
    fs::write(&img, b"\x89PNG\r\n\x1a\n").unwrap();
    fs::write(&deep, b"\x89PNG\r\n\x1a\n").unwrap();
    fs::write(root.join(".env.local"), b"API_KEY=123").unwrap();
    let tail = format!("See `{}` and [img](a/b/c/nested.PNG).", img.display());
    let list = collect_pane_artifacts("9", root.to_str().unwrap(), None, &tail, false);
    assert_eq!(list.len(), 2);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn reverse_artifacts_blocks_secrets_and_sets_safe_headers() {
    assert!(is_sensitive_path(Path::new("/home/u/.gemini/oauth_creds.json")));
    assert!(is_sensitive_path(Path::new("/home/u/.local/state/akhterm/remote-devices.json")));
    assert!(!is_sensitive_path(Path::new("/home/u/.gemini/antigravity/brain/abc/shot.png")));
    let bin = HttpResponse::binary_artifact("image/png", "график.png", b"PNG".to_vec());
    assert!(bin.extra_headers.iter().any(|h| h.contains("filename=\"artifact.png\"")));
    assert!(bin.extra_headers.iter().any(|h| h == "Cache-Control: no-store"));
}

#[test]
fn reverse_artifacts_rejects_files_outside_allowed_roots() {
    let root = std::env::temp_dir().join(format!("akhterm-art-sec-{}", std::process::id()));
    let out = std::env::temp_dir().join(format!("akhterm-art-out-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&out).unwrap();
    let other = out.join("leak.png");
    fs::write(&other, b"PNG").unwrap();
    assert!(validate_artifact_file(&other, &[fs::canonicalize(&root).unwrap()]).is_none());
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&out);
}

#[test]
fn reverse_artifacts_allows_upload_dir_under_dot_local_and_handles_apostrophes() {
    let up = super::upload::io::upload_dir().join("photo.png");
    assert!(!is_sensitive_path(&up), "uploads under ~/.local must remain viewable");
    assert!(is_sensitive_path(&super::upload::io::upload_dir().join(".env")));
    let tail = "It's done! Saved to \"plot chart.png\" and `summary.md`.";
    let found = super::artifacts::scan::extract_tail_candidates(tail, Path::new("/tmp"));
    assert!(found.iter().any(|p| p.ends_with("plot chart.png")));
    assert!(found.iter().any(|p| p.ends_with("summary.md")));
}
