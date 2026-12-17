//! Remote API v2 binary file, image, and camera photo upload handler for terminal panes.

use std::{path::Path, process::Command};
use crate::{app_state, ctl_protocol::parse_pane_id_num, ffi::GtkWidget, pane_registry::PaneId, remote::{http::{bad_req, HttpRequest, HttpResponse, RemoteBridgeResponse, MAX_UPLOAD_BYTES}, protocol::MAX_SEND_BYTES, wire::{feed_bytes, schedule_delayed_enter}}, sys::json_lite::JsonVal, tabs::is_ssh_host};
use super::{ok_json_obj, V2BridgeRequest};

#[path = "api_v2_upload_io.rs"]
pub(crate) mod io;

#[allow(unused_imports)]
pub use io::{sanitize_upload_filename, sanitize_upload_prompt, save_uploaded_file, shell_quote_path};

const SSH_OPTS: &[&str] = &["-o", "BatchMode=yes", "-o", "ConnectTimeout=5"];

fn prep_remote_dir(host: &str) -> Result<String, String> {
    let prep = "umask 077 && d=\"${XDG_RUNTIME_DIR:-/tmp}/akhterm-uploads-$(id -u)\" && mkdir -p \"$d\" && [ -d \"$d\" ] && [ ! -L \"$d\" ] && [ -O \"$d\" ] && chmod 700 \"$d\" && printf '%s' \"$d\"";
    let out = Command::new("ssh").args(SSH_OPTS).arg("--").args([host, prep]).output().map_err(|e| format!("ssh prep failed: {e}"))?;
    if !out.status.success() { return Err("ssh upload directory prep failed".into()); }
    let dir = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if !dir.starts_with('/') || dir.contains(['\n', '\r', '\0']) { return Err("invalid remote upload dir".into()); }
    Ok(dir)
}

fn try_upload_to_ssh_host(host: &str, local_path: &Path) -> Result<String, String> {
    if !is_ssh_host(host) { return Err(format!("invalid ssh host: {host}")); }
    let name = local_path.file_name().and_then(|n| n.to_str()).ok_or("invalid upload filename")?;
    let dir = prep_remote_dir(host)?;
    let remote = format!("{dir}/{name}");
    let target = if host.contains(':') && !host.starts_with('[') { format!("[{host}]:{remote}") } else { format!("{host}:{remote}") };
    let ok = Command::new("scp").args(["-q", "-p"]).args(SSH_OPTS).arg("--").arg(local_path).arg(&target).status().is_ok_and(|s| s.success());
    if ok { Ok(remote) } else { Err(format!("scp upload to {host} failed")) }
}

fn parse_flag(val: Option<&str>, default: bool) -> bool {
    let lower = val.map(|s| s.trim().to_ascii_lowercase());
    match lower.as_deref() {
        Some("1" | "true" | "yes") => true,
        Some("0" | "false" | "no") => false,
        _ => default,
    }
}

fn parse_prompt(req: &HttpRequest) -> Result<Option<String>, HttpResponse> {
    let (raw, decode) = match (req.query_param("prompt"), req.header("x-upload-prompt")) {
        (Some(q), _) => (q, true),
        (None, Some(h)) => (h, false),
        (None, None) => return Ok(None),
    };
    if raw.len() > MAX_SEND_BYTES * 6 { return Err(HttpResponse::error(413, "Payload Too Large", "upload prompt exceeds limit")); }
    sanitize_upload_prompt(raw, MAX_SEND_BYTES, decode).map_err(|m| HttpResponse::error(413, "Payload Too Large", m))
}

pub fn parse_v2_upload(req: &HttpRequest, pane_id: &str) -> Result<V2BridgeRequest, HttpResponse> {
    if req.body.is_empty() { return Err(bad_req("empty upload body")); }
    if req.body.len() > MAX_UPLOAD_BYTES { return Err(HttpResponse::error(413, "Payload Too Large", "upload exceeds 25 MiB limit")); }
    let (raw_name, decode) = req.query_param("filename").map_or_else(|| (req.header("x-filename").unwrap_or(""), false), |q| (q, true));
    let prompt = parse_prompt(req)?;
    let filename = sanitize_upload_filename(raw_name, req.header("content-type"), decode);
    let insert = parse_flag(req.query_param("insert"), true);
    let enter = parse_flag(req.query_param("enter"), prompt.is_some());
    Ok(V2BridgeRequest::PaneUpload { pane_id: pane_id.to_owned(), filename, data: req.body.clone(), insert, enter, prompt })
}

fn lookup_target(pane_id: &str) -> Result<(*mut GtkWidget, Option<String>), String> {
    let target = PaneId::new(parse_pane_id_num(pane_id).ok_or_else(|| format!("invalid pane_id '{pane_id}'"))?);
    app_state::with_app_mut(|app| app.sessions.iter_mut().find_map(|s| {
        let (vte, host) = {
            let p = s.pane_registry.get_mut(target)?;
            p.touch_activity();
            (p.vte, (!p.proc_info.ssh_host.is_empty()).then(|| p.proc_info.ssh_host.clone()))
        };
        Some((vte, host.or_else(|| s.remote().map(|r| r.host.clone()))))
    })).flatten().ok_or_else(|| format!("pane not found: {pane_id}"))
}

fn feed_upload(pane_id: &str, vte: *mut GtkWidget, path: &str, prompt: Option<&str>, enter: bool) {
    let quoted = shell_quote_path(path);
    let line = match prompt { Some(p) if !p.is_empty() => format!("{quoted} {p}"), _ => format!("{quoted} ") };
    feed_bytes(vte, line.as_bytes());
    if enter { schedule_delayed_enter(pane_id, vte); }
}

fn upload_json(pane_id: &str, filename: &str, path: String, bytes: usize, inserted: bool, prompt_sent: bool, remote: Option<String>) -> RemoteBridgeResponse {
    ok_json_obj(vec![
        ("ok".into(), JsonVal::Bool(true)), ("pane_id".into(), JsonVal::Str(pane_id.to_owned())),
        ("path".into(), JsonVal::Str(path)), ("filename".into(), JsonVal::Str(filename.to_owned())),
        ("bytes".into(), JsonVal::Number(bytes.to_string())), ("inserted".into(), JsonVal::Bool(inserted)),
        ("prompt_sent".into(), JsonVal::Bool(prompt_sent)),
        ("remote_host".into(), remote.map_or(JsonVal::Null, JsonVal::Str)),
    ])
}

pub fn handle_v2_upload_lookup(pane_id: &str) -> RemoteBridgeResponse {
    match lookup_target(pane_id) {
        Ok((_, ssh_host)) => RemoteBridgeResponse::UploadTarget(ssh_host),
        Err(m) => RemoteBridgeResponse::NotFound(m),
    }
}

pub fn handle_v2_upload_feed(pane_id: &str, path: &str, prompt: Option<&str>, enter: bool) -> RemoteBridgeResponse {
    match lookup_target(pane_id) {
        Ok((vte, _)) => {
            feed_upload(pane_id, vte, path, prompt, enter);
            RemoteBridgeResponse::OkJson("{\"ok\":true}".into())
        }
        Err(m) => RemoteBridgeResponse::NotFound(m),
    }
}

pub fn execute_upload_off_thread<F>(
    pane_id: String, filename: String, data: Vec<u8>, insert: bool, enter: bool, prompt: Option<String>,
    mut bridge: F,
) -> RemoteBridgeResponse
where
    F: FnMut(crate::remote::http::RemoteBridgeRequest) -> RemoteBridgeResponse,
{
    let ssh_host = match bridge(crate::remote::http::RemoteBridgeRequest::V2(V2BridgeRequest::PaneUploadLookup { pane_id: pane_id.clone() })) {
        RemoteBridgeResponse::UploadTarget(h) => h,
        other => return other,
    };
    let saved = match save_uploaded_file(&io::upload_dir(), &filename, &data) {
        Ok(p) => p,
        Err(e) => return RemoteBridgeResponse::Error(format!("save upload failed: {e}")),
    };
    let (path, remote) = match ssh_host.as_deref() {
        Some(h) => match try_upload_to_ssh_host(h, &saved) { Ok(rp) => (rp, Some(h.to_owned())), Err(e) => return RemoteBridgeResponse::Error(e) },
        None => (saved.to_string_lossy().into_owned(), None),
    };
    if insert {
        let req = V2BridgeRequest::PaneUploadFeed { pane_id: pane_id.clone(), path: path.clone(), prompt: prompt.clone(), enter };
        if let err @ (RemoteBridgeResponse::NotFound(_) | RemoteBridgeResponse::Error(_)) = bridge(crate::remote::http::RemoteBridgeRequest::V2(req)) {
            return err;
        }
    }
    upload_json(&pane_id, &filename, path, data.len(), insert, insert && prompt.as_deref().is_some_and(|p| !p.is_empty()), remote)
}

pub fn handle_v2_pane_upload(
    pane_id: &str, filename: &str, data: &[u8], insert: bool, enter: bool, prompt: Option<&str>,
) -> RemoteBridgeResponse {
    let (vte, ssh_host) = match lookup_target(pane_id) { Ok(v) => v, Err(m) => return RemoteBridgeResponse::NotFound(m) };
    let saved = match save_uploaded_file(&io::upload_dir(), filename, data) { Ok(p) => p, Err(e) => return RemoteBridgeResponse::Error(format!("save upload failed: {e}")) };
    let (path, remote) = match ssh_host.as_deref() {
        Some(h) => match try_upload_to_ssh_host(h, &saved) { Ok(rp) => (rp, Some(h.to_owned())), Err(e) => return RemoteBridgeResponse::Error(e) },
        None => (saved.to_string_lossy().into_owned(), None),
    };
    if insert { feed_upload(pane_id, vte, &path, prompt, enter); }
    upload_json(pane_id, filename, path, data.len(), insert, insert && prompt.is_some_and(|p| !p.is_empty()), remote)
}
