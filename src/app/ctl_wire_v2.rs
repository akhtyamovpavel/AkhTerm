//! Command handlers for `akhterm-ctl` v2 automation requests.

use std::ffi::{c_char, c_int};
use std::path::Path;

use crate::app_state;
use crate::ctl_protocol::{parse_pane_id_num, CtlRequest, CtlResponse};
use crate::ffi::{vte_terminal_feed_child, GtkWidget, GTK_ORIENTATION_HORIZONTAL, GTK_ORIENTATION_VERTICAL};
use crate::pane_registry::PaneId;
use crate::{git_checkpoints, pane_actions, paths, session_ops, tabs, topbar};

fn feed_vte_bytes(vte: *mut GtkWidget, text: &str, enter: bool) {
    if vte.is_null() {
        return;
    }
    let payload = if enter { format!("{text}\r") } else { text.to_owned() };
    let bytes = payload.as_bytes();
    unsafe { vte_terminal_feed_child(vte, bytes.as_ptr().cast::<c_char>(), bytes.len() as isize) };
}

fn find_pane_in_app(app: &app_state::AppState, pane_id: Option<&str>) -> Result<(usize, u64, *mut GtkWidget), String> {
    if let Some(raw) = pane_id.filter(|s| !s.eq_ignore_ascii_case("active")) {
        let num = parse_pane_id_num(raw).ok_or_else(|| format!("invalid pane_id '{raw}'"))?;
        let pid = PaneId::new(num);
        return app.sessions.iter().find_map(|s| s.pane_registry.get(pid).map(|p| (s.id, num, p.vte)))
            .ok_or_else(|| format!("pane not found: {raw}"));
    }
    let s = app.sessions.iter().find(|s| s.id == app.active_id).ok_or("no active tab")?;
    let vte = s.active_vte();
    let pane = s.pane_registry.by_vte(vte).ok_or("active pane not found")?;
    Ok((s.id, pane.id.raw(), vte))
}

fn resolve_pane_target(pane_id: Option<&str>) -> Result<(usize, u64, *mut GtkWidget), String> {
    app_state::with_app(|app| find_pane_in_app(app, pane_id))
        .unwrap_or_else(|| Err("AkhTerm UI is not initialized".to_owned()))
}

fn latest_pane_in_session(sid: usize) -> Option<(u64, *mut GtkWidget)> {
    app_state::with_app(|app| {
        let last = app.sessions.iter().find(|s| s.id == sid)?.pane_registry.panes().last()?;
        Some((last.id.raw(), last.vte))
    })
    .flatten()
}

pub(crate) fn dispatch_v2_request(req: CtlRequest) -> CtlResponse {
    match req {
        CtlRequest::NewTab { cwd, ssh, tmux, title, cmd } => handle_new_tab(cwd, ssh, tmux, title, cmd),
        CtlRequest::Split { pane_id, vertical } => handle_split(pane_id.as_deref(), vertical),
        CtlRequest::Close { pane_id, tab_id } => handle_close(pane_id.as_deref(), tab_id),
        CtlRequest::Tail { pane_id, lines } => handle_tail(&pane_id, lines),
        other => dispatch_pane_ops(other),
    }
}

fn dispatch_pane_ops(req: CtlRequest) -> CtlResponse {
    match req {
        CtlRequest::Broadcast { text, enter, panes, all_tabs } => handle_broadcast(&text, enter, panes, all_tabs),
        CtlRequest::Checkpoint { pane_id, label } => handle_checkpoint(pane_id.as_deref(), label.as_deref()),
        CtlRequest::SetBadge { pane_id, text } => handle_set_badge(&pane_id, text),
        CtlRequest::Preview { pane_id, path, content, title } => handle_preview(pane_id.as_deref(), path, content, title),
        CtlRequest::GuardCheck { pane_id, tool, target, reset, cost_check } => handle_guard_check(pane_id.as_deref(), &tool, target.as_deref(), reset, cost_check),
        CtlRequest::Policy { action, pane_id, secs } => handle_policy_req(&action, pane_id.as_deref(), secs),
        _ => err_msg("unsupported v2 request"),
    }
}

fn open_requested_tab(cwd: Option<String>, ssh: Option<String>, tmux: Option<String>) -> Result<usize, String> {
    if app_state::with_app(|_| ()).is_none() {
        return Err("AkhTerm UI is not initialized".to_owned());
    }
    if let Some(host) = ssh {
        return tabs::is_ssh_host(&host).then(|| session_ops::add_remote_session(&host, tmux.as_deref()))
            .ok_or_else(|| format!("invalid SSH host '{host}'"));
    }
    let dir = cwd.unwrap_or_else(paths::home_dir);
    Path::new(&dir).is_dir().then(|| session_ops::open_local_tab_in_folder(&dir))
        .ok_or_else(|| format!("directory not found: {dir}"))
}

fn handle_new_tab(cwd: Option<String>, ssh: Option<String>, tmux: Option<String>, title: Option<String>, cmd: Option<String>) -> CtlResponse {
    let sid = match open_requested_tab(cwd, ssh, tmux) { Ok(id) => id, Err(e) => return err_msg(e) };
    if title.is_some() {
        session_ops::apply_pinned_tab_title(sid, title);
    }
    let Some((pid, vte)) = latest_pane_in_session(sid) else { return ok_msg(format!("opened tab {sid}")) };
    if let Some(command) = cmd {
        feed_vte_bytes(vte, &command, true);
    }
    ok_msg(format!("opened tab {sid} pane {pid}"))
}

fn handle_split(pane_id: Option<&str>, vertical: bool) -> CtlResponse {
    let Ok((sid, _, vte)) = resolve_pane_target(pane_id) else {
        return err_msg("target pane not found");
    };
    let orient: c_int = if vertical { GTK_ORIENTATION_VERTICAL } else { GTK_ORIENTATION_HORIZONTAL };
    session_ops::split_pane_in_session(Some(sid), vte, orient);
    let new_id = latest_pane_in_session(sid).map_or(0, |(id, _)| id);
    ok_msg(format!("split tab {sid} pane {new_id}"))
}

fn close_tab_by_id(tid: usize) -> CtlResponse {
    if !app_state::with_app(|a| a.sessions.iter().any(|s| s.id == tid)).unwrap_or(false) {
        return err_msg(format!("tab not found: {tid}"));
    }
    session_ops::close_session(tid);
    ok_msg(format!("closed tab {tid}"))
}

fn handle_close(pane_id: Option<&str>, tab_id: Option<usize>) -> CtlResponse {
    if let Some(tid) = tab_id {
        return close_tab_by_id(tid);
    }
    match resolve_pane_target(pane_id) {
        Ok((_, pid, vte)) => { pane_actions::close_pane_by_vte(vte); ok_msg(format!("closed pane {pid}")) }
        Err(e) => err_msg(e),
    }
}

fn handle_tail(pane_id: &str, lines: usize) -> CtlResponse {
    let Ok((_, id, _)) = resolve_pane_target(Some(pane_id)) else {
        return err_msg(format!("pane not found: {pane_id}"));
    };
    match crate::remote::wire::capture_pane_tail(&id.to_string(), lines.clamp(1, 2000)) {
        Ok(tail) => CtlResponse::Capture { pane_id: tail.pane_id, lines: tail.lines },
        Err(e) => err_msg(e),
    }
}

fn collect_named_vtes(ids: &[String]) -> Result<Vec<*mut GtkWidget>, String> {
    let mut out = Vec::with_capacity(ids.len());
    for raw in ids {
        out.push(resolve_pane_target(Some(raw))?.2);
    }
    Ok(out)
}

fn collect_session_vtes(app: &app_state::AppState, all_tabs: bool) -> Vec<*mut GtkWidget> {
    let mut vtes = Vec::new();
    for s in &app.sessions {
        if all_tabs || s.id == app.active_id {
            s.panes.collect_vtes(s.vte, &mut vtes);
        }
    }
    vtes
}

fn collect_broadcast_vtes(panes: Option<&[String]>, all_tabs: bool) -> Result<Vec<*mut GtkWidget>, String> {
    if let Some(ids) = panes {
        return collect_named_vtes(ids);
    }
    app_state::with_app(|app| collect_session_vtes(app, all_tabs))
        .ok_or_else(|| "AkhTerm UI is not initialized".to_owned())
}

fn handle_broadcast(text: &str, enter: bool, panes: Option<Vec<String>>, all_tabs: bool) -> CtlResponse {
    let list = match collect_broadcast_vtes(panes.as_deref(), all_tabs) {
        Ok(v) if !v.is_empty() => v,
        Ok(_) => return err_msg("no target panes for broadcast"),
        Err(e) => return err_msg(e),
    };
    list.iter().for_each(|&v| feed_vte_bytes(v, text, enter));
    ok_msg(format!("broadcast to {} pane(s)", list.len()))
}

fn pane_cwd_if_local(s: &crate::session::TermSession, p: &crate::pane_registry::PaneRecord) -> Result<String, String> {
    let local = s.remote().is_none() && p.proc_info.ssh_host.is_empty() && !s.is_dynamic_ssh();
    if !local {
        return Err("checkpoints are available for local panes only".to_owned());
    }
    Ok(if p.cwd.is_empty() { s.cwd.clone() } else { p.cwd.clone() })
}

fn local_pane_cwd_in(app: &app_state::AppState, raw_id: u64) -> Result<String, String> {
    let pid = PaneId::new(raw_id);
    for s in &app.sessions {
        if let Some(p) = s.pane_registry.get(pid) {
            return pane_cwd_if_local(s, p);
        }
    }
    Err(format!("pane not found: {raw_id}"))
}

fn ok_msg(msg: impl Into<String>) -> CtlResponse {
    CtlResponse::Ok { message: Some(msg.into()) }
}

fn err_msg(msg: impl Into<String>) -> CtlResponse {
    CtlResponse::Error { message: msg.into() }
}

fn format_checkpoint_res(res: Result<git_checkpoints::CaptureOutcome, String>) -> CtlResponse {
    match res {
        Ok(git_checkpoints::CaptureOutcome::Saved(e)) => ok_msg(format!("checkpoint {} ({})", e.ref_name, e.short_sha)),
        Ok(git_checkpoints::CaptureOutcome::SkippedClean) => ok_msg("working tree clean"),
        Ok(git_checkpoints::CaptureOutcome::SkippedDuplicate(r)) => ok_msg(format!("checkpoint unchanged ({r})")),
        Ok(git_checkpoints::CaptureOutcome::SkippedNotRepo) => err_msg("not a git repository"),
        Err(message) => err_msg(message),
    }
}

fn resolve_local_pane_cwd(pane_id: Option<&str>) -> Result<(u64, String), String> {
    let (_, raw_id, _) = resolve_pane_target(pane_id)?;
    match app_state::with_app(|a| local_pane_cwd_in(a, raw_id)) {
        Some(Ok(cwd)) => Ok((raw_id, cwd)),
        Some(Err(e)) => Err(e),
        None => Err("AkhTerm UI is not initialized".to_owned()),
    }
}

fn handle_checkpoint(pane_id: Option<&str>, label: Option<&str>) -> CtlResponse {
    let (raw_id, cwd) = match resolve_local_pane_cwd(pane_id) { Ok(v) => v, Err(e) => return err_msg(e) };
    let key = git_checkpoints::pane_key_for_id(raw_id);
    format_checkpoint_res(git_checkpoints::capture_checkpoint(Path::new(&cwd), &key, label.unwrap_or("ctl")))
}

fn apply_badge_in(app: &mut app_state::AppState, raw_id: u64, clean: Option<String>) -> bool {
    let pid = PaneId::new(raw_id);
    for s in &mut app.sessions {
        let vte = s.pane_registry.get(pid).map(|r| r.vte);
        if let Some(p) = vte.and_then(|v| s.pane_registry.by_vte_mut(v)) {
            p.custom_badge = clean;
            return true;
        }
    }
    false
}

fn handle_set_badge(pane_id: &str, text: Option<String>) -> CtlResponse {
    let Ok((_, raw_id, _)) = resolve_pane_target(Some(pane_id)) else {
        return err_msg(format!("pane not found: {pane_id}"));
    };
    let clean = text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    if app_state::with_app_mut(|a| apply_badge_in(a, raw_id, clean)) != Some(true) {
        return err_msg("AkhTerm UI is not initialized");
    }
    topbar::refresh_ui();
    ok_msg(format!("updated badge on pane {raw_id}"))
}

fn handle_preview(pane_id: Option<&str>, path: Option<String>, content: Option<String>, title: Option<String>) -> CtlResponse {
    let origin = resolve_pane_target(pane_id).ok().and_then(|(_, _, vte)| crate::markdown::for_vte(vte));
    if let Some(source) = content {
        let heading = title.unwrap_or_else(|| "Preview".to_owned());
        crate::markdown::open_inline_text(&heading, source, origin);
        return ok_msg(format!("opened inline preview '{heading}'"));
    }
    let Some(p) = path.as_deref().map(Path::new).filter(|p| p.is_file()) else {
        return err_msg("preview file not found");
    };
    crate::markdown::open_local(p, origin);
    ok_msg(format!("opened {}", p.display()))
}

fn sync_guard_badge(pid: u64, badge: Option<&str>, footer: Option<&str>) {
    if pid == 0 {
        return;
    }
    let _ = app_state::with_app_mut(|a| apply_badge_in(a, pid, badge.map(str::to_owned)));
    if let Some(msg) = footer {
        app_state::set_footer_message(msg);
    }
    topbar::refresh_ui();
}

fn resolve_guard_pid(pane_id: Option<&str>) -> u64 {
    if let Ok((_, id, _)) = resolve_pane_target(pane_id) {
        return id;
    }
    pane_id.and_then(parse_pane_id_num).unwrap_or(0)
}

fn apply_guard_outcome(pid: u64, reset: bool, outcome: Result<String, String>) -> CtlResponse {
    match outcome {
        Ok(msg) => {
            if reset { sync_guard_badge(pid, None, None); }
            else if let Some(warn) = msg.strip_prefix("warn:") { sync_guard_badge(pid, Some("⚠ Policy"), Some(warn)); }
            ok_msg(msg)
        }
        Err(msg) => {
            let badge = if msg.contains("[policy:") { "🛡 Guard" } else { "⚠ Guard" };
            sync_guard_badge(pid, Some(badge), Some(&msg));
            err_msg(msg)
        }
    }
}

fn handle_policy_req(action: &str, pane_id: Option<&str>, secs: u64) -> CtlResponse {
    let pid = pane_id.and_then(|p| Some(resolve_guard_pid(Some(p))).filter(|&n| n > 0));
    match crate::policy_report::handle_policy_ctl(action, pid, secs) {
        Ok(msg) => { crate::hypervisor_hud::sync_topbar_pill(); ok_msg(msg) }
        Err(msg) => err_msg(msg),
    }
}

fn handle_guard_check(pane_id: Option<&str>, tool: &str, target: Option<&str>, reset: bool, cost_check: bool) -> CtlResponse {
    let pid = resolve_guard_pid(pane_id);
    let ctx = app_state::with_app(|a| crate::policy_engine::collect_guard_context(a, pid))
        .unwrap_or_else(|| crate::policy_engine::GuardContext { pane_id: pid, ..Default::default() });
    apply_guard_outcome(pid, reset, crate::policy_engine::evaluate_policy_guard(&ctx, tool, target, reset, cost_check))
}

#[cfg(test)]
#[path = "ctl_wire_v2_tests.rs"]
mod tests;
