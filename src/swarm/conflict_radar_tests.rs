use super::*;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

static TEST_SEQ: AtomicU32 = AtomicU32::new(1);

fn run_git_ok(cwd: &Path, args: &[&str]) {
    let out = Command::new("git").arg("-C").arg(cwd).args(args).stdin(Stdio::null()).output().unwrap();
    assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
}

fn temp_repo_pair(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!("akhterm_conflict_{tag}_{}_{}", std::process::id(), seq));
    let (main_repo, wt_repo) = (base.join("проект"), base.join("проект-wt-1"));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&main_repo).unwrap();
    run_git_ok(&main_repo, &["init", "-b", "main"]);
    run_git_ok(&main_repo, &["config", "user.name", "Test"]);
    run_git_ok(&main_repo, &["config", "user.email", "test@example.com"]);
    run_git_ok(&main_repo, &["config", "commit.gpgsign", "false"]);
    fs::write(main_repo.join("Cargo.lock"), "v1\n").unwrap();
    run_git_ok(&main_repo, &["add", "."]);
    run_git_ok(&main_repo, &["commit", "-m", "init"]);
    run_git_ok(&main_repo, &["worktree", "add", "-b", "wt/codex-a", wt_repo.to_str().unwrap()]);
    (base, main_repo, wt_repo)
}

fn snap(sid: usize, pane_id: u64, agent: &str, wt: &str, branch: &str, files: &[&str]) -> PaneFileSnapshot {
    PaneFileSnapshot {
        sid, pane_id, agent: agent.to_owned(), repo_family: "/repo".to_owned(),
        worktree_root: wt.to_owned(), branch: branch.to_owned(), is_linked_worktree: wt != "/repo",
        files: files.iter().map(|s| (*s).to_owned()).collect(),
    }
}

#[test]
fn lockfile_matcher_identifies_package_and_index_locks() {
    assert!(is_lockfile_path("Cargo.lock"));
    assert!(is_lockfile_path("frontend/package-lock.json"));
    assert!(is_lockfile_path("pnpm-lock.yaml"));
    assert!(is_lockfile_path("uv.lock"));
    assert!(is_lockfile_path(".git/index.lock"));
    assert!(!is_lockfile_path("src/main.rs"));
    assert!(!is_lockfile_path("Cargo.toml"));
}

#[test]
fn detects_cross_worktree_overlap_lockfile_contention_and_ignores_single_shell_pairs() {
    let snaps = vec![
        snap(1, 10, "claude", "/repo", "main", &["src/auth.rs", "Cargo.lock"]),
        snap(2, 20, "codex", "/repo-wt-1", "wt/codex", &["./src/auth.rs", "Cargo.lock", "src/only_b.rs"]),
        snap(3, 30, "shell", "/repo-solo", "feat/x", &["src/solo.rs"]),
        snap(4, 40, "claude", "/repo-solo", "feat/x", &["src/solo.rs"]),
    ];
    let report = detect_conflicts(&snaps, &[("/repo".to_owned(), true)]);
    assert_eq!((report.total_count(), report.index_lock_count(), report.lockfile_count()), (3, 1, 1));
    assert_eq!(report.conflicts[0].severity, ConflictSeverity::GitIndexLock);
    assert_eq!(report.conflicts[1].file_path, "Cargo.lock");
    assert_eq!(report.conflicts[2].file_path, "src/auth.rs");
}

#[test]
fn bilingual_banner_and_card_warnings_have_no_text_arrows() {
    let snaps = vec![
        snap(1, 10, "claude", "/repo", "main", &["src/auth.rs", "Cargo.lock"]),
        snap(2, 20, "codex", "/repo-wt-1", "wt/codex", &["src/auth.rs", "Cargo.lock"]),
    ];
    let report = detect_conflicts(&snaps, &[]);
    for locale in [UiLocale::Ru, UiLocale::En] {
        let banner = report.format_banner_text(locale).unwrap();
        let card = report.format_card_warning(1, 10, locale).unwrap();
        assert!(!banner.contains("->") && !banner.contains('→') && !banner.contains("=>"));
        assert!(!card.contains("->") && !card.contains('→') && !card.contains("=>"));
    }
}

#[test]
fn resolves_real_worktree_common_dir_and_git_index_lock() {
    let (base, main_repo, wt_repo) = temp_repo_pair("gitdirs");
    let (fam_main, git_main, common_main) = resolve_git_dirs(&main_repo).expect("main git dirs");
    let (fam_wt, git_wt, common_wt) = resolve_git_dirs(&wt_repo).expect("wt git dirs");
    assert_eq!(fam_main, fam_wt);
    assert_eq!(common_main, common_wt);
    assert!(!has_git_index_lock(&git_main, &common_main));
    fs::write(git_wt.join("index.lock"), "").unwrap();
    assert!(has_git_index_lock(&git_wt, &common_wt));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn headless_broadway_renders_conflict_banner_and_topbar_conflict_class() {
    crate::proc_radar::tests::with_headless_gtk(|| {
        let report = detect_conflicts(&[
            snap(1, 10, "claude", "/repo", "main", &["src/lib.rs"]),
            snap(2, 20, "codex", "/repo-wt", "wt/codex", &["src/lib.rs"]),
        ], &[]);
        let mut cards = vec![SwarmCardSpec {
            sid: 1, pane_id: 10, vte: std::ptr::null_mut(), agent: "claude".into(),
            repo_name: "repo".into(), branch_badge: "main".into(), is_worktree: false,
            state: crate::session::WorkState::Working, elapsed_secs: Some(5),
            context_badge: None, cost_usd: None, activity_line: None,
            preview_lines: Vec::new(), approval_id: None, approval_line: None, conflict_summary: None,
        }];
        annotate_swarm_cards(&mut cards, &report, UiLocale::Ru);
        let cb = crate::swarm_view::SwarmCallbacks::default();
        let view = crate::swarm_view::SwarmView::new(cb.clone(), UiLocale::Ru);
        view.update_cards_with_conflicts(&cards, &report, UiLocale::Ru);
        assert_eq!(view.card_count(), 1);
        let btn = unsafe { gtk_button_new_with_label(c"Swarm".as_ptr()) };
        crate::swarm_view::SwarmPopover::sync_topbar_button_with_conflicts(btn, &cards, report.total_count(), UiLocale::En);
        assert_eq!(unsafe { gtk_style_context_has_class(gtk_widget_get_style_context(btn), c"btn-conflict".as_ptr()) }, 1);
        let pop = crate::swarm_view::SwarmPopover::new(btn, cb, UiLocale::En);
        pop.update_cards_with_conflicts(&cards, &report, UiLocale::En);
        assert_eq!(pop.row_count(), 2);
    });
}

#[test]
fn conflict_radar_maintains_grade_b_mi_gate() {
    let src = include_str!("conflict_radar.rs");
    let (sloc, cc, mi) = crate::mi::compute_file_mi(src);
    assert!(mi >= 62.0, "conflict_radar.rs MI {mi:.2} < 62.0 (sloc={sloc}, cc={cc})");
}
