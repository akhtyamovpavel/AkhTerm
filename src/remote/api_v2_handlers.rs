//! Status bridge dispatcher for Remote API v2.

use crate::app_state;
use crate::remote::http::RemoteBridgeResponse;
use crate::remote::protocol::encode_status_json;
use crate::remote::wire::collect_remote_status;
use crate::sys::json_lite::{parse_json, JsonVal};

use super::cp::{handle_v2_checkpoints, handle_v2_undo_checkpoint};
use super::dispatch::{handle_v2_broadcast, handle_v2_dispatch};
use super::git::handle_v2_pane_diff;
use super::upload::handle_v2_pane_upload;
use super::{capability_list, ok_json_obj, V2BridgeRequest, API_VERSION_V2};

pub fn dispatch_v2_bridge(req: V2BridgeRequest) -> RemoteBridgeResponse {
    match req {
        V2BridgeRequest::Status => handle_v2_status(),
        V2BridgeRequest::Dispatch { agent, prompt, title, worktree } => handle_v2_dispatch(&agent, &prompt, &title, worktree),
        V2BridgeRequest::Broadcast { prompt, filter_agent } => handle_v2_broadcast(&prompt, filter_agent.as_deref()),
        V2BridgeRequest::PaneDiff { pane_id } => handle_v2_pane_diff(&pane_id),
        V2BridgeRequest::PaneCheckpoints { pane_id } => handle_v2_checkpoints(&pane_id),
        V2BridgeRequest::UndoCheckpoint { pane_id } => handle_v2_undo_checkpoint(&pane_id),
        V2BridgeRequest::PaneUpload { pane_id, filename, data, insert, enter } => handle_v2_pane_upload(&pane_id, &filename, &data, insert, enter),
        V2BridgeRequest::PolicyStatus => crate::policy_report::handle_v2_policy_status(),
        V2BridgeRequest::PolicyOverride { pane_id, secs } => crate::policy_report::handle_v2_policy_override(&pane_id, secs),
    }
}

fn handle_v2_status() -> RemoteBridgeResponse {
    let Some(status) = app_state::with_app(collect_remote_status) else {
        return RemoteBridgeResponse::Error("AkhTerm UI is not initialized".into());
    };
    let mut fields = match parse_json(&encode_status_json(&status)) { Ok(JsonVal::Object(p)) => p, _ => Vec::new() };
    fields.retain(|(k, _)| k != "api_version");
    fields.insert(0, ("api_version".into(), JsonVal::Number(API_VERSION_V2.to_string())));
    fields.push(("capabilities".into(), JsonVal::Array(capability_list())));
    ok_json_obj(fields)
}
