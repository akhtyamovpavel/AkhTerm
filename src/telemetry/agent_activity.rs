//! Live agent step checklists, active tool labels, and subagent counters for AGY and Claude Code.

use std::fs;
use std::path::Path;

use crate::i18n::UiLocale;
use crate::sys::json_lite::{parse_json, JsonVal};
use crate::telemetry::{json_direct_value, json_str};

const MAX_STEPS: usize = 24;
const MAX_TOOL_CHARS: usize = 36;
const MAX_BADGE_TOOL_CHARS: usize = 18;
const MAX_TOOLTIP_STEPS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepStatus {
    Done,
    InProgress,
    Pending,
    Skipped,
    Failed,
}

const STEP_META: [(StepStatus, &str, &str); 5] = [
    (StepStatus::Done, "done", "✓"),
    (StepStatus::InProgress, "in_progress", "●"),
    (StepStatus::Pending, "pending", "○"),
    (StepStatus::Skipped, "skipped", "–"),
    (StepStatus::Failed, "failed", "✕"),
];

impl StepStatus {
    pub fn as_str(self) -> &'static str {
        STEP_META.iter().find(|r| r.0 == self).map_or("pending", |r| r.1)
    }

    pub fn icon(self) -> &'static str {
        STEP_META.iter().find(|r| r.0 == self).map_or("○", |r| r.2)
    }

    pub fn parse(raw: &str) -> Self {
        let low = raw.trim().to_ascii_lowercase();
        match low.as_str() {
            "completed" => Self::Done,
            "running" => Self::InProgress,
            "error" => Self::Failed,
            other => STEP_META.iter().find(|r| r.1 == other).map_or(Self::Pending, |r| r.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentStep {
    pub title: String,
    pub status: StepStatus,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentActivity {
    pub steps: Vec<AgentStep>,
    pub active_tool: Option<String>,
    pub active_subagents: usize,
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_owned();
    }
    let head: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{head}…")
}

fn strip_nested_quotes(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return inner.replace("\\\"", "\"").trim().to_owned();
    }
    trimmed.to_owned()
}

fn format_subagent_tag(count: usize, with_plus: bool) -> Option<String> {
    if count == 0 {
        return None;
    }
    if with_plus {
        Some(format!("+{count} sub"))
    } else {
        Some(format!("{count} sub"))
    }
}

fn pick_loc<'a>(locale: UiLocale, ru: &'a str, en: &'a str) -> &'a str {
    if locale == UiLocale::Ru {
        ru
    } else {
        en
    }
}

impl AgentActivity {
    pub fn has_data(&self) -> bool {
        let has_steps = !self.steps.is_empty();
        let has_tool = self.active_tool.is_some();
        let has_subs = self.active_subagents > 0;
        has_steps || has_tool || has_subs
    }

    pub fn step_counts(&self) -> Option<(usize, usize)> {
        if self.steps.is_empty() {
            return None;
        }
        let done = self.steps.iter().filter(|s| s.status == StepStatus::Done).count();
        Some((done, self.steps.len()))
    }

    pub fn current_step_title(&self) -> Option<&str> {
        let hit = self.steps.iter().find(|s| s.status == StepStatus::InProgress);
        hit.or_else(|| self.steps.iter().find(|s| s.status == StepStatus::Failed))
            .or_else(|| self.steps.iter().find(|s| s.status == StepStatus::Pending))
            .map(|s| s.title.as_str())
    }

    pub fn compact_badge(&self) -> Option<String> {
        let steps = self.step_counts().map(|(done, total)| format!("{done}/{total}"));
        let subs = format_subagent_tag(self.active_subagents, steps.is_some());
        let mut parts = Vec::with_capacity(2);
        parts.extend(steps);
        parts.extend(subs);
        if !parts.is_empty() {
            return Some(parts.join(" "));
        }
        self.active_tool.as_deref().map(|t| truncate_chars(t, MAX_BADGE_TOOL_CHARS))
    }

    fn format_card_steps(&self) -> Option<String> {
        let (done, total) = self.step_counts()?;
        if let Some(title) = self.current_step_title() {
            return Some(format!("✓ {done}/{total} · {}", truncate_chars(title, 34)));
        }
        Some(format!("✓ {done}/{total}"))
    }

    pub fn card_summary_line(&self, locale: UiLocale) -> Option<String> {
        let mut parts: Vec<String> = self.format_card_steps().into_iter().collect();
        parts.extend(self.active_tool.as_deref().map(|t| format!("⚙ {}", truncate_chars(t, 24))));
        if self.active_subagents > 0 {
            parts.push(format!("{} {}", self.active_subagents, pick_loc(locale, "субаг.", "sub")));
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    pub fn tooltip_section(&self, locale: UiLocale) -> Option<String> {
        if !self.has_data() {
            return None;
        }
        let mut lines = Vec::new();
        self.push_tooltip_steps(locale, &mut lines);
        self.push_tooltip_meta(locale, &mut lines);
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    fn push_tooltip_steps(&self, locale: UiLocale, lines: &mut Vec<String>) {
        let Some((done, total)) = self.step_counts() else {
            return;
        };
        let label = pick_loc(locale, "Шаги", "Steps");
        lines.push(format!("{label} ({done}/{total}):"));
        for step in self.steps.iter().take(MAX_TOOLTIP_STEPS) {
            lines.push(format!("  {} {}", step.status.icon(), step.title));
        }
        if self.steps.len() > MAX_TOOLTIP_STEPS {
            lines.push(format!("  … +{}", self.steps.len() - MAX_TOOLTIP_STEPS));
        }
    }

    fn push_tooltip_meta(&self, locale: UiLocale, lines: &mut Vec<String>) {
        if let Some(ref tool) = self.active_tool {
            let label = pick_loc(locale, "Инструмент", "Tool");
            lines.push(format!("{label}: {tool}"));
        }
        if self.active_subagents > 0 {
            let label = pick_loc(locale, "Субагенты", "Subagents");
            lines.push(format!("{label}: {}", self.active_subagents));
        }
    }
}

fn parse_step_object(item: &JsonVal) -> Option<AgentStep> {
    let raw_title = item
        .get("title")
        .or_else(|| item.get("content"))
        .or_else(|| item.get("subject"))
        .and_then(JsonVal::as_str)?;
    let title = raw_title.trim();
    if title.is_empty() {
        return None;
    }
    let status = item.get("status").and_then(JsonVal::as_str).map_or(StepStatus::Pending, StepStatus::parse);
    Some(AgentStep { title: title.to_owned(), status })
}

fn parse_steps_array(arr: &[JsonVal]) -> Vec<AgentStep> {
    let mut out = Vec::new();
    for item in arr.iter().take(MAX_STEPS) {
        if let Some(step) = parse_step_object(item) {
            out.push(step);
        }
    }
    out
}

fn parse_steps_value(val: &JsonVal) -> Option<Vec<AgentStep>> {
    if let Some(arr) = val.as_array() {
        return Some(parse_steps_array(arr));
    }
    let raw = val.as_str()?.trim();
    let decoded = parse_json(raw).ok()?;
    let arr = decoded.as_array()?;
    Some(parse_steps_array(arr))
}

fn extract_agy_tool_label(call: &JsonVal, name: &str) -> String {
    let summary = call
        .get("args")
        .and_then(|a| a.get("toolSummary"))
        .and_then(JsonVal::as_str)
        .map(strip_nested_quotes)
        .filter(|s| !s.is_empty());
    truncate_chars(summary.as_deref().unwrap_or(name), MAX_TOOL_CHARS)
}

fn apply_agy_call(call: &JsonVal, act: &mut AgentActivity) {
    let Some(name) = call.get("name").and_then(JsonVal::as_str) else {
        return;
    };
    if name == "update_steps" {
        if let Some(steps) = call.get("args").and_then(|a| a.get("steps")).and_then(parse_steps_value) {
            act.steps = steps;
        }
        return;
    }
    act.active_tool = Some(extract_agy_tool_label(call, name));
}

fn is_agy_turn_done(line: &str) -> bool {
    let is_planner = json_str(line, "type").as_deref() == Some("PLANNER_RESPONSE");
    let is_done = json_str(line, "status").as_deref() == Some("DONE");
    is_planner && is_done
}

pub fn apply_agy_activity(line: &str, act: &mut AgentActivity) {
    if !line.contains("\"tool_calls\"") {
        if is_agy_turn_done(line) {
            act.active_tool = None;
        }
        return;
    }
    let Some(raw_calls) = json_direct_value(line, "tool_calls") else { return };
    let Ok(JsonVal::Array(calls)) = parse_json(raw_calls) else { return };
    calls.iter().for_each(|call| apply_agy_call(call, act));
}

fn agy_subagents_dir(transcript_path: &Path) -> Option<std::path::PathBuf> {
    let logs = transcript_path.parent()?;
    let sys_gen = logs.parent()?;
    let dir = sys_gen.join("subagents");
    dir.is_dir().then_some(dir)
}

fn is_alive_subagent_file(path: &Path) -> bool {
    let is_json = path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("json"));
    if !is_json {
        return false;
    }
    fs::read_to_string(path).is_ok_and(|raw| raw.contains("SUBAGENT_STATE_ALIVE"))
}

pub fn count_agy_live_subagents(transcript_path: &Path) -> usize {
    let Some(dir) = agy_subagents_dir(transcript_path) else {
        return 0;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries.flatten().filter(|e| is_alive_subagent_file(&e.path())).count()
}

fn apply_claude_task_create(input: &JsonVal, act: &mut AgentActivity) {
    let Some(title) = input
        .get("subject")
        .or_else(|| input.get("content"))
        .and_then(JsonVal::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    if act.steps.len() < MAX_STEPS {
        act.steps.push(AgentStep { title: title.to_owned(), status: StepStatus::Pending });
    }
}

fn apply_claude_task_update(input: &JsonVal, act: &mut AgentActivity) {
    let Some(status) = input.get("status").and_then(JsonVal::as_str).map(StepStatus::parse) else {
        return;
    };
    let by_id = input
        .get("taskId")
        .and_then(JsonVal::as_str)
        .and_then(|s| s.parse::<usize>().ok())
        .and_then(|n| n.checked_sub(1));
    if let Some(step) = by_id.and_then(|i| act.steps.get_mut(i)) {
        step.status = status;
        return;
    }
    let subj = input.get("subject").and_then(JsonVal::as_str).unwrap_or("");
    if let Some(step) = act.steps.iter_mut().find(|s| !subj.is_empty() && s.title == subj) {
        step.status = status;
    }
}

fn apply_claude_named_tool(name: &str, input: Option<&JsonVal>, act: &mut AgentActivity) {
    if name == "TodoWrite" {
        if let Some(todos) = input.and_then(|i| i.get("todos")).and_then(parse_steps_value) {
            act.steps = todos;
        }
        return;
    }
    match (name, input) {
        ("TaskCreate", Some(inp)) => apply_claude_task_create(inp, act),
        ("TaskUpdate", Some(inp)) => apply_claude_task_update(inp, act),
        _ => act.active_tool = Some(truncate_chars(name, MAX_TOOL_CHARS)),
    }
}

fn apply_claude_tool_block(block: &JsonVal, act: &mut AgentActivity) {
    if block.get("type").and_then(JsonVal::as_str) != Some("tool_use") {
        return;
    }
    let Some(name) = block.get("name").and_then(JsonVal::as_str) else {
        return;
    };
    apply_claude_named_tool(name, block.get("input"), act);
}

fn is_claude_end_turn(line: &str) -> bool {
    let compact = line.contains("\"stop_reason\":\"end_turn\"");
    let spaced = line.contains("\"stop_reason\": \"end_turn\"");
    compact || spaced
}

pub fn apply_claude_activity(line: &str, act: &mut AgentActivity) {
    if !line.contains("\"tool_use\"") {
        if is_claude_end_turn(line) {
            act.active_tool = None;
        }
        return;
    }
    let Some(msg) = json_direct_value(line, "message") else { return };
    let Some(raw_content) = json_direct_value(msg, "content") else { return };
    let Ok(JsonVal::Array(blocks)) = parse_json(raw_content) else { return };
    blocks.iter().for_each(|b| apply_claude_tool_block(b, act));
}

#[cfg(test)]
#[path = "agent_activity_tests.rs"]
mod tests;
