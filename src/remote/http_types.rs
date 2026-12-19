//! Bridge request/response types and HTTP response builders shared with the GTK main loop.

use crate::remote::protocol::{
    encode_status_json, encode_tail_json, ApproveAction, PaneTailResponse, RemoteKey,
    RemoteStatusResponse,
};

use super::HttpResponse;

const STATIC_CSP: &str = "Content-Security-Policy: default-src 'self'; frame-ancestors 'none'; object-src 'none'; base-uri 'none'; img-src 'self' blob:; style-src 'unsafe-inline'; script-src 'unsafe-inline'";

#[derive(Clone, Debug)]
pub enum RemoteBridgeRequest {
    Status,
    Tail { pane_id: String, lines: usize },
    Approve { pane_id: String, approval_id: String, action: ApproveAction },
    Send { pane_id: String, text: String, enter: bool },
    Key { pane_id: String, key: RemoteKey },
    Focus { pane_id: String },
    V2(crate::remote_api_v2::V2BridgeRequest),
}

#[derive(Clone, Debug)]
pub enum RemoteBridgeResponse {
    Status(RemoteStatusResponse),
    Tail(PaneTailResponse),
    OkJson(String),
    UploadTarget(Option<String>),
    ArtifactCtx { pane_id: String, cwd: String, git_root: Option<String>, tail: String, is_ssh: bool },
    Binary { content_type: &'static str, filename: String, body: Vec<u8> },
    PayloadTooLarge(String),
    StaleApproval,
    NotFound(String),
    Error(String),
}

pub(crate) fn static_asset_headers() -> Vec<String> {
    let raw = [
        "Cache-Control: no-cache",
        "X-Frame-Options: DENY",
        "X-Content-Type-Options: nosniff",
        "Referrer-Policy: no-referrer",
        STATIC_CSP,
    ];
    raw.into_iter().map(str::to_owned).collect()
}

fn content_disposition(content_type: &'static str, filename: &str) -> String {
    let safe = crate::remote_api_v2::safe_disposition_name(filename);
    let attach = content_type.starts_with("text/html") || matches!(content_type, "image/svg+xml" | "application/pdf");
    let disp = if attach { "attachment" } else { "inline" };
    format!("Content-Disposition: {disp}; filename=\"{safe}\"")
}

pub(crate) fn binary_artifact_headers(content_type: &'static str, filename: &str) -> Vec<String> {
    vec![
        "Cache-Control: no-store".into(),
        "X-Content-Type-Options: nosniff".into(),
        "Content-Security-Policy: default-src 'none'; sandbox".into(),
        content_disposition(content_type, filename),
    ]
}

fn bridge_err_to_http(resp: RemoteBridgeResponse) -> HttpResponse {
    match resp {
        RemoteBridgeResponse::PayloadTooLarge(m) => HttpResponse::error(413, "Payload Too Large", &m),
        RemoteBridgeResponse::StaleApproval => HttpResponse::error(409, "Conflict", "Approval has changed. Refresh the pane."),
        RemoteBridgeResponse::NotFound(m) => HttpResponse::error(404, "Not Found", &m),
        RemoteBridgeResponse::Error(m) => HttpResponse::error(500, "Internal Server Error", &m),
        _ => HttpResponse::error(500, "Internal Server Error", "internal bridge response"),
    }
}

pub(crate) fn bridge_resp_to_http(resp: RemoteBridgeResponse) -> HttpResponse {
    match resp {
        RemoteBridgeResponse::Status(s) => HttpResponse::json(200, "OK", encode_status_json(&s)),
        RemoteBridgeResponse::Tail(t) => HttpResponse::json(200, "OK", encode_tail_json(&t)),
        RemoteBridgeResponse::OkJson(json) => HttpResponse::json(200, "OK", json),
        RemoteBridgeResponse::Binary { content_type, filename, body } => HttpResponse::binary_artifact(content_type, &filename, body),
        other => bridge_err_to_http(other),
    }
}
