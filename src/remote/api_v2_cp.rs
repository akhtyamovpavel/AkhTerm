//! Checkpoint list and undo handlers for Remote API v2.

use std::path::Path;

use crate::remote::http::RemoteBridgeResponse;
use crate::swarm::git_checkpoints::{list_checkpoints, pane_key_for_id, undo_last_checkpoint, CheckpointEntry};
use crate::sys::json_lite::JsonVal;

use super::git::lookup_pane_repo;
use super::ok_json_obj;

fn checkpoint_to_json(cp: &CheckpointEntry) -> JsonVal {
    JsonVal::Object(vec![
        ("ref_name".into(), JsonVal::Str(cp.ref_name.clone())), ("sha".into(), JsonVal::Str(cp.sha.clone())),
        ("short_sha".into(), JsonVal::Str(cp.short_sha.clone())), ("timestamp_ms".into(), JsonVal::Number(cp.timestamp_ms.to_string())),
        ("seq".into(), JsonVal::Number(cp.seq.to_string())), ("label".into(), JsonVal::Str(cp.label.clone())),
        ("stat_summary".into(), JsonVal::Str(cp.stat_summary.clone())),
    ])
}

pub(crate) fn handle_v2_checkpoints(pane_id: &str) -> RemoteBridgeResponse {
    let (raw_id, root, _) = match lookup_pane_repo(pane_id) { Ok(v) => v, Err(r) => return r };
    match list_checkpoints(Path::new(&root), &pane_key_for_id(raw_id)) {
        Ok(list) => ok_json_obj(vec![
            ("pane_id".into(), JsonVal::Str(raw_id.to_string())), ("repo_root".into(), JsonVal::Str(root)),
            ("checkpoints".into(), JsonVal::Array(list.iter().map(checkpoint_to_json).collect())),
        ]),
        Err(err) => RemoteBridgeResponse::Error(err),
    }
}

pub(crate) fn handle_v2_undo_checkpoint(pane_id: &str) -> RemoteBridgeResponse {
    let (raw_id, root, _) = match lookup_pane_repo(pane_id) { Ok(v) => v, Err(r) => return r };
    match undo_last_checkpoint(Path::new(&root), &pane_key_for_id(raw_id)) {
        Ok(res) => ok_json_obj(vec![
            ("ok".into(), JsonVal::Bool(true)), ("pane_id".into(), JsonVal::Str(raw_id.to_string())),
            ("restored_ref".into(), JsonVal::Str(res.restored_ref)), ("short_sha".into(), JsonVal::Str(res.short_sha)),
            ("safety_ref".into(), res.safety_ref.map_or(JsonVal::Null, JsonVal::Str)),
        ]),
        Err(err) => RemoteBridgeResponse::NotFound(err),
    }
}
