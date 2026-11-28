//! Headless GTK integration test for dynamic SSH detection and reconnect UI.

use std::{ptr, thread, time::Duration};

use super::{cleanup_test_window, install_test_window, temp_test_path, wait_captured_output};
use crate::app_state::{self, APP};
use crate::ffi::{gtk_box_pack_start, gtk_button_new, gtk_widget_get_parent, gtk_widget_get_sensitive, gtk_widget_show_all, GtkWidget};
use crate::proc_radar::tests::pump_gtk_events;
use crate::{file_drop, pane_actions, session::SessionCategory, session_ops, tabs::Tab, topbar};

fn poll_dynamic_ssh_pid(expected_host: &str) -> Option<i32> {
    app_state::with_app_mut(|app| {
        let s = &mut app.sessions[0];
        session_ops::sync_session_proc(s, None);
        (s.proc_info.ssh_host == expected_host && s.proc_info.ssh_pid > 0).then_some(s.proc_info.ssh_pid)
    })
    .flatten()
}

fn wait_for_dynamic_ssh_pid(expected_host: &str) -> i32 {
    for _ in 0..80 {
        pump_gtk_events();
        if let Some(pid) = poll_dynamic_ssh_pid(expected_host) {
            return pid;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("dynamic ssh {expected_host} was not detected");
}

fn assert_dynamic_reconnect_ui(sid: usize, active: bool) {
    topbar::refresh_ui();
    let sensitive = app_state::with_app(|app| unsafe { gtk_widget_get_sensitive(app.reconnect_btn) != 0 }).unwrap_or(false);
    let menu_remote = pane_actions::build_tab_menu_spec(ptr::null_mut(), sid).unwrap().is_remote;
    assert_eq!(sensitive, active);
    assert_eq!(menu_remote, active);
}

fn attach_reconnect_btn() {
    let reconnect_btn = unsafe { gtk_button_new() };
    APP.with(|cell| {
        let mut guard = cell.borrow_mut();
        let app = guard.as_mut().unwrap();
        unsafe { gtk_box_pack_start(gtk_widget_get_parent(app.split_vert_btn), reconnect_btn, 0, 0, 0) };
        app.reconnect_btn = reconnect_btn;
    });
}

fn install_reconnect_window() -> (*mut GtkWidget, usize, *mut GtkWidget) {
    let (win, _) = install_test_window();
    attach_reconnect_btn();
    let sid = session_ops::add_tab("Shell", "", "/tmp", SessionCategory::Project, &["bash", "--noprofile", "--norc", "-i"], Tab::local("shell"));
    let vte = app_state::with_app(|app| app.sessions[0].vte).unwrap();
    unsafe { gtk_widget_show_all(win) };
    (win, sid, vte)
}

fn spawn_fake_dynamic_ssh(vte: *mut GtkWidget, out_file: &std::path::Path) {
    let setup = format!("ssh() {{ printf '%s\\n' \"$*\" > '{}'; }}\n", out_file.display());
    file_drop::feed_vte_text(vte, &setup, false);
    file_drop::feed_vte_text(vte, "bash -c 'exec -a ssh bash -c \"sleep 30; :\" -p 2222 user@prod-01'\n", false);
}

pub(crate) fn verify_dynamic_ssh_reconnect_flow() {
    let out_file = temp_test_path("akhterm_dyn_reconn");
    let (win, sid, vte) = install_reconnect_window();
    assert_dynamic_reconnect_ui(sid, false);
    spawn_fake_dynamic_ssh(vte, &out_file);
    let _ssh_pid = wait_for_dynamic_ssh_pid("user@prod-01");
    assert_dynamic_reconnect_ui(sid, true);
    session_ops::reconnect_session(sid);
    let captured = wait_captured_output(&out_file, "user@prod-01");
    assert!(captured.contains("-p 2222 user@prod-01"), "unexpected reconnect cmd: {captured:?}");
    let _ = std::fs::remove_file(&out_file);
    cleanup_test_window(win, &[sid]);
}
