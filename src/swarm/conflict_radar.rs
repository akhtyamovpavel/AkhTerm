//! Cross-agent file overlap, lockfile contention, and `.git/index.lock` conflict radar.

use crate::ffi::*;
use crate::git_status::{lookup_git_status, resolve_git_repo, GitRepoStatus};
use crate::i18n::UiLocale;
use crate::{app_state, paths, session::TermSession, swarm_view::SwarmCardSpec};
use std::{collections::{BTreeMap, HashMap, HashSet}, fs, path::{Path, PathBuf}};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConflictSeverity {
    GitIndexLock,
    LockfileContention,
    Overlap,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictPaneRef {
    pub sid: usize,
    pub pane_id: u64,
    pub agent: String,
    pub branch: String,
    pub worktree_root: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictEntry {
    pub repo_family: String,
    pub repo_name: String,
    pub file_path: String,
    pub severity: ConflictSeverity,
    pub panes: Vec<ConflictPaneRef>,
}

pub fn is_lockfile_path(rel_path: &str) -> bool {
    const LOCKS: &[&str] = &[
        "Cargo.lock", "package-lock.json", "pnpm-lock.yaml", "yarn.lock", "bun.lock",
        "bun.lockb", "poetry.lock", "uv.lock", "Pipfile.lock", "go.sum", "Gemfile.lock",
        "composer.lock", "flake.lock",
    ];
    let trimmed = rel_path.trim();
    if trimmed.ends_with(".git/index.lock") || trimmed == "index.lock" {
        return true;
    }
    Path::new(trimmed).file_name().and_then(|n| n.to_str()).is_some_and(|n| LOCKS.contains(&n))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneFileSnapshot {
    pub sid: usize,
    pub pane_id: u64,
    pub agent: String,
    pub repo_family: String,
    pub worktree_root: String,
    pub branch: String,
    pub is_linked_worktree: bool,
    pub files: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConflictReport {
    pub conflicts: Vec<ConflictEntry>,
}

fn canon_or_string(path: &Path) -> String {
    match fs::canonicalize(path) {
        Ok(p) => p.to_string_lossy().into_owned(),
        Err(_) => path.to_string_lossy().into_owned(),
    }
}

impl ConflictReport {
    pub fn total_count(&self) -> usize {
        self.conflicts.len()
    }

    #[cfg(test)]
    pub fn lockfile_count(&self) -> usize {
        self.conflicts.iter().filter(|c| c.severity == ConflictSeverity::LockfileContention).count()
    }

    #[cfg(test)]
    pub fn index_lock_count(&self) -> usize {
        self.conflicts.iter().filter(|c| c.severity == ConflictSeverity::GitIndexLock).count()
    }

    pub fn conflicts_for_pane(&self, sid: usize, pane_id: u64) -> Vec<&ConflictEntry> {
        self.conflicts.iter().filter(|c| c.panes.iter().any(|p| p.sid == sid && p.pane_id == pane_id)).collect()
    }

    pub fn conflicts_for_repo_family(&self, family: &str) -> Vec<&ConflictEntry> {
        if family.is_empty() {
            return Vec::new();
        }
        let target = canon_or_string(Path::new(family));
        self.conflicts.iter().filter(|c| canon_or_string(Path::new(&c.repo_family)) == target).collect()
    }

    pub fn format_banner_text(&self, locale: UiLocale) -> Option<String> {
        if self.conflicts.is_empty() {
            return None;
        }
        Some(render_banner_lines(&self.conflicts, locale))
    }

    pub fn format_card_warning(&self, sid: usize, pane_id: u64, locale: UiLocale) -> Option<String> {
        let hits = self.conflicts_for_pane(sid, pane_id);
        if hits.is_empty() {
            return None;
        }
        Some(render_card_warning(&hits, locale))
    }
}

fn resolve_rel_path(base: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    let joined = if p.is_absolute() { p.to_path_buf() } else { base.join(p) };
    fs::canonicalize(&joined).unwrap_or(joined)
}

fn read_gitdir_target(dot_git: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(dot_git).ok()?;
    let raw = text.lines().find_map(|l| l.trim().strip_prefix("gitdir:"))?.trim();
    let parent = dot_git.parent()?;
    (!raw.is_empty()).then(|| resolve_rel_path(parent, raw))
}

fn read_common_dir(git_dir: &Path) -> PathBuf {
    let Ok(raw) = fs::read_to_string(git_dir.join("commondir")) else {
        return git_dir.to_path_buf();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() { git_dir.to_path_buf() } else { resolve_rel_path(git_dir, trimmed) }
}

pub fn resolve_git_dirs(worktree_root: &Path) -> Option<(PathBuf, PathBuf, PathBuf)> {
    let dot_git = worktree_root.join(".git");
    if fs::metadata(&dot_git).ok()?.is_dir() {
        let (root, git) = (canon_or_string(worktree_root), canon_or_string(&dot_git));
        return Some((PathBuf::from(root), PathBuf::from(&git), PathBuf::from(git)));
    }
    let git_dir = read_gitdir_target(&dot_git)?;
    let common_dir = read_common_dir(&git_dir);
    let family = common_dir.parent().map(Path::to_path_buf).unwrap_or_else(|| worktree_root.to_path_buf());
    Some((fs::canonicalize(&family).unwrap_or(family), git_dir, common_dir))
}

pub fn has_git_index_lock(git_dir: &Path, common_dir: &Path) -> bool {
    git_dir.join("index.lock").exists() || common_dir.join("index.lock").exists()
}

fn repo_display_name(family: &str) -> String {
    let path = Path::new(family);
    match path.file_name().and_then(|n| n.to_str()) {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => family.to_owned(),
    }
}

fn make_pane_ref(snap: &PaneFileSnapshot) -> ConflictPaneRef {
    let agent = if snap.agent.trim().is_empty() {
        "shell".to_owned()
    } else {
        snap.agent.clone()
    };
    ConflictPaneRef {
        sid: snap.sid, pane_id: snap.pane_id, agent,
        branch: snap.branch.clone(), worktree_root: snap.worktree_root.clone(),
    }
}

fn push_index_lock_entry(family: &str, panes: &[&PaneFileSnapshot], out: &mut Vec<ConflictEntry>) {
    out.push(ConflictEntry {
        repo_family: family.to_owned(),
        repo_name: repo_display_name(family),
        file_path: ".git/index.lock".to_owned(),
        severity: ConflictSeverity::GitIndexLock,
        panes: panes.iter().map(|s| make_pane_ref(s)).collect(),
    });
}

fn append_index_lock_conflicts(
    grouped: &BTreeMap<String, Vec<&PaneFileSnapshot>>, index_locks: &[(String, bool)], out: &mut Vec<ConflictEntry>,
) {
    let locked: HashSet<&str> = index_locks.iter().filter(|(_, on)| *on).map(|(f, _)| f.as_str()).collect();
    for (family, panes) in grouped {
        if locked.contains(family.as_str()) && !panes.is_empty() {
            push_index_lock_entry(family, panes, out);
        }
    }
}

fn has_file_contention(file_path: &str, touchers: &[&PaneFileSnapshot]) -> bool {
    let distinct_wts: HashSet<&str> = touchers.iter().map(|s| s.worktree_root.as_str()).collect();
    if distinct_wts.len() >= 2 {
        return true;
    }
    let agents = touchers.iter().filter(|s| !s.agent.trim().is_empty() && !s.agent.eq_ignore_ascii_case("shell")).count();
    touchers.len() >= 2 && (is_lockfile_path(file_path) || agents >= 2)
}

fn push_pane_files<'a>(pane: &'a PaneFileSnapshot, by_file: &mut BTreeMap<String, Vec<&'a PaneFileSnapshot>>) {
    let mut uniq = HashSet::new();
    for file in &pane.files {
        let norm = file.trim().trim_start_matches("./").to_owned();
        if !norm.is_empty() && uniq.insert(norm.clone()) {
            by_file.entry(norm).or_default().push(pane);
        }
    }
}

fn make_overlap_entry(family: &str, file_path: String, touchers: Vec<&PaneFileSnapshot>) -> ConflictEntry {
    let severity = if is_lockfile_path(&file_path) { ConflictSeverity::LockfileContention } else { ConflictSeverity::Overlap };
    ConflictEntry {
        repo_family: family.to_owned(),
        repo_name: repo_display_name(family),
        file_path,
        severity,
        panes: touchers.into_iter().map(make_pane_ref).collect(),
    }
}

fn append_file_overlap_conflicts(family: &str, panes: &[&PaneFileSnapshot], out: &mut Vec<ConflictEntry>) {
    let mut by_file = BTreeMap::new();
    for pane in panes {
        push_pane_files(pane, &mut by_file);
    }
    for (file_path, touchers) in by_file {
        if has_file_contention(&file_path, &touchers) {
            out.push(make_overlap_entry(family, file_path, touchers));
        }
    }
}

fn group_unique_snapshots(snapshots: &[PaneFileSnapshot]) -> BTreeMap<String, Vec<&PaneFileSnapshot>> {
    let mut seen = HashSet::new();
    let mut grouped: BTreeMap<String, Vec<&PaneFileSnapshot>> = BTreeMap::new();
    for snap in snapshots.iter().filter(|s| seen.insert((s.sid, s.pane_id))) {
        grouped.entry(snap.repo_family.clone()).or_default().push(snap);
    }
    grouped
}

pub fn detect_conflicts(snapshots: &[PaneFileSnapshot], index_locks: &[(String, bool)]) -> ConflictReport {
    let grouped = group_unique_snapshots(snapshots);
    let mut conflicts = Vec::new();
    append_index_lock_conflicts(&grouped, index_locks, &mut conflicts);
    for (family, panes) in &grouped {
        append_file_overlap_conflicts(family, panes, &mut conflicts);
    }
    conflicts.sort_by(|a, b| (a.severity, &a.repo_name, &a.file_path).cmp(&(b.severity, &b.repo_name, &b.file_path)));
    ConflictReport { conflicts }
}

struct ScanCtx<'a> {
    git_map: &'a HashMap<String, GitRepoStatus>,
    home: &'a str,
    snaps: Vec<PaneFileSnapshot>,
    locks: Vec<(String, bool)>,
}

fn lookup_pane_files(git_map: &HashMap<String, GitRepoStatus>, cwd: &str, home: &str) -> Vec<String> {
    let Some(status) = lookup_git_status(git_map, cwd, home) else {
        return Vec::new();
    };
    status.files.iter().map(|f| f.path.clone()).collect()
}

fn push_pane_snapshot(ctx: &mut ScanCtx<'_>, sid: usize, pane_id: u64, agent: String, cwd: &str) {
    let Some((wt_root, head)) = resolve_git_repo(cwd, ctx.home) else { return };
    let Some((family_path, git_dir, common_dir)) = resolve_git_dirs(Path::new(&wt_root)) else { return };
    let repo_family = family_path.to_string_lossy().into_owned();
    if !ctx.locks.iter().any(|(f, _)| f == &repo_family) {
        ctx.locks.push((repo_family.clone(), has_git_index_lock(&git_dir, &common_dir)));
    }
    let files = lookup_pane_files(ctx.git_map, cwd, ctx.home);
    ctx.snaps.push(PaneFileSnapshot { sid, pane_id, agent, repo_family, worktree_root: wt_root, branch: head.head, is_linked_worktree: head.is_linked_worktree, files });
}

fn collect_session_snapshots(ctx: &mut ScanCtx<'_>, s: &TermSession) {
    if s.remote().is_some() || s.is_dynamic_ssh() {
        return;
    }
    if s.pane_registry.is_empty() {
        if let Some(cwd) = s.active_local_cwd() {
            push_pane_snapshot(ctx, s.id, 0, s.effective_agent(), &cwd);
        }
        return;
    }
    for pane in s.pane_registry.panes() {
        let cwd = if pane.cwd.is_empty() { &s.cwd } else { &pane.cwd };
        push_pane_snapshot(ctx, s.id, pane.id.raw(), pane.effective_agent(), cwd);
    }
}

pub fn analyze_sessions(sessions: &[TermSession], git_map: &HashMap<String, GitRepoStatus>, home: &str) -> ConflictReport {
    let mut ctx = ScanCtx { git_map, home, snaps: Vec::new(), locks: Vec::new() };
    for session in sessions {
        collect_session_snapshots(&mut ctx, session);
    }
    detect_conflicts(&ctx.snaps, &ctx.locks)
}

pub fn collect_cards_with_conflicts(
    sessions: &[TermSession], git_map: &HashMap<String, GitRepoStatus>, home: &str, now: std::time::Instant, locale: UiLocale,
) -> (Vec<SwarmCardSpec>, ConflictReport) {
    let mut cards = crate::swarm_view::collect_swarm_cards_from_sessions(sessions, now);
    let report = analyze_sessions(sessions, git_map, home);
    for card in &mut cards {
        card.conflict_summary = report.format_card_warning(card.sid, card.pane_id, locale);
    }
    (cards, report)
}

#[cfg(test)]
pub fn annotate_swarm_cards(cards: &mut [SwarmCardSpec], report: &ConflictReport, locale: UiLocale) {
    for card in cards {
        card.conflict_summary = report.format_card_warning(card.sid, card.pane_id, locale);
    }
}

fn severity_tag(sev: ConflictSeverity, ru: bool) -> &'static str {
    let pair = match sev {
        ConflictSeverity::GitIndexLock => ("блокировка git", "git index lock"),
        ConflictSeverity::LockfileContention => ("lockfile", "lockfile"),
        ConflictSeverity::Overlap => ("пересечение", "overlap"),
    };
    if ru { pair.0 } else { pair.1 }
}

fn render_banner_row(entry: &ConflictEntry, ru: bool) -> String {
    let tag = severity_tag(entry.severity, ru);
    let list = entry.panes.iter().take(4).map(|p| {
        if p.branch.is_empty() { format!("{}#{}", p.agent, p.sid) } else { format!("{} ({})", p.agent, p.branch) }
    }).collect::<Vec<_>>().join(", ");
    format!("· [{tag}] {} — {list}", entry.file_path)
}

fn render_banner_lines(conflicts: &[ConflictEntry], locale: UiLocale) -> String {
    let ru = locale == UiLocale::Ru || (locale == UiLocale::Auto && crate::ui_text::locale_is_ru());
    let head = if ru { format!("⚠ Радар конфликтов: {} пересеч.", conflicts.len()) } else { format!("⚠ Conflict radar: {} collision(s)", conflicts.len()) };
    let rows: Vec<String> = conflicts.iter().take(4).map(|c| render_banner_row(c, ru)).collect();
    let tail = if conflicts.len() > 4 { format!("\n· (+{})", conflicts.len() - 4) } else { String::new() };
    format!("{head}\n{}{tail}", rows.join("\n"))
}

fn render_card_warning(hits: &[&ConflictEntry], locale: UiLocale) -> String {
    let has_lock = hits.iter().any(|c| c.severity != ConflictSeverity::Overlap);
    let preview: Vec<&str> = hits.iter().take(2).map(|c| c.file_path.as_str()).collect();
    let suffix = if hits.len() > 2 { format!(" +{}", hits.len() - 2) } else { String::new() };
    let ru = locale == UiLocale::Ru || (locale == UiLocale::Auto && crate::ui_text::locale_is_ru());
    let pair = if has_lock { ("⚠ Блокировка/lockfile:", "⚠ Lock/lockfile collision:") } else { ("⚠ Общий файл:", "⚠ Shared file:") };
    let head = if ru { pair.0 } else { pair.1 };
    format!("{head} {}{suffix}", preview.join(", "))
}

fn make_banner_label(text: &str) -> *mut GtkWidget {
    unsafe {
        let lbl = gtk_label_new(c"".as_ptr());
        gtk_label_set_xalign(lbl.cast(), 0.0);
        gtk_label_set_line_wrap(lbl.cast(), 1);
        gtk_label_set_max_width_chars(lbl.cast(), 88);
        set_label_text(lbl, text);
        lbl
    }
}

pub fn build_conflict_banner_widget(report: &ConflictReport, locale: UiLocale) -> Option<*mut GtkWidget> {
    let text = report.format_banner_text(locale)?;
    let lbl = make_banner_label(&text);
    unsafe {
        let card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
        add_class(card, "popover-box");
        add_class(card, "conflict-banner");
        gtk_box_pack_start(card.cast(), lbl, 0, 0, 0);
        Some(card)
    }
}

pub fn pack_git_popover_banner(vbox: *mut GtkWidget, repo_root: &str) {
    if vbox.is_null() || repo_root.is_empty() {
        return;
    }
    let home = paths::home_dir();
    let filtered = app_state::with_app(|app| {
        let report = analyze_sessions(&app.sessions, &app.git_scheduler.snapshot(), &home);
        ConflictReport { conflicts: report.conflicts_for_repo_family(repo_root).into_iter().cloned().collect() }
    });
    if let Some(banner) = filtered.and_then(|r| build_conflict_banner_widget(&r, crate::i18n::current_locale())) {
        unsafe { gtk_box_pack_start(vbox, banner, 0, 1, 2) };
    }
}

#[cfg(test)]
#[path = "conflict_radar_tests.rs"]
mod tests;
