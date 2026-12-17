//! Reverse pane artifact discovery, opaque-ID registry, and Remote API v2 handlers.

use std::{collections::{HashMap, HashSet}, fs, io::Read, path::{Path, PathBuf}, sync::{Mutex, OnceLock}, time::{SystemTime, UNIX_EPOCH}};
use crate::{app_state, approval::read_vte_visible_text, ctl_protocol::parse_pane_id_num, git_status::resolve_git_repo, handoff::extract_vte_text, pane_registry::PaneId, paths::home_dir, remote::{http::RemoteBridgeResponse, sha256::sha256_hex}, secret_redact::scrub_for_export, sys::json_lite::JsonVal};
use super::ok_json_obj;

#[path = "api_v2_artifacts_fs.rs"]
pub(crate) mod fs_guard;
#[path = "api_v2_artifacts_scan.rs"]
pub(crate) mod scan;

pub use fs_guard::ArtifactEntry;
use fs_guard::{allowed_roots, open_verified_artifact, validate_artifact_file, MAX_ARTIFACT_BYTES};
use scan::gather_candidates;

static REGISTRY: OnceLock<Mutex<HashMap<(String, String), ArtifactEntry>>> = OnceLock::new();

fn make_entry(
    pane_id: &str, base: &Path, canon: PathBuf, mime: &'static str,
    is_image: bool, bytes: u64, mtime_unix: u64, source: &'static str,
) -> ArtifactEntry {
    let raw_id = format!("{pane_id}\0{}", canon.to_string_lossy());
    let id = sha256_hex(raw_id.as_bytes())[..24].to_owned();
    let name = canon.file_name().and_then(|n| n.to_str()).unwrap_or("artifact").to_owned();
    let rel_path = canon.strip_prefix(base).unwrap_or(&canon).to_string_lossy().into_owned();
    ArtifactEntry { id, path: canon, name, rel_path, mime, is_image, bytes, mtime_unix, source }
}

pub fn collect_pane_artifacts(pane_id: &str, cwd: &str, git_root: Option<&str>, tail_text: &str, is_ssh: bool) -> Vec<ArtifactEntry> {
    let roots = allowed_roots(cwd, git_root);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let raw_base = git_root.unwrap_or(cwd);
    let base = fs::canonicalize(raw_base).unwrap_or_else(|_| PathBuf::from(raw_base));
    let (mut seen, mut entries) = (HashSet::new(), Vec::new());
    for (raw, src, recent) in gather_candidates(cwd, git_root, tail_text, is_ssh) {
        let Some((canon, mime, is_image, bytes, mtime)) = validate_artifact_file(&raw, &roots) else { continue };
        if (recent && now.saturating_sub(mtime) > 86_400) || !seen.insert(canon.clone()) { continue; }
        entries.push(make_entry(pane_id, &base, canon, mime, is_image, bytes, mtime, src));
    }
    entries.sort_by(|a, b| b.mtime_unix.cmp(&a.mtime_unix).then_with(|| a.name.cmp(&b.name)));
    entries.truncate(30);
    store_pane_entries(pane_id, &entries);
    entries
}

fn store_pane_entries(pane_id: &str, entries: &[ArtifactEntry]) {
    let lock = REGISTRY.get_or_init(|| Mutex::new(HashMap::new()));
    let Ok(mut map) = lock.lock() else { return };
    map.retain(|(pid, _), _| pid != pane_id);
    if map.len() > 1024 { map.clear(); }
    for e in entries {
        map.insert((pane_id.to_owned(), e.id.clone()), e.clone());
    }
}

fn read_recent_tail(vte: *mut crate::ffi::GtkWidget) -> String {
    let scroll = extract_vte_text(vte.cast());
    let src = if scroll.is_empty() { read_vte_visible_text(vte) } else { scroll };
    let lines: Vec<&str> = src.lines().collect();
    lines[lines.len().saturating_sub(200)..].join("\n")
}

fn lookup_pane_context(pane_id: &str) -> Result<(String, String, Option<String>, String, bool), String> {
    let num = parse_pane_id_num(pane_id).ok_or_else(|| format!("invalid pane_id '{pane_id}'"))?;
    let target = PaneId::new(num);
    app_state::with_app(|app| app.sessions.iter().find_map(|s| {
        let p = s.pane_registry.get(target)?;
        let cwd = if p.cwd.is_empty() { s.cwd.clone() } else { p.cwd.clone() };
        let is_ssh = !p.proc_info.ssh_host.is_empty() || s.remote().is_some();
        let git_root = (!is_ssh).then(|| resolve_git_repo(&cwd, &home_dir()).map(|(r, _)| r)).flatten();
        Some((num.to_string(), cwd, git_root, read_recent_tail(p.vte), is_ssh))
    })).flatten().ok_or_else(|| format!("pane not found: {pane_id}"))
}

fn encode_entry(e: &ArtifactEntry) -> JsonVal {
    JsonVal::Object(vec![
        ("id".into(), JsonVal::Str(e.id.clone())), ("name".into(), JsonVal::Str(e.name.clone())),
        ("rel_path".into(), JsonVal::Str(e.rel_path.clone())), ("mime".into(), JsonVal::Str(e.mime.into())),
        ("bytes".into(), JsonVal::Number(e.bytes.to_string())), ("mtime_unix".into(), JsonVal::Number(e.mtime_unix.to_string())),
        ("is_image".into(), JsonVal::Bool(e.is_image)), ("source".into(), JsonVal::Str(e.source.into())),
    ])
}

fn read_and_redact(file: fs::File, mime: &'static str) -> Result<Vec<u8>, RemoteBridgeResponse> {
    let mut body = Vec::new();
    file.take(MAX_ARTIFACT_BYTES + 1).read_to_end(&mut body)
        .map_err(|e| RemoteBridgeResponse::Error(format!("read artifact failed: {e}")))?;
    if body.len() as u64 > MAX_ARTIFACT_BYTES { return Err(RemoteBridgeResponse::PayloadTooLarge("artifact exceeds 20 MiB limit".into())); }
    Ok(if mime.starts_with("text/") || mime.starts_with("application/json") {
        scrub_for_export(&String::from_utf8_lossy(&body)).into_bytes()
    } else { body })
}

fn read_artifact_blob(pane_id: &str, art_id: &str, cwd: &str, git_root: Option<&str>, tail: &str, is_ssh: bool) -> RemoteBridgeResponse {
    if art_id.len() != 24 || !art_id.bytes().all(|b| b.is_ascii_hexdigit()) { return RemoteBridgeResponse::NotFound("invalid artifact id".into()); }
    let get = || REGISTRY.get_or_init(|| Mutex::new(HashMap::new())).lock().ok()?.get(&(pane_id.to_owned(), art_id.to_owned())).cloned();
    let Some(entry) = get().or_else(|| { collect_pane_artifacts(pane_id, cwd, git_root, tail, is_ssh); get() }) else {
        return RemoteBridgeResponse::NotFound("artifact not found".into());
    };
    let Some((file, mime, size)) = open_verified_artifact(&entry.path, &allowed_roots(cwd, git_root)) else {
        return RemoteBridgeResponse::NotFound("artifact no longer accessible".into());
    };
    if size > MAX_ARTIFACT_BYTES { return RemoteBridgeResponse::PayloadTooLarge("artifact exceeds 20 MiB limit".into()); }
    match read_and_redact(file, mime) {
        Ok(body) => RemoteBridgeResponse::Binary { content_type: mime, filename: entry.name, body },
        Err(resp) => resp,
    }
}

pub fn handle_v2_artifact_ctx(pane_id: &str) -> RemoteBridgeResponse {
    match lookup_pane_context(pane_id) {
        Ok((norm_id, cwd, git_root, tail, is_ssh)) => {
            RemoteBridgeResponse::ArtifactCtx { pane_id: norm_id, cwd, git_root, tail, is_ssh }
        }
        Err(m) => RemoteBridgeResponse::NotFound(m),
    }
}

fn serve_artifact_from_ctx(
    norm_id: String, cwd: &str, git_root: Option<&str>, tail: &str, is_ssh: bool, art_id: Option<&str>,
) -> RemoteBridgeResponse {
    if let Some(id) = art_id {
        return read_artifact_blob(&norm_id, id, cwd, git_root, tail, is_ssh);
    }
    let list = collect_pane_artifacts(&norm_id, cwd, git_root, tail, is_ssh);
    ok_json_obj(vec![
        ("ok".into(), JsonVal::Bool(true)), ("pane_id".into(), JsonVal::Str(norm_id)),
        ("artifacts".into(), JsonVal::Array(list.iter().map(encode_entry).collect())),
    ])
}

pub fn execute_artifact_off_thread<F>(pane_id: String, art_id: Option<String>, mut bridge: F) -> RemoteBridgeResponse
where
    F: FnMut(crate::remote::http::RemoteBridgeRequest) -> RemoteBridgeResponse,
{
    let req = crate::remote::http::RemoteBridgeRequest::V2(super::V2BridgeRequest::PaneArtifactCtx { pane_id });
    match bridge(req) {
        RemoteBridgeResponse::ArtifactCtx { pane_id, cwd, git_root, tail, is_ssh } => {
            serve_artifact_from_ctx(pane_id, &cwd, git_root.as_deref(), &tail, is_ssh, art_id.as_deref())
        }
        other => other,
    }
}

pub fn handle_v2_pane_artifact(pane_id: &str, art_id: Option<&str>) -> RemoteBridgeResponse {
    let (norm_id, cwd, git_root, tail, is_ssh) = match lookup_pane_context(pane_id) { Ok(v) => v, Err(m) => return RemoteBridgeResponse::NotFound(m) };
    serve_artifact_from_ctx(norm_id, &cwd, git_root.as_deref(), &tail, is_ssh, art_id)
}
