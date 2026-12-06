//! CLI argument parsers for `akhterm-ctl` v2 automation commands.

use crate::sys::ctl_cli::CliCommand;
use crate::sys::ctl_protocol::CtlRequest;
use std::io::Read;
use std::path::{Path, PathBuf};

struct CliTokens {
    sock: Option<PathBuf>,
    flags: Vec<(String, Option<String>)>,
    pos: Vec<String>,
}

pub fn read_bounded_stdin() -> Result<String, String> {
    const MAX_STDIN: u64 = 512 * 1024;
    let mut buf = Vec::new();
    std::io::stdin().take(MAX_STDIN + 1).read_to_end(&mut buf).map_err(|e| format!("stdin error: {e}"))?;
    if buf.len() as u64 > MAX_STDIN {
        return Err("stdin preview exceeds 512 KiB limit".to_owned());
    }
    String::from_utf8(buf).map_err(|_| "stdin preview is not valid UTF-8".to_owned())
}

fn resolve_path_arg(raw: &str, cwd: Option<&Path>) -> String {
    let expanded = crate::sys::paths::expand_home(raw);
    if Path::new(&expanded).is_absolute() {
        return expanded;
    }
    cwd.map_or(expanded.clone(), |base| base.join(&expanded).to_string_lossy().into_owned())
}

pub fn parse_v2_subcommand(
    sub: &str, args: &[String], sock: Option<PathBuf>, env_pane: Option<&str>, cwd: Option<&Path>,
    read_stdin: &mut impl FnMut() -> Result<String, String>,
) -> Option<Result<CliCommand, String>> {
    match sub {
        "new-tab" | "new_tab" => Some(parse_new_tab(args, sock, cwd)),
        "split" => Some(parse_split(args, sock, env_pane)),
        "close" => Some(parse_close(args, sock, env_pane)),
        "tail" => Some(parse_tail(args, sock, env_pane)),
        _ => parse_v2_extra(sub, args, sock, env_pane, cwd, read_stdin),
    }
}

fn parse_v2_extra(
    sub: &str, args: &[String], sock: Option<PathBuf>, env_pane: Option<&str>, cwd: Option<&Path>,
    read_stdin: &mut impl FnMut() -> Result<String, String>,
) -> Option<Result<CliCommand, String>> {
    match sub {
        "broadcast" => Some(parse_broadcast(args, sock)),
        "checkpoint" => Some(parse_checkpoint(args, sock, env_pane)),
        "set-badge" | "set_badge" => Some(parse_set_badge(args, sock, env_pane)),
        "preview" => Some(parse_preview(args, sock, env_pane, cwd, read_stdin)),
        "guard-check" | "guard_check" | "pre-tool-use" => Some(parse_guard_check(args, sock, env_pane, read_stdin)),
        "policy" => Some(parse_policy(args, sock, env_pane)),
        _ => None,
    }
}

fn check_allowed(flags: &[(String, Option<String>)], allowed: &[&str]) -> Result<(), String> {
    if let Some((bad, _)) = flags.iter().find(|(k, _)| !allowed.contains(&k.as_str())) {
        return Err(format!("unexpected flag '{bad}'"));
    }
    Ok(())
}

fn push_flag(tok: &str, args: &[String], i: &mut usize, out: &mut CliTokens) -> Result<(), String> {
    if tok == "--socket" {
        *i += 1;
        out.sock = Some(PathBuf::from(args.get(*i).ok_or("--socket requires a value")?));
    } else if matches!(tok, "--enter" | "--json" | "--clear" | "--stdin" | "--cost-check" | "--reset" | "-") {
        out.flags.push((tok.to_owned(), None));
    } else if tok.starts_with("--") {
        *i += 1;
        out.flags.push((tok.to_owned(), Some(args.get(*i).cloned().ok_or_else(|| format!("{tok} requires a value"))?)));
    } else {
        out.pos.push(tok.to_owned());
    }
    Ok(())
}

fn split_tokens(args: &[String], sock: Option<PathBuf>, allowed: &[&str]) -> Result<CliTokens, String> {
    let mut out = CliTokens { sock, flags: Vec::new(), pos: Vec::new() };
    let mut i = 0;
    while i < args.len() {
        push_flag(&args[i], args, &mut i, &mut out)?;
        i += 1;
    }
    check_allowed(&out.flags, allowed)?;
    Ok(out)
}

fn flag_val(t: &CliTokens, key: &str) -> Option<String> {
    t.flags.iter().rev().find(|(k, _)| k == key).and_then(|(_, v)| v.clone())
}

fn flag_has(t: &CliTokens, key: &str) -> bool {
    t.flags.iter().any(|(k, _)| k == key)
}

fn take_pane(t: &mut CliTokens, env_pane: Option<&str>) -> Option<String> {
    if let Some(id) = flag_val(t, "--pane") {
        return Some(id);
    }
    t.pos.drain(..).next().or_else(|| env_pane.map(str::to_owned))
}

fn parse_usize_flag(t: &CliTokens, key: &str) -> Result<Option<usize>, String> {
    let Some(raw) = flag_val(t, key) else {
        return Ok(None);
    };
    raw.parse::<usize>().map(Some).map_err(|_| format!("invalid {key} value"))
}

fn parse_new_tab(args: &[String], sock: Option<PathBuf>, base: Option<&Path>) -> Result<CliCommand, String> {
    let t = split_tokens(args, sock, &["--cwd", "--ssh", "--tmux", "--title", "--cmd"])?;
    if let Some(bad) = t.pos.first() {
        return Err(format!("unexpected argument '{bad}' for new-tab"));
    }
    let cwd = flag_val(&t, "--cwd").map(|p| resolve_path_arg(&p, base));
    let request = CtlRequest::NewTab {
        cwd, ssh: flag_val(&t, "--ssh"), tmux: flag_val(&t, "--tmux"),
        title: flag_val(&t, "--title"), cmd: flag_val(&t, "--cmd"),
    };
    Ok(CliCommand::Request { socket: t.sock, request, json_output: false })
}

fn parse_split_dir(raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "v" | "vertical" => Ok(true),
        "h" | "horizontal" => Ok(false),
        _ => Err(format!("invalid --dir '{raw}'")),
    }
}

fn parse_split(args: &[String], sock: Option<PathBuf>, env_pane: Option<&str>) -> Result<CliCommand, String> {
    let mut t = split_tokens(args, sock, &["--pane", "--dir"])?;
    let vertical = flag_val(&t, "--dir").map(|d| parse_split_dir(&d)).transpose()?.unwrap_or(false);
    let request = CtlRequest::Split { pane_id: take_pane(&mut t, env_pane), vertical };
    Ok(CliCommand::Request { socket: t.sock, request, json_output: false })
}

fn parse_close(args: &[String], sock: Option<PathBuf>, env_pane: Option<&str>) -> Result<CliCommand, String> {
    let mut t = split_tokens(args, sock, &["--pane", "--tab"])?;
    let tab_id = parse_usize_flag(&t, "--tab")?;
    let pane_id = if tab_id.is_some() { flag_val(&t, "--pane") } else { take_pane(&mut t, env_pane) };
    Ok(CliCommand::Request { socket: t.sock, request: CtlRequest::Close { pane_id, tab_id }, json_output: false })
}

fn parse_tail(args: &[String], sock: Option<PathBuf>, env_pane: Option<&str>) -> Result<CliCommand, String> {
    let mut t = split_tokens(args, sock, &["--pane", "--lines", "--json"])?;
    let lines = parse_usize_flag(&t, "--lines")?.unwrap_or(100);
    let json_output = flag_has(&t, "--json");
    let pane_id = take_pane(&mut t, env_pane).unwrap_or_else(|| "active".to_owned());
    Ok(CliCommand::Request { socket: t.sock, request: CtlRequest::Tail { pane_id, lines }, json_output })
}

fn parse_panes_spec(spec: Option<&str>) -> (Option<Vec<String>>, bool) {
    let Some(raw) = spec else {
        return (None, false);
    };
    if raw.eq_ignore_ascii_case("all") {
        return (None, true);
    }
    let items: Vec<String> = raw.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect();
    ((!items.is_empty()).then_some(items), false)
}

fn parse_broadcast(args: &[String], sock: Option<PathBuf>) -> Result<CliCommand, String> {
    let mut t = split_tokens(args, sock, &["--enter", "--panes"])?;
    if t.pos.len() != 1 {
        return Err("broadcast requires <text>".to_owned());
    }
    let (panes, all_tabs) = parse_panes_spec(flag_val(&t, "--panes").as_deref());
    let request = CtlRequest::Broadcast { text: t.pos.remove(0), enter: flag_has(&t, "--enter"), panes, all_tabs };
    Ok(CliCommand::Request { socket: t.sock, request, json_output: false })
}

fn parse_checkpoint(args: &[String], sock: Option<PathBuf>, env_pane: Option<&str>) -> Result<CliCommand, String> {
    let t = split_tokens(args, sock, &["--pane", "--label"])?;
    if let Some(bad) = t.pos.first() {
        return Err(format!("unexpected argument '{bad}' for checkpoint"));
    }
    let request = CtlRequest::Checkpoint { pane_id: flag_val(&t, "--pane").or_else(|| env_pane.map(str::to_owned)), label: flag_val(&t, "--label") };
    Ok(CliCommand::Request { socket: t.sock, request, json_output: false })
}

fn resolve_badge_pair(t: &mut CliTokens, env_pane: Option<&str>) -> Result<(String, Option<String>), String> {
    let (clear, text) = (flag_has(t, "--clear"), flag_val(t, "--text"));
    let pane = if !clear && text.is_none() && t.pos.len() >= 2 {
        Some(t.pos.remove(0))
    } else if clear || text.is_some() {
        take_pane(t, env_pane)
    } else {
        flag_val(t, "--pane").or_else(|| env_pane.map(str::to_owned))
    };
    let pane_id = pane.ok_or_else(|| "set-badge requires <pane_id>".to_owned())?;
    Ok((pane_id, if clear { None } else { text.or_else(|| t.pos.drain(..).next()) }))
}

fn parse_set_badge(args: &[String], sock: Option<PathBuf>, env_pane: Option<&str>) -> Result<CliCommand, String> {
    let mut t = split_tokens(args, sock, &["--pane", "--text", "--clear"])?;
    let (pane_id, text) = resolve_badge_pair(&mut t, env_pane)?;
    Ok(CliCommand::Request { socket: t.sock, request: CtlRequest::SetBadge { pane_id, text }, json_output: false })
}

fn parse_preview(
    args: &[String], sock: Option<PathBuf>, env_pane: Option<&str>, cwd: Option<&Path>,
    read_stdin: &mut impl FnMut() -> Result<String, String>,
) -> Result<CliCommand, String> {
    let mut t = split_tokens(args, sock, &["--pane", "--title", "--stdin", "-"])?;
    let content = if flag_has(&t, "--stdin") || flag_has(&t, "-") { Some(read_stdin()?) } else { None };
    let path = t.pos.drain(..).next().as_deref().map(|p| resolve_path_arg(p, cwd));
    if content.is_none() && path.is_none() {
        return Err("preview requires <path> or --stdin".to_owned());
    }
    let request = CtlRequest::Preview {
        pane_id: flag_val(&t, "--pane").or_else(|| env_pane.map(str::to_owned)),
        path, content, title: flag_val(&t, "--title"),
    };
    Ok(CliCommand::Request { socket: t.sock, request, json_output: false })
}

fn read_guard_stdin(t: &CliTokens, read_stdin: &mut impl FnMut() -> Result<String, String>) -> Option<(String, Option<String>)> {
    if !flag_has(t, "--stdin") {
        return None;
    }
    let raw = read_stdin().ok()?;
    crate::loop_guard::parse_pre_tool_use_json(&raw)
}

fn parse_guard_check(
    args: &[String], sock: Option<PathBuf>, env_pane: Option<&str>,
    read_stdin: &mut impl FnMut() -> Result<String, String>,
) -> Result<CliCommand, String> {
    let mut t = split_tokens(args, sock, &["--pane", "--tool", "--target", "--stdin", "--cost-check", "--reset", "--json"])?;
    let stdin_info = read_guard_stdin(&t, read_stdin);
    let tool = flag_val(&t, "--tool").or_else(|| stdin_info.as_ref().map(|(n, _)| n.clone())).unwrap_or_else(|| "tool".into());
    let target = flag_val(&t, "--target").or_else(|| stdin_info.and_then(|(_, tgt)| tgt));
    let pane_id = take_pane(&mut t, env_pane);
    let json_output = flag_has(&t, "--json");
    let request = CtlRequest::GuardCheck { pane_id, tool, target, reset: flag_has(&t, "--reset"), cost_check: flag_has(&t, "--cost-check") };
    Ok(CliCommand::Request { socket: t.sock, request, json_output })
}

fn parse_policy(args: &[String], sock: Option<PathBuf>, env_pane: Option<&str>) -> Result<CliCommand, String> {
    let mut t = split_tokens(args, sock, &["--pane", "--secs", "--json"])?;
    let json_output = flag_has(&t, "--json");
    let raw_action = if !t.pos.is_empty() { t.pos.remove(0) } else { "status".into() };
    let action = if json_output && raw_action == "status" { "json".into() } else { raw_action };
    let pane_id = take_pane(&mut t, env_pane);
    let secs = flag_val(&t, "--secs").and_then(|v| v.parse::<u64>().ok()).unwrap_or(120);
    Ok(CliCommand::Request { socket: t.sock, request: CtlRequest::Policy { action, pane_id, secs }, json_output })
}

pub fn exit_code_for_error(msg: &str) -> Option<std::process::ExitCode> {
    let rest = msg.strip_prefix("throttle:")?;
    let (_, reason) = rest.split_once(':').unwrap_or(("0", rest));
    eprintln!("akhterm guard: {reason}");
    Some(std::process::ExitCode::from(2))
}
