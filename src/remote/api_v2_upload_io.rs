//! Filename sanitization, shell quoting, and 0700/0600 temporary storage for uploads.

use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static UPLOAD_SEQ: AtomicU64 = AtomicU64::new(1);

const MIME_EXTS: &[(&str, &str)] = &[
    ("image/jpeg", "jpg"), ("image/jpg", "jpg"), ("image/png", "png"), ("image/webp", "webp"),
    ("image/gif", "gif"), ("image/heic", "heic"), ("image/heif", "heif"),
    ("application/pdf", "pdf"), ("text/plain", "txt"), ("application/json", "json"),
];

extern "C" {
    #[link_name = "geteuid"]
    fn libc_geteuid() -> u32;
}

fn hex_at(raw: &str, idx: usize) -> Option<u8> {
    raw.as_bytes().get(idx).filter(|&&b| b == b'%')?;
    u8::from_str_radix(raw.get(idx + 1..idx + 3)?, 16).ok()
}

pub fn percent_decode_utf8(raw: &str) -> String {
    let (b, mut out, mut i) = (raw.as_bytes(), Vec::with_capacity(raw.len()), 0);
    while i < b.len() {
        match hex_at(raw, i) {
            Some(v) => { out.push(v); i += 3; }
            None => { out.push(if b[i] == b'+' { b' ' } else { b[i] }); i += 1; }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn ext_for_mime(mime: Option<&str>) -> &'static str {
    let key = mime.unwrap_or("").split(';').next().unwrap_or("").trim();
    MIME_EXTS.iter().find(|(m, _)| m.eq_ignore_ascii_case(key)).map_or("bin", |(_, e)| *e)
}

fn safe_char(c: char) -> char {
    if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }
}

pub fn sanitize_upload_filename(raw: &str, mime: Option<&str>) -> String {
    let dec = percent_decode_utf8(raw);
    let base = dec.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let clean: String = base.chars().filter(|c| !c.is_control()).map(safe_char).take(96).collect();
    let mut clean = clean.trim_start_matches('.').to_owned();
    let ext = ext_for_mime(mime);
    if clean.is_empty() || clean.chars().all(|c| c == '_') { return format!("upload.{ext}"); }
    if !clean.contains('.') && ext != "bin" { clean.push('.'); clean.push_str(ext); }
    clean
}

fn is_bare_shell(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '-' | '_' | ':' | '~')
}

pub fn shell_quote_path(path: &str) -> String {
    if !path.is_empty() && path.chars().all(is_bare_shell) {
        path.to_owned()
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    }
}

pub fn upload_dir() -> PathBuf {
    std::env::temp_dir().join(format!("akhterm-uploads-{}", unsafe { libc_geteuid() }))
}

pub fn save_uploaded_file(base_dir: &Path, safe_name: &str, data: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(base_dir)?;
    let _ = fs::set_permissions(base_dir, Permissions::from_mode(0o700));
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let path = base_dir.join(format!("{ms}-{}-{safe_name}", UPLOAD_SEQ.fetch_add(1, Ordering::Relaxed)));
    let mut f = OpenOptions::new().create_new(true).write(true).mode(0o600).open(&path)?;
    f.write_all(data)?;
    f.flush()?;
    Ok(path)
}
