//! Deterministic PreToolUse gates: File-Lease conflict prevention, MI commit gate, and command denylist.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::policy_config::MiGateConfig;

const FILE_WRITE_TOOLS: [&str; 12] = [
    "edit", "edit_file", "write", "write_file", "multiedit", "multi_edit",
    "replace_file_content", "multi_replace_file_content", "notebookedit",
    "create_file", "delete_file", "str_replace_editor",
];

const SHELL_TOOLS: [&str; 6] = ["bash", "run_command", "shell", "exec", "terminal", "sh"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileLease {
    pub pane_id: u64,
    pub agent: String,
    pub branch: String,
    pub title: String,
    pub acquired_at: Instant,
}

#[derive(Clone, Debug, Default)]
pub struct LeaseTable {
    entries: HashMap<PathBuf, FileLease>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiblingEdit {
    pub pane_id: u64,
    pub agent: String,
    pub branch: String,
    pub title: String,
    pub file_path: PathBuf,
}

impl LeaseTable {
    pub fn prune(&mut self, now: Instant, ttl: Duration) {
        self.entries.retain(|_, lease| now.saturating_duration_since(lease.acquired_at) <= ttl);
    }

    pub fn conflict_for(&self, path: &Path, pane_id: u64) -> Option<&FileLease> {
        self.entries.get(path).filter(|lease| lease.pane_id != pane_id)
    }

    pub fn acquire(&mut self, path: PathBuf, lease: FileLease) {
        self.entries.insert(path, lease);
    }

    pub fn release_pane(&mut self, pane_id: u64) {
        self.entries.retain(|_, lease| lease.pane_id != pane_id);
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn snapshot(&self) -> Vec<(PathBuf, FileLease)> {
        self.entries.iter().map(|(p, l)| (p.clone(), l.clone())).collect()
    }
}

pub fn is_file_write_tool(tool: &str) -> bool {
    let low = tool.trim().to_ascii_lowercase();
    FILE_WRITE_TOOLS.iter().any(|t| *t == low)
}

pub fn is_shell_tool(tool: &str) -> bool {
    let low = tool.trim().to_ascii_lowercase();
    SHELL_TOOLS.iter().any(|t| *t == low)
}

pub fn normalize_spaces(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn is_git_commit_command(cmd: &str) -> bool {
    let norm = normalize_spaces(cmd);
    let tokens: Vec<&str> = norm.split(' ').collect();
    tokens.windows(2).any(|w| w[0] == "git" && w[1] == "commit")
        || (tokens.contains(&"git") && tokens.contains(&"commit") && tokens.contains(&"-C"))
}

fn commit_uses_all_flag(cmd: &str) -> bool {
    normalize_spaces(cmd)
        .split(' ')
        .any(|tok| tok == "--all" || tok == "-a" || (tok.starts_with('-') && !tok.starts_with("--") && tok.contains('a')))
}

pub fn check_command_deny(tool: &str, target: &str, deny_list: &[String]) -> Option<String> {
    if !is_shell_tool(tool) || target.trim().is_empty() {
        return None;
    }
    let norm = normalize_spaces(target).to_ascii_lowercase();
    for rule in deny_list {
        let pat = normalize_spaces(rule).to_ascii_lowercase();
        if !pat.is_empty() && norm.contains(&pat) {
            return Some(format!("command blocked by policy denylist: matches '{rule}'"));
        }
    }
    None
}

pub fn resolve_target_path(cwd: &Path, target: &str) -> Option<PathBuf> {
    let clean = target.trim();
    if clean.is_empty() {
        return None;
    }
    let raw = Path::new(clean);
    let joined = if raw.is_absolute() { raw.to_path_buf() } else { cwd.join(raw) };
    Some(fs::canonicalize(&joined).unwrap_or(joined))
}

fn format_owner_tag(pane_id: u64, agent: &str, branch: &str, title: &str) -> String {
    let who = if !agent.is_empty() { agent } else if !title.is_empty() { title } else { "pane" };
    if branch.is_empty() {
        format!("{who} (pane #{pane_id})")
    } else {
        format!("{who} on '{branch}' (pane #{pane_id})")
    }
}

pub fn check_file_lease(
    tool: &str, target: &str, cwd: &Path, pane_id: u64, leases: &LeaseTable, siblings: &[SiblingEdit],
) -> Option<String> {
    if !is_file_write_tool(tool) {
        return None;
    }
    let resolved = resolve_target_path(cwd, target)?;
    let display = resolved.strip_prefix(cwd).unwrap_or(&resolved).display().to_string();
    if let Some(other) = leases.conflict_for(&resolved, pane_id) {
        let owner = format_owner_tag(other.pane_id, &other.agent, &other.branch, &other.title);
        return Some(format!("file lease conflict on {display}: held by {owner} — coordinate or use a separate worktree"));
    }
    if let Some(sib) = siblings.iter().find(|s| s.pane_id != pane_id && s.file_path == resolved) {
        let owner = format_owner_tag(sib.pane_id, &sib.agent, &sib.branch, &sib.title);
        return Some(format!("uncommitted file overlap on {display}: active edits in {owner}"));
    }
    None
}

fn run_git_output(cwd: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn has_checked_extension(rel_path: &str, extensions: &[String]) -> bool {
    let Some(ext) = Path::new(rel_path).extension().and_then(|e| e.to_str()) else {
        return false;
    };
    extensions.iter().any(|allowed| allowed.eq_ignore_ascii_case(ext))
}

fn evaluate_file_mi_violation(
    rel: &str, after_src: &str, before_src: Option<&str>, cfg: &MiGateConfig,
) -> Option<String> {
    let (sloc, _, after_mi) = crate::mi::compute_file_mi(after_src);
    if sloc < 4 {
        return None;
    }
    if let Some(prev) = before_src {
        let (_, _, before_mi) = crate::mi::compute_file_mi(prev);
        let drop = before_mi - after_mi;
        let exceeded_drop = cfg.max_drop > 0.0 && drop > cfg.max_drop;
        let regressed_low = cfg.min_mi > 0.0 && after_mi < cfg.min_mi && drop > 0.05;
        if exceeded_drop || regressed_low {
            return Some(format!("{rel} MI {before_mi:.1} -> {after_mi:.1} (min {:.1}, max drop {:.1})", cfg.min_mi, cfg.max_drop));
        }
        return None;
    }
    if cfg.min_mi > 0.0 && after_mi < cfg.min_mi {
        return Some(format!("{rel} new file MI {after_mi:.1} < min {:.1}", cfg.min_mi));
    }
    None
}

fn read_commit_file_source(cwd: &Path, rel: &str, all_flag: bool) -> Option<String> {
    if all_flag {
        fs::read_to_string(cwd.join(rel)).ok()
    } else {
        run_git_output(cwd, &["show", &format!(":{rel}")])
    }
}

fn collect_mi_violations(cwd: &Path, listed: &str, all_flag: bool, cfg: &MiGateConfig) -> Vec<String> {
    let mut violations = Vec::new();
    for rel in listed.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !has_checked_extension(rel, &cfg.extensions) {
            continue;
        }
        let Some(after_src) = read_commit_file_source(cwd, rel, all_flag) else { continue };
        let before_src = run_git_output(cwd, &["show", &format!("HEAD:{rel}")]);
        if let Some(msg) = evaluate_file_mi_violation(rel, &after_src, before_src.as_deref(), cfg) {
            violations.push(msg);
        }
    }
    violations
}

pub fn check_mi_commit_gate(tool: &str, target: &str, cwd: &Path, cfg: &MiGateConfig) -> Option<String> {
    if !is_shell_tool(tool) || !is_git_commit_command(target) || (cfg.min_mi <= 0.0 && cfg.max_drop <= 0.0) {
        return None;
    }
    let all_flag = commit_uses_all_flag(target);
    let diff_args: &[&str] = if all_flag {
        &["diff", "--name-only", "--diff-filter=ACM", "HEAD"]
    } else {
        &["diff", "--cached", "--name-only", "--diff-filter=ACM"]
    };
    let listed = run_git_output(cwd, diff_args)?;
    let violations = collect_mi_violations(cwd, &listed, all_flag, cfg);
    (!violations.is_empty()).then(|| format!("MI gate failed before commit: {} — split large functions first", violations.join("; ")))
}
