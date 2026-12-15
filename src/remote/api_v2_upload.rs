//! Remote API v2 binary file, image, and camera photo upload handler for terminal panes.

use std::path::Path;
use std::process::Command;

use crate::app_state;
use crate::ctl_protocol::parse_pane_id_num;
use crate::ffi::GtkWidget;
use crate::pane_registry::PaneId;
use crate::remote::http::{bad_req, HttpRequest, HttpResponse, RemoteBridgeResponse, MAX_UPLOAD_BYTES};
use crate::remote::wire::feed_bytes;
use crate::sys::json_lite::JsonVal;

use super::{ok_json_obj, V2BridgeRequest};

#[path = "api_v2_upload_io.rs"]
pub(crate) mod io;

#[allow(unused_imports)]
pub use io::{sanitize_upload_filename, save_uploaded_file, shell_quote_path};

fn try_upload_to_ssh_host(host: &str, local_path: &Path) -> Option<String> {
    let remote = format!("/tmp/akhterm-uploads/{}", local_path.file_name()?.to_str()?);
    let opts = ["-o", "BatchMode=yes", "-o", "ConnectTimeout=5"];
    let mk = Command::new("ssh").args(opts).args([host, "mkdir -p /tmp/akhterm-uploads && chmod 700 /tmp/akhterm-uploads"]).status().is_ok_and(|s| s.success());
    let cp = mk && Command::new("scp").arg("-q").args(opts).arg(local_path).arg(format!("{host}:{remote}")).status().is_ok_and(|s| s.success());
    cp.then_some(remote)
}

fn flag(val: Option<&str>, default: bool) -> bool {
    match val.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "true" | "yes") => true,
        Some("0" | "false" | "no") => false,
        _ => default,
    }
}

pub fn parse_v2_upload(req: &HttpRequest, pane_id: &str) -> Result<V2BridgeRequest, HttpResponse> {
    if req.body.is_empty() { return Err(bad_req("empty upload body")); }
    if req.body.len() > MAX_UPLOAD_BYTES { return Err(HttpResponse::error(413, "Payload Too Large", "upload exceeds 25 MiB limit")); }
    let raw = req.query_param("filename").or_else(|| req.header("x-filename")).unwrap_or("");
    Ok(V2BridgeRequest::PaneUpload {
        pane_id: pane_id.to_owned(), filename: sanitize_upload_filename(raw, req.header("content-type")),
        data: req.body.clone(), insert: flag(req.query_param("insert"), true), enter: flag(req.query_param("enter"), false),
    })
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

pub fn handle_v2_pane_upload(pane_id: &str, filename: &str, data: &[u8], insert: bool, enter: bool) -> RemoteBridgeResponse {
    let (vte, ssh_host) = match lookup_target(pane_id) { Ok(v) => v, Err(m) => return RemoteBridgeResponse::NotFound(m) };
    let saved = match save_uploaded_file(&io::upload_dir(), filename, data) { Ok(p) => p, Err(e) => return RemoteBridgeResponse::Error(format!("save upload failed: {e}")) };
    let (path, remote) = ssh_host.as_deref()
        .and_then(|h| try_upload_to_ssh_host(h, &saved).map(|rp| (rp, Some(h.to_owned()))))
        .unwrap_or_else(|| (saved.to_string_lossy().into_owned(), None));
    if insert { feed_bytes(vte, format!("{}{}", shell_quote_path(&path), if enter { " \r" } else { " " }).as_bytes()); }
    ok_json_obj(vec![
        ("ok".into(), JsonVal::Bool(true)), ("pane_id".into(), JsonVal::Str(pane_id.to_owned())),
        ("path".into(), JsonVal::Str(path)), ("filename".into(), JsonVal::Str(filename.to_owned())),
        ("bytes".into(), JsonVal::Number(data.len().to_string())), ("inserted".into(), JsonVal::Bool(insert)),
        ("remote_host".into(), remote.map_or(JsonVal::Null, JsonVal::Str)),
    ])
}
