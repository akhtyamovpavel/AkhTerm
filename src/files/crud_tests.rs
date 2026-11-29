use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::files::crud::{
    build_remote_delete_script, build_remote_mkdir_script, build_remote_rename_script,
    create_local_dir, delete_local_entry, is_protected_path, rename_local_entry, validate_entry_name,
};
use crate::files::rsync::{build_rsync_download_args, build_rsync_upload_args, is_rsync_enabled, set_rsync_enabled};
use crate::telemetry::mi::compute_file_mi;
use crate::telemetry::ssh_connection::SshRoute;

fn temp_dir(tag: &str) -> PathBuf {
    let ns = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("akhterm-crud-{tag}-{ns}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn local_crud_creates_renames_prevents_overwrite_and_deletes() {
    let root = temp_dir("local");
    let created = create_local_dir(&root, "docs").unwrap();
    assert!(created.is_dir());

    let renamed = rename_local_entry(&created, "notes").unwrap();
    assert!(renamed.is_dir() && !created.exists());

    let blocker = root.join("taken");
    fs::write(&blocker, "x").unwrap();
    assert!(rename_local_entry(&renamed, "taken").is_err(), "must not overwrite existing entry");

    delete_local_entry(&renamed).unwrap();
    delete_local_entry(&blocker).unwrap();
    assert!(!renamed.exists() && !blocker.exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn validates_names_and_protects_root_and_home() {
    assert!(validate_entry_name("").is_err());
    assert!(validate_entry_name("..").is_err());
    assert!(validate_entry_name("a/b").is_err());
    assert_eq!(validate_entry_name(" valid ").unwrap(), "valid");

    assert!(is_protected_path("/"));
    assert!(is_protected_path("~"));
    assert!(delete_local_entry(std::path::Path::new("/")).is_err());
    assert!(build_remote_delete_script("/").is_err());
    assert!(build_remote_rename_script("/", "x").is_err());
}

#[test]
fn builds_safe_remote_crud_and_rsync_commands() {
    let mk = build_remote_mkdir_script("/srv/data", "my dir").unwrap();
    assert!(mk.contains("mkdir --") && mk.contains("'my dir'"));
    let mv = build_remote_rename_script("/srv/data/old name", "new name").unwrap();
    assert!(mv.contains("mv --") && mv.contains("'new name'"));

    let route = SshRoute::for_host("gpu-box").unwrap();
    let up = build_rsync_upload_args(&route, std::path::Path::new("/tmp/a.txt"), "/srv/work").unwrap();
    assert!(up[0] == "-az" && up[1] == "-e" && up[2].contains("ssh") && up[4] == "gpu-box:/srv/work/");
    let dl = build_rsync_download_args(&route, "/srv/work/a.txt", std::path::Path::new("/tmp/a.txt")).unwrap();
    assert!(dl[3] == "gpu-box:/srv/work/a.txt" && dl[4] == "/tmp/a.txt");

    set_rsync_enabled(false);
    assert!(!is_rsync_enabled());
}

#[test]
fn overlay_scrolling_is_enabled_on_wrapped_vte_scroll() {
    crate::proc_radar::tests::with_headless_gtk(|| {
        let vte = unsafe { crate::ffi::vte_terminal_new() };
        let sw = crate::split_pane::wrap_vte_scroll(vte);
        assert_eq!(unsafe { crate::ffi::gtk_scrolled_window_get_overlay_scrolling(sw) }, 1);
        unsafe { crate::ffi::gtk_widget_destroy(sw) };
    });
}

#[test]
fn files_crud_modules_meet_grade_b_mi() {
    for path in ["src/files/crud.rs", "src/files/rsync.rs", "src/files/crud_ui.rs"] {
        let raw = fs::read_to_string(path).unwrap();
        let (sloc, cc, mi) = compute_file_mi(&raw);
        assert!(mi >= 60.0, "{path} MI {mi:.2} < 60.0 (SLOC={sloc}, CC={cc})");
    }
}
