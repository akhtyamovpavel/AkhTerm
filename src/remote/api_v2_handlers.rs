//! Status bridge dispatcher for Remote API v2.

use crate::app_state;
use crate::remote::http::RemoteBridgeResponse;
use crate::remote::protocol::encode_status_json;
use crate::remote::wire::collect_remote_status;
use crate::sys::json_lite::{parse_json, JsonVal};

use super::artifacts::{handle_v2_artifact_ctx, handle_v2_pane_artifact};
use super::cp::{handle_v2_checkpoints, handle_v2_undo_checkpoint};
use super::dispatch::{handle_v2_broadcast, handle_v2_dispatch};
use super::git::handle_v2_pane_diff;
use super::upload::{handle_v2_pane_upload, handle_v2_upload_feed, handle_v2_upload_lookup};
use super::{capability_list, ok_json_obj, V2BridgeRequest, API_VERSION_V2};

pub fn dispatch_v2_bridge(req: V2BridgeRequest) -> RemoteBridgeResponse {
    match req {
        V2BridgeRequest::Status => handle_v2_status(),
        V2BridgeRequest::Dispatch { agent, prompt, title, worktree } => handle_v2_dispatch(&agent, &prompt, &title, worktree),
        V2BridgeRequest::Broadcast { prompt, filter_agent } => handle_v2_broadcast(&prompt, filter_agent.as_deref()),
        V2BridgeRequest::PolicyStatus => crate::policy_report::handle_v2_policy_status(),
        V2BridgeRequest::PolicyOverride { pane_id, secs } => crate::policy_report::handle_v2_policy_override(&pane_id, secs),
        other => dispatch_pane_req(other),
    }
}

fn dispatch_pane_req(req: V2BridgeRequest) -> RemoteBridgeResponse {
    match req {
        V2BridgeRequest::PaneDiff { pane_id } => handle_v2_pane_diff(&pane_id),
        V2BridgeRequest::PaneCheckpoints { pane_id } => handle_v2_checkpoints(&pane_id),
        V2BridgeRequest::UndoCheckpoint { pane_id } => handle_v2_undo_checkpoint(&pane_id),
        other => dispatch_media_req(other),
    }
}

fn dispatch_media_req(req: V2BridgeRequest) -> RemoteBridgeResponse {
    match req {
        V2BridgeRequest::PaneUpload { pane_id, filename, data, insert, enter, prompt } => handle_v2_pane_upload(&pane_id, &filename, &data, insert, enter, prompt.as_deref()),
        V2BridgeRequest::PaneUploadLookup { pane_id } => handle_v2_upload_lookup(&pane_id),
        V2BridgeRequest::PaneUploadFeed { pane_id, path, prompt, enter } => handle_v2_upload_feed(&pane_id, &path, prompt.as_deref(), enter),
        V2BridgeRequest::PaneArtifact { pane_id, artifact_id } => handle_v2_pane_artifact(&pane_id, artifact_id.as_deref()),
        V2BridgeRequest::PaneArtifactCtx { pane_id } => handle_v2_artifact_ctx(&pane_id),
        _ => RemoteBridgeResponse::Error("unsupported v2 request".into()),
    }
}

fn handle_v2_status() -> RemoteBridgeResponse {
    let Some(status) = app_state::with_app(collect_remote_status) else {
        return RemoteBridgeResponse::Error("AkhTerm UI is not initialized".into());
    };
    let mut fields = match parse_json(&encode_status_json(&status)) {
        Ok(JsonVal::Object(p)) => p,
        _ => Vec::new(),
    };
    fields.retain(|(k, _)| k != "api_version");
    fields.insert(0, ("api_version".into(), JsonVal::Number(API_VERSION_V2.to_string())));
    fields.push(("capabilities".into(), JsonVal::Array(capability_list())));
    ok_json_obj(fields)
}
