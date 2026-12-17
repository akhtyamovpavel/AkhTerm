//! Remote API v2: Last-Event-ID SSE, scoped tokens, devices, and request routing.

#[path = "api_v2_artifacts.rs"]
mod artifacts;
#[path = "api_v2_cp.rs"]
mod cp;
#[path = "api_v2_dispatch.rs"]
mod dispatch;
#[path = "api_v2_git.rs"]
mod git;
#[path = "api_v2_handlers.rs"]
mod handlers;
#[path = "api_v2_upload.rs"]
mod upload;
#[cfg(test)]
#[path = "api_v2_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "api_v2_artifacts_tests.rs"]
mod artifacts_tests;

#[cfg(test)]
pub use git::collect_redacted_git_diff;
pub use artifacts::execute_artifact_off_thread;
pub use artifacts::fs_guard::safe_disposition_name;
pub use handlers::dispatch_v2_bridge;
pub use upload::execute_upload_off_thread;

use crate::remote::auth::{PairedDevice, RemoteAuthStore, TokenScope};
use crate::remote::http::{bad_req, parse_json_body, HttpRequest, HttpResponse, RemoteBridgeRequest, RemoteBridgeResponse};
use crate::remote::protocol::MAX_SEND_BYTES;
use crate::sys::json_lite::{format_compact, JsonVal};

pub const API_VERSION_V2: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum V2BridgeRequest {
    Status,
    Dispatch { agent: String, prompt: String, title: String, worktree: bool },
    Broadcast { prompt: String, filter_agent: Option<String> },
    PaneDiff { pane_id: String },
    PaneCheckpoints { pane_id: String },
    UndoCheckpoint { pane_id: String },
    PaneUpload { pane_id: String, filename: String, data: Vec<u8>, insert: bool, enter: bool, prompt: Option<String> },
    PaneUploadLookup { pane_id: String },
    PaneUploadFeed { pane_id: String, path: String, prompt: Option<String>, enter: bool },
    PaneArtifact { pane_id: String, artifact_id: Option<String> },
    PaneArtifactCtx { pane_id: String },
    PolicyStatus,
    PolicyOverride { pane_id: String, secs: u64 },
}

pub(crate) fn capability_list() -> Vec<JsonVal> {
    ["sse_replay", "token_scopes", "tailscale_qr", "dispatch", "broadcast", "pane_diff", "checkpoints", "policy_hypervisor", "pane_upload", "pane_artifacts", "camera_actions"]
        .iter().map(|s| JsonVal::Str((*s).into())).collect()
}

pub(crate) fn ok_json_obj(fields: Vec<(String, JsonVal)>) -> RemoteBridgeResponse {
    RemoteBridgeResponse::OkJson(format_compact(&JsonVal::Object(fields)))
}

fn json_200(fields: Vec<(String, JsonVal)>) -> HttpResponse {
    HttpResponse::json(200, "OK", format_compact(&JsonVal::Object(fields)))
}

pub fn health_v2_response(version: &str) -> HttpResponse {
    json_200(vec![
        ("ok".into(), JsonVal::Bool(true)), ("api_version".into(), JsonVal::Number(API_VERSION_V2.to_string())),
        ("capabilities".into(), JsonVal::Array(capability_list())), ("version".into(), JsonVal::Str(version.into())),
    ])
}

pub fn extract_last_event_id(req: &HttpRequest) -> Option<u64> {
    req.header("last-event-id").or_else(|| req.query_param("last_event_id"))?.trim().parse().ok()
}

pub fn parse_pair_scope(val: &JsonVal) -> TokenScope {
    val.get("scope").and_then(JsonVal::as_str).map(TokenScope::parse).unwrap_or_default()
}

pub fn check_token_scope(scope: TokenScope, method: &str, path: &str) -> Result<(), HttpResponse> {
    let need = if method == "GET" || path == "/api/v1/unpair" { TokenScope::ReadOnly }
        else if path.ends_with("/approve") || path.ends_with("/focus") || path == "/api/v2/policy/override" { TokenScope::Approve }
        else { TokenScope::Full };
    if scope >= need { Ok(()) } else { Err(HttpResponse::error(403, "Forbidden", "insufficient token scope")) }
}

fn device_summary_json(dev: &PairedDevice, cur: &str) -> JsonVal {
    JsonVal::Object(vec![
        ("device_id".into(), JsonVal::Str(dev.device_id.clone())), ("device_name".into(), JsonVal::Str(dev.device_name.clone())),
        ("platform".into(), JsonVal::Str(dev.platform.clone())), ("scope".into(), JsonVal::Str(dev.scope.as_str().into())),
        ("created_unix".into(), JsonVal::Number(dev.created_unix.to_string())),
        ("last_seen_unix".into(), JsonVal::Number(dev.last_seen_unix.to_string())),
        ("is_current".into(), JsonVal::Bool(dev.device_id == cur)),
    ])
}

pub fn try_auth_v2_route(req: &HttpRequest, auth: &mut RemoteAuthStore, cur: &str) -> Option<(HttpResponse, Option<String>)> {
    if req.method == "GET" && req.path == "/api/v2/devices" {
        let arr = auth.devices().iter().map(|d| device_summary_json(d, cur)).collect();
        return Some((json_200(vec![("devices".into(), JsonVal::Array(arr))]), None));
    }
    let id = req.path.strip_prefix("/api/v2/devices/")?.strip_suffix("/revoke")?;
    if req.method != "POST" || id.is_empty() { return None; }
    if !auth.revoke_device(id) { return Some((HttpResponse::error(404, "Not Found", "device not found"), None)); }
    Some((json_200(vec![("ok".into(), JsonVal::Bool(true)), ("revoked".into(), JsonVal::Bool(true)), ("device_id".into(), JsonVal::Str(id.into()))]), Some(id.into())))
}

fn parse_prompt(val: &JsonVal) -> Result<String, HttpResponse> {
    let p = val.get("prompt").and_then(JsonVal::as_str).map(str::trim).unwrap_or("");
    if p.is_empty() { return Err(bad_req("missing prompt")); }
    if p.len() > MAX_SEND_BYTES { return Err(HttpResponse::error(413, "Payload Too Large", "prompt exceeds 16 KiB")); }
    Ok(p.into())
}

fn parse_dispatch(req: &HttpRequest) -> Result<RemoteBridgeRequest, HttpResponse> {
    let val = parse_json_body(req)?;
    let prompt = parse_prompt(&val)?;
    let agent = val.get("agent").and_then(JsonVal::as_str).unwrap_or("claude").trim().into();
    let title = val.get("title").and_then(JsonVal::as_str).unwrap_or("").trim().into();
    let worktree = val.get("worktree").and_then(JsonVal::as_bool).unwrap_or(true);
    Ok(RemoteBridgeRequest::V2(V2BridgeRequest::Dispatch { agent, prompt, title, worktree }))
}

fn parse_v2_pane_route(req: &HttpRequest, rest: &str) -> Result<RemoteBridgeRequest, HttpResponse> {
    let Some((pid, act)) = rest.split_once('/') else { return Err(HttpResponse::error(404, "Not Found", "unknown route")); };
    if pid.is_empty() || !pid.chars().all(|c| c.is_ascii_digit()) { return Err(bad_req("invalid pane_id")); }
    let v2 = match (req.method.as_str(), act) {
        ("GET", "diff") => V2BridgeRequest::PaneDiff { pane_id: pid.into() },
        ("GET", "checkpoints") => V2BridgeRequest::PaneCheckpoints { pane_id: pid.into() },
        ("POST", "checkpoints/undo") => V2BridgeRequest::UndoCheckpoint { pane_id: pid.into() },
        ("POST", "upload") => upload::parse_v2_upload(req, pid)?,
        ("GET", "artifacts") => V2BridgeRequest::PaneArtifact { pane_id: pid.into(), artifact_id: None },
        ("GET", sub) if sub.starts_with("artifacts/") => V2BridgeRequest::PaneArtifact {
            pane_id: pid.into(), artifact_id: Some(sub["artifacts/".len()..].into()),
        },
        _ => return Err(HttpResponse::error(404, "Not Found", "unknown v2 pane action")),
    };
    Ok(RemoteBridgeRequest::V2(v2))
}

fn parse_policy_override(req: &HttpRequest) -> Result<RemoteBridgeRequest, HttpResponse> {
    let val = parse_json_body(req)?;
    let pid = val.get("pane_id").and_then(|v| match v {
        JsonVal::Str(s) => Some(s.clone()),
        JsonVal::Number(n) => Some(n.clone()),
        _ => None,
    }).unwrap_or_default();
    if pid.is_empty() || !pid.chars().all(|c| c.is_ascii_digit()) {
        return Err(bad_req("invalid pane_id"));
    }
    let secs = val.get("secs").and_then(JsonVal::as_u64).unwrap_or(120);
    Ok(RemoteBridgeRequest::V2(V2BridgeRequest::PolicyOverride { pane_id: pid, secs }))
}

pub fn parse_v2_bridge_request(req: &HttpRequest) -> Option<Result<RemoteBridgeRequest, HttpResponse>> {
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/v2/status") => Some(Ok(RemoteBridgeRequest::V2(V2BridgeRequest::Status))),
        ("GET", "/api/v2/policy/status") => Some(Ok(RemoteBridgeRequest::V2(V2BridgeRequest::PolicyStatus))),
        ("POST", "/api/v2/policy/override") => Some(parse_policy_override(req)),
        ("POST", "/api/v2/dispatch") => Some(parse_dispatch(req)),
        ("POST", "/api/v2/broadcast") => Some(parse_json_body(req).and_then(|v| {
            let prompt = parse_prompt(&v)?;
            let filter_agent = v.get("agent").and_then(JsonVal::as_str).map(|s| s.trim().into()).filter(|s: &String| !s.is_empty());
            Ok(RemoteBridgeRequest::V2(V2BridgeRequest::Broadcast { prompt, filter_agent }))
        })),
        _ => req.path.strip_prefix("/api/v2/panes/").map(|rest| parse_v2_pane_route(req, rest)),
    }
}
