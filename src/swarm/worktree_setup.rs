//! Optional `.akhterm/worktree-setup.sh` bootstrap and clean-worktree prune prompt on tab close.

use crate::ffi::*;
use crate::git_status::remove_clean_worktree;
use crate::git_wt::{detect_git_repo, resolve_primary_worktree_root};
use crate::i18n::{current_locale, UiLocale};
use crate::{app_state, connect_click, paths::shorten_home};
use std::cell::Cell;
use std::ffi::{c_int, c_void, CString};
use std::{fs, io::Read, path::{Path, PathBuf}, process::{Child, Command, Stdio}, ptr, thread, time::{Duration, Instant}};

pub const WORKTREE_SETUP_REL: &str = ".akhterm/worktree-setup.sh";

pub fn find_worktree_setup_script(primary_root: &Path, wt_path: &Path) -> Option<PathBuf> {
    let in_primary = primary_root.join(WORKTREE_SETUP_REL);
    if in_primary.is_file() {
        return Some(in_primary);
    }
    let in_wt = wt_path.join(WORKTREE_SETUP_REL);
    in_wt.is_file().then_some(in_wt)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeSetupOutcome {
    pub script: PathBuf,
    pub stdout_line: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanWorktreeCandidate {
    pub wt_root: PathBuf,
    pub main_repo: PathBuf,
    pub branch: String,
    pub is_merged: bool,
}

fn spawn_setup_child(script: &Path, primary: &Path, wt_path: &Path, branch: &str) -> Result<Child, String> {
    let mut cmd = Command::new("sh");
    cmd.arg(script).current_dir(wt_path);
    cmd.envs([("AKHTERM_WORKTREE_PATH", wt_path.as_os_str()), ("AKHTERM_PRIMARY_REPO", primary.as_os_str())]);
    cmd.env("AKHTERM_WORKTREE_BRANCH", branch).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.spawn().map_err(|e| format!("worktree-setup.sh spawn error: {e}"))
}

fn first_nonempty_line(mut pipe: Option<impl Read>) -> String {
    let mut text = String::new();
    if let Some(ref mut reader) = pipe {
        let _ = reader.read_to_string(&mut text);
    }
    text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_owned()
}

fn kill_timed_out(child: &mut Child, timeout: Duration) -> String {
    let _ = child.kill();
    let _ = child.wait();
    format!("worktree-setup.sh timed out after {}s", timeout.as_secs().max(1))
}

fn wait_child_bounded(child: &mut Child, timeout: Duration) -> Result<bool, String> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.success()),
            Ok(None) if start.elapsed() >= timeout => return Err(kill_timed_out(child, timeout)),
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(format!("worktree-setup.sh wait error: {e}")),
        }
    }
}

pub fn run_worktree_setup_with_timeout(
    primary_root: &Path, wt_path: &Path, branch: &str, timeout: Duration,
) -> Result<Option<WorktreeSetupOutcome>, String> {
    let Some(script) = find_worktree_setup_script(primary_root, wt_path) else {
        return Ok(None);
    };
    let mut child = spawn_setup_child(&script, primary_root, wt_path, branch)?;
    let ok = wait_child_bounded(&mut child, timeout)?;
    let (out, err) = (first_nonempty_line(child.stdout.take()), first_nonempty_line(child.stderr.take()));
    if !ok {
        return Err(format!("worktree-setup.sh: {}", if err.is_empty() { "exit != 0" } else { &err }));
    }
    Ok(Some(WorktreeSetupOutcome { script, stdout_line: (!out.is_empty()).then_some(out) }))
}

pub fn run_worktree_setup(primary_root: &Path, wt_path: &Path, branch: &str) -> Result<Option<WorktreeSetupOutcome>, String> {
    const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
    if !wt_path.is_dir() {
        return Ok(None);
    }
    run_worktree_setup_with_timeout(primary_root, wt_path, branch, DEFAULT_TIMEOUT)
}

pub fn format_setup_status(outcome: &Result<Option<WorktreeSetupOutcome>, String>, locale: UiLocale) -> Option<String> {
    match outcome {
        Ok(None) => None,
        Ok(Some(_)) => Some("setup OK".to_owned()),
        Err(err) if locale == UiLocale::Ru => Some(format!("setup ошибка: {err}")),
        Err(err) => Some(format!("setup error: {err}")),
    }
}

fn run_git_trim(cwd: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").arg("-C").arg(cwd).args(args).stdin(Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn is_worktree_in_use(remaining_cwds: &[String], wt_root: &Path) -> bool {
    remaining_cwds.iter().filter(|raw| !raw.trim().is_empty()).any(|raw| {
        let p = Path::new(raw.trim());
        let canon = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        canon == wt_root || canon.starts_with(wt_root)
    })
}

fn is_clean_and_merged(wt_root: &Path, main_repo: &Path) -> Option<bool> {
    let status = run_git_trim(wt_root, &["status", "--porcelain=v1", "-uall"])?;
    if !status.is_empty() {
        return None;
    }
    let sha = run_git_trim(wt_root, &["rev-parse", "--verify", "HEAD"])?;
    Some(run_git_trim(main_repo, &["merge-base", "--is-ancestor", &sha, "HEAD"]).is_some())
}

pub fn inspect_clean_worktree_candidate(closed_cwd: &Path, remaining_cwds: &[String]) -> Option<CleanWorktreeCandidate> {
    let (wt_raw, head) = detect_git_repo(closed_cwd)?;
    if !head.is_linked_worktree {
        return None;
    }
    let wt_root = fs::canonicalize(&wt_raw).unwrap_or(wt_raw);
    if is_worktree_in_use(remaining_cwds, &wt_root) {
        return None;
    }
    let main_repo = resolve_primary_worktree_root(&wt_root)?;
    let is_merged = (main_repo != wt_root).then(|| is_clean_and_merged(&wt_root, &main_repo)).flatten()?;
    Some(CleanWorktreeCandidate { wt_root, main_repo, branch: head.head, is_merged })
}

struct PruneExecDone {
    wt_root: PathBuf,
    main_repo: PathBuf,
    result: Result<String, String>,
}

thread_local! { static PRUNE_PROMPT_WIN: Cell<*mut GtkWidget> = const { Cell::new(ptr::null_mut()) }; }

extern "C" {
    fn gtk_window_set_transient_for(window: *mut GtkWidget, parent: *mut GtkWidget);
    fn gtk_window_set_position(window: *mut GtkWidget, position: c_int);
}

fn close_existing_prune_prompt() {
    let prev = PRUNE_PROMPT_WIN.with(|cell| cell.replace(ptr::null_mut()));
    if prev.is_null() {
        return;
    }
    unsafe { gtk_widget_destroy(prev) };
}

fn prune_prompt_strings(is_merged: bool, ru: bool) -> (&'static str, &'static str, &'static str, &'static str) {
    if ru {
        let state = if is_merged { "изменения влиты" } else { "ветка не влита, но дерево чистое" };
        return ("Удалить чистый worktree?", state, "Удалить worktree", "Оставить");
    }
    let state = if is_merged { "merged" } else { "clean working tree" };
    ("Remove clean worktree?", state, "Prune worktree", "Keep")
}

fn format_prune_prompt_copy(cand: &CleanWorktreeCandidate, locale: UiLocale) -> (&'static str, String, &'static str, &'static str) {
    let ru = locale == UiLocale::Ru;
    let (title, state, prune, keep) = prune_prompt_strings(cand.is_merged, ru);
    let short = shorten_home(&cand.wt_root.to_string_lossy());
    let intro = if ru { "Вкладка закрыта. Удалить чистый worktree?" } else { "Tab closed. Remove this clean worktree?" };
    (title, format!("{intro}\n{} ({state})\n{short}", cand.branch), prune, keep)
}

fn apply_prune_result(done: PruneExecDone) {
    match done.result {
        Ok(msg) => {
            app_state::with_app(|app| {
                app.git_scheduler.remove_root(&done.wt_root.to_string_lossy());
                app.git_scheduler.request_refresh(&done.main_repo.to_string_lossy());
            });
            app_state::set_footer_message(&msg);
        }
        Err(err) => app_state::set_footer_message(&format!("⚠ {err}")),
    }
}

extern "C" fn on_prune_exec_done(data: *mut c_void) -> c_int {
    if data.is_null() {
        return 0;
    }
    apply_prune_result(unsafe { *Box::from_raw(data as *mut PruneExecDone) });
    0
}

fn spawn_prune_removal(wt_root: PathBuf) {
    thread::spawn(move || {
        let (main_repo, result) = match remove_clean_worktree(&wt_root) {
            Ok(out) => (out.main_repo.clone(), Ok(out.success_message())),
            Err(err) => (PathBuf::new(), Err(err)),
        };
        let payload = Box::new(PruneExecDone { wt_root, main_repo, result });
        unsafe { g_idle_add(on_prune_exec_done, Box::into_raw(payload) as *mut c_void) };
    });
}

extern "C" fn on_prune_confirm_clicked(_btn: *mut GtkWidget, data: *mut c_void) {
    close_existing_prune_prompt();
    if data.is_null() {
        return;
    }
    spawn_prune_removal(unsafe { *Box::from_raw(data as *mut PathBuf) });
}

extern "C" fn on_prune_dismiss(_btn: *mut GtkWidget, _data: *mut c_void) {
    PRUNE_PROMPT_WIN.with(|cell| cell.set(ptr::null_mut()));
}

extern "C" fn on_prune_keep_clicked(_btn: *mut GtkWidget, _data: *mut c_void) {
    close_existing_prune_prompt();
}

fn pack_prune_action_buttons(row: *mut GtkWidget, win: *mut GtkWidget, keep_btn: *mut GtkWidget, prune_btn: *mut GtkWidget, wt_ptr: *mut PathBuf) {
    add_class(prune_btn, "btn-mi-c");
    connect_click(keep_btn, on_prune_keep_clicked, ptr::null_mut());
    connect_click(prune_btn, on_prune_confirm_clicked, wt_ptr.cast());
    unsafe {
        g_signal_connect_data(win, c"destroy".as_ptr(), on_prune_dismiss as *const c_void, ptr::null_mut(), ptr::null(), 0);
        gtk_box_pack_end(row, prune_btn, 0, 0, 0);
        gtk_box_pack_end(row, keep_btn, 0, 0, 0);
    }
}

fn wire_prune_buttons(win: *mut GtkWidget, wt_ptr: *mut PathBuf, keep_lbl: &str, prune_lbl: &str) -> *mut GtkWidget {
    let row = unsafe { gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8) };
    let keep_c = CString::new(keep_lbl).unwrap_or_default();
    let prune_c = CString::new(prune_lbl).unwrap_or_default();
    let keep_btn = unsafe { gtk_button_new_with_label(keep_c.as_ptr()) };
    let prune_btn = unsafe { gtk_button_new_with_label(prune_c.as_ptr()) };
    pack_prune_action_buttons(row, win, keep_btn, prune_btn, wt_ptr);
    row
}

fn build_prompt_window(parent_win: *mut GtkWidget, title: &str) -> *mut GtkWidget {
    unsafe {
        let win = gtk_window_new(GTK_WINDOW_TOPLEVEL);
        gtk_window_set_title(win as *mut GtkWindow, CString::new(title).unwrap_or_default().as_ptr());
        gtk_window_set_default_size(win as *mut GtkWindow, 400, 140);
        gtk_window_set_resizable(win as *mut GtkWindow, 0);
        if !parent_win.is_null() {
            gtk_window_set_transient_for(win, parent_win);
            gtk_window_set_position(win, 4);
        }
        win
    }
}

fn pack_prompt_content(win: *mut GtkWidget, body: &str, buttons: *mut GtkWidget) {
    unsafe {
        let (vbox, lbl) = (gtk_box_new(GTK_ORIENTATION_VERTICAL, 10), gtk_label_new(c"".as_ptr()));
        add_class(vbox, "popover-box");
        set_label_text(lbl, body);
        gtk_label_set_xalign(lbl.cast(), 0.0);
        gtk_box_pack_start(vbox, lbl, 1, 1, 0);
        gtk_box_pack_start(vbox, buttons, 0, 0, 0);
        gtk_container_add(win, vbox);
    }
}

pub fn show_prune_prompt_dialog(parent_win: *mut GtkWidget, candidate: CleanWorktreeCandidate) -> *mut GtkWidget {
    close_existing_prune_prompt();
    let (title, body, prune_lbl, keep_lbl) = format_prune_prompt_copy(&candidate, current_locale());
    let wt_ptr = Box::into_raw(Box::new(candidate.wt_root));
    let win = build_prompt_window(parent_win, title);
    pack_prompt_content(win, &body, wire_prune_buttons(win, wt_ptr, keep_lbl, prune_lbl));
    PRUNE_PROMPT_WIN.with(|cell| cell.set(win));
    unsafe { gtk_widget_show_all(win) };
    win
}

extern "C" fn on_prune_candidate_ready(data: *mut c_void) -> c_int {
    if data.is_null() {
        return 0;
    }
    let cand = unsafe { *Box::from_raw(data as *mut CleanWorktreeCandidate) };
    let parent = app_state::with_app(|app| app.win).unwrap_or(ptr::null_mut());
    if !parent.is_null() {
        let _ = show_prune_prompt_dialog(parent, cand);
    }
    0
}

fn spawn_prune_probe(cwd_path: PathBuf, remaining: Vec<String>) {
    thread::spawn(move || {
        if let Some(cand) = inspect_clean_worktree_candidate(&cwd_path, &remaining) {
            unsafe { g_idle_add(on_prune_candidate_ready, Box::into_raw(Box::new(cand)) as *mut c_void) };
        }
    });
}

pub fn maybe_prompt_prune_after_close(closed_cwd: Option<String>) {
    let Some(cwd) = closed_cwd.filter(|s| !s.is_empty()) else {
        return;
    };
    let cwd_path = PathBuf::from(&cwd);
    if !detect_git_repo(&cwd_path).is_some_and(|(_, info)| info.is_linked_worktree) {
        return;
    }
    let remaining = app_state::with_app(|app| app_state::collect_local_cwds(app)).unwrap_or_default();
    if app_state::with_app(|app| !app.win.is_null()).unwrap_or(false) {
        spawn_prune_probe(cwd_path, remaining);
    }
}

#[cfg(test)]
#[path = "worktree_setup_tests.rs"]
mod tests;
