//! Live `/proc` proxy-env, bound agent session-ID, and allowlisted app capture for pane restore.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use crate::agent_detect::{detect_argv_agent, select_tree_agent};
use crate::pane_restore::{
    is_allowlisted_app, is_proxy_env_key, is_valid_session_id, sanitize_proxy_env, AgentKind,
    PaneRestoreSpec, RestoredAgent,
};
use crate::proc_radar::{collect_proc_tree, read_proc_groups};
use crate::ssh_detect::{exe_basename, ProcEntry};
use crate::telemetry::{json_obj_prefix, json_str, SessionTelemetry, TelemetrySource};
use crate::telemetry_agy::{discover_agy_by_fd, discover_agy_transcript};
use crate::tmux_local::{discover_codex_by_fd, is_shell_name};

pub fn parse_proc_environ_proxies(raw: &[u8]) -> Vec<(String, String)> {
    let entries: Vec<(String, String)> = raw
        .split(|&b| b == 0)
        .filter_map(|item| std::str::from_utf8(item).ok()?.split_once('='))
        .filter(|(k, v)| is_proxy_env_key(k) && !v.is_empty())
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    sanitize_proxy_env(&entries)
}

pub fn read_pid_proxy_env(pid: i32) -> Option<Vec<(String, String)>> {
    if pid <= 0 {
        return None;
    }
    let raw = fs::read(format!("/proc/{pid}/environ")).ok()?;
    Some(parse_proc_environ_proxies(&raw))
}

pub fn extract_agy_conversation_id(path: &Path) -> Option<String> {
    let comps: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let idx = comps.iter().rposition(|c| c == "brain")?;
    let id = comps.get(idx + 1)?;
    is_valid_session_id(id).then(|| id.clone())
}

fn extract_uuid_from_rollout_stem(stem: &str) -> Option<String> {
    let rest = stem.strip_prefix("rollout-")?;
    let candidate = rest.get(20..)?;
    is_valid_session_id(candidate).then(|| candidate.to_owned())
}

fn parse_codex_id_line(line: &str) -> Option<String> {
    let payload = json_obj_prefix(line, "payload").unwrap_or(line);
    json_str(payload, "id")
        .or_else(|| json_str(payload, "session_id"))
        .filter(|s| is_valid_session_id(s))
}

fn read_codex_header_id(path: &Path) -> Option<String> {
    let mut reader = BufReader::new(File::open(path).ok()?.take(65_536));
    let mut line = String::new();
    for _ in 0..3 {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        if let Some(found) = parse_codex_id_line(&line) {
            return Some(found);
        }
    }
    None
}

fn extract_codex_id_from_file(path: &Path) -> Option<String> {
    read_codex_header_id(path)
        .or_else(|| path.file_stem()?.to_str().and_then(extract_uuid_from_rollout_stem))
}

pub fn extract_session_id_from_path(kind: AgentKind, path: &Path) -> Option<String> {
    match kind {
        AgentKind::Agy => extract_agy_conversation_id(path),
        AgentKind::Claude | AgentKind::OpenCode => {
            let stem = path.file_stem()?.to_str()?;
            is_valid_session_id(stem).then(|| stem.to_owned())
        }
        AgentKind::Codex => extract_codex_id_from_file(path),
        _ => None,
    }
}

fn match_flag_token(argv: &[String], idx: usize, flag: &str) -> Option<String> {
    let tok = argv.get(idx)?;
    if tok == flag {
        return argv.get(idx + 1).filter(|v| is_valid_session_id(v)).cloned();
    }
    tok.strip_prefix(&format!("{flag}="))
        .filter(|v| is_valid_session_id(v))
        .map(str::to_owned)
}

fn parse_flag_value(argv: &[String], flags: &[&str]) -> Option<String> {
    (0..argv.len()).find_map(|idx| flags.iter().find_map(|f| match_flag_token(argv, idx, f)))
}

fn parse_codex_resume_arg(argv: &[String]) -> Option<String> {
    let pos = argv.iter().position(|t| t == "resume")?;
    argv[pos + 1..]
        .iter()
        .find(|t| !t.starts_with('-') && is_valid_session_id(t))
        .cloned()
}

pub fn extract_session_id_from_argv(kind: AgentKind, argv: &[String]) -> Option<String> {
    match kind {
        AgentKind::Agy => parse_flag_value(argv, &["--conversation", "--resume", "-r"]),
        AgentKind::Claude => parse_flag_value(argv, &["--resume", "-r"]),
        AgentKind::Codex => parse_codex_resume_arg(argv),
        AgentKind::OpenCode => parse_flag_value(argv, &["--session", "-s"]),
        AgentKind::Kimi => parse_flag_value(argv, &["--session", "-S"]),
        AgentKind::Dsh => parse_flag_value(argv, &["--resume"]),
        AgentKind::Gemini | AgentKind::DeepSeek => None,
    }
}

fn is_oneshot_agent_invocation(kind: AgentKind, argv: &[String]) -> bool {
    let args = &argv[1..];
    match kind {
        AgentKind::Agy | AgentKind::Claude | AgentKind::Gemini => args
            .iter()
            .any(|a| matches!(a.as_str(), "-p" | "--print" | "--prompt") || a.starts_with("--print=")),
        AgentKind::Codex => args.iter().any(|a| matches!(a.as_str(), "exec" | "e" | "review")),
        AgentKind::OpenCode => args.first().is_some_and(|a| a == "run"),
        _ => false,
    }
}

fn flag_rules(kind: AgentKind) -> (&'static [&'static str], &'static [&'static str]) {
    match kind {
        AgentKind::Agy => (&["--model", "--mode", "--effort", "--agent", "--project", "--add-dir"], &["--dangerously-skip-permissions", "--sandbox", "--remote-agent", "--remote-control"]),
        AgentKind::Claude => (&["--model", "--effort", "--agent", "--permission-mode", "--add-dir"], &["--dangerously-skip-permissions"]),
        AgentKind::Codex => (&["-m", "--model", "-p", "--profile", "-s", "--sandbox", "-a", "--ask-for-approval"], &["--full-auto", "--dangerously-bypass-approvals-and-sandbox"]),
        AgentKind::OpenCode => (&["-m", "--model", "--agent"], &["--mini", "--auto"]),
        AgentKind::Kimi => (&["--agent", "--add-dir"], &[]),
        AgentKind::Gemini => (&["-m", "--model", "--approval-mode", "--include-directories"], &["-y", "--yolo", "-s", "--sandbox"]),
        AgentKind::Dsh | AgentKind::DeepSeek => (&["-m", "--model"], &[]),
    }
}

fn collect_flag_step(
    argv: &[String],
    idx: usize,
    valued: &[&str],
    bools: &[&str],
    out: &mut Vec<String>,
) -> usize {
    let tok = argv[idx].as_str();
    if valued.contains(&tok) {
        if let Some(val) = argv.get(idx + 1) {
            out.push(tok.to_owned());
            out.push(val.clone());
            return 2;
        }
    } else if bools.contains(&tok) || valued.iter().any(|f| tok.starts_with(&format!("{f}="))) {
        out.push(tok.to_owned());
    }
    1
}

pub fn extract_agent_extra_flags(kind: AgentKind, argv: &[String]) -> Option<Vec<String>> {
    if argv.is_empty() || is_oneshot_agent_invocation(kind, argv) {
        return None;
    }
    let (valued, bools) = flag_rules(kind);
    let mut out = Vec::new();
    let mut idx = 1usize;
    while idx < argv.len() {
        idx += collect_flag_step(argv, idx, valued, bools, &mut out);
    }
    Some(out)
}

fn detect_entry_agent(argv: &[String]) -> Option<AgentKind> {
    if let Some(name) = detect_argv_agent(argv) {
        return AgentKind::from_detected_name(name);
    }
    let base = exe_basename(argv.first()?);
    matches!(base.as_str(), "gemini" | "gemini-cli").then_some(AgentKind::Gemini)
}

fn matches_telemetry_source(kind: AgentKind, source: TelemetrySource) -> bool {
    matches!(
        (kind, source),
        (AgentKind::Agy, TelemetrySource::Agy)
            | (AgentKind::Claude, TelemetrySource::Claude)
            | (AgentKind::Codex, TelemetrySource::Codex)
            | (AgentKind::OpenCode, TelemetrySource::OpenCode)
    )
}

fn discover_live_session_path(kind: AgentKind, root_pid: i32, cwd: &str, home: &Path) -> Option<PathBuf> {
    match kind {
        AgentKind::Agy => {
            discover_agy_by_fd(root_pid, home).or_else(|| {
                let shared = crate::telemetry::transcript_owner::shared_workspace(root_pid, Path::new(cwd), "AGY");
                (!shared).then(|| discover_agy_transcript(home, cwd, root_pid)).flatten()
            })
        }
        AgentKind::Claude => crate::telemetry::transcript_owner::claude_fd(root_pid, home),
        AgentKind::Codex => discover_codex_by_fd(root_pid, home),
        AgentKind::OpenCode => crate::telemetry::opencode::discover(root_pid),
        _ => None,
    }
}

fn resolve_agent_session_id(
    kind: AgentKind,
    argv: &[String],
    root_pid: i32,
    cwd: &str,
    telemetry: &SessionTelemetry,
    home: &Path,
) -> Option<String> {
    if matches_telemetry_source(kind, telemetry.tailer.kind) {
        if let Some(id) = telemetry.tailer.path.as_deref().and_then(|p| extract_session_id_from_path(kind, p)) {
            return Some(id);
        }
    }
    if let Some(id) = discover_live_session_path(kind, root_pid, cwd, home)
        .and_then(|p| extract_session_id_from_path(kind, &p))
    {
        return Some(id);
    }
    extract_session_id_from_argv(kind, argv)
}

fn find_foreground_non_shell<'a>(root_pid: i32, tpgid: i32, procs: &'a [ProcEntry]) -> Option<&'a ProcEntry> {
    let matching = procs.iter().find(|p| {
        (p.pid != root_pid || is_allowlisted_app(&p.argv))
            && (tpgid <= 0 || p.pgrp == tpgid || p.pid == tpgid)
            && !p.argv.first().is_some_and(|a| is_shell_name(&exe_basename(a)))
    });
    matching
}

fn agent_match_rank(p: &ProcEntry, kind: AgentKind, tpgid: i32) -> Option<u8> {
    if detect_entry_agent(&p.argv) != Some(kind) {
        return None;
    }
    let fg = u8::from(tpgid <= 0 || p.pgrp == tpgid || p.pid == tpgid) * 2;
    let interactive = u8::from(!is_oneshot_agent_invocation(kind, &p.argv));
    Some(fg + interactive)
}

fn pick_matching_agent_entry<'a>(
    kind: AgentKind,
    tpgid: i32,
    procs: &'a [ProcEntry],
) -> Option<&'a ProcEntry> {
    let mut best: Option<(u8, &'a ProcEntry)> = None;
    for p in procs {
        if let Some(rank) = agent_match_rank(p, kind, tpgid) {
            if best.is_none_or(|(b, _)| rank > b) {
                best = Some((rank, p));
            }
        }
    }
    best.map(|(_, p)| p)
}

fn find_agent_entry<'a>(root_pid: i32, tpgid: i32, procs: &'a [ProcEntry]) -> Option<(AgentKind, &'a ProcEntry)> {
    if let Some(name) = select_tree_agent(root_pid, tpgid, procs) {
        if let Some(kind) = AgentKind::from_detected_name(name) {
            if let Some(entry) = pick_matching_agent_entry(kind, tpgid, procs) {
                return Some((kind, entry));
            }
        }
    }
    let fg = find_foreground_non_shell(root_pid, tpgid, procs)?;
    detect_entry_agent(&fg.argv).map(|kind| (kind, fg))
}

fn resolve_pane_proxy_env(
    root_pid: i32,
    fg_pid: Option<i32>,
    cached_proxy: &[(String, String)],
) -> Vec<(String, String)> {
    if let Some(env) = fg_pid.and_then(read_pid_proxy_env) {
        return env;
    }
    if !cached_proxy.is_empty() {
        return sanitize_proxy_env(cached_proxy);
    }
    read_pid_proxy_env(root_pid).unwrap_or_default()
}

fn capture_agent_spec(
    kind: AgentKind,
    entry: &ProcEntry,
    root_pid: i32,
    cwd: &str,
    telemetry: &SessionTelemetry,
    home: &Path,
    cached_proxy: &[(String, String)],
) -> (PaneRestoreSpec, Vec<(String, String)>, bool) {
    let proxy_env = resolve_pane_proxy_env(root_pid, Some(entry.pid), cached_proxy);
    let agent = extract_agent_extra_flags(kind, &entry.argv).map(|extra_flags| RestoredAgent {
        kind,
        session_id: resolve_agent_session_id(kind, &entry.argv, root_pid, cwd, telemetry, home),
        extra_flags,
    });
    let spec = PaneRestoreSpec { proxy_env: proxy_env.clone(), agent, app_argv: Vec::new() }.sanitized();
    (spec, proxy_env, true)
}

fn capture_app_spec(
    fg: &ProcEntry,
    root_pid: i32,
    cached_proxy: &[(String, String)],
    pending: Option<&PaneRestoreSpec>,
) -> (PaneRestoreSpec, Vec<(String, String)>, bool) {
    if !is_allowlisted_app(&fg.argv) {
        return pending_or_non_allowlisted(fg.pid, root_pid, cached_proxy, pending);
    }
    let proxy_env = resolve_pane_proxy_env(root_pid, Some(fg.pid), cached_proxy);
    let spec = PaneRestoreSpec { proxy_env: proxy_env.clone(), agent: None, app_argv: fg.argv.clone() }.sanitized();
    (spec, proxy_env, true)
}

fn pending_or_non_allowlisted(
    fg_pid: i32,
    root_pid: i32,
    cached_proxy: &[(String, String)],
    pending: Option<&PaneRestoreSpec>,
) -> (PaneRestoreSpec, Vec<(String, String)>, bool) {
    if let Some(prev) = pending {
        let spec = prev.sanitized();
        return (spec.clone(), spec.proxy_env.clone(), false);
    }
    let proxy_env = resolve_pane_proxy_env(root_pid, Some(fg_pid), cached_proxy);
    let spec = PaneRestoreSpec { proxy_env: proxy_env.clone(), agent: None, app_argv: Vec::new() }.sanitized();
    (spec, proxy_env, false)
}

fn pending_or_idle_spec(
    root_pid: i32,
    cached_proxy: &[(String, String)],
    pending: Option<&PaneRestoreSpec>,
) -> (PaneRestoreSpec, Vec<(String, String)>, bool) {
    if let Some(prev) = pending {
        let spec = prev.sanitized();
        return (spec.clone(), spec.proxy_env.clone(), false);
    }
    let proxy_env = resolve_pane_proxy_env(root_pid, None, cached_proxy);
    let spec = PaneRestoreSpec { proxy_env: proxy_env.clone(), agent: None, app_argv: Vec::new() }.sanitized();
    (spec, proxy_env, false)
}

pub fn capture_pane_restore(
    root_pid: i32,
    cwd: &str,
    telemetry: &SessionTelemetry,
    home: &Path,
    cached_proxy: &[(String, String)],
    pending: Option<&PaneRestoreSpec>,
) -> (PaneRestoreSpec, Vec<(String, String)>, bool) {
    if root_pid <= 0 {
        let spec = pending.cloned().unwrap_or_default().sanitized();
        return (spec.clone(), spec.proxy_env.clone(), false);
    }
    let tpgid = read_proc_groups(root_pid).map_or(0, |(_, t)| t);
    let (_, procs) = collect_proc_tree(root_pid);
    if let Some((kind, entry)) = find_agent_entry(root_pid, tpgid, &procs) {
        return capture_agent_spec(kind, entry, root_pid, cwd, telemetry, home, cached_proxy);
    }
    if let Some(fg) = find_foreground_non_shell(root_pid, tpgid, &procs) {
        return capture_app_spec(fg, root_pid, cached_proxy, pending);
    }
    pending_or_idle_spec(root_pid, cached_proxy, pending)
}

pub fn capture_session_panes(
    s: &mut crate::session::TermSession,
    tab: &crate::tabs::Tab,
) -> Vec<(usize, PaneRestoreSpec)> {
    let local_proj = matches!(tab, crate::tabs::Tab::Local { .. })
        && s.category == crate::session::SessionCategory::Project;
    if !local_proj {
        return Vec::new();
    }
    let home = PathBuf::from(crate::paths::home_dir());
    let now = std::time::Instant::now();
    s.panes
        .ordered_vtes(s.scroll_wrap, s.vte)
        .into_iter()
        .enumerate()
        .filter_map(|(i, v)| capture_registered_pane(s, v, &home, now).map(|sp| (i, sp)))
        .collect()
}

fn update_pane_cache(
    pane: &mut crate::pane_registry::PaneRecord,
    next_proxy: Vec<(String, String)>,
    saw_fg: bool,
) {
    pane.last_proxy_env = next_proxy;
    if saw_fg {
        pane.pending_restore = None;
    }
}

fn capture_registered_pane(
    s: &mut crate::session::TermSession,
    vte: *mut crate::ffi::GtkWidget,
    home: &Path,
    now: std::time::Instant,
) -> Option<PaneRestoreSpec> {
    let pane = s.pane_registry.by_vte_mut(vte)?;
    let cwd = if pane.cwd.is_empty() { s.cwd.as_str() } else { pane.cwd.as_str() };
    let pending = pane.active_pending_restore(now).cloned();
    let (spec, next_proxy, saw_fg) = capture_pane_restore(
        pane.child_pid, cwd, &pane.telemetry, home, &pane.last_proxy_env, pending.as_ref(),
    );
    update_pane_cache(pane, next_proxy, saw_fg);
    (!spec.is_empty()).then_some(spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_proxy_vars_from_proc_environ() {
        let raw = b"PATH=/usr/bin\0ANTHROPIC_API_KEY=secret\0HTTPS_PROXY=http://127.0.0.1:8080\0HTTP_PROXY=http://127.0.0.1:8081\0no_proxy=localhost,127.0.0.1\0";
        let proxies = parse_proc_environ_proxies(raw);
        assert_eq!(
            proxies,
            vec![
                ("HTTP_PROXY".into(), "http://127.0.0.1:8081".into()),
                ("HTTPS_PROXY".into(), "http://127.0.0.1:8080".into()),
                ("no_proxy".into(), "localhost,127.0.0.1".into()),
            ]
        );
    }

    #[test]
    fn extracts_session_ids_from_agy_claude_opencode_paths() {
        let agy_path = Path::new("/home/u/.gemini/antigravity-cli/brain/7842b86b-6539-4591-93af-75709ae0ded4/.system_generated/logs/transcript.jsonl");
        assert_eq!(extract_session_id_from_path(AgentKind::Agy, agy_path).as_deref(), Some("7842b86b-6539-4591-93af-75709ae0ded4"));
        let claude_path = Path::new("/home/u/.claude/projects/-home-u-proj/abc-123.jsonl");
        assert_eq!(extract_session_id_from_path(AgentKind::Claude, claude_path).as_deref(), Some("abc-123"));
        let oc_path = Path::new("/home/u/.local/state/akhterm/opencode/client-1/ses_xyz9.jsonl");
        assert_eq!(extract_session_id_from_path(AgentKind::OpenCode, oc_path).as_deref(), Some("ses_xyz9"));
    }

    #[test]
    fn extracts_codex_header_id_and_agy_argv_flags() {
        let tmp = std::env::temp_dir().join("rollout-2026-12-12T14-19-57-01a269fb-2751-7c71-af81-6172f32bfdbe.jsonl");
        fs::write(&tmp, "{\"type\":\"session_meta\",\"payload\":{\"id\":\"01a269fb-2751-7c71-af81-6172f32bfdbe\"}}\n").unwrap();
        assert_eq!(extract_session_id_from_path(AgentKind::Codex, &tmp).as_deref(), Some("01a269fb-2751-7c71-af81-6172f32bfdbe"));
        let _ = fs::remove_file(&tmp);

        let agy_argv: Vec<String> = ["agy", "--model", "pro", "--conversation", "conv-99"].map(str::to_owned).to_vec();
        assert_eq!(extract_session_id_from_argv(AgentKind::Agy, &agy_argv).as_deref(), Some("conv-99"));
        assert_eq!(extract_agent_extra_flags(AgentKind::Agy, &agy_argv), Some(vec!["--model".into(), "pro".into()]));

        let oneshot: Vec<String> = ["agy", "-p", "hello"].map(str::to_owned).to_vec();
        assert_eq!(extract_agent_extra_flags(AgentKind::Agy, &oneshot), None);
    }

    #[test]
    fn spawns_vte_pane_with_restored_http_and_https_proxy_env() {
        use crate::proc_radar::tests::{pump_gtk_events, with_headless_gtk};
        use crate::session::create_vte_widget_with_env;

        with_headless_gtk(|| {
            let extra = vec![
                ("HTTP_PROXY".into(), "http://127.0.0.1:18080".into()),
                ("HTTPS_PROXY".into(), "http://127.0.0.1:18443".into()),
            ];
            let (vte, pid) = create_vte_widget_with_env("/tmp", &["/bin/sh", "-c", "sleep 2"], &extra);
            assert!(pid > 0);
            pump_gtk_events();
            let observed = read_pid_proxy_env(pid).unwrap_or_default();
            assert_eq!(observed, extra);
            unsafe {
                crate::ffi::kill(pid, 15);
                crate::ffi::gtk_widget_destroy(vte);
            }
        });
    }

    #[test]
    fn rollout_stem_handles_multibyte_utf8_without_panicking() {
        let cyr = "rollout-привет-мир-тест-файл";
        let short = "rollout-short";
        assert_eq!(extract_uuid_from_rollout_stem(cyr), None);
        assert_eq!(extract_uuid_from_rollout_stem(short), None);
    }

    #[test]
    fn prefers_foreground_interactive_agent_entry() {
        let p0 = ProcEntry { pid: 100, ppid: 1, pgrp: 100, argv: vec!["zsh".into()] };
        let p1 = ProcEntry { pid: 101, ppid: 100, pgrp: 101, argv: vec!["claude".into(), "-p".into(), "bg".into()] };
        let p2 = ProcEntry { pid: 102, ppid: 100, pgrp: 102, argv: vec!["claude".into(), "--model".into(), "opus".into()] };
        let procs = [p0, p1, p2];
        let (kind, entry) = find_agent_entry(100, 102, &procs).expect("fg agent");
        assert_eq!(kind, AgentKind::Claude);
        assert_eq!(entry.pid, 102);
    }

    #[test]
    fn preserves_pending_restore_on_transient_fg_command() {
        let fg = ProcEntry { pid: 103, ppid: 100, pgrp: 103, argv: vec!["starship".into(), "prompt".into()] };
        let agent = RestoredAgent { kind: AgentKind::Agy, session_id: Some("conv-1".into()), extra_flags: vec![] };
        let pending = PaneRestoreSpec { proxy_env: vec![], agent: Some(agent), app_argv: vec![] };
        let (spec, _, saw_fg) = capture_app_spec(&fg, 100, &[], Some(&pending));
        assert!(!saw_fg);
        assert_eq!(spec.agent, pending.agent);
    }

    #[test]
    fn pane_restore_proc_module_meets_mi_target() {
        let (_, _, mi) = crate::mi::compute_file_mi(include_str!("pane_restore_proc.rs"));
        assert!(mi >= 60.0, "pane_restore_proc.rs MI = {mi:.2}");
    }
}
