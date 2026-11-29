use super::*;
use crate::osc_parser::OscStreamParser;

#[test]
fn parses_osc9_progress_variants_and_plain_notifications() {
    assert_eq!(parse_osc9_payload("4;1;42"), Some(OscEvent::Progress(OscProgress { state: ProgressState::Normal, percent: Some(42) })));
    assert_eq!(parse_osc9_payload("4;2;150"), Some(OscEvent::Progress(OscProgress { state: ProgressState::Error, percent: Some(100) })));
    assert_eq!(parse_osc9_payload("4;3"), Some(OscEvent::Progress(OscProgress { state: ProgressState::Indeterminate, percent: None })));
    assert_eq!(parse_osc9_payload("4;4;70"), Some(OscEvent::Progress(OscProgress { state: ProgressState::Paused, percent: Some(70) })));
    assert_eq!(parse_osc9_payload("4;0"), Some(OscEvent::Progress(OscProgress { state: ProgressState::Hidden, percent: None })));
    assert_eq!(parse_osc9_payload("Build finished"), Some(OscEvent::Notify(OscNotification { title: "AkhTerm".into(), body: "Build finished".into(), urgency: 1 })));
}

#[test]
fn parses_osc777_and_osc99_single_and_multichunk_base64() {
    assert_eq!(parse_osc777_payload("notify;Cargo;All tests passed"), Some(OscEvent::Notify(OscNotification { title: "Cargo".into(), body: "All tests passed".into(), urgency: 1 })));
    assert!(parse_osc777_payload("other;x;y").is_none());

    let mut asm = Osc99Assembler::default();
    assert!(parse_osc99_payload("i=job1:d=0:p=title;Сборка", &mut asm).is_none());
    let done = parse_osc99_payload("i=job1:d=1:p=body:u=2:e=1;R29vZCBidWlsZA==", &mut asm).expect("final chunk");
    assert_eq!(done, OscEvent::Notify(OscNotification { title: "Сборка".into(), body: "Good build".into(), urgency: 2 }));
}

#[test]
fn osc_stream_parser_routes_osc9_osc99_and_osc777_across_chunk_splits() {
    let mut p = OscStreamParser::new();
    let (mut out, mut events) = (Vec::new(), Vec::new());
    let stream = "hello\x1b]9;4;1;65\x07\x1b]777;notify;Test;Ok\x1b\\\x1b]99;i=a:d=1:p=title;Hi\x07мир".as_bytes();
    for ch in stream.chunks(5) {
        p.feed(ch, &mut out, &mut events);
    }
    assert_eq!(String::from_utf8(out).unwrap(), "helloмир");
    assert_eq!(events.len(), 3);
    assert!(matches!(events[0], OscEvent::Progress(OscProgress { state: ProgressState::Normal, percent: Some(65) })));
    assert!(matches!(events[1], OscEvent::Notify(ref n) if n.title == "Test" && n.body == "Ok"));
    assert!(matches!(events[2], OscEvent::Notify(ref n) if n.title == "Hi"));
}

#[test]
fn tracks_per_pane_and_session_progress_and_builds_unity_launcher_args() {
    let (v1, v2) = (9001usize, 9002usize);
    set_pane_progress(v1, OscProgress { state: ProgressState::Normal, percent: Some(42) });
    set_pane_progress(v2, OscProgress { state: ProgressState::Error, percent: Some(90) });
    assert_eq!(session_progress(&[v1, v2]), Some(OscProgress { state: ProgressState::Error, percent: Some(90) }));
    clear_pane_progress(v2);
    assert_eq!(session_progress(&[v1, v2]), Some(OscProgress { state: ProgressState::Normal, percent: Some(42) }));
    let args = build_unity_launcher_args(pane_progress(v1));
    assert!(args.contains(&"com.canonical.Unity.LauncherEntry.Update".into()));
    assert!(args.iter().any(|a| a.contains("'progress': <0.42>") && a.contains("'progress-visible': <true>")));
    clear_pane_progress(v1);
    assert!(build_unity_launcher_args(None).iter().any(|a| a.contains("'progress-visible': <false>")));
}

#[test]
fn headless_broadway_applies_tab_and_pane_header_progress_bars() {
    crate::proc_radar::tests::with_headless_gtk(|| unsafe {
        let win = gtk_window_new(GTK_WINDOW_TOPLEVEL);
        let root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
        let bar = gtk_progress_bar_new();
        gtk_container_add(win, root);
        gtk_box_pack_start(root, bar, 0, 1, 0);
        apply_progress_bar(bar, Some(OscProgress { state: ProgressState::Normal, percent: Some(50) }));
        assert_eq!(gtk_widget_get_visible(bar), 1);
        assert_eq!(gtk_style_context_has_class(gtk_widget_get_style_context(bar), c"osc-progress-normal".as_ptr()), 1);
        apply_progress_bar(bar, Some(OscProgress { state: ProgressState::Error, percent: Some(80) }));
        assert_eq!(gtk_style_context_has_class(gtk_widget_get_style_context(bar), c"osc-progress-error".as_ptr()), 1);
        apply_progress_bar(bar, Some(OscProgress { state: ProgressState::Hidden, percent: None }));
        assert_eq!(gtk_widget_get_visible(bar), 0);
        gtk_widget_destroy(win);
        crate::proc_radar::tests::pump_gtk_events();
    });
}

#[test]
fn osc_ext_modules_meet_grade_b_mi_gate() {
    let (sloc, cc, mi) = crate::mi::compute_file_mi(include_str!("osc_ext.rs"));
    assert!(mi >= 62.0, "osc_ext.rs MI {mi:.2} < 62.0 (sloc={sloc}, cc={cc})");
    let (_, _, t_mi) = crate::mi::compute_file_mi(include_str!("osc_ext_tests.rs"));
    assert!(t_mi >= 58.0, "osc_ext_tests.rs MI {t_mi:.2} < 58.0");
}
