//! Opt-in 1-click shell integration (OSC 7 / OSC 133) installer for Bash, Zsh, and Fish.

use std::{fs::{self, OpenOptions}, io::Write, os::unix::fs::OpenOptionsExt, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};

const MARKER_VERSION: &str = "# AKHTERM-SHELL-INTEGRATION v1";
const BLOCK_BEGIN: &str = "# BEGIN AKHTERM SHELL INTEGRATION";
const BLOCK_END: &str = "# END AKHTERM SHELL INTEGRATION";
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellTarget { Bash, Zsh, Fish }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellInstallStatus { Installed, NotInstalled, Outdated }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellActionReport { pub target: ShellTarget, pub status: ShellInstallStatus, pub path: PathBuf, pub changed: bool, pub detail: String }

impl ShellTarget {
    pub const ALL: [Self; 3] = [Self::Bash, Self::Zsh, Self::Fish];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bash => "Bash",
            Self::Zsh => "Zsh",
            Self::Fish => "Fish",
        }
    }

    pub fn rc_path(self, home: &Path) -> PathBuf {
        match self {
            Self::Bash => home.join(".bashrc"),
            Self::Zsh => home.join(".zshrc"),
            Self::Fish => home.join(".config").join("fish").join("conf.d").join("akhterm.fish"),
        }
    }

    pub fn snippet_path(self, home: &Path) -> PathBuf {
        let dir = home.join(".local").join("share").join("akhterm").join("shell-integration");
        match self {
            Self::Bash => dir.join("bash.sh"),
            Self::Zsh => dir.join("zsh.zsh"),
            Self::Fish => self.rc_path(home),
        }
    }
}

fn write_atomic(path: &Path, body: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension(format!("akhterm.tmp.{}.{}", std::process::id(), TMP_SEQ.fetch_add(1, Ordering::Relaxed)));
    let mut f = OpenOptions::new().create(true).truncate(true).write(true).mode(0o600).open(&tmp)
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    if let Err(err) = f.write_all(body.as_bytes()).and_then(|()| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("{}: {err}", path.display()));
    }
    Ok(())
}

fn source_block(snippet: &Path) -> String {
    let q = snippet.to_string_lossy().replace('\'', "'\"'\"'");
    format!("{BLOCK_BEGIN}\n[ -r '{q}' ] && . '{q}'\n{BLOCK_END}\n")
}

fn strip_managed_block(raw: &str) -> (String, bool) {
    let (mut out, mut skipping, mut found) = (Vec::new(), false, false);
    for line in raw.lines() {
        if line.trim() == BLOCK_BEGIN { (skipping, found) = (true, true); }
        else if skipping && line.trim() == BLOCK_END { skipping = false; }
        else if !skipping { out.push(line); }
    }
    let mut joined = out.join("\n");
    if !joined.is_empty() { joined.push('\n'); }
    (joined, found)
}

fn merge_rc_content(raw: &str, snippet: &Path) -> (String, bool) {
    let block = source_block(snippet);
    let (cleaned, had_block) = strip_managed_block(raw);
    let trimmed = cleaned.trim_end_matches('\n');
    let next = if trimmed.is_empty() { block } else { format!("{trimmed}\n\n{block}") };
    let changed = !had_block || next != raw;
    (next, changed)
}

fn inspect_fish(rc_path: &Path, expected: &str) -> ShellInstallStatus {
    let Ok(text) = fs::read_to_string(rc_path) else {
        return ShellInstallStatus::NotInstalled;
    };
    if text == expected { return ShellInstallStatus::Installed; }
    if text.contains(MARKER_VERSION) || text.contains("AKHTERM-SHELL-INTEGRATION") {
        ShellInstallStatus::Outdated
    } else { ShellInstallStatus::NotInstalled }
}

pub fn inspect_shell(home: &Path, target: ShellTarget) -> ShellInstallStatus {
    let (expected, rc_path) = (shell_snippet_content(target), target.rc_path(home));
    if target == ShellTarget::Fish {
        return inspect_fish(&rc_path, expected);
    }
    let rc_raw = fs::read_to_string(&rc_path).unwrap_or_default();
    if !rc_raw.contains(BLOCK_BEGIN) { return ShellInstallStatus::NotInstalled; }
    let snip_ok = fs::read_to_string(target.snippet_path(home)).is_ok_and(|t| t == expected);
    let blk_ok = rc_raw.contains(source_block(&target.snippet_path(home)).trim());
    if snip_ok && blk_ok { ShellInstallStatus::Installed } else { ShellInstallStatus::Outdated }
}

pub fn inspect_all_shells(home: &Path) -> [(ShellTarget, ShellInstallStatus); 3] {
    [
        (ShellTarget::Bash, inspect_shell(home, ShellTarget::Bash)),
        (ShellTarget::Zsh, inspect_shell(home, ShellTarget::Zsh)),
        (ShellTarget::Fish, inspect_shell(home, ShellTarget::Fish)),
    ]
}

pub fn shell_snippet_content(target: ShellTarget) -> &'static str {
    match target {
        ShellTarget::Bash => include_str!("shell_bash.sh"),
        ShellTarget::Zsh => include_str!("shell_zsh.zsh"),
        ShellTarget::Fish => include_str!("shell_fish.fish"),
    }
}

fn report_ok(target: ShellTarget, status: ShellInstallStatus, path: PathBuf, changed: bool, verb: &str) -> ShellActionReport {
    let detail = format!("{} {verb}", target.label());
    ShellActionReport {
        target,
        status,
        path,
        changed,
        detail,
    }
}

fn check_fish_existing(path: &Path, expected: &str) -> Result<Option<ShellActionReport>, String> {
    let Ok(existing) = fs::read_to_string(path) else {
        return Ok(None);
    };
    if existing == expected {
        return Ok(Some(report_ok(ShellTarget::Fish, ShellInstallStatus::Installed, path.to_path_buf(), false, "OK")));
    }
    if !existing.contains("AKHTERM-SHELL-INTEGRATION") && !existing.trim().is_empty() {
        return Err(format!("Unmanaged {}", path.display()));
    }
    Ok(None)
}

fn install_fish_shell(home: &Path) -> Result<ShellActionReport, String> {
    let (path, expected) = (ShellTarget::Fish.rc_path(home), shell_snippet_content(ShellTarget::Fish));
    if let Some(early) = check_fish_existing(&path, expected)? {
        return Ok(early);
    }
    write_atomic(&path, expected)?;
    Ok(report_ok(ShellTarget::Fish, ShellInstallStatus::Installed, path, true, "installed"))
}

pub fn install_shell(home: &Path, target: ShellTarget) -> Result<ShellActionReport, String> {
    if target == ShellTarget::Fish { return install_fish_shell(home); }
    let (snip, expected) = (target.snippet_path(home), shell_snippet_content(target));
    let snip_changed = fs::read_to_string(&snip).ok().as_deref() != Some(expected);
    if snip_changed { write_atomic(&snip, expected)?; }
    let rc_path = target.rc_path(home);
    let (next_rc, rc_changed) = merge_rc_content(&fs::read_to_string(&rc_path).unwrap_or_default(), &snip);
    if rc_changed { write_atomic(&rc_path, &next_rc)?; }
    Ok(report_ok(target, ShellInstallStatus::Installed, rc_path, snip_changed || rc_changed, "installed"))
}

pub fn uninstall_shell(home: &Path, target: ShellTarget) -> Result<ShellActionReport, String> {
    let rc_path = target.rc_path(home);
    if target == ShellTarget::Fish {
        let rm = fs::read_to_string(&rc_path).is_ok_and(|s| s.contains("AKHTERM-SHELL-INTEGRATION")) && fs::remove_file(&rc_path).is_ok();
        return Ok(report_ok(target, ShellInstallStatus::NotInstalled, rc_path, rm, "removed"));
    }
    let snip_rm = fs::remove_file(target.snippet_path(home)).is_ok();
    let (cleaned, had_block) = strip_managed_block(&fs::read_to_string(&rc_path).unwrap_or_default());
    if had_block { write_atomic(&rc_path, &cleaned)?; }
    Ok(report_ok(target, ShellInstallStatus::NotInstalled, rc_path, had_block || snip_rm, "removed"))
}

pub fn install_all_shells(home: &Path) -> Result<Vec<ShellActionReport>, String> {
    let mut reports = Vec::with_capacity(3);
    for target in ShellTarget::ALL { reports.push(install_shell(home, target)?); }
    Ok(reports)
}

#[cfg(test)]
#[path = "shell_integration_tests.rs"]
mod tests;
