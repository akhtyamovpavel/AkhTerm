use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

static SETUP_SEQ: AtomicU32 = AtomicU32::new(1);

fn run_git_ok(cwd: &Path, args: &[&str]) {
    let out = Command::new("git").arg("-C").arg(cwd).args(args).stdin(Stdio::null()).output().unwrap();
    assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
}

fn temp_wt_repo(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let seq = SETUP_SEQ.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!("akhterm_wtsetup_{tag}_{}_{}", std::process::id(), seq));
    let (primary, wt) = (base.join("репо"), base.join("репо-wt-1"));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&primary).unwrap();
    run_git_ok(&primary, &["init", "-b", "main"]);
    run_git_ok(&primary, &["config", "user.name", "Test"]);
    run_git_ok(&primary, &["config", "user.email", "test@example.com"]);
    run_git_ok(&primary, &["config", "commit.gpgsign", "false"]);
    fs::write(primary.join("README.md"), "base\n").unwrap();
    run_git_ok(&primary, &["add", "."]);
    run_git_ok(&primary, &["commit", "-m", "init"]);
    run_git_ok(&primary, &["worktree", "add", "-b", "wt/codex-task", wt.to_str().unwrap()]);
    (base, primary, wt)
}

#[test]
fn runs_optional_worktree_setup_script_with_env_vars() {
    let (base, primary, wt) = temp_wt_repo("hook");
    assert_eq!(run_worktree_setup(&primary, &wt, "wt/codex-task"), Ok(None));
    let script = primary.join(WORKTREE_SETUP_REL);
    fs::create_dir_all(script.parent().unwrap()).unwrap();
    fs::write(&script, "#!/bin/sh\necho \"ok $AKHTERM_WORKTREE_BRANCH\"\nprintf '%s' \"$AKHTERM_PRIMARY_REPO\" > .setup-env\n").unwrap();
    let res = run_worktree_setup(&primary, &wt, "wt/codex-task").unwrap();
    assert_eq!(res.as_ref().unwrap().stdout_line.as_deref(), Some("ok wt/codex-task"));
    assert_eq!(format_setup_status(&Ok(res), UiLocale::En).as_deref(), Some("setup OK"));
    assert!(fs::read_to_string(wt.join(".setup-env")).unwrap().contains("репо"));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn reports_worktree_setup_failure_and_timeout() {
    let (base, primary, wt) = temp_wt_repo("err");
    let script = primary.join(WORKTREE_SETUP_REL);
    fs::create_dir_all(script.parent().unwrap()).unwrap();
    fs::write(&script, "#!/bin/sh\necho boom >&2\nexit 7\n").unwrap();
    let err = run_worktree_setup(&primary, &wt, "wt/codex-task").unwrap_err();
    assert!(err.contains("boom"));
    fs::write(&script, "#!/bin/sh\nsleep 2\n").unwrap();
    let timeout_err = run_worktree_setup_with_timeout(&primary, &wt, "wt/codex-task", Duration::from_millis(120)).unwrap_err();
    assert!(timeout_err.contains("timed out"));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn detects_clean_unused_linked_worktree_and_skips_dirty_or_in_use_or_primary() {
    let (base, primary, wt) = temp_wt_repo("prune");
    assert!(inspect_clean_worktree_candidate(&primary, &[]).is_none());
    assert!(inspect_clean_worktree_candidate(&wt, &[wt.to_string_lossy().into_owned()]).is_none());
    let clean = inspect_clean_worktree_candidate(&wt, &[primary.to_string_lossy().into_owned()]).expect("clean");
    assert_eq!((clean.branch, clean.is_merged), ("wt/codex-task".to_owned(), true));
    fs::write(wt.join("dirty.txt"), "wip\n").unwrap();
    assert!(inspect_clean_worktree_candidate(&wt, &[]).is_none());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn headless_broadway_renders_prune_prompt_dialog_and_keep_closes_it() {
    crate::proc_radar::tests::with_headless_gtk(|| {
        let parent = unsafe { gtk_window_new(GTK_WINDOW_TOPLEVEL) };
        let cand = CleanWorktreeCandidate {
            wt_root: PathBuf::from("/tmp/demo-wt"), main_repo: PathBuf::from("/tmp/demo"),
            branch: "wt/claude-radar".to_owned(), is_merged: true,
        };
        assert!(!show_prune_prompt_dialog(parent, cand).is_null());
        on_prune_keep_clicked(ptr::null_mut(), ptr::null_mut());
        while unsafe { gtk_events_pending() } != 0 {
            unsafe { gtk_main_iteration_do(0) };
        }
        PRUNE_PROMPT_WIN.with(|cell| assert!(cell.get().is_null()));
        unsafe { gtk_widget_destroy(parent) };
    });
}

#[test]
fn worktree_setup_maintains_grade_b_mi_gate() {
    let src = include_str!("worktree_setup.rs");
    let (sloc, cc, mi) = crate::mi::compute_file_mi(src);
    assert!(mi >= 62.0, "worktree_setup.rs MI {mi:.2} < 62.0 (sloc={sloc}, cc={cc})");
}
