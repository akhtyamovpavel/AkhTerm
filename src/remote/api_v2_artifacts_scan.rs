//! Workspace & VTE tail candidate scanning for reverse pane artifacts.

use std::{collections::VecDeque, fs, path::{Path, PathBuf}, process::Command};
use crate::paths::home_dir;
use super::super::upload::io::percent_decode_utf8;
use super::fs_guard::{artifact_mime, is_broad_dir, is_visual_artifact};

const SKIP_SCAN_DIRS: &[&str] = &["target", "node_modules", "venv", ".venv", "__pycache__", "vendor", "dist", "build"];

fn resolve_path_token(s: &str, base: &Path) -> Option<PathBuf> {
    if let Some(r) = s.strip_prefix("~/") { return Some(PathBuf::from(home_dir()).join(r)); }
    if s.starts_with('/') { return Some(PathBuf::from(s)); }
    if s.contains('/') || s.contains('.') { return Some(base.join(s)); }
    None
}

fn trim_token_edges(raw: &str) -> &str {
    raw.trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';' | ':' | '*' | '.' | '?' | '!'))
}

fn clean_candidate(raw: &str, base: &Path) -> Option<PathBuf> {
    let s = trim_token_edges(raw);
    let stripped = s.strip_prefix("file://localhost/").or_else(|| s.strip_prefix("file:///"));
    let norm = match stripped {
        Some(rest) => percent_decode_utf8(&format!("/{}", rest.split('#').next().unwrap_or(""))),
        None => s.split('#').next().unwrap_or("").to_owned(),
    };
    if norm.is_empty() || norm.contains("://") { return None; }
    let expanded = resolve_path_token(&norm, base)?;
    artifact_mime(&expanded).map(|_| expanded)
}

fn extract_quoted_paths(text: &str, base: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for delim in ['`', '"', '\''] {
        out.extend(text.split(delim).skip(1).step_by(2).filter_map(|s| clean_candidate(s.trim(), base)));
    }
    out
}

fn extract_md_links(text: &str, base: &Path) -> Vec<PathBuf> {
    text.split("](").skip(1).filter_map(|p| p.split_once(')').and_then(|(l, _)| clean_candidate(l.trim(), base))).collect()
}

pub fn extract_tail_candidates(text: &str, base: &Path) -> Vec<PathBuf> {
    let mut out = extract_quoted_paths(text, base);
    out.extend(extract_md_links(text, base));
    out.extend(text.split_whitespace().filter_map(|t| clean_candidate(t, base)));
    out
}

fn parse_porcelain_z(raw: &[u8], base: &Path) -> Vec<PathBuf> {
    let (mut recs, mut res) = (raw.split(|&b| b == 0), Vec::new());
    while let Some(rec) = recs.next() {
        let Ok(s) = std::str::from_utf8(rec) else { continue };
        let Some(rel) = s.get(3..) else { continue };
        if matches!(s.as_bytes().first(), Some(b'R' | b'C')) { let _ = recs.next(); }
        if !rel.is_empty() { res.push(base.join(rel)); }
    }
    res
}

pub fn git_changed_paths(root: &str) -> Vec<PathBuf> {
    let args = ["-C", root, "-c", "core.quotepath=false", "status", "--porcelain", "-uall", "-z"];
    Command::new("git").args(args).output().map_or_else(|_| Vec::new(), |o| parse_porcelain_z(&o.stdout, Path::new(root)))
}

fn visit_dir_entry(entry: fs::DirEntry, depth: u8, max_depth: u8, q: &mut VecDeque<(PathBuf, u8)>, out: &mut Vec<PathBuf>) {
    let ns = entry.file_name().to_string_lossy().into_owned();
    if ns.starts_with('.') || SKIP_SCAN_DIRS.contains(&ns.as_str()) { return; }
    let Ok(ft) = entry.file_type() else { return };
    if ft.is_dir() && depth < max_depth { q.push_back((entry.path(), depth + 1)); }
    else if ft.is_file() && is_visual_artifact(&entry.path()) { out.push(entry.path()); }
}

pub fn scan_visuals_bfs(start: &Path, max_depth: u8, mut budget: usize) -> Vec<PathBuf> {
    if is_broad_dir(start) { return Vec::new(); }
    let (mut q, mut out) = (VecDeque::from([(start.to_path_buf(), 0u8)]), Vec::new());
    while let Some((dir, depth)) = q.pop_front() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            if budget == 0 { return out; }
            budget -= 1;
            visit_dir_entry(entry, depth, max_depth, &mut q, &mut out);
        }
    }
    out
}

pub fn gather_candidates(cwd: &str, git_root: Option<&str>, tail: &str, is_ssh: bool) -> Vec<(PathBuf, &'static str, bool)> {
    let mut cands: Vec<_> = extract_tail_candidates(tail, Path::new(cwd)).into_iter().map(|p| (p, "tail", false)).collect();
    if !is_ssh {
        add_local_candidates(cwd, git_root, &mut cands);
    }
    cands
}

fn add_local_candidates(cwd: &str, git_root: Option<&str>, cands: &mut Vec<(PathBuf, &'static str, bool)>) {
    if let Some(root) = git_root {
        cands.extend(git_changed_paths(root).into_iter().map(|p| (p, "git", false)));
        cands.extend(scan_visuals_bfs(Path::new(root), 4, 800).into_iter().map(|p| (p, "workspace", true)));
    }
    if git_root != Some(cwd) {
        cands.extend(scan_visuals_bfs(Path::new(cwd), 4, 400).into_iter().map(|p| (p, "workspace", true)));
    }
}
