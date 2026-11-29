use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

const SAMPLE_PR_JSON: &str = r#"{
    "number": 136,
    "title": "feat(git): PR & CI status pill",
    "url": "https://github.com/akhtyamovpavel/AkhTerm/pull/136",
    "state": "OPEN",
    "isDraft": false,
    "headRefName": "feature/136-pr-ci-pill",
    "statusCheckRollup": [
        {"name": "Build Debian", "status": "COMPLETED", "conclusion": "SUCCESS", "detailsUrl": ""},
        {"name": "Build Fedora RPM", "status": "COMPLETED", "conclusion": "FAILURE", "detailsUrl": "https://github.com/akhtyamovpavel/AkhTerm/actions/runs/111222/job/333444"},
        {"context": "lint/clippy", "state": "FAILURE", "targetUrl": "https://github.com/akhtyamovpavel/AkhTerm/actions/runs/111222/job/555666"},
        {"name": "Slow Suite", "status": "IN_PROGRESS", "conclusion": "", "detailsUrl": ""}
    ]
}"#;

#[test]
fn pollable_branch_filters_default_and_detached_branches() {
    for bad in ["", "main", "master", "HEAD", "bedf74f", "0123456789abcdef0123456789abcdef01234567"] {
        assert!(!is_pollable_branch(bad), "{bad}");
    }
    assert!(is_pollable_branch("feature/136-pr-ci-pill"));
    assert!(is_pollable_branch("fix/123-tail"));
}

#[test]
fn extracts_github_actions_run_and_job_ids_from_urls() {
    let url = "https://github.com/org/repo/actions/runs/123456789/job/987654321?pr=1";
    assert_eq!(extract_actions_run_job(url), (Some("123456789".into()), Some("987654321".into())));
    let run_only = "https://github.com/org/repo/actions/runs/555666";
    assert_eq!(extract_actions_run_job(run_only), (Some("555666".into()), None));
    assert_eq!(extract_actions_run_job("https://ci.example.com/build/42"), (None, None));
}

#[test]
fn parses_open_pr_with_passing_failing_and_pending_checks() {
    let pr = parse_gh_pr_view_json(SAMPLE_PR_JSON).expect("open PR parsed");
    assert_eq!((pr.number, pr.passed, pr.failed, pr.pending), (136, 1, 2, 1));
    assert_eq!(pr.pill_label(), "PR #136 ✗2");
    assert_eq!(pr.failed_checks[0].run_id.as_deref(), Some("111222"));
    assert_eq!(pr.failed_checks[0].job_id.as_deref(), Some("333444"));
    let pill = pr.to_pill_state(UiLocale::En);
    assert!(pill.tooltip.contains("Build Fedora RPM") && !pill.tooltip.contains("->"));
}

#[test]
fn ignores_closed_or_merged_prs_and_parses_pr_checks_fallback() {
    assert!(parse_gh_pr_view_json(r#"{"number": 99, "state": "MERGED", "title": "old"}"#).is_none());
    let checks = concat!(
        r#"[{"name": "deb", "bucket": "pass", "state": "pass", "link": ""},"#,
        r#"{"name": "rpm", "bucket": "fail", "state": "fail", "link": "https://github.com/a/b/actions/runs/77/job/88"},"#,
        r#"{"name": "fmt", "bucket": "pending", "state": "pending", "link": ""}]"#,
    );
    let parsed = parse_gh_pr_checks_json(checks);
    assert_eq!((parsed.len(), parsed[0].0, parsed[1].0, parsed[2].0), (3, CiStatusKind::Pass, CiStatusKind::Fail, CiStatusKind::Pending));
    assert_eq!(parsed[1].1.job_id.as_deref(), Some("88"));
}

#[test]
fn strips_ansi_sequences_and_tails_lines() {
    let noisy = "\x1b[31merror[E0425]\x1b[0m: missing\r\n\x1b]0;title\x07line2\nline3\n\n";
    assert_eq!(strip_ansi_and_tail_log(noisy, 2, 128), "line2\nline3");
    assert!(strip_ansi_and_tail_log(noisy, 10, 128).starts_with("error[E0425]: missing"));
}

#[test]
fn formats_bilingual_failed_ci_prompts_without_arrows() {
    let pr = PrCiInfo { number: 136, title: "feat(git): PR pill".into(), url: "https://github.com/a/b/pull/136".into(), failed: 1, ..PrCiInfo::default() };
    let check = FailedCheck { name: "cargo test".into(), run_id: Some("10".into()), job_id: Some("20".into()), details_url: "https://github.com/a/b/actions/runs/10/job/20".into() };
    for locale in [UiLocale::Ru, UiLocale::En] {
        let prompt = format_failed_ci_prompt(&pr, Some(&check), "line2\nline3", locale);
        assert!(prompt.contains("PR #136") && prompt.contains("cargo test") && prompt.contains("```text\nline2\nline3\n```"));
        assert!(!prompt.contains("->") && !prompt.contains('→') && !prompt.contains("=>"));
    }
}

#[test]
fn scheduler_stays_silent_when_disabled_and_respects_ttl_and_refresh() {
    let sched = PrCiScheduler::new(Duration::from_secs(60));
    let calls = AtomicUsize::new(0);
    sched.sync_targets(vec![("/repo".into(), "feature/x".into())]);
    let t0 = Instant::now();
    assert_eq!(sched.refresh_due_with(t0, |_, _| { calls.fetch_add(1, Ordering::Relaxed); None }), 0);
    sched.set_enabled(true);
    let pr = || Some(PrCiInfo { number: 42, passed: 2, ..PrCiInfo::default() });
    assert_eq!(sched.refresh_due_with(t0, |_, _| { calls.fetch_add(1, Ordering::Relaxed); pr() }), 1);
    assert_eq!(sched.lookup("/repo", "feature/x").map(|p| p.pill_label()), Some("PR #42 ✓".into()));
    assert_eq!(sched.refresh_due_with(t0 + Duration::from_secs(10), |_, _| { calls.fetch_add(1, Ordering::Relaxed); None }), 0);
    sched.request_refresh("/repo", "feature/x");
    assert_eq!(sched.refresh_due_with(t0 + Duration::from_secs(11), |_, _| { calls.fetch_add(1, Ordering::Relaxed); pr() }), 1);
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}

fn make_test_session(title: &str) -> crate::session::TermSession {
    use crate::proc_radar::ProcInfo;
    use crate::session::{SessionCategory, TermSession, WorkState};
    let cat = SessionCategory::Project;
    TermSession {
        id: 1, base_title: title.into(), profile_cwd: "/tmp".into(), title: title.into(),
        osc_title: String::new(), pinned_title: None, cwd: "/tmp".into(), category: cat,
        vte: std::ptr::null_mut(), scroll_wrap: std::ptr::null_mut(),
        panes: crate::split_pane::TabPanes::empty_for_test(),
        sidebar_row: crate::sidebar::SidebarRow::empty_for_test(cat),
        top_tab: crate::tab_strip::TabView::empty_for_test(cat),
        child_pid: 0, state: WorkState::Ready, unread: false, last_output: Instant::now(),
        work_started: Instant::now(), work_started_at: None, last_turn_secs: None,
        last_notified: None, proc_info: ProcInfo::default(),
        tab: crate::tabs::Tab::Local { profile: "work".into(), cwd: "/tmp".into() },
        remote_tmux: None, tmux_title_from_vte: false,
        telemetry: crate::telemetry::SessionTelemetry::default(),
        pane_registry: crate::pane_registry::PaneRegistry::default(),
    }
}

fn failing_pr_fixture() -> PrCiInfo {
    let check = FailedCheck {
        name: "deb".into(),
        run_id: Some("1".into()),
        job_id: Some("2".into()),
        details_url: String::new(),
    };
    PrCiInfo {
        number: 136, title: "PR CI Pill".into(), url: "https://example.com/pr/136".into(),
        failed: 1, failed_checks: vec![check], ..PrCiInfo::default()
    }
}

#[test]
fn headless_broadway_renders_sidebar_pr_pill_and_git_popover_ci_card() {
    crate::proc_radar::tests::with_headless_gtk(|| {
        let cb = crate::sidebar::SidebarRowHandlers { on_select: noop_click, on_press: noop_evt, on_motion: noop_evt, on_release: noop_evt };
        let parent = unsafe { crate::ffi::gtk_box_new(crate::ffi::GTK_ORIENTATION_VERTICAL, 0) };
        let row = crate::sidebar::Sidebar::new(parent, noop_click).append_tab_with_handlers(crate::session::SessionCategory::Project, 1, cb);
        let sess = make_test_session("tab-1");
        row.prepare_update(0, &sess, None, "", true).apply();
        assert_eq!(unsafe { crate::ffi::gtk_widget_get_visible(row.pr_pill_widget()) }, 0);
        let pr = failing_pr_fixture();
        row.prepare_update(0, &sess, None, "", true).with_pr_pill(Some(pr.to_pill_state(UiLocale::Ru))).apply();
        assert_eq!(unsafe { crate::ffi::gtk_widget_get_visible(row.pr_pill_widget()) }, 1);
        assert_eq!(unsafe { crate::ffi::gtk_style_context_has_class(crate::ffi::gtk_widget_get_style_context(row.pr_pill_widget()), c"sidebar-pr-fail".as_ptr()) }, 1);
        let pop_box = unsafe { crate::ffi::gtk_box_new(crate::ffi::GTK_ORIENTATION_VERTICAL, 4) };
        crate::pr_ci_ui::pack_pr_ci_card(pop_box, std::ptr::null_mut(), "/tmp", "feature/136-pr-ci-pill", Some(&pr), UiLocale::En);
    });
}

extern "C" fn noop_click(_w: *mut crate::ffi::GtkWidget, _d: *mut std::ffi::c_void) {}
extern "C" fn noop_evt(_w: *mut crate::ffi::GtkWidget, _e: *const crate::ffi::GdkEvent, _d: *mut std::ffi::c_void) -> std::ffi::c_int { 0 }

#[test]
fn pr_ci_modules_meet_grade_b_mi_gate() {
    for (name, src) in [("pr_ci.rs", include_str!("pr_ci.rs")), ("pr_ci_ui.rs", include_str!("pr_ci_ui.rs"))] {
        let (sloc, cc, mi) = crate::mi::compute_file_mi(src);
        assert!(mi >= 62.0, "{name} MI {mi:.2} < 62.0 (sloc={sloc}, cc={cc})");
    }
    let (_, _, test_mi) = crate::mi::compute_file_mi(include_str!("pr_ci_tests.rs"));
    assert!(test_mi >= 58.0, "pr_ci_tests.rs MI {test_mi:.2} < 58.0");
}
