//! Security validation, MIME mapping, and anti-TOCTOU file opening for reverse pane artifacts.

use std::{fs::{self, File, OpenOptions}, os::unix::fs::{MetadataExt, OpenOptionsExt}, path::{Component, Path, PathBuf}, time::UNIX_EPOCH};
use crate::paths::home_dir;
use super::super::upload::io::upload_dir;

pub const MAX_ARTIFACT_BYTES: u64 = 20 * 1024 * 1024;
#[cfg(target_arch = "aarch64")]
const OPEN_SAFE_FLAGS: i32 = 0o100000 | 0o4000 | 0o2000000;
#[cfg(not(target_arch = "aarch64"))]
const OPEN_SAFE_FLAGS: i32 = 0o400000 | 0o4000 | 0o2000000;

extern "C" {
    #[link_name = "geteuid"]
    fn libc_geteuid() -> u32;
}

#[derive(Clone, Debug)]
pub struct ArtifactEntry {
    pub id: String, pub path: PathBuf, pub name: String, pub rel_path: String,
    pub mime: &'static str, pub is_image: bool, pub bytes: u64, pub mtime_unix: u64, pub source: &'static str,
}

const ARTIFACT_MIMES: &[(&str, &str, bool)] = &[
    ("png", "image/png", true), ("jpg", "image/jpeg", true), ("jpeg", "image/jpeg", true),
    ("webp", "image/webp", true), ("gif", "image/gif", true), ("svg", "image/svg+xml", false),
    ("pdf", "application/pdf", false), ("html", "text/html; charset=utf-8", false),
    ("htm", "text/html; charset=utf-8", false), ("md", "text/markdown; charset=utf-8", false),
    ("csv", "text/csv; charset=utf-8", false), ("json", "application/json; charset=utf-8", false),
    ("txt", "text/plain; charset=utf-8", false),
];

const SENSITIVE_DIRS: &[&str] = &[".ssh", ".gnupg", ".aws", ".kube", ".docker", ".config", ".local", ".claude", ".codex", ".akhterm", ".git"];
const SENSITIVE_EXTS: &[&str] = &["pem", "key", "p12", "pfx", "jks", "keystore", "kdbx"];
const SENSITIVE_SUBSTRS: &[&str] = &["secret", "credential", "oauth", "token", "password", "auth", "service-account", "service_account"];

pub fn safe_disposition_name(filename: &str) -> String {
    let raw: String = filename.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')).take(80).collect();
    let trimmed = raw.trim_start_matches('.');
    let ext = filename.rsplit('.').next().filter(|e| e.len() <= 8 && e.chars().all(|c| c.is_ascii_alphanumeric())).unwrap_or("bin");
    if trimmed.is_empty() || (!trimmed.contains('.') && trimmed == ext) { format!("artifact.{ext}") } else { trimmed.to_owned() }
}

pub fn artifact_mime(path: &Path) -> Option<(&'static str, bool)> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    for &(known, mime, img) in ARTIFACT_MIMES {
        if known == ext { return Some((mime, img)); }
    }
    None
}

pub fn is_visual_artifact(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else { return false };
    let lower = ext.to_ascii_lowercase();
    matches!(lower.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "pdf" | "html" | "htm")
}

fn strip_safe_upload_prefix(path: &Path) -> Option<PathBuf> {
    let up = upload_dir();
    if let Ok(rel) = path.strip_prefix(&up) {
        return Some(rel.to_path_buf());
    }
    let canon_up = fs::canonicalize(&up).ok()?;
    path.strip_prefix(&canon_up).ok().map(Path::to_path_buf)
}

pub fn is_sensitive_path(path: &Path) -> bool {
    let owned = strip_safe_upload_prefix(path);
    let check_path = owned.as_deref().unwrap_or(path);
    let comps: Vec<String> = check_path.components().filter_map(|c| match c {
        Component::Normal(os) => Some(os.to_string_lossy().to_ascii_lowercase()), _ => None,
    }).collect();
    let bad_dir = comps.iter().any(|s| SENSITIVE_DIRS.contains(&s.as_str()));
    let bad_gem = comps.iter().any(|s| s == ".gemini") && !path.to_string_lossy().contains("/.gemini/antigravity/brain/");
    bad_dir || bad_gem || is_sensitive_filename(path)
}

fn is_sensitive_filename(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let exact = matches!(name.as_str(), "devices.json" | "remote-devices.json" | ".netrc" | ".npmrc");
    let pref = [".env", "id_rsa", "id_ed25519", "id_ecdsa", "id_dsa"].iter().any(|p| name.starts_with(p));
    exact || pref || name.contains(".env.") || SENSITIVE_EXTS.contains(&ext.as_str()) || SENSITIVE_SUBSTRS.iter().any(|k| name.contains(k))
}

pub fn is_broad_dir(dir: &Path) -> bool {
    fs::canonicalize(dir).map_or(true, |c| c == Path::new("/") || fs::canonicalize(home_dir()).is_ok_and(|h| h == c))
}

pub fn allowed_roots(cwd: &str, git_root: Option<&str>) -> Vec<PathBuf> {
    let home = PathBuf::from(home_dir());
    let mut raw = vec![home.join(".gemini/antigravity/brain"), upload_dir()];
    for opt in [git_root, Some(cwd)] {
        if let Some(p) = opt.map(PathBuf::from).filter(|p| !is_broad_dir(p)) { raw.push(p); }
    }
    raw.into_iter().filter_map(|p| fs::canonicalize(p).ok()).collect()
}

pub fn validate_artifact_file(raw: &Path, roots: &[PathBuf]) -> Option<(PathBuf, &'static str, bool, u64, u64)> {
    let canon = fs::canonicalize(raw).ok()?;
    let meta = fs::metadata(&canon).ok()?;
    if !meta.is_file() || meta.uid() != unsafe { libc_geteuid() } { return None; }
    if meta.len() == 0 || meta.len() > MAX_ARTIFACT_BYTES || is_sensitive_path(&canon) { return None; }
    if !roots.iter().any(|r| canon.starts_with(r)) { return None; }
    let (mime, is_image) = artifact_mime(&canon)?;
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    Some((canon, mime, is_image, meta.len(), mtime))
}

pub fn open_verified_artifact(raw: &Path, roots: &[PathBuf]) -> Option<(File, &'static str, u64)> {
    let canon = fs::canonicalize(raw).ok()?;
    if is_sensitive_path(&canon) || !roots.iter().any(|r| canon.starts_with(r)) { return None; }
    let (mime, _) = artifact_mime(&canon)?;
    let file = OpenOptions::new().read(true).custom_flags(OPEN_SAFE_FLAGS).open(&canon).ok()?;
    let meta = file.metadata().ok()?;
    let ok = meta.is_file() && meta.uid() == unsafe { libc_geteuid() } && meta.len() > 0;
    ok.then_some((file, mime, meta.len()))
}
