//! Git diff handler and repo lookup for Remote API v2.

use std::process::Command;

use crate::remote::http::RemoteBridgeResponse;
use crate::secret_redact::scrub_for_export;
use crate::sys::json_lite::JsonVal;
use crate::{app_state, ctl_protocol::parse_pane_id_num, git_status::resolve_git_repo, pane_registry::PaneId, paths::home_dir};

use super::ok_json_obj;

const MAX_DIFF_BYTES: usize = 64 * 1024;

fn find_pane_cwd(raw_id: u64) -> Option<String> {
    let target = PaneId::new(raw_id);
    app_state::with_app(|app| {
        for s in &app.sessions {
            if let Some(p) = s.pane_registry.get(target) {
                return Some(if p.cwd.is_empty() { s.cwd.clone() } else { p.cwd.clone() });
            }
        }
        None
    }).flatten()
}

pub(crate) fn lookup_pane_repo(pane_id: &str) -> Result<(u64, String, String), RemoteBridgeResponse> {
    let raw_id = parse_pane_id_num(pane_id).ok_or_else(|| RemoteBridgeResponse::NotFound(format!("invalid pane_id '{pane_id}'")))?;
    let cwd = find_pane_cwd(raw_id).ok_or_else(|| RemoteBridgeResponse::NotFound(format!("pane not found: {pane_id}")))?;
    let (root, info) = resolve_git_repo(&cwd, &home_dir()).ok_or_else(|| RemoteBridgeResponse::NotFound(format!("pane {pane_id} is not in a git repo")))?;
    Ok((raw_id, root, info.badge()))
}

fn read_changed_files(repo_root: &str) -> Vec<JsonVal> {
    let Ok(out) = Command::new("git").args(["-C", repo_root, "status", "--porcelain"]).output() else { return Vec::new(); };
    let mut files = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if line.len() > 3 { files.push(JsonVal::Str(line[3..].trim().into())); }
    }
    files
}

pub fn collect_redacted_git_diff(repo_root: &str) -> Result<(String, bool, Vec<JsonVal>), String> {
    let out = Command::new("git").args(["-C", repo_root, "diff", "--no-color", "HEAD"]).output().map_err(|e| format!("git diff failed: {e}"))?;
    let scrubbed = scrub_for_export(&String::from_utf8_lossy(&out.stdout));
    let truncated = scrubbed.len() > MAX_DIFF_BYTES;
    let mut end = scrubbed.len().min(MAX_DIFF_BYTES);
    while truncated && !scrubbed.is_char_boundary(end) { end -= 1; }
    Ok((scrubbed[..end].to_owned(), truncated, read_changed_files(repo_root)))
}

pub(crate) fn handle_v2_pane_diff(pane_id: &str) -> RemoteBridgeResponse {
    let (raw_id, root, branch) = match lookup_pane_repo(pane_id) { Ok(v) => v, Err(r) => return r };
    let Ok((diff, truncated, files)) = collect_redacted_git_diff(&root) else {
        return RemoteBridgeResponse::Error("failed to collect git diff".into());
    };
    ok_json_obj(vec![
        ("pane_id".into(), JsonVal::Str(raw_id.to_string())), ("repo_root".into(), JsonVal::Str(root)),
        ("branch".into(), JsonVal::Str(branch)), ("diff".into(), JsonVal::Str(diff)),
        ("truncated".into(), JsonVal::Bool(truncated)), ("files".into(), JsonVal::Array(files)),
    ])
}
