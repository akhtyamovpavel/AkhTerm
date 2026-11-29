//! Optional rsync transport over existing `SshRoute` options when enabled and available.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use crate::files::local_fs::resolve_unique_local_path;
use crate::telemetry::ssh_connection::SshRoute;

static RSYNC_ENABLED: AtomicBool = AtomicBool::new(false);
static RSYNC_BIN_FOUND: OnceLock<bool> = OnceLock::new();

pub fn set_rsync_enabled(enabled: bool) {
    RSYNC_ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn is_rsync_enabled() -> bool {
    RSYNC_ENABLED.load(Ordering::Relaxed)
}

pub fn is_rsync_available() -> bool {
    *RSYNC_BIN_FOUND.get_or_init(|| {
        Command::new("rsync").arg("--version").stdout(Stdio::null()).stderr(Stdio::null())
            .status().is_ok_and(|s| s.success())
    })
}

pub fn build_rsync_upload_args(route: &SshRoute, local_src: &Path, remote_dir: &str) -> Option<Vec<String>> {
    let (ssh_cmd, host) = route.rsync_spec()?;
    let dest = format!("{host}:{}/", remote_dir.trim_end_matches('/'));
    Some(vec!["-az".into(), "-e".into(), ssh_cmd, local_src.to_string_lossy().into_owned(), dest])
}

pub fn build_rsync_download_args(route: &SshRoute, remote_src: &str, local_target: &Path) -> Option<Vec<String>> {
    let (ssh_cmd, host) = route.rsync_spec()?;
    let src = format!("{host}:{}", remote_src.trim_end_matches('/'));
    Some(vec!["-az".into(), "-e".into(), ssh_cmd, src, local_target.to_string_lossy().into_owned()])
}

fn run_rsync(args: &[String], cwd: &Path) -> io::Result<()> {
    let status = Command::new("rsync").args(args).current_dir(cwd)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).status()?;
    if status.success() { return Ok(()); }
    Err(io::Error::other("rsync transfer failed"))
}

/// Attempt fast-path `rsync` upload; returns `None` when disabled or `rsync` is unavailable.
pub(crate) fn try_rsync_upload(route: &SshRoute, sources: &[PathBuf], dest_dir: &str) -> Option<io::Result<Vec<String>>> {
    if !is_rsync_enabled() || !is_rsync_available() {
        return None;
    }
    let mut uploaded = Vec::with_capacity(sources.len());
    for src in sources {
        let Some(args) = build_rsync_upload_args(route, src, dest_dir) else { return None; };
        if let Err(err) = run_rsync(&args, route.working_dir()) { return Some(Err(err)); }
        let leaf = src.file_name().and_then(|n| n.to_str()).unwrap_or("item");
        uploaded.push(format!("{}/{}", dest_dir.trim_end_matches('/'), leaf));
    }
    Some(Ok(uploaded))
}

/// Attempt fast-path `rsync` download; returns `None` when disabled or `rsync` is unavailable.
pub(crate) fn try_rsync_download(route: &SshRoute, remote_paths: &[String], local_dir: &Path) -> Option<io::Result<Vec<PathBuf>>> {
    if !is_rsync_enabled() || !is_rsync_available() {
        return None;
    }
    let mut saved = Vec::with_capacity(remote_paths.len());
    for rpath in remote_paths {
        let leaf = rpath.trim_end_matches('/').rsplit('/').next().unwrap_or("item");
        let target = resolve_unique_local_path(local_dir, leaf);
        let Some(args) = build_rsync_download_args(route, rpath, &target) else { return None; };
        if let Err(err) = run_rsync(&args, route.working_dir()) { return Some(Err(err)); }
        saved.push(target);
    }
    Some(Ok(saved))
}
