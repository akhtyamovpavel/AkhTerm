//! JSON serialization and decoding helpers for `akhterm-ctl` v2 requests.

use crate::sys::ctl_protocol::CtlRequest;
use crate::sys::json_lite::JsonVal;

fn j_str(s: &str) -> JsonVal {
    JsonVal::Str(s.to_owned())
}

fn j_opt_str(opt: &Option<String>) -> JsonVal {
    match opt {
        Some(s) => JsonVal::Str(s.clone()),
        None => JsonVal::Null,
    }
}

fn j_opt_str_list(list: &Option<Vec<String>>) -> JsonVal {
    match list {
        Some(items) => JsonVal::Array(items.iter().map(|s| j_str(s)).collect()),
        None => JsonVal::Null,
    }
}

fn opt_str(val: &JsonVal, key: &str) -> Option<String> {
    match val.get(key) {
        Some(JsonVal::Str(s)) if !s.is_empty() => Some(s.clone()),
        Some(JsonVal::Number(n)) if !n.is_empty() => Some(n.clone()),
        _ => None,
    }
}

fn req_str(val: &JsonVal, key: &str) -> Result<String, String> {
    match val.get(key) {
        Some(JsonVal::Str(s)) => Ok(s.clone()),
        Some(JsonVal::Number(n)) => Ok(n.clone()),
        _ => Err(format!("missing string field '{key}'")),
    }
}

fn flag_bool(val: &JsonVal, key: &str) -> bool {
    val.get(key).and_then(JsonVal::as_bool).unwrap_or(false)
}

pub fn encode_v2_request(req: &CtlRequest) -> JsonVal {
    match req {
        CtlRequest::NewTab { cwd, ssh, tmux, title, cmd } => encode_new_tab(cwd, ssh, tmux, title, cmd),
        CtlRequest::Split { pane_id, vertical } => encode_split(pane_id, *vertical),
        CtlRequest::Close { pane_id, tab_id } => encode_close(pane_id, *tab_id),
        CtlRequest::Tail { pane_id, lines } => encode_tail(pane_id, *lines),
        CtlRequest::Broadcast { text, enter, panes, all_tabs } => encode_broadcast(text, *enter, panes, *all_tabs),
        CtlRequest::Checkpoint { pane_id, label } => encode_checkpoint(pane_id, label),
        CtlRequest::SetBadge { pane_id, text } => encode_set_badge(pane_id, text),
        CtlRequest::Preview { pane_id, path, content, title } => encode_preview(pane_id, path, content, title),
        CtlRequest::GuardCheck { pane_id, tool, target, reset, cost_check } => {
            encode_guard_check(pane_id, tool, target, *reset, *cost_check)
        }
        CtlRequest::Policy { action, pane_id, secs } => encode_policy(action, pane_id, *secs),
        _ => JsonVal::Null,
    }
}

fn encode_new_tab(
    cwd: &Option<String>,
    ssh: &Option<String>,
    tmux: &Option<String>,
    title: &Option<String>,
    cmd: &Option<String>,
) -> JsonVal {
    JsonVal::Object(vec![
        ("cmd".into(), j_str("new_tab")), ("cwd".into(), j_opt_str(cwd)),
        ("ssh".into(), j_opt_str(ssh)), ("tmux".into(), j_opt_str(tmux)),
        ("title".into(), j_opt_str(title)), ("shell_cmd".into(), j_opt_str(cmd)),
    ])
}

fn encode_split(pane_id: &Option<String>, vertical: bool) -> JsonVal {
    JsonVal::Object(vec![
        ("cmd".into(), j_str("split")),
        ("pane_id".into(), j_opt_str(pane_id)),
        ("vertical".into(), JsonVal::Bool(vertical)),
    ])
}

fn encode_close(pane_id: &Option<String>, tab_id: Option<usize>) -> JsonVal {
    let tab_val = tab_id.map_or(JsonVal::Null, |id| JsonVal::Number(id.to_string()));
    JsonVal::Object(vec![
        ("cmd".into(), j_str("close")),
        ("pane_id".into(), j_opt_str(pane_id)),
        ("tab_id".into(), tab_val),
    ])
}

fn encode_tail(pane_id: &str, lines: usize) -> JsonVal {
    JsonVal::Object(vec![
        ("cmd".into(), j_str("tail")),
        ("pane_id".into(), j_str(pane_id)),
        ("lines".into(), JsonVal::Number(lines.to_string())),
    ])
}

fn encode_broadcast(text: &str, enter: bool, panes: &Option<Vec<String>>, all_tabs: bool) -> JsonVal {
    JsonVal::Object(vec![
        ("cmd".into(), j_str("broadcast")),
        ("text".into(), j_str(text)),
        ("enter".into(), JsonVal::Bool(enter)),
        ("panes".into(), j_opt_str_list(panes)),
        ("all_tabs".into(), JsonVal::Bool(all_tabs)),
    ])
}

fn encode_checkpoint(pane_id: &Option<String>, label: &Option<String>) -> JsonVal {
    JsonVal::Object(vec![
        ("cmd".into(), j_str("checkpoint")),
        ("pane_id".into(), j_opt_str(pane_id)),
        ("label".into(), j_opt_str(label)),
    ])
}

fn encode_set_badge(pane_id: &str, text: &Option<String>) -> JsonVal {
    JsonVal::Object(vec![
        ("cmd".into(), j_str("set_badge")),
        ("pane_id".into(), j_str(pane_id)),
        ("text".into(), j_opt_str(text)),
    ])
}

fn encode_preview(
    pane_id: &Option<String>,
    path: &Option<String>,
    content: &Option<String>,
    title: &Option<String>,
) -> JsonVal {
    JsonVal::Object(vec![
        ("cmd".into(), j_str("preview")), ("pane_id".into(), j_opt_str(pane_id)),
        ("path".into(), j_opt_str(path)), ("content".into(), j_opt_str(content)),
        ("title".into(), j_opt_str(title)),
    ])
}

pub fn decode_v2_request(cmd: &str, val: &JsonVal) -> Option<Result<CtlRequest, String>> {
    match cmd {
        "new_tab" | "new-tab" => Some(decode_new_tab(val)),
        "split" => Some(Ok(CtlRequest::Split {
            pane_id: opt_str(val, "pane_id"),
            vertical: flag_bool(val, "vertical"),
        })),
        "close" => Some(decode_close(val)),
        "tail" => Some(decode_tail(val)),
        "broadcast" => Some(decode_broadcast(val)),
        "checkpoint" => Some(Ok(CtlRequest::Checkpoint {
            pane_id: opt_str(val, "pane_id"),
            label: opt_str(val, "label"),
        })),
        "set_badge" | "set-badge" => Some(decode_set_badge(val)),
        "preview" => Some(decode_preview(val)),
        "guard_check" | "guard-check" | "pre-tool-use" => Some(decode_guard_check(val)),
        "policy" => Some(decode_policy(val)),
        _ => None,
    }
}

fn encode_guard_check(pane_id: &Option<String>, tool: &str, target: &Option<String>, reset: bool, cost_check: bool) -> JsonVal {
    JsonVal::Object(vec![
        ("cmd".into(), j_str("guard_check")), ("pane_id".into(), j_opt_str(pane_id)),
        ("tool".into(), j_str(tool)), ("target".into(), j_opt_str(target)),
        ("reset".into(), JsonVal::Bool(reset)), ("cost_check".into(), JsonVal::Bool(cost_check)),
    ])
}

fn decode_guard_check(val: &JsonVal) -> Result<CtlRequest, String> {
    Ok(CtlRequest::GuardCheck {
        pane_id: opt_str(val, "pane_id"), tool: opt_str(val, "tool").unwrap_or_else(|| "tool".into()),
        target: opt_str(val, "target"), reset: flag_bool(val, "reset"), cost_check: flag_bool(val, "cost_check"),
    })
}

fn encode_policy(action: &str, pane_id: &Option<String>, secs: u64) -> JsonVal {
    JsonVal::Object(vec![
        ("cmd".into(), j_str("policy")),
        ("action".into(), j_str(action)),
        ("pane_id".into(), j_opt_str(pane_id)),
        ("secs".into(), JsonVal::Number(secs.to_string())),
    ])
}

fn decode_policy(val: &JsonVal) -> Result<CtlRequest, String> {
    Ok(CtlRequest::Policy {
        action: opt_str(val, "action").unwrap_or_else(|| "status".into()),
        pane_id: opt_str(val, "pane_id"),
        secs: val.get("secs").and_then(JsonVal::as_u64).unwrap_or(120),
    })
}

fn decode_new_tab(val: &JsonVal) -> Result<CtlRequest, String> {
    Ok(CtlRequest::NewTab {
        cwd: opt_str(val, "cwd"),
        ssh: opt_str(val, "ssh"),
        tmux: opt_str(val, "tmux"),
        title: opt_str(val, "title"),
        cmd: opt_str(val, "shell_cmd"),
    })
}

fn decode_close(val: &JsonVal) -> Result<CtlRequest, String> {
    let tab_id = val.get("tab_id").and_then(JsonVal::as_u64).map(|n| n as usize);
    Ok(CtlRequest::Close { pane_id: opt_str(val, "pane_id"), tab_id })
}

fn decode_tail(val: &JsonVal) -> Result<CtlRequest, String> {
    let lines = val.get("lines").and_then(JsonVal::as_u64).unwrap_or(100) as usize;
    Ok(CtlRequest::Tail { pane_id: req_str(val, "pane_id")?, lines })
}

fn decode_broadcast(val: &JsonVal) -> Result<CtlRequest, String> {
    let panes = val.get("panes").and_then(JsonVal::as_array).map(|arr| {
        arr.iter()
            .filter_map(|v| match v {
                JsonVal::Str(s) => Some(s.clone()),
                JsonVal::Number(n) => Some(n.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    Ok(CtlRequest::Broadcast {
        text: req_str(val, "text")?,
        enter: flag_bool(val, "enter"),
        panes,
        all_tabs: flag_bool(val, "all_tabs"),
    })
}

fn decode_set_badge(val: &JsonVal) -> Result<CtlRequest, String> {
    Ok(CtlRequest::SetBadge {
        pane_id: req_str(val, "pane_id")?,
        text: opt_str(val, "text"),
    })
}

fn decode_preview(val: &JsonVal) -> Result<CtlRequest, String> {
    let path = opt_str(val, "path");
    let content = match val.get("content") {
        Some(JsonVal::Str(s)) => Some(s.clone()),
        _ => None,
    };
    if path.is_none() && content.is_none() {
        return Err("preview requires 'path' or 'content'".to_owned());
    }
    Ok(CtlRequest::Preview {
        pane_id: opt_str(val, "pane_id"),
        path,
        content,
        title: opt_str(val, "title"),
    })
}

#[cfg(test)]
#[path = "ctl_v2_tests.rs"]
mod tests;
