//! Remote dispatch and broadcast handlers for API v2.

use std::path::{Path, PathBuf};

use crate::handoff::current_unix_secs;
use crate::remote::http::RemoteBridgeResponse;
use crate::remote::wire::{feed_bytes, schedule_delayed_enter};
use crate::swarm::task_dispatch as td;
use crate::sys::json_lite::JsonVal;
use crate::{app_state, paths::home_dir, session::SessionCategory, session_ops, tabs::Tab, ui_text::AGENT_ACTIONS};

use super::ok_json_obj;

fn active_base_cwd() -> PathBuf {
    let cur = app_state::with_app(|app| {
        for s in &app.sessions {
            if s.id == app.active_id { return Some(PathBuf::from(&s.cwd)); }
        }
        app.sessions.first().map(|s| PathBuf::from(&s.cwd))
    }).flatten();
    match cur { Some(p) if p.exists() => p, _ => PathBuf::from(home_dir()) }
}

fn launch_plain_agent_tab(base_cwd: &Path, cmd_name: &str, slug: &str, prompt: &str) -> Result<(), String> {
    let path = td::write_dispatch_file(&td::dispatches_dir(), slug, prompt, current_unix_secs()).map_err(|e| e.to_string())?;
    let cwd_s = base_cwd.to_string_lossy();
    let sid = session_ops::add_tab(slug, "", &cwd_s, SessionCategory::Project, &["bash", "-i"], Tab::local("shell"));
    let delivery = format!("Read task instructions from {} and execute them.", path.display());
    if let Some(vte) = app_state::with_app(|app| app.sessions.iter().find(|s| s.id == sid).map(|s| s.vte)).flatten() {
        td::schedule_agent_delivery(sid, vte, cmd_name.to_owned(), slug.to_owned(), delivery);
    }
    Ok(())
}

fn find_agent_spec(agent: &str) -> (usize, &'static str) {
    let needle = agent.trim().to_ascii_lowercase();
    for (idx, (_, cmd)) in AGENT_ACTIONS.iter().enumerate() {
        if cmd.trim() == needle { return (idx, cmd.trim()); }
    }
    (2, "claude")
}

pub(crate) fn handle_v2_dispatch(agent: &str, prompt: &str, title: &str, worktree: bool) -> RemoteBridgeResponse {
    let base_cwd = active_base_cwd();
    let slug = if title.is_empty() { td::derive_branch_slug(prompt) } else { td::sanitize_slug(title) };
    let (idx, cmd) = find_agent_spec(agent);
    let use_wt = worktree && td::resolve_repo_root(&base_cwd).is_ok();
    if use_wt {
        td::execute_dispatch_in_app(&base_cwd, td::DispatchSubmit { prompt: prompt.into(), slug: slug.clone(), agent_indices: vec![idx] });
    } else if let Err(err) = launch_plain_agent_tab(&base_cwd, cmd, &slug, prompt) {
        return RemoteBridgeResponse::Error(err);
    }
    ok_json_obj(vec![("ok".into(), JsonVal::Bool(true)), ("agent".into(), JsonVal::Str(cmd.into())), ("slug".into(), JsonVal::Str(slug)), ("worktree".into(), JsonVal::Bool(use_wt))])
}

pub(crate) fn handle_v2_broadcast(prompt: &str, filter_agent: Option<&str>) -> RemoteBridgeResponse {
    let needle = filter_agent.map(|s| s.trim().to_ascii_lowercase());
    let Some(targets) = app_state::with_app(|app| {
        let mut out = Vec::new();
        for s in &app.sessions {
            for p in s.pane_registry.panes() {
                let a = p.effective_agent();
                if !a.is_empty() && !a.eq_ignore_ascii_case("shell") && needle.as_deref().map_or(true, |n| a.eq_ignore_ascii_case(n)) {
                    out.push((p.id.0.to_string(), p.vte));
                }
            }
        }
        out
    }) else { return RemoteBridgeResponse::Error("AkhTerm UI is not initialized".into()); };
    let mut ids = Vec::with_capacity(targets.len());
    for (pid, vte) in targets {
        feed_bytes(vte, prompt.as_bytes());
        schedule_delayed_enter(&pid, vte);
        ids.push(JsonVal::Str(pid));
    }
    ok_json_obj(vec![("ok".into(), JsonVal::Bool(true)), ("delivered_count".into(), JsonVal::Number(ids.len().to_string())), ("pane_ids".into(), JsonVal::Array(ids))])
}
