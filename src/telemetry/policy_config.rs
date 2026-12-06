//! Zero-crate `.akhterm-policy.toml` discovery and parser for the Ring-0 Agent Hypervisor.

use std::fs;
use std::path::{Path, PathBuf};

pub const POLICY_FILE_NAME: &str = ".akhterm-policy.toml";
const MAX_ASCENT_DEPTH: usize = 6;
const DEFAULT_MIN_MI: f64 = 60.0;
const DEFAULT_MAX_DROP: f64 = 3.0;
const DEFAULT_LEASE_TTL_SECS: u64 = 180;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyMode {
    Enforce,
    Warn,
    Off,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MiGateConfig {
    pub min_mi: f64,
    pub max_drop: f64,
    pub extensions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaseGateConfig {
    pub enabled: bool,
    pub ttl_secs: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutopilotConfig {
    pub auto_ci_fix: bool,
    pub auto_checkpoint_rot: bool,
    pub escalation_only_human: bool,
    pub cooldown_secs: u64,
}

impl Default for AutopilotConfig {
    fn default() -> Self {
        Self {
            auto_ci_fix: false,
            auto_checkpoint_rot: false,
            escalation_only_human: false,
            cooldown_secs: 300,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PolicyConfig {
    pub mode: PolicyMode,
    pub source_path: Option<PathBuf>,
    pub mi: MiGateConfig,
    pub leases: LeaseGateConfig,
    pub autopilot: AutopilotConfig,
    pub deny_commands: Vec<String>,
    pub loop_burst_limit: Option<u32>,
    pub loop_throttle_secs: Option<u64>,
}

fn default_code_extensions() -> Vec<String> {
    ["rs", "py", "ts", "tsx", "js", "go", "kt", "java", "c", "cpp", "h", "sh"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

fn default_deny_commands() -> Vec<String> {
    [
        "git push --force",
        "git push -f",
        "git reset --hard",
        "rm -rf /",
        "rm -rf ~",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

impl PolicyConfig {
    pub fn default_with_mode(mode: PolicyMode, source_path: Option<PathBuf>) -> Self {
        Self {
            mode,
            source_path,
            mi: MiGateConfig {
                min_mi: DEFAULT_MIN_MI,
                max_drop: DEFAULT_MAX_DROP,
                extensions: default_code_extensions(),
            },
            leases: LeaseGateConfig { enabled: true, ttl_secs: DEFAULT_LEASE_TTL_SECS },
            autopilot: AutopilotConfig::default(),
            deny_commands: default_deny_commands(),
            loop_burst_limit: None,
            loop_throttle_secs: None,
        }
    }

    pub fn default_warn() -> Self {
        Self::default_with_mode(PolicyMode::Warn, None)
    }
}

pub fn discover_policy_file(cwd: &Path, stop_at: Option<&Path>) -> Option<PathBuf> {
    let mut cur = cwd.to_path_buf();
    for _ in 0..=MAX_ASCENT_DEPTH {
        let candidate = cur.join(POLICY_FILE_NAME);
        if candidate.is_file() {
            return Some(candidate);
        }
        let at_stop = stop_at.is_some_and(|s| s == cur) || cur.join(".git").exists();
        if at_stop || !cur.pop() {
            break;
        }
    }
    None
}

pub fn load_policy_for_cwd(cwd: &Path) -> PolicyConfig {
    let home = PathBuf::from(crate::paths::home_dir());
    let Some(path) = discover_policy_file(cwd, Some(&home)) else {
        return PolicyConfig::default_warn();
    };
    match fs::read_to_string(&path) {
        Ok(raw) => parse_policy_toml(&raw, Some(path)),
        Err(_) => PolicyConfig::default_warn(),
    }
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && in_quotes {
            escaped = true;
        } else if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == '#' && !in_quotes {
            return &line[..idx];
        }
    }
    line
}

fn unquote_str(raw: &str) -> String {
    let t = raw.trim();
    t.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| t.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        .unwrap_or(t)
        .to_owned()
}

fn parse_str_array(raw: &str) -> Vec<String> {
    let inner = raw.trim().strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or("");
    inner
        .split(',')
        .map(unquote_str)
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_mode(raw: &str) -> Option<PolicyMode> {
    match unquote_str(raw).to_ascii_lowercase().as_str() {
        "enforce" | "strict" | "block" => Some(PolicyMode::Enforce),
        "warn" | "audit" => Some(PolicyMode::Warn),
        "off" | "disabled" => Some(PolicyMode::Off),
        _ => None,
    }
}

fn parse_bool(raw: &str) -> Option<bool> {
    match unquote_str(raw).to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

fn apply_root_key(cfg: &mut PolicyConfig, key: &str, val: &str) {
    if key == "mode" {
        if let Some(m) = parse_mode(val) {
            cfg.mode = m;
        }
    }
}

fn apply_mi_key(cfg: &mut PolicyConfig, key: &str, val: &str) {
    match key {
        "min_mi" => {
            if let Ok(v) = val.trim().parse::<f64>() {
                cfg.mi.min_mi = v.clamp(0.0, 100.0);
            }
        }
        "max_drop" => {
            if let Ok(v) = val.trim().parse::<f64>() {
                cfg.mi.max_drop = v.max(0.0);
            }
        }
        "extensions" => {
            cfg.mi.extensions = parse_str_array(val)
                .into_iter()
                .map(|s| s.trim_start_matches('.').to_ascii_lowercase())
                .collect();
        }
        _ => {}
    }
}

fn apply_leases_key(cfg: &mut PolicyConfig, key: &str, val: &str) {
    match key {
        "enabled" => {
            if let Some(b) = parse_bool(val) {
                cfg.leases.enabled = b;
            }
        }
        "ttl_secs" => {
            if let Ok(v) = val.trim().parse::<u64>() {
                cfg.leases.ttl_secs = v.clamp(10, 3600);
            }
        }
        _ => {}
    }
}

fn apply_commands_key(cfg: &mut PolicyConfig, key: &str, val: &str) {
    if key == "deny" {
        cfg.deny_commands = parse_str_array(val);
    }
}

fn apply_loops_key(cfg: &mut PolicyConfig, key: &str, val: &str) {
    match key {
        "burst_limit" => cfg.loop_burst_limit = val.trim().parse::<u32>().ok(),
        "throttle_secs" => cfg.loop_throttle_secs = val.trim().parse::<u64>().ok(),
        _ => {}
    }
}

fn apply_autopilot_key(cfg: &mut PolicyConfig, key: &str, val: &str) {
    match key {
        "auto_ci_fix" => if let Some(b) = parse_bool(val) { cfg.autopilot.auto_ci_fix = b; },
        "auto_checkpoint_rot" => if let Some(b) = parse_bool(val) { cfg.autopilot.auto_checkpoint_rot = b; },
        "escalation_only_human" => if let Some(b) = parse_bool(val) { cfg.autopilot.escalation_only_human = b; },
        "cooldown_secs" => if let Ok(v) = val.trim().parse::<u64>() { cfg.autopilot.cooldown_secs = v.clamp(15, 3600); },
        _ => {}
    }
}

fn apply_kv(cfg: &mut PolicyConfig, section: &str, key: &str, val: &str) {
    match section {
        "" => apply_root_key(cfg, key, val),
        "mi" => apply_mi_key(cfg, key, val),
        "leases" => apply_leases_key(cfg, key, val),
        "autopilot" => apply_autopilot_key(cfg, key, val),
        "commands" => apply_commands_key(cfg, key, val),
        "loops" => apply_loops_key(cfg, key, val),
        _ => {}
    }
}

pub fn parse_policy_toml(raw: &str, source_path: Option<PathBuf>) -> PolicyConfig {
    let mut cfg = PolicyConfig::default_with_mode(PolicyMode::Enforce, source_path);
    let mut section = String::new();
    for line in raw.lines() {
        let clean = strip_toml_comment(line).trim();
        if clean.is_empty() {
            continue;
        }
        if let Some(sec) = clean.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = sec.trim().to_ascii_lowercase();
            continue;
        }
        if let Some((k, v)) = clean.split_once('=') {
            apply_kv(&mut cfg, &section, k.trim(), v.trim());
        }
    }
    cfg
}
