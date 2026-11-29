use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

use super::*;

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_owned).collect()
}

#[test]
fn disabled_by_default_preserves_legacy_control_flags() {
    assert!(!is_enabled());
    assert_eq!(interactive_mux_args("devbox"), vec!["-oControlPath=none"]);
    assert_eq!(route_mux_args(&words("-- devbox"), Path::new("/tmp")), vec!["-oControlMaster=no"]);
    assert!(host_probe_mux_args("devbox").is_empty());
}

#[test]
fn canonical_key_matches_client_and_isolates_ports_and_keys() {
    let dir = Path::new("/tmp/akhterm-mux-1000");
    let base = socket_path_in(dir, &words("-- devbox"), Some(Path::new("/a"))).unwrap();
    let client_args = words("-o ConnectTimeout=10 -o ServerAliveInterval=15 -o ControlMaster=auto -o ControlPath=/run/user/1000/akhterm/ssh-mux/m-deadbeef.sock -- devbox");
    assert_eq!(base, socket_path_in(dir, &client_args, Some(Path::new("/b"))).unwrap());
    let alt_port = socket_path_in(dir, &words("-p 2222 -- devbox"), None).unwrap();
    assert_eq!(alt_port, socket_path_in(dir, &words("-p2222 -- devbox"), None).unwrap());
    assert_ne!(alt_port, base);
}

#[test]
fn canonical_key_isolates_identities_and_relative_cwds() {
    let dir = Path::new("/tmp/akhterm-mux-1000");
    assert_ne!(
        socket_path_in(dir, &words("-i /keys/a -- devbox"), None).unwrap(),
        socket_path_in(dir, &words("-i /keys/b -- devbox"), None).unwrap(),
    );
    assert_ne!(
        socket_path_in(dir, &words("-i keys/id -- devbox"), Some(Path::new("/d1"))).unwrap(),
        socket_path_in(dir, &words("-i keys/id -- devbox"), Some(Path::new("/d2"))).unwrap(),
    );
}

#[test]
fn respects_user_custom_control_path_and_enforces_sun_len_cap() {
    let dir = Path::new("/tmp/akhterm-mux-1000");
    let custom = words("-S /tmp/my-custom.sock -- devbox");
    assert!(has_custom_control_path(&custom));
    let args = mux_args_for_route_with(true, Some(dir), &custom, None, false);
    assert_eq!(args, vec!["-oControlMaster=auto", "-oControlPersist=120s"]);

    let long_runtime = PathBuf::from(format!("/run/user/1000/{}", "nested_segment_".repeat(8)));
    let resolved = resolve_mux_dir_with(Some(&long_runtime), 1000);
    assert_eq!(resolved, PathBuf::from("/tmp/akhterm-mux-1000"));
    let long_host = format!("{}.example.com", "sub.".repeat(50));
    let sock = socket_path_in(&resolved, &["--".into(), long_host], None).unwrap();
    assert!(sock.as_os_str().len() <= 88);
}

#[test]
fn ensure_mux_dir_enforces_0700_and_rejects_symlinks() {
    let root = std::env::temp_dir().join(format!("akhterm_mux_sec_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let mux = root.join("mux");
    fs::create_dir(&mux).unwrap();
    fs::set_permissions(&mux, Permissions::from_mode(0o755)).unwrap();

    let uid = crate::ctl_socket::current_uid();
    ensure_mux_dir_at(&mux, uid).unwrap();
    assert_eq!(fs::symlink_metadata(&mux).unwrap().permissions().mode() & 0o777, 0o700);

    let sym = root.join("sym");
    std::os::unix::fs::symlink(&mux, &sym).unwrap();
    assert!(ensure_mux_dir_at(&sym, uid).is_err());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cleans_dead_sockets_and_allows_per_host_opt_in() {
    let host = "akhterm-mux-unit-host.invalid";
    set_hosts(&[host.to_owned()]);
    assert!(is_enabled_for_host(host));
    assert!(interactive_mux_args(host).iter().any(|a| a == "-oControlMaster=auto"));
    set_hosts(&[]);
    assert!(!is_enabled_for_host(host));

    let root = std::env::temp_dir().join(format!("akhterm_mux_clean_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    ensure_mux_dir_at(&root, crate::ctl_socket::current_uid()).unwrap();
    let sock = socket_path_in(&root, &["--".into(), host.into()], None).unwrap();
    drop(UnixListener::bind(&sock).unwrap());
    assert!(prune_stale_socket_at(&sock, &root));
    assert!(!sock.exists());
    drop(UnixListener::bind(&sock).unwrap());
    assert_eq!(cleanup_masters_in(&root), 1);
    assert!(!sock.exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn ssh_mux_meets_maintainability_index_gate() {
    let (_, _, mi) = crate::mi::compute_file_mi(include_str!("ssh_mux.rs"));
    assert!(mi >= 62.0, "ssh_mux.rs MI {mi:.2} < 62.0");
}
