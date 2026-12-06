//! Deterministic cross-vendor transcript checkpoint compiler for M2 Live Migration.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::agent_handoff::{cap_text_tail, safe_code_fence, ContextHealth};
use crate::i18n::UiLocale;
use crate::paths::shorten_home;
use crate::sys::json_lite::{parse_json, JsonVal};

const HEAD_BUDGET_BYTES: u64 = 32_768;
const TAIL_BUDGET_BYTES: u64 = 262_144;
const MAX_GOAL_CHARS: usize = 420;
const MAX_DECISION_CHARS: usize = 360;
const MAX_ERROR_CHARS: usize = 260;
const MAX_DECISIONS: usize = 3;
const MAX_ERRORS: usize = 3;
const MAX_FILES: usize = 16;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TranscriptDigest {
    pub source_kind: String,
    pub first_goal: Option<String>,
    pub latest_user: Option<String>,
    pub recent_decisions: Vec<String>,
    pub touched_files: Vec<String>,
    pub recent_errors: Vec<String>,
    pub turn_count: usize,
}

#[derive(Clone, Debug)]
pub struct MigrationPackInput {
    pub parent_sid: usize,
    pub session_title: String,
    pub source_agent: String,
    pub target_label: String,
    pub source_ctx_tokens: u64,
    pub cwd: String,
    pub git_branch: Option<String>,
    pub git_diff_stat: Option<String>,
    pub active_brief: Option<PathBuf>,
    pub health: ContextHealth,
    pub digest: Option<TranscriptDigest>,
    pub terminal_tail: String,
    pub locale: UiLocale,
}

#[derive(Default)]
struct DigestAcc {
    first_goal: Option<String>,
    latest_user: Option<String>,
    decisions: VecDeque<String>,
    errors: VecDeque<String>,
    files: Vec<String>,
    turns: usize,
}

fn clean_snippet(raw: &str, max_chars: usize) -> String {
    let joined: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = joined.chars().take(max_chars).collect();
    if joined.chars().count() > max_chars {
        out.push('…');
    }
    out
}

fn push_bounded(queue: &mut VecDeque<String>, item: String, cap: usize) {
    if item.is_empty() || queue.back().is_some_and(|last| last == &item) {
        return;
    }
    if queue.len() >= cap {
        queue.pop_front();
    }
    queue.push_back(item);
}

fn is_valid_file_ref(s: &str) -> bool {
    !s.is_empty() && s.len() <= 240 && !s.contains('\n')
}

fn push_unique_file(files: &mut Vec<String>, raw: &str) {
    let trimmed = raw.trim();
    if !is_valid_file_ref(trimmed) || files.iter().any(|f| f == trimmed) {
        return;
    }
    if files.len() >= MAX_FILES {
        files.remove(0);
    }
    files.push(trimmed.to_owned());
}

fn record_user_text(acc: &mut DigestAcc, raw: &str, is_head: bool) {
    let clean = clean_snippet(raw, MAX_GOAL_CHARS);
    if clean.len() < 4 {
        return;
    }
    if acc.first_goal.is_none() {
        acc.first_goal = Some(clean.clone());
    }
    if !is_head {
        acc.latest_user = Some(clean);
        acc.turns = acc.turns.saturating_add(1);
    }
}

fn record_assistant_text(acc: &mut DigestAcc, raw: &str, is_head: bool) {
    if is_head {
        return;
    }
    let clean = clean_snippet(raw, MAX_DECISION_CHARS);
    if clean.len() >= 8 {
        push_bounded(&mut acc.decisions, clean, MAX_DECISIONS);
    }
}

fn record_error_text(acc: &mut DigestAcc, raw: &str, is_head: bool) {
    if is_head {
        return;
    }
    let clean = clean_snippet(raw, MAX_ERROR_CHARS);
    if !clean.is_empty() {
        push_bounded(&mut acc.errors, clean, MAX_ERRORS);
    }
}

fn scan_obj_file_keys(val: &JsonVal, files: &mut Vec<String>) {
    for key in ["file_path", "path", "Path", "TargetFile", "AbsolutePath"] {
        if let Some(p) = val.get(key).and_then(JsonVal::as_str) {
            push_unique_file(files, p);
        }
    }
}

fn record_role_text(acc: &mut DigestAcc, txt: &str, is_user: bool, is_head: bool) {
    if is_user {
        record_user_text(acc, txt, is_head);
    } else {
        record_assistant_text(acc, txt, is_head);
    }
}

fn is_error_tool_result(block: &JsonVal) -> bool {
    block.get("type").and_then(JsonVal::as_str) == Some("tool_result")
        && block.get("is_error").and_then(JsonVal::as_bool) == Some(true)
}

fn handle_content_block(block: &JsonVal, acc: &mut DigestAcc, is_user: bool, is_head: bool) {
    if let Some(inp) = block.get("input") {
        scan_obj_file_keys(inp, &mut acc.files);
    }
    if is_error_tool_result(block) {
        if let Some(err) = block.get("content").and_then(JsonVal::as_str) {
            record_error_text(acc, err, is_head);
        }
        return;
    }
    if let Some(txt) = block.get("text").and_then(JsonVal::as_str) {
        record_role_text(acc, txt, is_user, is_head);
    }
}

fn extract_content_blocks(content: &JsonVal, acc: &mut DigestAcc, is_user: bool, is_head: bool) {
    if let Some(s) = content.as_str() {
        record_role_text(acc, s, is_user, is_head);
        return;
    }
    if let Some(arr) = content.as_array() {
        arr.iter().for_each(|b| handle_content_block(b, acc, is_user, is_head));
    }
}

fn agy_text_field<'a>(val: &'a JsonVal, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| val.get(k).and_then(JsonVal::as_str))
}

fn record_agy_event(val: &JsonVal, kind: &str, acc: &mut DigestAcc, is_head: bool) {
    if kind == "USER_INPUT" {
        if let Some(s) = agy_text_field(val, &["content", "text"]) { record_user_text(acc, s, is_head); }
    } else if kind == "PLANNER_RESPONSE" {
        if let Some(s) = agy_text_field(val, &["response", "text", "content"]) { record_assistant_text(acc, s, is_head); }
    } else if matches!(kind, "TOOL_RESULT" | "ERROR") {
        if let Some(e) = agy_text_field(val, &["error"]) { record_error_text(acc, e, is_head); }
    }
}

fn consume_agy_line(val: &JsonVal, kind: &str, acc: &mut DigestAcc, is_head: bool) {
    record_agy_event(val, kind, acc, is_head);
    if let Some(args) = val.get("args").or_else(|| val.get("arguments")) {
        scan_obj_file_keys(args, &mut acc.files);
    }
}

fn consume_codex_payload(payload: &JsonVal, acc: &mut DigestAcc, is_head: bool) {
    scan_obj_file_keys(payload, &mut acc.files);
    let role = payload.get("role").and_then(JsonVal::as_str).unwrap_or("");
    let ptype = payload.get("type").and_then(JsonVal::as_str).unwrap_or("");
    let is_user = role == "user" || ptype == "user_message";
    let is_asst = role == "assistant" || ptype == "agent_message";
    if is_user || is_asst {
        if let Some(c) = payload.get("content").or_else(|| payload.get("message")) {
            extract_content_blocks(c, acc, is_user, is_head);
        }
    }
}

fn consume_claude_msg(val: &JsonVal, kind: &str, acc: &mut DigestAcc, is_head: bool) {
    if let Some(msg) = val.get("message") {
        let is_user = kind == "user" || msg.get("role").and_then(JsonVal::as_str) == Some("user");
        if let Some(content) = msg.get("content") {
            extract_content_blocks(content, acc, is_user, is_head);
        }
    }
}

fn consume_jsonl_line(line: &str, acc: &mut DigestAcc, is_head: bool) {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') { return; }
    let Ok(val) = parse_json(trimmed) else { return };
    scan_obj_file_keys(&val, &mut acc.files);
    let kind = val.get("type").and_then(JsonVal::as_str).unwrap_or("");
    if matches!(kind, "USER_INPUT" | "PLANNER_RESPONSE" | "TOOL_RESULT" | "ERROR") {
        consume_agy_line(&val, kind, acc, is_head);
    } else if let Some(payload) = val.get("payload") {
        consume_codex_payload(payload, acc, is_head);
    } else {
        consume_claude_msg(&val, kind, acc, is_head);
    }
}

fn read_bounded_chunk(file: &mut File, offset: u64, limit: u64) -> Option<String> {
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut buf = Vec::new();
    file.take(limit).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn consume_chunk_lines(chunk: &str, acc: &mut DigestAcc, is_head: bool) {
    for line in chunk.lines() {
        consume_jsonl_line(line, acc, is_head);
    }
}

fn finalize_digest(acc: DigestAcc, source_kind: &str) -> TranscriptDigest {
    TranscriptDigest {
        source_kind: source_kind.to_owned(),
        first_goal: acc.first_goal,
        latest_user: acc.latest_user,
        recent_decisions: acc.decisions.into_iter().collect(),
        touched_files: acc.files,
        recent_errors: acc.errors.into_iter().collect(),
        turn_count: acc.turns,
    }
}

pub fn extract_transcript_digest(path: &Path, source_kind: &str) -> Option<TranscriptDigest> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len == 0 {
        return None;
    }
    let mut acc = DigestAcc::default();
    if len > TAIL_BUDGET_BYTES {
        if let Some(head) = read_bounded_chunk(&mut file, 0, HEAD_BUDGET_BYTES) {
            consume_chunk_lines(&head, &mut acc, true);
        }
    }
    let tail = read_bounded_chunk(&mut file, len.saturating_sub(TAIL_BUDGET_BYTES), TAIL_BUDGET_BYTES)?;
    consume_chunk_lines(&tail, &mut acc, false);
    Some(finalize_digest(acc, source_kind))
}

fn push_bullets(out: &mut String, heading: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    out.push_str(&format!("\n## {heading}\n\n"));
    for item in items {
        out.push_str(&format!("- {item}\n"));
    }
}

fn collect_goal_items(digest: &TranscriptDigest) -> Vec<String> {
    let mut goals = Vec::new();
    if let Some(g) = &digest.first_goal {
        goals.push(g.clone());
    }
    if let Some(l) = &digest.latest_user {
        if digest.first_goal.as_deref() != Some(l.as_str()) {
            goals.push(l.clone());
        }
    }
    goals
}

fn push_digest_sections(out: &mut String, digest: &TranscriptDigest, ru: bool) {
    let goals = collect_goal_items(digest);
    push_bullets(out, if ru { "Цель и последний запрос" } else { "Goal & Latest Request" }, &goals);
    push_bullets(out, if ru { "Последние решения агента" } else { "Recent Agent Decisions" }, &digest.recent_decisions);
    let files: Vec<String> = digest.touched_files.iter().map(|f| format!("`{}`", shorten_home(f))).collect();
    push_bullets(out, if ru { "Затронутые файлы (из транскрипта)" } else { "Touched Files (from transcript)" }, &files);
    push_bullets(out, if ru { "Последние ошибки инструментов" } else { "Recent Tool Errors" }, &digest.recent_errors);
}

fn push_opt_meta(out: &mut String, label: &str, val: Option<&str>) {
    if let Some(v) = val {
        out.push_str(&format!("- {label}: `{v}`\n"));
    }
}

fn push_header_meta(out: &mut String, input: &MigrationPackInput, ru: bool) {
    out.push_str(if ru { "# Чекпоинт миграции сессии\n\n" } else { "# Live Session Migration Checkpoint\n\n" });
    let cwd = if input.cwd.is_empty() { "~".to_owned() } else { shorten_home(&input.cwd) };
    let src = if input.source_agent.is_empty() { "Terminal" } else { &input.source_agent };
    out.push_str(&format!("- Source: `{}` (#{}, `{}`, ctx ~{}k)\n", input.session_title, input.parent_sid, src, input.source_ctx_tokens / 1000));
    push_opt_meta(out, "Target", Some(&input.target_label));
    push_opt_meta(out, "Workspace", Some(&cwd));
    push_opt_meta(out, "Git branch", input.git_branch.as_deref());
    let brief_s = input.active_brief.as_ref().map(|b| shorten_home(&b.to_string_lossy()));
    push_opt_meta(out, "Active brief", brief_s.as_deref());
    if let Some(note) = input.health.tooltip_note(input.locale) {
        out.push_str(&format!("- Context health: {note}\n"));
    }
}

fn push_fenced_block(out: &mut String, heading: &str, body: &str) {
    let fence = safe_code_fence(body);
    out.push_str(&format!("\n## {heading}\n\n{fence}text\n{body}\n{fence}\n"));
}

fn continuation_note(ru: bool) -> &'static str {
    if ru {
        "\n## Продолжение\n\nПродолжай задачу с последней точки без повторения уже сделанного; сначала проверь `git status` и `git diff`.\n"
    } else {
        "\n## Continuation\n\nContinue from the latest state without repeating completed work; inspect `git status` and `git diff` first.\n"
    }
}

fn push_diff_and_tail(out: &mut String, input: &MigrationPackInput, ru: bool) {
    if let Some(diff) = input.git_diff_stat.as_deref().filter(|d| !d.trim().is_empty()) {
        push_fenced_block(out, if ru { "Git diff --stat" } else { "Git Diff Stat" }, diff);
    }
    let tail = cap_text_tail(&input.terminal_tail, 25, 2_000);
    if !tail.is_empty() {
        push_fenced_block(out, if ru { "Хвост терминала" } else { "Recent Terminal Tail" }, &tail);
    }
}

pub fn build_migration_checkpoint(input: &MigrationPackInput) -> String {
    let ru = input.locale == UiLocale::Ru;
    let mut out = String::with_capacity(2048);
    push_header_meta(&mut out, input, ru);
    if let Some(digest) = &input.digest {
        push_digest_sections(&mut out, digest, ru);
    }
    push_diff_and_tail(&mut out, input, ru);
    out.push_str(continuation_note(ru));
    crate::secret_redact::scrub_for_export(&out)
}

pub fn build_warm_start_prompt(checkpoint_path: &Path, source_agent: &str, locale: UiLocale) -> String {
    let path_s = checkpoint_path.to_string_lossy();
    let src = if source_agent.is_empty() { "previous session" } else { source_agent };
    if locale == UiLocale::Ru {
        format!("Прочитай чекпоинт миграции сессии из {path_s} (перенос из {src}) и продолжи задачу с последней точки без повторения уже сделанных шагов.\n")
    } else {
        format!("Read the session migration checkpoint at {path_s} (migrated from {src}) and continue the task from the latest point without repeating completed work.\n")
    }
}
