//! Unit tests for AGY and Claude live step, tool, and subagent telemetry.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;
use crate::remote::protocol::{encode_status_json, ApprovalKind, RemotePaneSummary, RemoteStatusResponse, RemoteStep};
use crate::sys::json_lite::{parse_json, JsonVal};

fn temp_agy_brain(tag: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let root = std::env::temp_dir().join(format!("akhterm-act-{tag}-{nanos}"));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join(".system_generated/logs")).unwrap();
    fs::create_dir_all(root.join(".system_generated/subagents")).unwrap();
    root
}

#[test]
fn parses_agy_stringified_steps_tool_summary_and_done_reset() {
    let mut act = AgentActivity::default();
    let step_line = r#"{"type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"update_steps","args":{"steps":"[{\"status\":\"done\",\"title\":\"Inspect UI\"},{\"status\":\"in_progress\",\"title\":\"Собрать релиз v1.7\"},{\"status\":\"pending\",\"title\":\"Run tests\"}]"}}]}"#;
    apply_agy_activity(step_line, &mut act);
    assert_eq!(act.step_counts(), Some((1, 3)));
    assert_eq!(act.current_step_title(), Some("Собрать релиз v1.7"));
    assert_eq!(act.compact_badge().as_deref(), Some("1/3"));

    let tool_line = r#"{"type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[{"name":"run_command","args":{"toolSummary":"\"Unit test execution\""}}]}"#;
    apply_agy_activity(tool_line, &mut act);
    assert_eq!(act.active_tool.as_deref(), Some("Unit test execution"));

    let final_line = r#"{"type":"PLANNER_RESPONSE","status":"DONE","text":"All done"}"#;
    apply_agy_activity(final_line, &mut act);
    assert_eq!(act.active_tool, None);
}

#[test]
fn parses_agy_direct_steps_array_and_counts_alive_subagents() {
    let mut act = AgentActivity::default();
    let direct = r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"update_steps","args":{"steps":[{"title":"One","status":"done"},{"title":"Two","status":"failed"}]}}]}"#;
    apply_agy_activity(direct, &mut act);
    assert_eq!(act.steps.len(), 2);
    assert_eq!(act.steps[1].status, StepStatus::Failed);

    let root = temp_agy_brain("subagents");
    let tr = root.join(".system_generated/logs/transcript.jsonl");
    fs::write(&tr, "{}\n").unwrap();
    let subs = root.join(".system_generated/subagents");
    fs::write(subs.join("a.json"), r#"{"state":"SUBAGENT_STATE_ALIVE"}"#).unwrap();
    fs::write(subs.join("b.json"), r#"{"state":"SUBAGENT_STATE_COMPLETED"}"#).unwrap();
    fs::write(subs.join("c.json"), r#"{"state":"SUBAGENT_STATE_ALIVE"}"#).unwrap();
    act.active_subagents = count_agy_live_subagents(&tr);
    assert_eq!(act.active_subagents, 2);
    assert_eq!(act.compact_badge().as_deref(), Some("1/2 +2 sub"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn parses_claude_todowrite_task_create_update_and_end_turn() {
    let mut act = AgentActivity::default();
    let todo = r#"{"message":{"content":[{"type":"tool_use","name":"TodoWrite","input":{"todos":[{"content":"Audit parser","status":"completed"},{"content":"Wire sidebar","status":"in_progress"}]}}]}}"#;
    apply_claude_activity(todo, &mut act);
    assert_eq!(act.step_counts(), Some((1, 2)));
    assert_eq!(act.current_step_title(), Some("Wire sidebar"));

    let add = r#"{"message":{"content":[{"type":"tool_use","name":"TaskCreate","input":{"subject":"Add tests"}}]}}"#;
    let upd = r#"{"message":{"content":[{"type":"tool_use","name":"TaskUpdate","input":{"taskId":"3","status":"in_progress"}}]}}"#;
    let bash = r#"{"message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"cargo test"}}]}}"#;
    let stop = r#"{"message":{"stop_reason":"end_turn","content":[{"type":"text","text":"ok"}]}}"#;
    apply_claude_activity(add, &mut act);
    apply_claude_activity(upd, &mut act);
    apply_claude_activity(bash, &mut act);
    assert_eq!(act.steps[2].status, StepStatus::InProgress);
    assert_eq!(act.active_tool.as_deref(), Some("Bash"));
    apply_claude_activity(stop, &mut act);
    assert_eq!(act.active_tool, None);
}

#[test]
fn formats_bilingual_tooltips_swarm_summary_and_remote_json() {
    let act = AgentActivity {
        steps: vec![
            AgentStep { title: "Проверка".into(), status: StepStatus::Done },
            AgentStep { title: "Сборка UI".into(), status: StepStatus::InProgress },
        ],
        active_tool: Some("cargo test".into()),
        active_subagents: 1,
    };
    let ru = act.tooltip_section(UiLocale::Ru).unwrap();
    let en = act.tooltip_section(UiLocale::En).unwrap();
    assert!(ru.contains("Шаги (1/2):") && ru.contains("Инструмент: cargo test") && ru.contains("Субагенты: 1"));
    assert!(en.contains("Steps (1/2):") && en.contains("Tool: cargo test") && en.contains("Subagents: 1"));
    assert_eq!(act.card_summary_line(UiLocale::En).as_deref(), Some("✓ 1/2 · Сборка UI · ⚙ cargo test · 1 sub"));

    let status = RemoteStatusResponse {
        version: "1.6.1".into(),
        host_name: "box".into(),
        desktop_focused: true,
        mute_when_focused: false,
        active_tab_id: 1,
        panes: vec![RemotePaneSummary {
            pane_id: "1".into(), tab_id: 1, tab_title: "t".into(), active_tab: true, focused_pane: true,
            agent: "AGY".into(), repo_name: "akhterm".into(), branch_badge: "main".into(),
            is_worktree: false, ssh_host: None, state: "working".into(), elapsed_secs: Some(3),
            last_activity_unix: Some(1_765_000_000), context_badge: None, unread: false, preview_lines: vec![],
            approval_snippet: None, approval_id: None, approval_kind: Some(ApprovalKind::EnterConfirm),
            steps: vec![RemoteStep { title: "Проверка".into(), status: "done".into() }],
            active_tool: Some("cargo test".into()),
            active_subagents: 1,
        }],
    };
    let json = parse_json(&encode_status_json(&status)).unwrap();
    let pane = &json.get("panes").unwrap().as_array().unwrap()[0];
    assert_eq!(pane.get("active_subagents").and_then(JsonVal::as_u64), Some(1));
    assert_eq!(pane.get("active_tool").and_then(JsonVal::as_str), Some("cargo test"));
    assert_eq!(pane.get("steps").and_then(JsonVal::as_array).unwrap().len(), 1);
}

#[test]
fn agent_activity_meets_maintainability_index_gate() {
    let (sloc, cc, mi) = crate::telemetry::mi::compute_file_mi(include_str!("agent_activity.rs"));
    assert!(mi >= 62.0, "agent_activity.rs SLOC {sloc} CC {cc} MI {mi:.2} < 62.0");
}
