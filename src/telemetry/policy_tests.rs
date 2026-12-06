//! Unit, real-git MI gate, and Maintainability Index tests for the Ring-0 Policy Engine.

use super::*;
use crate::policy_config::{discover_policy_file, parse_policy_toml, POLICY_FILE_NAME};
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_workspace(tag: &str) -> PathBuf {
    let n = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("akhterm-policy-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git").arg("-C").arg(dir).args(args).status().unwrap().success();
    assert!(ok, "git {args:?} failed in {}", dir.display());
}

fn init_temp_repo(tag: &str) -> PathBuf {
    let dir = temp_workspace(tag);
    run_git(&dir, &["init", "-q"]);
    run_git(&dir, &["config", "user.name", "AkhTerm Test"]);
    run_git(&dir, &["config", "user.email", "test@akhterm.local"]);
    dir
}

fn sample_bloated_rust() -> String {
    let mut s = String::from("fn huge(mut x: i32) -> i32 {\n");
    for i in 0..85 {
        s.push_str(&format!("    if x % {} == 0 && x > {} {{ x += {} + 1; }} else {{ x -= 1; }}\n", i + 2, i, i));
    }
    s.push_str("    x\n}\n");
    s
}

#[test]
fn discovers_policy_file_and_defaults_to_enforce_when_present_or_warn_when_absent() {
    let root = temp_workspace("discover");
    let sub = root.join("crates/core");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();

    assert_eq!(discover_policy_file(&sub, Some(&root)), None);
    assert_eq!(PolicyConfig::default_warn().mode, PolicyMode::Warn);

    let policy_path = root.join(POLICY_FILE_NAME);
    let toml = r#"
# repo constitution
[mi]
min_mi = 70.0 # strict
max_drop = 2.5
extensions = [".rs", "py"]

[leases]
enabled = true
ttl_secs = 90

[commands]
deny = ["git push --force", "rm -rf /"]

[loops]
burst_limit = 4
throttle_secs = 15
"#;
    fs::write(&policy_path, toml).unwrap();
    assert_eq!(discover_policy_file(&sub, Some(&root)).as_deref(), Some(policy_path.as_path()));

    let cfg = parse_policy_toml(toml, Some(policy_path));
    assert_eq!(cfg.mode, PolicyMode::Enforce);
    assert_eq!((cfg.mi.min_mi, cfg.mi.max_drop), (70.0, 2.5));
    assert_eq!(cfg.mi.extensions, vec!["rs", "py"]);
    assert_eq!((cfg.leases.enabled, cfg.leases.ttl_secs), (true, 90));
    assert_eq!(cfg.deny_commands, vec!["git push --force", "rm -rf /"]);
    assert_eq!((cfg.loop_burst_limit, cfg.loop_throttle_secs), (Some(4), Some(15)));
    let _ = fs::remove_dir_all(&root);
}

fn pane_ctx(pane_id: u64, agent: &str, branch: &str, cwd: &Path) -> GuardContext {
    GuardContext {
        pane_id,
        agent: agent.into(),
        branch: branch.into(),
        title: format!("{agent}-{pane_id}"),
        cwd: Some(cwd.to_path_buf()),
        siblings: Vec::new(),
    }
}

#[test]
fn file_lease_blocks_other_pane_in_enforce_warns_in_warn_and_releases_on_commit() {
    let dir = temp_workspace("lease");
    let file = dir.join("src/main.rs");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "fn main() {}\n").unwrap();

    let mut rt = PolicyRuntime::default();
    let enforce = PolicyConfig::default_with_mode(PolicyMode::Enforce, None);
    let warn = PolicyConfig::default_warn();
    let p1 = pane_ctx(1, "AGY", "main", &dir);
    let p2 = pane_ctx(2, "Claude", "main", &dir);
    let t0 = Instant::now();

    assert_eq!(evaluate_with_config(&mut rt, &enforce, &p1, "edit_file", "src/main.rs", t0), Ok(None));
    assert_eq!(evaluate_with_config(&mut rt, &enforce, &p1, "edit_file", "src/main.rs", t0), Ok(None));

    let blocked = evaluate_with_config(&mut rt, &enforce, &p2, "Edit", "src/main.rs", t0).unwrap_err();
    assert!(blocked.starts_with("throttle:0:[policy:file-lease]") && blocked.contains("AGY on 'main'"));
    assert_eq!(rt.stats().blocked, 1);

    let warned = evaluate_with_config(&mut rt, &warn, &p2, "Edit", "src/main.rs", t0).unwrap();
    assert!(warned.as_deref().is_some_and(|w| w.starts_with("warn:[policy:file-lease]")));
    assert_eq!(rt.stats().warned, 1);

    rt.set_override(2, Duration::from_secs(30), t0);
    let bypassed = evaluate_with_config(&mut rt, &enforce, &p2, "Edit", "src/main.rs", t0).unwrap();
    assert!(bypassed.as_deref().is_some_and(|w| w.starts_with("warn:[policy:file-lease]")));

    assert_eq!(evaluate_with_config(&mut rt, &enforce, &p1, "bash", "git commit -m ok", t0), Ok(None));
    assert_eq!(evaluate_with_config(&mut rt, &enforce, &p2, "Edit", "src/main.rs", t0), Ok(None));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn command_denylist_catches_normalized_destructive_commands() {
    let dir = temp_workspace("deny");
    let mut rt = PolicyRuntime::default();
    let cfg = PolicyConfig::default_with_mode(PolicyMode::Enforce, None);
    let ctx = pane_ctx(7, "Codex", "main", &dir);
    let now = Instant::now();

    let err = evaluate_with_config(&mut rt, &cfg, &ctx, "bash", "git   push   --force origin main", now).unwrap_err();
    assert!(err.contains("[policy:command]") && err.contains("git push --force"));
    assert_eq!(evaluate_with_config(&mut rt, &cfg, &ctx, "bash", "git status", now), Ok(None));
    assert_eq!(rt.audit_entries().len(), 1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mi_commit_gate_blocks_regression_and_allows_improvement_in_real_git_repo() {
    let repo = init_temp_repo("mi-gate");
    let src = repo.join("src");
    fs::create_dir_all(&src).unwrap();
    let f = src.join("clean.rs");
    fs::write(&f, "fn add(a: i32, b: i32) -> i32 {\n    let s = a + b;\n    s\n}\n").unwrap();
    run_git(&repo, &["add", "src/clean.rs"]);
    run_git(&repo, &["commit", "-qm", "init"]);

    fs::write(&f, sample_bloated_rust()).unwrap();
    run_git(&repo, &["add", "src/clean.rs"]);

    let mut rt = PolicyRuntime::default();
    let cfg = PolicyConfig::default_with_mode(PolicyMode::Enforce, None);
    let ctx = pane_ctx(3, "AGY", "main", &repo);
    let blocked = evaluate_with_config(&mut rt, &cfg, &ctx, "run_command", "git commit -m bad", Instant::now()).unwrap_err();
    assert!(blocked.contains("[policy:mi]") && blocked.contains("src/clean.rs"));

    fs::write(&f, "fn add(a: i32, b: i32) -> i32 {\n    let sum = a + b;\n    sum + 1\n}\n").unwrap();
    run_git(&repo, &["add", "src/clean.rs"]);
    assert_eq!(evaluate_with_config(&mut rt, &cfg, &ctx, "run_command", "git commit -m clean", Instant::now()), Ok(None));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn policy_modules_meet_grade_b_maintainability_index_target() {
    let checks = [
        ("policy_config.rs", include_str!("policy_config.rs"), 60.0),
        ("policy_gates.rs", include_str!("policy_gates.rs"), 60.0),
        ("policy_engine.rs", include_str!("policy_engine.rs"), 60.0),
    ];
    for (name, src, min) in checks {
        let (_, _, mi) = crate::mi::compute_file_mi(src);
        assert!(mi >= min, "{name} MI {mi:.2} must be >= {min:.1}");
    }
}
