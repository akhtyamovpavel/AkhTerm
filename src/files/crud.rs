//! Files drawer CRUD operations (New Folder, Rename, Delete) for local and SSH endpoints.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::paths::home_dir;
use crate::proc_radar::shell_quote;
use crate::telemetry::ssh_connection::SshRoute;

/// Validate a single file or directory leaf name for CRUD actions.
pub fn validate_entry_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err("Name cannot be empty or '.' / '..'".into());
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains('\0') {
        return Err("Name cannot contain path separators".into());
    }
    Ok(trimmed.to_owned())
}

/// Refuse destructive operations on root `/` or user home directory.
pub fn is_protected_path(path: &str) -> bool {
    let trimmed = path.trim().trim_end_matches('/');
    if trimmed.is_empty() || matches!(trimmed, "/" | "~" | "$HOME") {
        return true;
    }
    trimmed == home_dir().trim_end_matches('/')
}

pub fn create_local_dir(parent: &Path, raw_name: &str) -> io::Result<PathBuf> {
    let name = validate_entry_name(raw_name).map_err(io::Error::other)?;
    let target = parent.join(name);
    fs::create_dir(&target)?;
    Ok(target)
}

pub fn rename_local_entry(path: &Path, raw_new_name: &str) -> io::Result<PathBuf> {
    let new_name = validate_entry_name(raw_new_name).map_err(io::Error::other)?;
    let parent = path.parent().ok_or_else(|| io::Error::other("missing parent directory"))?;
    let target = parent.join(new_name);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "Target already exists"));
    }
    fs::rename(path, &target)?;
    Ok(target)
}

pub fn delete_local_entry(path: &Path) -> io::Result<()> {
    let s = path.to_string_lossy();
    if is_protected_path(&s) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Refusing to delete protected path"));
    }
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) }
}

pub fn build_remote_mkdir_script(parent_dir: &str, name: &str) -> io::Result<String> {
    let clean = validate_entry_name(name).map_err(io::Error::other)?;
    let dir_expr = if parent_dir.trim().is_empty() { "\"$HOME\"".into() } else { shell_quote(parent_dir) };
    Ok(format!("mkdir -- {}/{}", dir_expr, shell_quote(&clean)))
}

pub fn build_remote_rename_script(path: &str, new_name: &str) -> io::Result<String> {
    let clean = validate_entry_name(new_name).map_err(io::Error::other)?;
    if is_protected_path(path) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Protected path"));
    }
    let q_src = shell_quote(path);
    let q_name = shell_quote(&clean);
    Ok(format!("src={q_src}; dst=\"$(dirname -- \"$src\")/\"{q_name}; [ ! -e \"$dst\" ] && mv -- \"$src\" \"$dst\""))
}

pub fn build_remote_delete_script(path: &str) -> io::Result<String> {
    if is_protected_path(path) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Refusing to delete protected path"));
    }
    Ok(format!("rm -rf -- {}", shell_quote(path)))
}

fn run_remote_cmd(route: &SshRoute, script: &str, err_msg: &str) -> io::Result<()> {
    let out = route.spawn(script, Stdio::null(), "15")?.wait_with_output()?;
    if out.status.success() { return Ok(()); }
    let detail = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    Err(io::Error::other(if detail.is_empty() { err_msg.to_owned() } else { detail }))
}

pub fn create_remote_dir(route: &SshRoute, parent: &str, name: &str) -> io::Result<()> {
    let script = build_remote_mkdir_script(parent, name)?;
    run_remote_cmd(route, &script, "Remote mkdir failed")
}

pub fn rename_remote_entry(route: &SshRoute, path: &str, new_name: &str) -> io::Result<()> {
    let script = build_remote_rename_script(path, new_name)?;
    run_remote_cmd(route, &script, "Remote rename failed")
}

pub fn delete_remote_entry(route: &SshRoute, path: &str) -> io::Result<()> {
    let script = build_remote_delete_script(path)?;
    run_remote_cmd(route, &script, "Remote delete failed")
}
