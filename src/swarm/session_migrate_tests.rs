//! Unit, transcript extraction, lineage ledger, and MI gate tests for M2 Live Migration.

use super::*;
use crate::migrate_extract::TranscriptDigest;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicU64, Ordering};

static MIG_SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = MIG_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("akhterm-mig-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_sample_agy(dir: &Path) -> PathBuf {
    let p = dir.join("agy.jsonl");
    let body = concat!(
        "{\"type\":\"USER_INPUT\",\"content\":\"Fix shared workspace AGY context telemetry\"}\n",
        "{\"type\":\"PLANNER_RESPONSE\",\"response\":\"Found presence lock descriptor in /proc/pid/fd\",\"args\":{\"Path\":\"src/telemetry/telemetry_agy.rs\"}}\n",
        "{\"type\":\"TOOL_RESULT\",\"error\":\"cargo test failed: dead_code warning\"}\n",
        "{\"type\":\"USER_INPUT\",\"content\":\"Add remote SSH presence lock test too\"}\n",
    );
    fs::write(&p, body).unwrap();
    p
}

fn write_sample_claude(dir: &Path) -> PathBuf {
    let p = dir.join("claude.jsonl");
    let body = concat!(
        "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"Refactor policy engine\"}}\n",
        "{\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"content\":[{\"type\":\"text\",\"text\":\"Split gates into policy_gates.rs\"},{\"type\":\"tool_use\",\"input\":{\"file_path\":\"src/telemetry/policy_gates.rs\"}}]}}\n",
        "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":[{\"type\":\"tool_result\",\"is_error\":true,\"content\":\"MI 55.1 < 58.0\"}]}}\n",
    );
    fs::write(&p, body).unwrap();
    p
}

#[test]
fn extracts_agy_transcript_digest_cleanly() {
    let dir = temp_dir("agy");
    let d = extract_transcript_digest(&write_sample_agy(&dir), "AGY").expect("agy digest");
    assert_eq!(d.first_goal.as_deref(), Some("Fix shared workspace AGY context telemetry"));
    assert_eq!(d.latest_user.as_deref(), Some("Add remote SSH presence lock test too"));
    assert_eq!(d.touched_files, vec!["src/telemetry/telemetry_agy.rs"]);
    assert_eq!(d.recent_errors, vec!["cargo test failed: dead_code warning"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn extracts_claude_transcript_digest_cleanly() {
    let dir = temp_dir("claude");
    let d = extract_transcript_digest(&write_sample_claude(&dir), "Claude").expect("claude digest");
    assert_eq!(d.first_goal.as_deref(), Some("Refactor policy engine"));
    assert_eq!(d.touched_files, vec!["src/telemetry/policy_gates.rs"]);
    assert_eq!(d.recent_errors, vec!["MI 55.1 < 58.0"]);
    let _ = fs::remove_dir_all(&dir);
}

fn sample_migration_input() -> MigrationPackInput {
    MigrationPackInput {
        parent_sid: 9, session_title: "Productivity".into(), source_agent: "AGY".into(),
        target_label: "Claude".into(), source_ctx_tokens: 135_000, cwd: "/tmp/proj".into(),
        git_branch: Some("feature/156".into()), git_diff_stat: Some(" src/lib.rs | 12 +++++\n".into()),
        active_brief: None,
        health: ContextHealth::from_snapshot(&crate::telemetry::TokenSnapshot::default()),
        digest: Some(TranscriptDigest {
            source_kind: "AGY".into(), first_goal: Some("Implement cross-vendor teleport".into()),
            latest_user: Some("Wire Ctrl+Shift+M".into()),
            recent_decisions: vec!["Reuse schedule_agent_delivery".into()],
            touched_files: vec!["src/swarm/session_migrate.rs".into()],
            recent_errors: vec!["TOKEN=ghp_1234567890abcdef1234567890abcdef1234".into()],
            turn_count: 4,
        }),
        terminal_tail: "test result: ok".into(), locale: UiLocale::En,
    }
}

#[test]
fn compiles_scrubbed_checkpoint_and_stages_0600_file() {
    let dir = temp_dir("stage");
    let pack = build_migration_checkpoint(&sample_migration_input());
    assert!(pack.contains("Live Session Migration Checkpoint") && pack.contains("Implement cross-vendor teleport"));
    assert!(!pack.contains("ghp_1234567890abcdef1234567890abcdef1234"));
    let path = stage_migration_checkpoint(&dir, "AGY", MigrateTarget::Claude, &pack, 1700000).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(build_warm_start_prompt(&path, "AGY", UiLocale::Ru).contains("чекпоинт"));
    assert!(build_warm_start_prompt(&path, "AGY", UiLocale::En).contains("checkpoint"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn matches_shortcut_lineage_and_bilingual_palette_items() {
    let cs = GDK_CONTROL_MASK | GDK_SHIFT_MASK;
    assert!(is_migrate_shortcut('M' as c_uint, cs, 0) && is_migrate_shortcut(0x06cc, cs, KEYCODE_M));
    assert!(!is_migrate_shortcut('M' as c_uint, GDK_CONTROL_MASK, KEYCODE_M));
    record_migration(MigrationRecord {
        parent_sid: 77, child_sid: 88, source_agent: "AGY".into(), target_agent: "Codex".into(),
        source_ctx_tokens: 140_000, checkpoint_path: PathBuf::from("/tmp/m.md"), ts_secs: 42,
    });
    assert!(children_of(77).iter().any(|r| r.child_sid == 88 && r.target_agent == "Codex"));
    assert_eq!(build_palette_migrate_items(UiLocale::Ru).len(), 4);
    assert_eq!(build_palette_migrate_items(UiLocale::En).len(), 4);
    assert_eq!(target_button_caption(MigrateTarget::Agy, "AGY"), "AGY (fresh)");
}

#[test]
fn migration_modules_meet_grade_b_maintainability_index_target() {
    for (name, src) in [
        ("migrate_extract.rs", include_str!("migrate_extract.rs")),
        ("session_migrate.rs", include_str!("session_migrate.rs")),
    ] {
        let (_, _, mi) = crate::mi::compute_file_mi(src);
        assert!(mi >= 60.0, "{name} MI {mi:.2} must be >= 60.0");
    }
}
