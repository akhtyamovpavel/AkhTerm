//! Per-pane restore specification: proxy environment, bound agent session, and allowlisted TUI apps.

use crate::proc_radar::shell_quote;
use crate::ssh_detect::exe_basename;

pub const PROXY_ENV_KEYS: [&str; 8] = [
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
];

const RESTORABLE_APPS: [&str; 29] = [
    "nvim", "vim", "vi", "nano", "micro", "hx", "helix", "emacs",
    "htop", "btop", "top", "nvtop", "iotop", "glances", "ncdu",
    "k9s", "lazydocker", "lazygit", "tig", "mc", "ranger", "yazi", "lf",
    "tmux", "mosh", "ssh", "less", "man", "watch",
];

const MAX_PROXY_ENV: usize = 8;
const MAX_AGENT_FLAGS: usize = 24;
const MAX_APP_ARGV: usize = 32;
const MAX_SESSION_ID_LEN: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentKind {
    Agy,
    Claude,
    Codex,
    OpenCode,
    Kimi,
    Dsh,
    Gemini,
    DeepSeek,
}

impl AgentKind {
    pub fn as_tag(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Kimi => "kimi",
            Self::Dsh => "dsh",
            Self::Gemini => "gemini",
            Self::DeepSeek => "deepseek",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag {
            "agy" => Some(Self::Agy),
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            "opencode" => Some(Self::OpenCode),
            "kimi" => Some(Self::Kimi),
            "dsh" => Some(Self::Dsh),
            "gemini" => Some(Self::Gemini),
            "deepseek" => Some(Self::DeepSeek),
            _ => None,
        }
    }

    pub fn from_detected_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "agy" | "antigravity" => Some(Self::Agy),
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            "opencode" => Some(Self::OpenCode),
            "kimi" => Some(Self::Kimi),
            "dsh" => Some(Self::Dsh),
            "gemini" => Some(Self::Gemini),
            "deepseek" => Some(Self::DeepSeek),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoredAgent {
    pub kind: AgentKind,
    pub session_id: Option<String>,
    pub extra_flags: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaneRestoreSpec {
    pub proxy_env: Vec<(String, String)>,
    pub agent: Option<RestoredAgent>,
    pub app_argv: Vec<String>,
}

pub fn is_valid_session_id(raw: &str) -> bool {
    let valid_len = !raw.is_empty() && raw.len() <= MAX_SESSION_ID_LEN;
    valid_len && raw.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub fn is_proxy_env_key(key: &str) -> bool {
    PROXY_ENV_KEYS.contains(&key)
}

pub fn is_allowlisted_app(argv: &[String]) -> bool {
    let Some(prog) = argv.first() else {
        return false;
    };
    let base = exe_basename(prog);
    RESTORABLE_APPS.contains(&base.as_str())
}

fn clean_token(raw: &str) -> Option<String> {
    let clean: String = raw.chars().filter(|c| !c.is_control()).collect();
    (!clean.is_empty()).then_some(clean)
}

pub fn sanitize_proxy_env(entries: &[(String, String)]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for key in PROXY_ENV_KEYS {
        if let Some((_, val)) = entries.iter().rfind(|(k, _)| k == key) {
            if let Some(clean) = clean_token(val) {
                out.push((key.to_owned(), clean));
            }
        }
    }
    out
}

fn sanitize_agent(agent: &RestoredAgent) -> RestoredAgent {
    let session_id = agent
        .session_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_valid_session_id(id))
        .map(str::to_owned);
    let extra_flags = agent
        .extra_flags
        .iter()
        .filter_map(|f| clean_token(f))
        .take(MAX_AGENT_FLAGS)
        .collect();
    RestoredAgent { kind: agent.kind, session_id, extra_flags }
}

fn sanitize_app_argv(argv: &[String]) -> Vec<String> {
    if !is_allowlisted_app(argv) {
        return Vec::new();
    }
    argv.iter().filter_map(|a| clean_token(a)).take(MAX_APP_ARGV).collect()
}

impl RestoredAgent {
    pub fn build_argv(&self) -> Vec<String> {
        let mut argv = vec![self.kind.as_tag().to_owned()];
        match self.kind {
            AgentKind::Codex => build_codex_argv(&mut argv, self),
            AgentKind::Dsh => build_dsh_argv(&mut argv, self),
            _ => build_standard_agent_argv(&mut argv, self),
        }
        argv
    }
}

fn build_codex_argv(argv: &mut Vec<String>, agent: &RestoredAgent) {
    argv.push("resume".to_owned());
    argv.extend(agent.extra_flags.iter().cloned());
    match &agent.session_id {
        Some(id) => argv.push(id.clone()),
        None => argv.push("--last".to_owned()),
    }
}

fn build_dsh_argv(argv: &mut Vec<String>, agent: &RestoredAgent) {
    if let Some(id) = &agent.session_id {
        argv.push("tui".to_owned());
        argv.push("--resume".to_owned());
        argv.push(id.clone());
    }
    argv.extend(agent.extra_flags.iter().cloned());
}

pub fn normalize_tab_panes(
    is_local: bool,
    max_idx: usize,
    panes: &[(usize, PaneRestoreSpec)],
) -> Vec<(usize, PaneRestoreSpec)> {
    if !is_local {
        return Vec::new();
    }
    let mut out: Vec<(usize, PaneRestoreSpec)> = Vec::new();
    for (idx, spec) in panes {
        upsert_clean_pane(&mut out, *idx, max_idx, spec);
    }
    out.sort_by_key(|(idx, _)| *idx);
    out
}

fn upsert_clean_pane(
    out: &mut Vec<(usize, PaneRestoreSpec)>,
    idx: usize,
    max_idx: usize,
    spec: &PaneRestoreSpec,
) {
    if idx > max_idx {
        return;
    }
    let clean = spec.sanitized();
    if clean.is_empty() {
        return;
    }
    if let Some(existing) = out.iter_mut().find(|(i, _)| *i == idx) {
        existing.1 = clean;
    } else {
        out.push((idx, clean));
    }
}

fn build_standard_agent_argv(argv: &mut Vec<String>, agent: &RestoredAgent) {
    argv.extend(agent.extra_flags.iter().cloned());
    if let Some((flag, val)) = resume_flag_pair(agent.kind, agent.session_id.as_deref()) {
        argv.push(flag.to_owned());
        if let Some(id) = val {
            argv.push(id.to_owned());
        }
    }
}

fn resume_flag_pair(kind: AgentKind, id: Option<&str>) -> Option<(&'static str, Option<&str>)> {
    match (kind, id) {
        (AgentKind::Agy, Some(id)) => Some(("--conversation", Some(id))),
        (AgentKind::Agy, None) => Some(("--continue", None)),
        (AgentKind::Claude, Some(id)) => Some(("--resume", Some(id))),
        (AgentKind::Claude, None) => Some(("--continue", None)),
        (AgentKind::OpenCode, Some(id)) => Some(("-s", Some(id))),
        (AgentKind::OpenCode, None) => Some(("-c", None)),
        (AgentKind::Kimi, Some(id)) => Some(("--session", Some(id))),
        (AgentKind::Kimi, None) => Some(("--continue", None)),
        _ => None,
    }
}

fn format_shell_argv(argv: &[String]) -> String {
    argv.iter().map(|a| shell_quote(a)).collect::<Vec<_>>().join(" ")
}

fn resume_app(mut argv: Vec<String>) -> Vec<String> {
    // Only the plain named-session form is safe to convert to attach-or-create.
    if let [program, command, flag, _] = argv.as_slice() {
        if exe_basename(program) == "tmux" && matches!(command.as_str(), "new" | "new-session") && flag == "-s" {
            argv.insert(2, "-A".into());
        }
    }
    argv
}

impl PaneRestoreSpec {
    pub fn is_empty(&self) -> bool {
        self.proxy_env.is_empty() && self.agent.is_none() && self.app_argv.is_empty()
    }

    pub fn has_launch_command(&self) -> bool {
        self.agent.is_some() || !self.app_argv.is_empty()
    }

    pub fn sanitized(&self) -> Self {
        let proxy_env = sanitize_proxy_env(&self.proxy_env);
        let agent = self.agent.as_ref().map(sanitize_agent);
        let app_argv = if agent.is_some() { Vec::new() } else { sanitize_app_argv(&self.app_argv) };
        Self { proxy_env, agent, app_argv }
    }

    pub fn build_launch_command(&self) -> Option<String> {
        let clean = self.sanitized();
        let argv = match &clean.agent {
            Some(agent) => agent.build_argv(),
            None if !clean.app_argv.is_empty() => resume_app(clean.app_argv),
            None => return None,
        };
        // The child already inherits proxy variables at spawn. Keep values out of VTE output.
        Some(format!(" {}\n", format_shell_argv(&argv)))
    }

    pub fn push_tokens(&self, tab_idx: usize, pane_idx: usize, out: &mut Vec<String>) {
        let clean = self.sanitized();
        if clean.is_empty() {
            return;
        }
        out.push("meta:pane".to_owned());
        out.push(tab_idx.to_string());
        out.push(pane_idx.to_string());
        push_env_tokens(&clean.proxy_env, out);
        push_agent_tokens(clean.agent.as_ref(), out);
        push_vec_tokens(&clean.app_argv, out);
    }

    pub fn decode_tokens<'a>(
        fields: &mut impl Iterator<Item = &'a str>,
    ) -> Option<(usize, usize, Self)> {
        let tab_idx = fields.next()?.parse().ok()?;
        let pane_idx = fields.next()?.parse().ok()?;
        let proxy_env = decode_env_tokens(fields)?;
        let agent = decode_agent_tokens(fields)?;
        let app_argv = decode_vec_tokens(fields, MAX_APP_ARGV)?;
        let spec = Self { proxy_env, agent, app_argv }.sanitized();
        Some((tab_idx, pane_idx, spec))
    }
}

fn push_env_tokens(env: &[(String, String)], out: &mut Vec<String>) {
    out.push(env.len().to_string());
    for (k, v) in env {
        out.push(k.clone());
        out.push(v.clone());
    }
}

fn push_agent_tokens(agent: Option<&RestoredAgent>, out: &mut Vec<String>) {
    let Some(a) = agent else {
        out.push(String::new());
        out.push(String::new());
        out.push("0".to_owned());
        return;
    };
    out.push(a.kind.as_tag().to_owned());
    out.push(a.session_id.clone().unwrap_or_default());
    push_vec_tokens(&a.extra_flags, out);
}

fn push_vec_tokens(items: &[String], out: &mut Vec<String>) {
    out.push(items.len().to_string());
    out.extend(items.iter().cloned());
}

fn decode_env_tokens<'a>(fields: &mut impl Iterator<Item = &'a str>) -> Option<Vec<(String, String)>> {
    let count: usize = fields.next()?.parse().ok()?;
    if count > MAX_PROXY_ENV {
        return None;
    }
    let mut env = Vec::with_capacity(count);
    for _ in 0..count {
        let key = fields.next()?.to_owned();
        let val = fields.next()?.to_owned();
        env.push((key, val));
    }
    Some(env)
}

fn decode_agent_tokens<'a>(fields: &mut impl Iterator<Item = &'a str>) -> Option<Option<RestoredAgent>> {
    let tag = fields.next()?;
    let sid = fields.next()?;
    let flags = decode_vec_tokens(fields, MAX_AGENT_FLAGS)?;
    if tag.is_empty() {
        return Some(None);
    }
    let kind = AgentKind::from_tag(tag)?;
    let session_id = (!sid.is_empty()).then(|| sid.to_owned());
    Some(Some(RestoredAgent { kind, session_id, extra_flags: flags }))
}

fn decode_vec_tokens<'a>(
    fields: &mut impl Iterator<Item = &'a str>,
    cap: usize,
) -> Option<Vec<String>> {
    let count: usize = fields.next()?.parse().ok()?;
    if count > cap {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(fields.next()?.to_owned());
    }
    Some(out)
}

struct DelayedPaneCmd {
    vte: *mut crate::ffi::GtkWidget,
    cmd: String,
}

extern "C" fn on_delayed_pane_restore(data: *mut std::ffi::c_void) -> std::ffi::c_int {
    if !data.is_null() {
        let payload = unsafe { Box::from_raw(data.cast::<DelayedPaneCmd>()) };
        if crate::app_state::has_live_vte(payload.vte) {
            if let Ok(c) = std::ffi::CString::new(payload.cmd.as_str()) {
                unsafe {
                    crate::ffi::vte_terminal_feed_child(payload.vte, c.as_ptr(), payload.cmd.len() as isize);
                }
            }
        }
    }
    0
}

pub fn schedule_pane_restore(vte: *mut crate::ffi::GtkWidget, spec: &PaneRestoreSpec) {
    if vte.is_null() {
        return;
    }
    if let Some(cmd) = spec.build_launch_command() {
        let payload = Box::into_raw(Box::new(DelayedPaneCmd { vte, cmd })).cast::<std::ffi::c_void>();
        unsafe { crate::ffi::g_timeout_add(300, on_delayed_pane_restore, payload) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::{SplitOrientation, SplitTree, Tab, TabMeta, TabsState};

    #[test]
    fn named_tmux_restore_reuses_live_session() {
        let argv = ["tmux", "new-session", "-s", "work"].map(String::from).to_vec();
        let spec = PaneRestoreSpec { app_argv: argv, ..Default::default() };
        assert_eq!(spec.build_launch_command().unwrap().trim(), "'tmux' 'new-session' '-A' '-s' 'work'");
    }

    #[test]
    fn builds_bound_session_resume_commands_for_agy_and_all_agents() {
        let agy = sample_agy_spec("7842b86b-6539-4591-93af-75709ae0ded4");
        assert_eq!(
            agy.build_launch_command().as_deref(),
            Some(" 'agy' '--model' 'gemini-3' '--conversation' '7842b86b-6539-4591-93af-75709ae0ded4'\n")
        );
        verify_other_agent_argvs();
    }

    fn sample_agy_spec(id: &str) -> PaneRestoreSpec {
        PaneRestoreSpec {
            proxy_env: vec![
                ("HTTP_PROXY".into(), "http://127.0.0.1:7890".into()),
                ("HTTPS_PROXY".into(), "https://proxy.example:8443".into()),
            ],
            agent: Some(RestoredAgent {
                kind: AgentKind::Agy,
                session_id: Some(id.into()),
                extra_flags: vec!["--model".into(), "gemini-3".into()],
            }),
            app_argv: Vec::new(),
        }
    }

    fn verify_other_agent_argvs() {
        let cases: &[(AgentKind, &str, &[&str], &[&str])] = &[
            (AgentKind::Claude, "sess-42", &["--dangerously-skip-permissions"], &["claude", "--dangerously-skip-permissions", "--resume", "sess-42"]),
            (AgentKind::Codex, "01a269fb-2751-7c71-af81-6172f32bfdbe", &["-m", "gpt-5"], &["codex", "resume", "-m", "gpt-5", "01a269fb-2751-7c71-af81-6172f32bfdbe"]),
            (AgentKind::OpenCode, "ses_abc123", &[], &["opencode", "-s", "ses_abc123"]),
            (AgentKind::Kimi, "k-1", &[], &["kimi", "--session", "k-1"]),
            (AgentKind::Dsh, "d-7", &[], &["dsh", "tui", "--resume", "d-7"]),
        ];
        for (kind, id, flags, expected) in cases {
            let agent = RestoredAgent {
                kind: *kind,
                session_id: Some((*id).into()),
                extra_flags: flags.iter().map(|s| (*s).to_owned()).collect(),
            };
            assert_eq!(agent.build_argv(), expected.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        }
    }

    #[test]
    fn allowlists_safe_tui_apps_and_rejects_destructive_commands() {
        let ok = PaneRestoreSpec {
            proxy_env: Vec::new(),
            agent: None,
            app_argv: vec!["nvim".into(), "src/main.rs".into()],
        };
        assert_eq!(ok.build_launch_command().as_deref(), Some(" 'nvim' 'src/main.rs'\n"));

        let bad = PaneRestoreSpec {
            proxy_env: Vec::new(),
            agent: None,
            app_argv: vec!["rm".into(), "-rf".into(), "/tmp/x".into()],
        };
        assert!(bad.sanitized().is_empty());
        assert_eq!(bad.build_launch_command(), None);
    }

    #[test]
    fn tabs_state_round_trips_meta_pane_for_primary_and_split_panes() {
        let tree = SplitTree::split(SplitOrientation::Horizontal, SplitTree::Primary, SplitTree::Pane("/tmp/side".into()));
        let spec0 = PaneRestoreSpec {
            proxy_env: vec![("HTTPS_PROXY".into(), "http://127.0.0.1:8001".into())],
            agent: Some(RestoredAgent {
                kind: AgentKind::Agy,
                session_id: Some("conv-uuid-1".into()),
                extra_flags: vec!["--effort".into(), "high".into()],
            }),
            app_argv: Vec::new(),
        };
        let spec1 = PaneRestoreSpec {
            proxy_env: vec![("HTTP_PROXY".into(), "http://10.0.0.2:3128".into())],
            agent: None,
            app_argv: vec!["lazygit".into()],
        };
        let state = TabsState::with_meta(
            0,
            vec![Tab::Local { profile: "shell".into(), cwd: "/tmp/main".into() }],
            vec![TabMeta {
                pinned_title: Some("Агент · ЦУ".into()),
                splits: Some(tree),
                panes: vec![(0, spec0.clone()), (1, spec1.clone())],
            }],
        );
        let decoded = TabsState::decode(&state.encode()).expect("decode tabs-v2 with meta:pane");
        assert_eq!(decoded, state);
        assert_eq!(decoded.pane_restore_at(0, 0), Some(&spec0));
        assert_eq!(decoded.pane_restore_at(0, 1), Some(&spec1));
    }

    #[test]
    fn pane_restore_module_meets_mi_target() {
        let (_, _, mi) = crate::mi::compute_file_mi(include_str!("pane_restore.rs"));
        assert!(mi >= 60.0, "pane_restore.rs MI = {mi:.2}");
    }
}
