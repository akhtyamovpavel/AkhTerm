//! Opt-in OpenSSH ControlMaster socket pool shared across tabs, Files, Diff, and Markdown.

use std::fs::{self, DirBuilder, Permissions};
use std::os::unix::{fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt}, net::UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{atomic::{AtomicBool, Ordering}, Mutex, OnceLock};
use std::{collections::HashSet, io};

pub const CONTROL_PERSIST: &str = "120s";
const MAX_CONTROL_PATH_BYTES: usize = 88;
const SOCK_PREFIX: &str = "m-";
const SOCK_SUFFIX: &str = ".sock";
static SSH_MUX_ENABLED: AtomicBool = AtomicBool::new(false);
static SSH_MUX_HOSTS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

pub fn set_enabled(enabled: bool) { SSH_MUX_ENABLED.store(enabled, Ordering::Release); }
pub fn is_enabled() -> bool { SSH_MUX_ENABLED.load(Ordering::Acquire) }

pub fn apply_global_mux_pref(enabled: bool) {
    let was_enabled = SSH_MUX_ENABLED.swap(enabled, Ordering::AcqRel);
    if was_enabled && !enabled {
        cleanup_all_masters_async();
    }
}

pub fn set_hosts(hosts: &[String]) {
    let lock = SSH_MUX_HOSTS.get_or_init(|| Mutex::new(HashSet::new()));
    if let Ok(mut guard) = lock.lock() {
        guard.clear();
        guard.extend(hosts.iter().cloned());
    }
}

pub fn is_enabled_for_host(host: &str) -> bool {
    if is_enabled() {
        return true;
    }
    let Some(lock) = SSH_MUX_HOSTS.get() else {
        return false;
    };
    lock.lock().is_ok_and(|set| set.contains(host))
}

pub fn resolve_mux_dir_with(runtime_dir: Option<&Path>, uid: u32) -> PathBuf {
    if let Some(base) = runtime_dir.filter(|p| p.is_absolute()) {
        let candidate = base.join("akhterm").join("ssh-mux");
        if candidate.as_os_str().len() + 24 <= MAX_CONTROL_PATH_BYTES {
            return candidate;
        }
    }
    PathBuf::from(format!("/tmp/akhterm-mux-{uid}"))
}

pub fn default_mux_dir() -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    resolve_mux_dir_with(runtime.as_deref(), crate::ctl_socket::current_uid())
}

fn verify_dir_owner_and_mode(dir: &Path, uid: u32) -> io::Result<()> {
    let meta = fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid mux dir"));
    }
    if meta.uid() != uid {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "wrong mux dir owner"));
    }
    if (meta.permissions().mode() & 0o777) != 0o700 {
        fs::set_permissions(dir, Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn ensure_parent_dir(dir: &Path) -> io::Result<()> {
    let Some(parent) = dir.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(());
    };
    if fs::symlink_metadata(parent).is_ok() {
        return Ok(());
    }
    fs::create_dir_all(parent)?;
    if parent.file_name().is_some_and(|n| n == "akhterm") {
        let _ = fs::set_permissions(parent, Permissions::from_mode(0o700));
    }
    Ok(())
}

pub fn ensure_mux_dir_at(dir: &Path, uid: u32) -> io::Result<PathBuf> {
    if fs::symlink_metadata(dir).is_err() {
        ensure_parent_dir(dir)?;
        let _ = DirBuilder::new().mode(0o700).create(dir);
    }
    verify_dir_owner_and_mode(dir, uid)?;
    Ok(dir.to_path_buf())
}

fn split_ssh_kv(raw: &str) -> Option<(String, &str)> {
    let (key, val) = raw.split_once(['=', ' ', '\t'])?;
    Some((key.trim().to_ascii_lowercase(), val.trim()))
}

fn option_takes_value(flag: &str) -> bool {
    const FLAGS: &[&str] = &[
        "-F", "-i", "-J", "-l", "-p", "-S", "-o", "-b", "-c", "-D",
        "-E", "-e", "-I", "-L", "-m", "-O", "-Q", "-R", "-W", "-w",
    ];
    FLAGS.contains(&flag)
}

pub fn route_destination(route_args: &[String]) -> Option<&str> {
    let mut iter = route_args.iter().map(String::as_str);
    let mut last_host = None;
    while let Some(tok) = iter.next() {
        if tok == "--" {
            return iter.next().filter(|s| !s.is_empty());
        }
        if !tok.starts_with('-') {
            last_host = Some(tok);
            continue;
        }
        if tok.split_at_checked(2).is_some_and(|(f, t)| t.is_empty() && option_takes_value(f)) {
            let _ = iter.next();
        }
    }
    last_host.filter(|s| !s.is_empty())
}

fn is_user_custom_path(val: &str, mux_dir: Option<&Path>) -> bool {
    if val.is_empty() || val.eq_ignore_ascii_case("none") {
        return false;
    }
    let path = Path::new(val);
    let def = default_mux_dir();
    !path.starts_with(&def) && !mux_dir.is_some_and(|d| path.starts_with(d))
}

fn option_custom_path<'a>(
    tok: &'a str,
    rest: &mut impl Iterator<Item = &'a str>,
    mux_dir: Option<&Path>,
) -> bool {
    let Some((flag, tail)) = tok.split_at_checked(2) else {
        return false;
    };
    let val = if matches!(flag, "-S" | "-o") {
        if tail.is_empty() { rest.next() } else { Some(tail) }
    } else {
        if tail.is_empty() && option_takes_value(flag) {
            let _ = rest.next();
        }
        return false;
    };
    if flag == "-S" {
        return val.is_some_and(|v| is_user_custom_path(v, mux_dir));
    }
    val.and_then(split_ssh_kv)
        .is_some_and(|(k, v)| k == "controlpath" && is_user_custom_path(v, mux_dir))
}

#[cfg(test)]
pub fn has_custom_control_path(route_args: &[String]) -> bool {
    has_custom_control_path_in(route_args, None)
}

fn has_custom_control_path_in(route_args: &[String], mux_dir: Option<&Path>) -> bool {
    let mut iter = route_args.iter().map(String::as_str);
    while let Some(tok) = iter.next() {
        if tok == "--" {
            break;
        }
        if tok.starts_with('-') && option_custom_path(tok, &mut iter, mux_dir) {
            return true;
        }
    }
    false
}

fn is_identity_ssh_opt(key: &str) -> bool {
    const KEYS: &[&str] = &[
        "hostname", "user", "port", "identityfile", "identitiesonly", "proxyjump",
        "userknownhostsfile", "globalknownhostsfile", "hostkeyalias", "stricthostkeychecking",
    ];
    KEYS.contains(&key)
}

fn needs_cwd_for_opt(flag: &str, key: &str, val: &str) -> bool {
    let is_file = matches!(flag, "-F" | "-i")
        || matches!(key, "identityfile" | "userknownhostsfile" | "globalknownhostsfile");
    is_file && !val.starts_with(['/', '~']) && !val.eq_ignore_ascii_case("none")
}

fn push_dash_o_identity(raw: &str, out: &mut Vec<String>, needs_cwd: &mut bool) {
    let Some((k, val)) = split_ssh_kv(raw) else {
        return;
    };
    if is_identity_ssh_opt(&k) {
        *needs_cwd |= needs_cwd_for_opt("-o", &k, val);
        out.push(format!("o:{k}={val}"));
    }
}

fn push_identity_flag<'a>(
    tok: &'a str,
    rest: &mut impl Iterator<Item = &'a str>,
    out: &mut Vec<String>,
    needs_cwd: &mut bool,
) {
    if matches!(tok, "-4" | "-6") {
        out.push(tok.to_owned());
        return;
    }
    let Some((flag, tail)) = tok.split_at_checked(2) else { return; };
    let val = if tail.is_empty() && option_takes_value(flag) { rest.next() } else { Some(tail) };
    let Some(val) = val.filter(|_| !tail.is_empty() || option_takes_value(flag)) else { return; };
    if matches!(flag, "-F" | "-i" | "-J" | "-l" | "-p") {
        *needs_cwd |= needs_cwd_for_opt(flag, "", val);
        out.push(format!("{flag}\0{val}"));
    } else if flag == "-o" {
        push_dash_o_identity(val, out, needs_cwd);
    }
}

pub fn canonical_route_key(route_args: &[String], cwd: Option<&Path>) -> Option<String> {
    let dest = route_destination(route_args)?;
    let mut parts = vec![dest.to_owned()];
    let mut needs_cwd = false;
    let mut iter = route_args.iter().map(String::as_str);
    while let Some(tok) = iter.next() {
        if tok == "--" {
            break;
        }
        if tok.starts_with('-') {
            push_identity_flag(tok, &mut iter, &mut parts, &mut needs_cwd);
        }
    }
    if needs_cwd {
        if let Some(dir) = cwd.filter(|p| !p.as_os_str().is_empty()) {
            parts.push(format!("cwd:{}", dir.to_string_lossy()));
        }
    }
    Some(parts.join("\0"))
}

pub fn socket_path_in(dir: &Path, route_args: &[String], cwd: Option<&Path>) -> Option<PathBuf> {
    let key = canonical_route_key(route_args, cwd)?;
    let digest = crate::remote::sha256::sha256_hex(key.as_bytes());
    let path = dir.join(format!("{SOCK_PREFIX}{}{SOCK_SUFFIX}", &digest[..16]));
    (path.as_os_str().len() <= MAX_CONTROL_PATH_BYTES).then_some(path)
}

pub fn mux_args_for_route_with(
    enabled: bool,
    dir: Option<&Path>,
    route_args: &[String],
    cwd: Option<&Path>,
    interactive: bool,
) -> Vec<String> {
    let fallback = || vec![if interactive { "-oControlPath=none" } else { "-oControlMaster=no" }.to_owned()];
    if !enabled {
        return fallback();
    }
    let persist = format!("-oControlPersist={CONTROL_PERSIST}");
    if has_custom_control_path_in(route_args, dir) {
        return vec!["-oControlMaster=auto".to_owned(), persist];
    }
    let Some(sock) = dir.and_then(|d| socket_path_in(d, route_args, cwd)) else {
        return fallback();
    };
    vec!["-oControlMaster=auto".to_owned(), persist, format!("-oControlPath={}", sock.display())]
}

fn ensure_default_mux_dir() -> Option<PathBuf> {
    let dir = default_mux_dir();
    ensure_mux_dir_at(&dir, crate::ctl_socket::current_uid()).ok()
}

pub fn interactive_mux_args(host: &str) -> Vec<String> {
    let route = ["--".to_owned(), host.to_owned()];
    let enabled = is_enabled_for_host(host);
    let dir = enabled.then(ensure_default_mux_dir).flatten();
    mux_args_for_route_with(enabled, dir.as_deref(), &route, None, true)
}

pub fn route_mux_args(route_args: &[String], cwd: &Path) -> Vec<String> {
    let enabled = route_destination(route_args).is_some_and(is_enabled_for_host);
    let dir = enabled.then(ensure_default_mux_dir).flatten();
    mux_args_for_route_with(enabled, dir.as_deref(), route_args, Some(cwd), false)
}

pub fn host_probe_mux_args(host: &str) -> Vec<String> {
    if !is_enabled_for_host(host) {
        return Vec::new();
    }
    let route = ["--".to_owned(), host.to_owned()];
    let dir = ensure_default_mux_dir();
    mux_args_for_route_with(true, dir.as_deref(), &route, None, false)
}

fn is_dead_socket(path: &Path) -> bool {
    match UnixStream::connect(path) {
        Ok(_) => false,
        Err(err) => matches!(err.kind(), io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound),
    }
}

pub fn prune_stale_socket_at(sock_path: &Path, mux_dir: &Path) -> bool {
    if !sock_path.starts_with(mux_dir) {
        return false;
    }
    let Ok(meta) = fs::symlink_metadata(sock_path) else {
        return false;
    };
    meta.file_type().is_socket() && is_dead_socket(sock_path) && fs::remove_file(sock_path).is_ok()
}

pub fn prune_stale_socket_from_argv(argv: &[String]) {
    let mux_dir = default_mux_dir();
    for arg in argv {
        if let Some(raw) = arg.strip_prefix("-oControlPath=") {
            let _ = prune_stale_socket_at(Path::new(raw), &mux_dir);
        }
    }
}

fn close_live_master(path: &Path) {
    let _ = Command::new("ssh")
        .args(["-O", "exit", "-oBatchMode=yes", "-oConnectTimeout=1", "-S"])
        .arg(path)
        .arg("_akhterm_mux_exit")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn close_or_remove_socket(path: &Path) -> bool {
    if !is_dead_socket(path) {
        close_live_master(path);
    }
    !path.exists() || (is_dead_socket(path) && fs::remove_file(path).is_ok())
}

fn cleanup_entry(entry: &fs::DirEntry, uid: u32) -> bool {
    let name = entry.file_name();
    let name_s = name.to_string_lossy();
    let is_sock_name = name_s.starts_with(SOCK_PREFIX) && name_s.ends_with(SOCK_SUFFIX);
    let owned = is_sock_name
        && fs::symlink_metadata(entry.path()).is_ok_and(|m| m.file_type().is_socket() && m.uid() == uid);
    owned && close_or_remove_socket(&entry.path())
}

pub fn cleanup_masters_in(dir: &Path) -> usize {
    let uid = crate::ctl_socket::current_uid();
    let Ok(entries) = fs::read_dir(dir) else { return 0 };
    entries.flatten().filter(|e| cleanup_entry(e, uid)).count()
}

pub fn cleanup_all_masters_sync() { let _ = cleanup_masters_in(&default_mux_dir()); }
pub fn cleanup_all_masters_async() { std::thread::spawn(cleanup_all_masters_sync); }

#[cfg(test)]
#[path = "ssh_mux_tests.rs"]
mod tests;
