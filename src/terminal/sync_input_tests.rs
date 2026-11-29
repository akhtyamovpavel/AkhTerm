use super::*;
use crate::app::app_tests::{cleanup_test_window, install_test_window};
use crate::proc_radar::tests::{pump_gtk_events, with_headless_gtk};
use crate::session::SessionCategory;
use crate::tabs::Tab;
use crate::{app_state, session_ops};

#[test]
fn matches_ctrl_shift_i_across_latin_cyrillic_and_keycode() {
    let cs = GDK_CONTROL_MASK | GDK_SHIFT_MASK;
    assert!(is_sync_input_shortcut(u32::from(b'I'), cs, 0));
    assert!(is_sync_input_shortcut(0x06db, cs, 0));
    assert!(is_sync_input_shortcut(0, cs, 31));
    assert!(!is_sync_input_shortcut(u32::from(b'I'), GDK_CONTROL_MASK, 31));
    assert!(!is_sync_input_shortcut(u32::from(b'I'), cs | GDK_MOD1_MASK, 31));
    assert!(!is_sync_input_shortcut(u32::from(b'T'), cs, 28));
}

#[test]
fn headless_broadway_toggles_sync_input_mirrors_commit_and_styles_header() {
    with_headless_gtk(|| {
        let (win, _) = install_test_window();
        let sid = session_ops::add_tab("Sync", "", "/tmp", SessionCategory::Project, &["cat"], Tab::local("shell"));
        toggle_for_active();
        assert!(!is_session_synced(sid), "single pane tab must not enable sync");

        let (vte1, _pid) = app_state::with_app(|a| (a.sessions[0].vte, a.sessions[0].child_pid)).unwrap();
        session_ops::split_pane_in_session(Some(sid), vte1, GTK_ORIENTATION_HORIZONTAL);
        pump_gtk_events();
        let siblings = sibling_vtes_for(vte1);
        assert_eq!(siblings.len(), 1);
        let vte2 = siblings[0];

        toggle_for_active();
        assert!(is_session_synced(sid) && is_vte_synced(vte1 as usize) && is_vte_synced(vte2 as usize));

        let bar = unsafe { gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0) };
        let container = unsafe { gtk_box_new(GTK_ORIENTATION_VERTICAL, 0) };
        let lbl = unsafe { gtk_label_new(c"shell".as_ptr()) };
        decorate_pane_header(container, bar, lbl, vte1 as usize);
        assert!(has_class(bar, "pane-header-sync") && has_class(container, "sync-input-frame"));
        let txt = unsafe { CStr::from_ptr(gtk_label_get_text(lbl as *mut GtkLabel)).to_string_lossy().into_owned() };
        assert!(txt.contains("SYNC"));

        let payload = c"sync-hello";
        on_vte_commit(vte1, payload.as_ptr(), 10, ptr::null_mut());
        pump_gtk_events();

        toggle_for_active();
        assert!(!is_session_synced(sid) && !is_vte_synced(vte1 as usize));
        cleanup_test_window(win, &[sid]);
    });
}

#[test]
fn sync_input_modules_meet_grade_b_mi_gate() {
    let (_, _, mi) = crate::mi::compute_file_mi(include_str!("sync_input.rs"));
    let (_, _, test_mi) = crate::mi::compute_file_mi(include_str!("sync_input_tests.rs"));
    assert!(mi >= 62.0, "sync_input.rs MI {mi:.2} < 62.0");
    assert!(test_mi >= 58.0, "sync_input_tests.rs MI {test_mi:.2} < 58.0");
}
