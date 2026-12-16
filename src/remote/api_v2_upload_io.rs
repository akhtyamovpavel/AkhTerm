//! Filename/prompt sanitization, shell quoting, and private 0700/0600 storage for uploads.

use std::{fs::{self, OpenOptions, Permissions}, io::{self, Write}, os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt}, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH}};
use crate::paths::state_dir;

static UPLOAD_SEQ: AtomicU64 = AtomicU64::new(1);
const MAX_KEPT_UPLOADS: usize = 50;

const MIME_EXTS: &[(&str, &str)] = &[
    ("image/jpeg", "jpg"), ("image/jpg", "jpg"), ("image/png", "png"), ("image/webp", "webp"),
    ("image/gif", "gif"), ("image/heic", "heic"), ("image/heif", "heif"),
    ("application/pdf", "pdf"), ("text/plain", "txt"), ("application/json", "json"),
];

extern "C" {
    #[link_name = "geteuid"]
    fn libc_geteuid() -> u32;
}

pub fn percent_decode_utf8(raw: &str) -> String {
    let (b, mut out, mut i) = (raw.as_bytes(), Vec::with_capacity(raw.len()), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| raw.get(i + 1..i + 3)).flatten()
            .and_then(|s| u8::from_str_radix(s, 16).ok());
        match hex {
            Some(v) => { out.push(v); i += 3; }
            None => { out.push(b[i]); i += 1; }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn ext_for_mime(mime: Option<&str>) -> &'static str {
    let key = mime.unwrap_or("").split(';').next().unwrap_or("").trim();
    for &(m, ext) in MIME_EXTS {
        if m.eq_ignore_ascii_case(key) { return ext; }
    }
    "bin"
}

fn clean_segment(raw: &str, max_chars: usize) -> String {
    let keep = |c: char| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' };
    raw.chars().filter(|c| !c.is_control()).map(keep).take(max_chars).collect()
}

fn split_name_ext(base: &str, hint: &str) -> (String, String) {
    if let Some((s, e)) = base.rsplit_once('.') {
        if !s.is_empty() && !e.is_empty() && e.len() <= 10 && e.chars().all(|c| c.is_ascii_alphanumeric()) {
            return (clean_segment(s, 80), e.to_ascii_lowercase());
        }
    }
    let ext = if hint != "bin" { hint.to_owned() } else { String::new() };
    (clean_segment(base, 80), ext)
}

pub fn sanitize_upload_filename(raw: &str, mime: Option<&str>, decode_query: bool) -> String {
    let decoded = if decode_query { percent_decode_utf8(raw) } else { raw.to_owned() };
    let base = decoded.rsplit(['/', '\\']).next().unwrap_or("").trim().trim_start_matches('.');
    let hint = ext_for_mime(mime);
    let (stem, ext) = split_name_ext(base, hint);
    let stem = stem.trim_start_matches('.');
    if stem.is_empty() || stem.chars().all(|c| c == '_') { return format!("upload.{hint}"); }
    if ext.is_empty() { stem.to_owned() } else { format!("{stem}.{ext}") }
}

pub fn shell_quote_path(path: &str) -> String {
    let bare = |c: char| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '-' | '_' | ':');
    if !path.is_empty() && path.chars().all(bare) { path.to_owned() } else { format!("'{}'", path.replace('\'', "'\\''")) }
}

fn clean_prompt_char(c: char) -> Option<char> {
    if matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}') { return None; }
    if matches!(c, '\r' | '\n' | '\t') { return Some(' '); }
    (!c.is_control()).then_some(c)
}

pub fn sanitize_upload_prompt(raw: &str, max_bytes: usize, decode_query: bool) -> Result<Option<String>, &'static str> {
    let dec = if decode_query { percent_decode_utf8(raw) } else { raw.to_owned() };
    let clean: String = dec.chars().filter_map(clean_prompt_char).collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() { return Ok(None); }
    if trimmed.len() > max_bytes { return Err("upload prompt exceeds 16 KiB limit"); }
    Ok(Some(trimmed.to_owned()))
}

pub fn upload_dir() -> PathBuf {
    let rt = std::env::var("XDG_RUNTIME_DIR").ok();
    if let Some(dir) = rt.map(|s| PathBuf::from(s.trim())).filter(|p| p.is_absolute() && p.is_dir()) {
        return dir.join("akhterm-uploads");
    }
    state_dir().join("uploads")
}

fn prune_old_uploads(base_dir: &Path) {
    let Ok(rd) = fs::read_dir(base_dir) else { return };
    let mut files: Vec<(u128, PathBuf)> = rd.flatten().filter_map(|e| {
        let m = e.metadata().ok()?;
        let t = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
        m.is_file().then(|| (t, e.path()))
    }).collect();
    if files.len() < MAX_KEPT_UPLOADS { return; }
    files.sort_by_key(|(t, _)| *t);
    for (_, old) in files.iter().take(files.len() + 1 - MAX_KEPT_UPLOADS) { let _ = fs::remove_file(old); }
}

fn ensure_private_dir(base_dir: &Path) -> io::Result<()> {
    fs::create_dir_all(base_dir)?;
    let meta = fs::symlink_metadata(base_dir)?;
    let ok = !meta.file_type().is_symlink() && meta.is_dir() && meta.uid() == unsafe { libc_geteuid() };
    if !ok { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "unsafe upload directory")); }
    fs::set_permissions(base_dir, Permissions::from_mode(0o700))
}

pub fn save_uploaded_file(base_dir: &Path, safe_name: &str, data: &[u8]) -> io::Result<PathBuf> {
    ensure_private_dir(base_dir)?;
    prune_old_uploads(base_dir);
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let path = base_dir.join(format!("{ms}-{}-{safe_name}", UPLOAD_SEQ.fetch_add(1, Ordering::Relaxed)));
    let mut f = OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path)?;
    f.write_all(data)?;
    f.flush()?;
    Ok(path)
}
