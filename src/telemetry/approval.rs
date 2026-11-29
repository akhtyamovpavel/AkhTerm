//! Agent approval prompt detection, next-attention tab cycling, and unfocused notifications.

use std::ffi::{c_uint, c_void, CStr};
#[cfg(test)]
use std::thread;
use std::time::{Duration, Instant};

use crate::ffi::*;
use crate::pane_registry::{PaneId, PaneRegistry};
use crate::session::{SessionCategory, TermSession, WorkState};
use crate::ui_text as text;

pub const RECENT_PROMPT_LINES: usize = 6;
const TUI_MENU_PROMPT_LINES: usize = 12;
pub const QUIET_SETTLE_DELAY: Duration = Duration::from_millis(2200);
pub const LONG_WORK_NOTIFY_MIN: Duration = Duration::from_secs(12);
pub const NOTIFY_COOLDOWN: Duration = Duration::from_secs(10);
pub const KEYCODE_U: u16 = 30;

const TUI_APPROVAL_OPTIONS: &[&str] = &[
    "yes and save",
    "yes, and save",
    "yes, allow",
    "yes, always",
    "yes and always",
    "yes, and don't ask",
    "yes, for this session",
    "always allow",
];

const LOWER_PROMPTS: &[&str] = &[
    "[y/n]",
    "(y/n)",
    "[n/y]",
    "(n/y)",
    "[yes/no]",
    "(yes/no)",
    "do you want to proceed",
    "do you want to allow",
    "would you like to proceed",
    "yes, allow",
    "yes and save",
    "yes, and save",
    "yes, always",
    "yes and always",
    "yes, and don't ask",
    "yes, for this session",
    "always allow",
    "allow this command",
    "approve once",
    "approve always",
    "run command?",
    "run this command?",
    "waiting for approval",
    "requires approval",
    "needs approval",
    "ждёт апрува",
    "разрешить выполнение",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabAttention {
    pub id: usize,
    pub state: WorkState,
    pub unread: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneAttention {
    pub session_id: usize,
    pub pane_id: PaneId,
    pub vte: *mut GtkWidget,
    pub state: WorkState,
    pub unread: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneAttentionTarget {
    pub session_id: usize,
    pub pane_id: PaneId,
    pub vte: *mut GtkWidget,
}

pub fn read_vte_visible_text(vte: *mut GtkWidget) -> String {
    if vte.is_null() {
        return String::new();
    }
    let raw = unsafe { vte_terminal_get_text_format(vte, VTE_FORMAT_TEXT) };
    if raw.is_null() {
        return String::new();
    }
    let out = unsafe { CStr::from_ptr(raw).to_string_lossy().into_owned() };
    unsafe { g_free(raw as *mut c_void) };
    out
}

fn is_frame_or_space(ch: char) -> bool {
    ch.is_whitespace() || "│┃┆┊║╭╮╰╯┌┐└┘├┤┬┴┼─━═".contains(ch)
}

fn clean_terminal_line(line: &str) -> &str {
    line.trim_matches(is_frame_or_space)
}

fn has_approve_word(line: &str) -> bool {
    line.match_indices("Approve").any(|(idx, word)| {
        let rest = &line[idx + word.len()..];
        !rest.starts_with(|c: char| c.is_ascii_alphabetic())
    })
}

fn is_allow_prompt(line: &str) -> bool {
    if line.contains("[Allow") {
        return true;
    }
    let core = strip_choice_markers(line.trim());
    if !core.starts_with("Allow ") {
        return false;
    }
    core.ends_with('?') || has_choice_marker(line) || (core.chars().count() <= 48 && !core.ends_with('.'))
}

fn is_approve_prompt(line: &str) -> bool {
    if !has_approve_word(line) {
        return false;
    }
    let trimmed = line.trim();
    has_choice_marker(trimmed)
        || trimmed.contains("[Approve]")
        || trimmed.starts_with("Approve")
        || trimmed.ends_with('?')
}

fn line_needs_approval(line: &str) -> bool {
    if is_allow_prompt(line) || is_approve_prompt(line) {
        return true;
    }
    let lower = line.to_lowercase();
    LOWER_PROMPTS.iter().any(|pat| lower.contains(pat))
}

fn strip_one_choice_marker(s: &str) -> Option<&str> {
    let trimmed = s.trim_start();
    for prefix in ["❯", ">", "▸", "▶", "●", "○", "•", "[x]", "[ ]", "1.", "2.", "3.", "4.", "[1]", "[2]", "[3]", "[4]"] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return Some(rest.trim_start());
        }
    }
    None
}

fn has_choice_marker(line: &str) -> bool {
    strip_one_choice_marker(&line.to_lowercase()).is_some()
}

fn strip_choice_markers(low: &str) -> &str {
    let once = strip_one_choice_marker(low).unwrap_or(low);
    strip_one_choice_marker(once).unwrap_or(once)
}

fn is_tui_option_text(low: &str) -> bool {
    TUI_APPROVAL_OPTIONS.iter().any(|pat| low.contains(pat))
}

fn is_yes_choice(low: &str) -> bool {
    let core = strip_choice_markers(low);
    core == "yes" || core.starts_with("yes (") || core.starts_with("yes,") || core.starts_with("yes and ")
}

fn is_no_choice(low: &str) -> bool {
    let core = strip_choice_markers(low);
    core == "no" || core.starts_with("no (") || core.starts_with("no,")
}

fn is_approval_option_line(line: &str) -> bool {
    let low = line.to_lowercase();
    is_tui_option_text(&low) || (has_choice_marker(line) && (is_yes_choice(&low) || is_no_choice(&low)))
}

fn has_tui_yes_no_menu(lines: &[&str]) -> bool {
    let mut has_yes = false;
    let mut has_no = false;
    let mut has_marked = false;
    for &line in lines {
        let low = line.to_lowercase();
        if is_tui_option_text(&low) {
            return true;
        }
        let marked = has_choice_marker(line);
        if is_yes_choice(&low) {
            has_yes = true;
            has_marked |= marked;
        } else if is_no_choice(&low) {
            has_no = true;
            has_marked |= marked;
        }
    }
    has_yes && has_no && has_marked
}

fn find_tui_menu_snippet<'a>(recent_wide: &[&'a str]) -> Option<&'a str> {
    recent_wide
        .iter()
        .copied()
        .find(|line| line_needs_approval(line) && !is_approval_option_line(line))
        .or_else(|| recent_wide.iter().copied().find(|line| line.ends_with('?') && !is_approval_option_line(line)))
        .or_else(|| recent_wide.iter().copied().find(|line| is_tui_option_text(&line.to_lowercase())))
        .or_else(|| recent_wide.iter().copied().find(|line| is_yes_choice(&line.to_lowercase())))
}

fn truncate_snippet(line: &str, max_chars: usize) -> String {
    if line.chars().count() <= max_chars {
        return line.to_owned();
    }
    let head: String = line.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{head}…")
}

pub fn extract_approval_snippet(text: &str) -> Option<String> {
    let recent_wide: Vec<&str> = text
        .lines()
        .rev()
        .map(clean_terminal_line)
        .filter(|line| !line.is_empty())
        .take(TUI_MENU_PROMPT_LINES)
        .collect();
    let recent = &recent_wide[..recent_wide.len().min(RECENT_PROMPT_LINES)];
    let best = recent
        .iter()
        .copied()
        .find(|line| line_needs_approval(line) && !is_approval_option_line(line))
        .or_else(|| has_tui_yes_no_menu(&recent_wide).then(|| find_tui_menu_snippet(&recent_wide)).flatten())
        .or_else(|| recent.iter().copied().find(|line| line_needs_approval(line)));
    best.map(|line| truncate_snippet(line, 140))
}

pub fn classify_terminal_text(text: &str) -> WorkState {
    if extract_approval_snippet(text).is_some() {
        WorkState::NeedsApproval
    } else {
        WorkState::Ready
    }
}

pub fn classify_terminal_text_with_snippet(text: &str) -> (WorkState, Option<String>) {
    match extract_approval_snippet(text) {
        Some(snippet) => (WorkState::NeedsApproval, Some(snippet)),
        None => (WorkState::Ready, None),
    }
}

pub fn classify_vte_state(vte: *mut GtkWidget) -> WorkState {
    let visible = read_vte_visible_text(vte);
    classify_terminal_text(&visible)
}

#[allow(dead_code)]
pub fn classify_vte_state_with_snippet(vte: *mut GtkWidget) -> (WorkState, Option<String>) {
    let visible = read_vte_visible_text(vte);
    classify_terminal_text_with_snippet(&visible)
}

pub fn is_jump_attention_shortcut(keyval: c_uint, keycode: u16) -> bool {
    matches!(char::from_u32(keyval), Some('U' | 'u')) || keycode == KEYCODE_U
}

#[cfg(test)]
fn find_cyclic_match(
    tabs: &[TabAttention],
    start: usize,
    active_id: usize,
    pred: fn(&TabAttention) -> bool,
) -> Option<usize> {
    let len = tabs.len();
    (0..len)
        .map(|off| &tabs[(start + off) % len])
        .find(|tab| tab.id != active_id && pred(tab))
        .map(|tab| tab.id)
}

#[cfg(test)]
fn is_approval_tab(tab: &TabAttention) -> bool {
    tab.state == WorkState::NeedsApproval
}

#[cfg(test)]
fn is_ready_or_unread_tab(tab: &TabAttention) -> bool {
    tab.unread || tab.state == WorkState::Ready
}

#[cfg(test)]
pub fn next_attention_tab(tabs: &[TabAttention], active_id: usize) -> Option<usize> {
    if tabs.is_empty() {
        return None;
    }
    let start = tabs
        .iter()
        .position(|tab| tab.id == active_id)
        .map_or(0, |idx| (idx + 1) % tabs.len());
    find_cyclic_match(tabs, start, active_id, is_approval_tab)
        .or_else(|| find_cyclic_match(tabs, start, active_id, is_ready_or_unread_tab))
}

fn is_same_pane(p: &PaneAttention, active_session_id: usize, active_vte: *mut GtkWidget) -> bool {
    if p.session_id != active_session_id {
        return false;
    }
    active_vte.is_null() || p.vte == active_vte
}

fn is_approval_pane(pane: &PaneAttention) -> bool {
    pane.state == WorkState::NeedsApproval
}

fn is_ready_or_unread_pane(pane: &PaneAttention) -> bool {
    pane.unread || pane.state == WorkState::Ready
}

#[allow(dead_code)]
fn pane_start_index(
    panes: &[PaneAttention],
    active_session_id: usize,
    active_vte: *mut GtkWidget,
) -> usize {
    let exact = panes
        .iter()
        .position(|p| p.session_id == active_session_id && !active_vte.is_null() && p.vte == active_vte);
    let idx = exact.or_else(|| panes.iter().position(|p| p.session_id == active_session_id));
    idx.map_or(0, |i| (i + 1) % panes.len())
}

#[allow(dead_code)]
fn find_cyclic_pane_match(
    panes: &[PaneAttention],
    start: usize,
    active_session_id: usize,
    active_vte: *mut GtkWidget,
    pred: fn(&PaneAttention) -> bool,
) -> Option<PaneAttentionTarget> {
    let len = panes.len();
    (0..len)
        .map(|off| &panes[(start + off) % len])
        .find(|p| !is_same_pane(p, active_session_id, active_vte) && pred(p))
        .map(|p| PaneAttentionTarget { session_id: p.session_id, pane_id: p.pane_id, vte: p.vte })
}

#[allow(dead_code)]
pub fn next_pane_attention(
    panes: &[PaneAttention],
    active_session_id: usize,
    active_vte: *mut GtkWidget,
) -> Option<PaneAttentionTarget> {
    if panes.is_empty() {
        return None;
    }
    let start = pane_start_index(panes, active_session_id, active_vte);
    find_cyclic_pane_match(panes, start, active_session_id, active_vte, is_approval_pane)
        .or_else(|| find_cyclic_pane_match(panes, start, active_session_id, active_vte, is_ready_or_unread_pane))
}

#[allow(dead_code)]
pub fn collect_session_pane_attentions(
    sessions: &[(&TermSession, Option<&PaneRegistry>)],
) -> Vec<PaneAttention> {
    let mut out = Vec::new();
    for &(s, maybe_reg) in sessions {
        append_session_panes(s, maybe_reg, &mut out);
    }
    out
}

#[allow(dead_code)]
fn append_session_panes(
    s: &TermSession,
    maybe_reg: Option<&PaneRegistry>,
    out: &mut Vec<PaneAttention>,
) {
    if let Some(reg) = maybe_reg.filter(|r| !r.is_empty()) {
        for p in reg.panes() {
            out.push(PaneAttention {
                session_id: s.id,
                pane_id: p.id,
                vte: p.vte,
                state: p.state,
                unread: p.unread,
            });
        }
        return;
    }
    out.push(PaneAttention {
        session_id: s.id,
        pane_id: PaneId::new(s.id as u64),
        vte: s.active_vte(),
        state: s.state,
        unread: s.unread,
    });
}

pub fn find_next_pane_attention(
    sessions: &[(&TermSession, Option<&PaneRegistry>)],
    active_id: usize,
    active_vte: *mut GtkWidget,
) -> Option<PaneAttentionTarget> {
    let panes = collect_session_pane_attentions(sessions);
    next_pane_attention(&panes, active_id, active_vte)
}

pub fn should_notify_background(
    window_active: bool,
    settled_state: WorkState,
    work_span: Duration,
) -> bool {
    !window_active
        && (settled_state == WorkState::NeedsApproval || work_span >= LONG_WORK_NOTIFY_MIN)
}

pub fn can_notify_session(last_notified: Option<Instant>, now: Instant) -> bool {
    last_notified.is_none_or(|prev| now.saturating_duration_since(prev) >= NOTIFY_COOLDOWN)
}

#[cfg(test)]
pub fn run_notify_command(program: &str, summary: &str, body: &str) -> bool {
    crate::platform::build_notify_command(program, summary, body)
        .status()
        .is_ok_and(|st| st.success())
}

pub fn spawn_desktop_notification_for_pane(
    needs_approval: bool,
    tab_title: &str,
    pane_id: Option<&str>,
) {
    let summary_c = if needs_approval {
        text::NOTIFY_APPROVAL_TITLE
    } else {
        text::NOTIFY_READY_TITLE
    };
    let summary = summary_c.to_string_lossy().into_owned();
    crate::platform::spawn_clickable_notification(
        summary,
        tab_title.to_owned(),
        pane_id.map(str::to_owned),
    );
}

pub fn sync_window_focus_urgency(win: *mut GtkWidget) -> bool {
    if win.is_null() {
        return true;
    }
    let active = unsafe { gtk_window_is_active(win) } != 0;
    if active && unsafe { gtk_window_get_urgency_hint(win) } != 0 {
        unsafe { gtk_window_set_urgency_hint(win, 0) };
    }
    active
}

fn apply_settled_state(session: &mut TermSession, classified: WorkState, active_id: usize) {
    if classified == WorkState::NeedsApproval {
        session.state = WorkState::NeedsApproval;
        session.unread = session.id != active_id;
    } else if session.id != active_id {
        session.state = WorkState::Ready;
        session.unread = true;
    } else {
        session.state = WorkState::Idle;
        session.unread = false;
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn maybe_notify_background_event(
    classified: WorkState,
    work_span: Duration,
    title: &str,
    last_notified: &mut Option<Instant>,
    now: Instant,
    win: *mut GtkWidget,
    window_active: bool,
) {
    maybe_notify_background_event_for_pane(
        classified, work_span, title, last_notified, now, win, window_active, None,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn maybe_notify_background_event_for_pane(
    classified: WorkState,
    work_span: Duration,
    title: &str,
    last_notified: &mut Option<Instant>,
    now: Instant,
    win: *mut GtkWidget,
    window_active: bool,
    pane_id: Option<&str>,
) {
    if !should_notify_background(window_active, classified, work_span) {
        return;
    }
    if !win.is_null() {
        unsafe { gtk_window_set_urgency_hint(win, 1) };
    }
    if can_notify_session(*last_notified, now) {
        *last_notified = Some(now);
        spawn_desktop_notification_for_pane(classified.needs_approval(), title, pane_id);
    }
}

fn maybe_notify_settled(
    session: &mut TermSession,
    now: Instant,
    classified: WorkState,
    work_span: Duration,
    win: *mut GtkWidget,
    window_active: bool,
) {
    maybe_notify_background_event(
        classified,
        work_span,
        &session.title,
        &mut session.last_notified,
        now,
        win,
        window_active,
    );
}

fn record_settled_turn(session: &mut TermSession, work_span: Duration) {
    let secs = work_span.as_secs();
    if secs >= 1 {
        session.last_turn_secs = Some(secs);
    } else if matches!(session.state, WorkState::Ready | WorkState::NeedsApproval)
        && session.last_turn_secs.is_none()
    {
        session.last_turn_secs = Some(1);
    }
}

pub fn settle_working_session(
    session: &mut TermSession,
    now: Instant,
    active_id: usize,
    win: *mut GtkWidget,
    window_active: bool,
) {
    if session.category == SessionCategory::Daemon || session.state != WorkState::Working {
        return;
    }
    if now.saturating_duration_since(session.last_output) <= QUIET_SETTLE_DELAY {
        return;
    }
    let started = session.work_started_at.take().unwrap_or(session.work_started);
    let work_span = session.last_output.saturating_duration_since(started);
    let classified = classify_vte_state(session.active_vte());
    apply_settled_state(session, classified, active_id);
    record_settled_turn(session, work_span);
    maybe_notify_settled(session, now, classified, work_span, win, window_active);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_char;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::ptr;

    #[test]
    fn classifies_approval_prompts_across_agents_and_cli_tools() {
        let samples = [
            "Continue installation? [Y/n]",
            "Overwrite config? [y/N]",
            "Proceed with changes? [y/n]",
            "Delete temporary branch? (y/n)",
            "╭────────────────────────────╮\n│ Do you want to proceed?    │\n│ ❯ 1. Yes                   │\n│   2. Yes, allow all edits  │\n╰────────────────────────────╯",
            "Allow Bash(cargo test --offline)?",
            "[Allow]  [Deny]",
            "❯ Allow once",
            "Tool call requires review\n[1] Approve  [2] Reject",
            "Agent wants to edit src/main.rs\nRun command?",
        ];
        for sample in samples {
            assert_eq!(
                classify_terminal_text(sample),
                WorkState::NeedsApproval,
                "expected NeedsApproval for: {sample}"
            );
        }
    }

    #[test]
    fn classifies_agy_yes_and_save_menus_with_tui_footers() {
        let agy_vertical_with_footer = concat!(
            "╭──────────────────────────────────────────╮\n",
            "│ Run git push origin main?                │\n",
            "│ ❯ Yes                                    │\n",
            "│   Yes and save                           │\n",
            "│   No                                     │\n",
            "╰──────────────────────────────────────────╯\n",
            "↑/↓ navigate · Enter confirm · Esc cancel\n",
            "Ctrl+K approve · Ctrl+C abort\n",
            "~/Productivity · main · gemini-4\n",
        );
        assert_eq!(
            classify_terminal_text_with_snippet(agy_vertical_with_footer),
            (WorkState::NeedsApproval, Some("Run git push origin main?".to_owned()))
        );

        let agy_horizontal = "Confirm shell command\n[Yes]  [Yes and save]  [No]\n~/Productivity · main";
        assert_eq!(classify_terminal_text(agy_horizontal), WorkState::NeedsApproval);

        let agy_numbered = "1. Yes\n2. Yes and save\n3. No\nEnter to select\n~/akhterm-rs · main";
        assert_eq!(classify_terminal_text(agy_numbered), WorkState::NeedsApproval);

        let agy_binary_marked = "Execute tool?\n❯ Yes\n  No\nEnter confirm\n~/proj · main";
        assert_eq!(
            classify_terminal_text_with_snippet(agy_binary_marked),
            (WorkState::NeedsApproval, Some("Execute tool?".to_owned()))
        );

        let prose_yes_no = "Yes, the build passed.\nNo errors found.\nuser@host:~/proj$";
        assert_eq!(classify_terminal_text(prose_yes_no), WorkState::Ready);
    }

    #[test]
    fn ignores_ordinary_output_false_positives_and_scrolled_prompts() {
        let ready_samples = [
            "",
            "   \n\t\n",
            "test result: ok. 12 passed; 0 failed; finished in 1.10s\nuser@host:~/proj$",
            "On branch feat/issue-1-approvals\nnothing to commit, working tree clean",
            "warning: #[allow(dead_code)] on module\nPR Approved by reviewer",
            "(Когда отправишь Свете и нажмёшь Allow в Chrome — пиши «поехали», сразу добьём оставшиеся 183 номера в реестре Пуска.)",
            "Click Allow in Chrome to finish signing in.",
            "Нажми Approve в браузере и возвращайся к задаче.",
            "Allow Chrome notifications.",
            "Continue? [y/n]\nline 1\nline 2\nline 3\nline 4\nline 5\nline 6\ndone$",
        ];
        for sample in ready_samples {
            assert_eq!(
                classify_terminal_text(sample),
                WorkState::Ready,
                "expected Ready for: {sample}"
            );
        }
    }

    #[test]
    fn cycles_needs_approval_tabs_first_then_ready_tabs() {
        let tabs = [
            TabAttention { id: 10, state: WorkState::Idle, unread: false },
            TabAttention { id: 20, state: WorkState::Ready, unread: true },
            TabAttention { id: 30, state: WorkState::NeedsApproval, unread: true },
            TabAttention { id: 40, state: WorkState::NeedsApproval, unread: false },
        ];
        assert_eq!(next_attention_tab(&tabs, 10), Some(30));
        assert_eq!(next_attention_tab(&tabs, 30), Some(40));
        assert_eq!(next_attention_tab(&tabs, 40), Some(30));

        let ready_only = [
            TabAttention { id: 10, state: WorkState::Ready, unread: true },
            TabAttention { id: 20, state: WorkState::Idle, unread: false },
            TabAttention { id: 30, state: WorkState::Idle, unread: true },
        ];
        assert_eq!(next_attention_tab(&ready_only, 20), Some(30));
        assert_eq!(next_attention_tab(&ready_only, 30), Some(10));
    }

    #[test]
    fn returns_none_when_no_other_tab_needs_attention() {
        let idle = [
            TabAttention { id: 1, state: WorkState::Idle, unread: false },
            TabAttention { id: 2, state: WorkState::Working, unread: false },
        ];
        assert_eq!(next_attention_tab(&[], 1), None);
        assert_eq!(next_attention_tab(&idle, 1), None);
        let single = [TabAttention { id: 7, state: WorkState::NeedsApproval, unread: true }];
        assert_eq!(next_attention_tab(&single, 7), None);
    }

    #[test]
    fn extracts_clean_approval_snippet_from_claude_box_and_cli() {
        let box_prompt = "╭────────────────────────────╮\n│ Do you want to proceed?    │\n│ ❯ 1. Yes                   │\n│   2. Yes, allow all edits  │\n╰────────────────────────────╯";
        assert_eq!(extract_approval_snippet(box_prompt).as_deref(), Some("Do you want to proceed?"));
        let bash_prompt = "Allow Bash(cargo test --offline)?";
        assert_eq!(
            classify_terminal_text_with_snippet(bash_prompt),
            (WorkState::NeedsApproval, Some(bash_prompt.to_owned()))
        );
        assert_eq!(classify_terminal_text_with_snippet("all done$"), (WorkState::Ready, None));
    }

    #[test]
    fn cycles_pane_attention_within_tab_and_across_tabs_prioritizing_approval() {
        let (v1, v2, v3) = (1usize as *mut GtkWidget, 2usize as *mut GtkWidget, 3usize as *mut GtkWidget);
        let panes = [
            PaneAttention { session_id: 1, pane_id: PaneId::new(1), vte: v1, state: WorkState::Working, unread: false },
            PaneAttention { session_id: 1, pane_id: PaneId::new(2), vte: v2, state: WorkState::Ready, unread: true },
            PaneAttention { session_id: 2, pane_id: PaneId::new(3), vte: v3, state: WorkState::NeedsApproval, unread: true },
        ];
        let hit1 = next_pane_attention(&panes, 1, v1).expect("jumps to approval pane first");
        assert_eq!((hit1.session_id, hit1.pane_id, hit1.vte), (2, PaneId::new(3), v3));
        let panes_same_tab_approval = [
            PaneAttention { session_id: 1, pane_id: PaneId::new(1), vte: v1, state: WorkState::Working, unread: false },
            PaneAttention { session_id: 1, pane_id: PaneId::new(2), vte: v2, state: WorkState::NeedsApproval, unread: true },
        ];
        let hit2 = next_pane_attention(&panes_same_tab_approval, 1, v1).expect("jumps to split pane 2");
        assert_eq!((hit2.session_id, hit2.pane_id, hit2.vte), (1, PaneId::new(2), v2));
        assert_eq!(next_pane_attention(&panes_same_tab_approval, 1, v2), None);
    }

    #[test]
    fn matches_ctrl_shift_u_on_latin_and_cyrillic_keycodes() {
        assert!(is_jump_attention_shortcut(u32::from(b'U'), 0));
        assert!(is_jump_attention_shortcut(u32::from(b'u'), 0));
        assert!(is_jump_attention_shortcut(0x06e7, KEYCODE_U));
        assert!(!is_jump_attention_shortcut(u32::from(b'T'), 28));
        assert!(!is_jump_attention_shortcut(u32::from(b'W'), 25));
    }

    #[test]
    fn background_notification_checks_focus_duration_and_cooldown() {
        let short = Duration::from_secs(3);
        let long = Duration::from_secs(14);
        assert!(should_notify_background(false, WorkState::NeedsApproval, short));
        assert!(should_notify_background(false, WorkState::Ready, long));
        assert!(!should_notify_background(false, WorkState::Ready, short));
        assert!(!should_notify_background(true, WorkState::NeedsApproval, long));

        let t0 = Instant::now();
        assert!(can_notify_session(None, t0));
        assert!(!can_notify_session(Some(t0), t0 + Duration::from_secs(4)));
        assert!(can_notify_session(Some(t0), t0 + Duration::from_secs(11)));
        assert!(!run_notify_command("/nonexistent/akhterm-missing-notify-bin", "t", "b"));
    }

    #[test]
    fn maintainability_index_meets_module_target() {
        let (_, _, mi) = crate::mi::compute_file_mi(include_str!("approval.rs"));
        assert!(mi >= 58.0, "approval.rs MI {mi:.2} must stay >= 58.0");
    }

    fn clean_broadway_dir(dir: &Path) {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let _ = fs::remove_file(entry.path());
            }
        }
        let _ = fs::remove_dir(dir);
    }

    fn spawn_isolated_broadway(dir: &Path) -> Option<Child> {
        let http_sock = dir.join("http.sock");
        Command::new("broadwayd")
            .arg("-u")
            .arg(&http_sock)
            .arg(":11")
            .env("XDG_RUNTIME_DIR", dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()
    }

    fn pump_events() {
        for _ in 0..60 {
            if unsafe { gtk_events_pending() } == 0 {
                break;
            }
            unsafe { gtk_main_iteration_do(0) };
        }
    }

    fn feed_and_pump(vte: *mut GtkWidget, payload: &str) {
        unsafe {
            vte_terminal_feed(vte, payload.as_ptr() as *const c_char, payload.len() as isize);
        }
        thread::sleep(Duration::from_millis(30));
        pump_events();
    }

    fn run_broadway_vte_scenario(dir: &Path) {
        std::env::set_var("XDG_RUNTIME_DIR", dir);
        std::env::set_var("GDK_BACKEND", "broadway");
        std::env::set_var("BROADWAY_DISPLAY", ":11");
        if unsafe { gtk_init_check(ptr::null_mut(), ptr::null_mut()) } == 0 {
            return;
        }
        let win = unsafe { gtk_window_new(GTK_WINDOW_TOPLEVEL) };
        let vte = unsafe { vte_terminal_new() };
        unsafe {
            gtk_window_set_default_size(win, 800, 480);
            gtk_container_add(win, vte);
            gtk_widget_show_all(win);
        }
        pump_events();
        feed_and_pump(vte, "Проверка пакета ЦУ\r\nDo you want to proceed? [Y/n]");
        let text = read_vte_visible_text(vte);
        assert!(text.contains("Проверка пакета ЦУ"), "visible text: {text:?}");
        assert_eq!(classify_vte_state(vte), WorkState::NeedsApproval);
        feed_and_pump(vte, "\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\nГотово!\r\n");
        assert_eq!(classify_vte_state(vte), WorkState::Ready);
        unsafe { gtk_widget_destroy(win) };
    }

    fn execute_broadway_child() {
        let dir: PathBuf = std::env::temp_dir().join(format!("akhterm_app_bway_{}", std::process::id()));
        clean_broadway_dir(&dir);
        if fs::create_dir_all(&dir).is_err() {
            return;
        }
        if let Some(mut child) = spawn_isolated_broadway(&dir) {
            let sock = dir.join("broadway12.socket");
            let deadline = Instant::now() + Duration::from_secs(2);
            while !sock.exists() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(20));
            }
            run_broadway_vte_scenario(&dir);
            let _ = child.kill();
            let _ = child.wait();
        }
        clean_broadway_dir(&dir);
    }

    #[test]
    fn headless_broadway_vte_reads_and_classifies_prompts() {
        if std::env::var_os("AKHTERM_APPROVAL_BWAY_CHILD").is_some() {
            execute_broadway_child();
            return;
        }
        let exe = std::env::current_exe().expect("test binary path");
        let status = Command::new(exe)
            .args(["--exact", "telemetry::approval::tests::headless_broadway_vte_reads_and_classifies_prompts", "--nocapture"])
            .env("AKHTERM_APPROVAL_BWAY_CHILD", "1")
            .status()
            .expect("spawn isolated broadway test");
        assert!(status.success());
    }
}
