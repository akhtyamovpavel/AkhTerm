use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::{custom_prefs::CustomPrefs, i18n::UiLocale, paths::{config_path, expand_home, home_dir}, tabs::{is_profile_key, is_ssh_host, Tab}, theme_mode::ThemeMode};

pub const DEFAULT_FONT_DESC: &str = "DejaVu Sans Mono 10.5";
pub const DEFAULT_SCROLLBACK_LINES: usize = 15_000;
pub const MIN_SCROLLBACK_LINES: usize = 500;
pub const MAX_SCROLLBACK_LINES: usize = 500_000;
pub const DEFAULT_NOTIFY_SECS: u64 = 15;
pub const MAX_NOTIFY_SECS: u64 = 3_600;

const MANAGED_PREF_KEYS: [&str; 8] = [
    "theme",
    "locale",
    "font",
    "scrollback",
    "osc52",
    "ssh-mux",
    "gh-pr-poll",
    "notify-secs",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserPrefs {
    pub theme: ThemeMode,
    pub locale: UiLocale,
    pub font_desc: String,
    pub scrollback_lines: usize,
    pub osc52_enabled: bool,
    pub ssh_mux_enabled: bool,
    pub pr_ci_enabled: bool,
    pub notify_secs: u64,
}

impl Default for UserPrefs {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            locale: UiLocale::Auto,
            font_desc: DEFAULT_FONT_DESC.to_owned(),
            scrollback_lines: DEFAULT_SCROLLBACK_LINES,
            osc52_enabled: true,
            ssh_mux_enabled: false,
            pr_ci_enabled: false,
            notify_secs: DEFAULT_NOTIFY_SECS,
        }
    }
}

#[derive(Clone)]
pub struct LocalProfile {
    pub key: String,
    pub title: String,
    pub icon: String,
    pub directory: String,
    pub monitor: bool,
}

impl LocalProfile {
    fn shell() -> Self {
        Self {
            key: "shell".to_owned(),
            title: "Терминал".to_owned(),
            icon: "⌂".to_owned(),
            directory: home_dir(),
            monitor: false,
        }
    }

    pub fn resolve_cwd(&self, saved: &str) -> String {
        if valid_directory(saved) {
            return saved.to_owned();
        }
        if valid_directory(&self.directory) {
            return self.directory.clone();
        }
        home_dir()
    }
}

fn valid_directory(path: &str) -> bool {
    let path = Path::new(path);
    path.is_absolute() && path.is_dir()
}

pub struct WorkspaceConfig {
    pub profiles: Vec<LocalProfile>,
    pub startup: Vec<Tab>,
    pub watch: Vec<String>,
    pub ssh_mux_hosts: Vec<String>,
    pub shell: String,
    pub briefs_dir: Option<PathBuf>,
    pub mi_root: Option<String>,
    pub theme: Option<ThemeMode>,
    pub font_desc: String,
    pub scrollback_lines: usize,
    pub locale: UiLocale,
    pub osc52_enabled: bool,
    pub ssh_mux_enabled: bool,
    pub pr_ci_enabled: bool,
    pub notify_secs: u64,
    pub guard: crate::budget_guard::GuardConfig,
    pub custom: CustomPrefs,
    new_tab: String,
}

impl Default for WorkspaceConfig {
    fn default() -> Self {
        Self {
            profiles: vec![LocalProfile::shell()],
            startup: Vec::new(),
            watch: Vec::new(),
            ssh_mux_hosts: Vec::new(),
            shell: shell_path(),
            briefs_dir: None,
            mi_root: None,
            theme: None,
            font_desc: DEFAULT_FONT_DESC.to_owned(),
            scrollback_lines: DEFAULT_SCROLLBACK_LINES,
            locale: UiLocale::Auto,
            osc52_enabled: true,
            ssh_mux_enabled: false,
            pr_ci_enabled: false,
            notify_secs: DEFAULT_NOTIFY_SECS,
            guard: crate::budget_guard::GuardConfig::default(),
            custom: CustomPrefs::default(),
            new_tab: "shell".to_owned(),
        }
    }
}

fn shell_path() -> String {
    env::var("SHELL")
        .ok()
        .filter(|path| Path::new(path).is_absolute() && Path::new(path).is_file())
        .unwrap_or_else(|| "/bin/sh".to_owned())
}

pub fn parse_bool_flag(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" => Some(true),
        "off" | "false" | "0" => Some(false),
        _ => None,
    }
}

fn set_bool_pref(slot: &mut bool, raw: &str) -> bool {
    let Some(enabled) = parse_bool_flag(raw) else {
        return false;
    };
    *slot = enabled;
    true
}

impl WorkspaceConfig {
    pub fn load() -> Self {
        let path = config_path();
        match fs::read_to_string(&path) {
            Ok(content) => Self::parse(&content, &path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(error) => {
                eprintln!("AkhTerm: cannot read {}: {error}", path.display());
                Self::default()
            }
        }
    }

    pub fn parse(content: &str, path: &Path) -> Self {
        let mut config = Self::default();
        for (index, line) in content.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<_> = line.split('|').map(str::trim).collect();
            if line.contains('\0') || !config.apply(&fields) {
                eprintln!("AkhTerm: invalid setting in {}:{}", path.display(), index + 1);
            }
        }
        config
    }

    fn apply(&mut self, fields: &[&str]) -> bool {
        match fields {
            [kind @ ("local" | "monitor"), key, title, icon, cwd] if is_profile_key(key) => {
                self.add_profile(kind == &"monitor", key, title, icon, cwd);
            }
            ["new-tab", key] if is_profile_key(key) => self.new_tab = (*key).to_owned(),
            ["startup", key] if is_profile_key(key) => self.startup.push(Tab::local(key)),
            ["startup-ssh", host] if is_ssh_host(host) => self.startup.push(Tab::remote(host, None)),
            ["startup-ssh", host, tmux] if is_ssh_host(host) && !tmux.is_empty() => {
                self.startup.push(Tab::remote(host, Some(tmux)));
            }
            ["watch", host] if is_ssh_host(host) => self.watch.push((*host).to_owned()),
            ["ssh-mux-host", host] if is_ssh_host(host) => self.add_ssh_mux_host(host),
            ["shell", path] if Path::new(path).is_absolute() => self.shell = (*path).to_owned(),
            ["briefs", path] => self.briefs_dir = Some(PathBuf::from(expand_home(path))),
            ["mi-root", path] => self.mi_root = Some(expand_home(path)),
            _ => return self.apply_pref_field(fields),
        }
        true
    }

    fn apply_pref_field(&mut self, fields: &[&str]) -> bool {
        match fields {
            ["theme", mode] => self.set_theme(mode),
            ["font", desc] => self.set_font(desc),
            ["scrollback", raw] => self.set_scrollback(raw),
            ["locale", raw] => self.set_locale_pref(raw),
            ["osc52", raw] => set_bool_pref(&mut self.osc52_enabled, raw),
            ["ssh-mux", raw] => set_bool_pref(&mut self.ssh_mux_enabled, raw),
            ["gh-pr-poll", raw] => set_bool_pref(&mut self.pr_ci_enabled, raw),
            ["notify-secs", raw] => self.set_notify_secs(raw),
            _ => self.custom.fallback(&mut self.guard, fields),
        }
    }

    fn set_theme(&mut self, mode: &str) -> bool {
        let Some(parsed) = ThemeMode::parse_config(mode) else {
            return false;
        };
        self.theme = Some(parsed);
        true
    }

    fn set_font(&mut self, desc: &str) -> bool {
        let trimmed = desc.trim();
        if trimmed.is_empty() {
            return false;
        }
        self.font_desc = trimmed.to_owned();
        true
    }

    fn set_scrollback(&mut self, raw: &str) -> bool {
        let Ok(lines) = raw.trim().parse::<usize>() else {
            return false;
        };
        self.scrollback_lines = lines.clamp(MIN_SCROLLBACK_LINES, MAX_SCROLLBACK_LINES);
        true
    }

    fn set_locale_pref(&mut self, raw: &str) -> bool {
        let Some(loc) = UiLocale::from_config(raw) else {
            return false;
        };
        self.locale = loc;
        true
    }

    fn add_ssh_mux_host(&mut self, host: &str) {
        if !self.ssh_mux_hosts.iter().any(|h| h == host) {
            self.ssh_mux_hosts.push(host.to_owned());
        }
    }

    fn set_notify_secs(&mut self, raw: &str) -> bool {
        let Ok(secs) = raw.trim().parse::<u64>() else {
            return false;
        };
        self.notify_secs = secs.min(MAX_NOTIFY_SECS);
        true
    }

    fn add_profile(&mut self, monitor: bool, key: &str, title: &str, icon: &str, cwd: &str) {
        let profile = LocalProfile {
            key: key.to_owned(),
            title: title.to_owned(),
            icon: icon.to_owned(),
            directory: expand_home(cwd),
            monitor,
        };
        self.profiles.retain(|current| current.key != key);
        self.profiles.push(profile);
    }

    pub fn profile(&self, key: &str) -> LocalProfile {
        self.profiles
            .iter()
            .find(|profile| profile.key == key)
            .cloned()
            .unwrap_or_else(LocalProfile::shell)
    }

    pub fn new_tab(&self) -> Tab {
        Tab::local(&self.profile(&self.new_tab).key)
    }

    pub fn mi_directories(&self) -> Vec<String> {
        let mut paths: Vec<_> = self.profiles.iter().map(|p| p.directory.clone()).collect();
        paths.extend(self.mi_root.iter().cloned());
        let home = home_dir();
        paths.retain(|path| path != &home && valid_directory(path));
        paths.sort();
        paths.dedup();
        paths
    }

    pub fn to_user_prefs(&self, active_theme: ThemeMode) -> UserPrefs {
        UserPrefs {
            theme: self.theme.unwrap_or(active_theme),
            locale: self.locale,
            font_desc: self.font_desc.clone(),
            scrollback_lines: self.scrollback_lines,
            osc52_enabled: self.osc52_enabled,
            ssh_mux_enabled: self.ssh_mux_enabled,
            pr_ci_enabled: self.pr_ci_enabled,
            notify_secs: self.notify_secs,
        }
    }

    pub fn apply_user_prefs(&mut self, prefs: &UserPrefs) {
        let norm = normalize_prefs(prefs);
        self.theme = Some(norm.theme);
        self.locale = norm.locale;
        self.font_desc = norm.font_desc;
        self.scrollback_lines = norm.scrollback_lines;
        self.osc52_enabled = norm.osc52_enabled;
        self.ssh_mux_enabled = norm.ssh_mux_enabled;
        self.pr_ci_enabled = norm.pr_ci_enabled;
        self.notify_secs = norm.notify_secs;
    }
}

pub fn normalize_prefs(prefs: &UserPrefs) -> UserPrefs {
    let trimmed = prefs.font_desc.trim();
    let font_desc = if trimmed.is_empty() { DEFAULT_FONT_DESC } else { trimmed }.to_owned();
    UserPrefs {
        theme: prefs.theme, locale: prefs.locale, font_desc,
        scrollback_lines: prefs.scrollback_lines.clamp(MIN_SCROLLBACK_LINES, MAX_SCROLLBACK_LINES),
        osc52_enabled: prefs.osc52_enabled, ssh_mux_enabled: prefs.ssh_mux_enabled,
        pr_ci_enabled: prefs.pr_ci_enabled, notify_secs: prefs.notify_secs.min(MAX_NOTIFY_SECS),
    }
}

fn format_pref_line(key: &str, prefs: &UserPrefs) -> String {
    let flag = |b| if b { "on" } else { "off" };
    match key {
        "theme" => format!("theme | {}", prefs.theme.as_str()),
        "locale" => format!("locale | {}", prefs.locale.as_config_str()),
        "font" => format!("font | {}", prefs.font_desc),
        "scrollback" => format!("scrollback | {}", prefs.scrollback_lines),
        "osc52" => format!("osc52 | {}", flag(prefs.osc52_enabled)),
        "ssh-mux" => format!("ssh-mux | {}", flag(prefs.ssh_mux_enabled)),
        "gh-pr-poll" => format!("gh-pr-poll | {}", flag(prefs.pr_ci_enabled)),
        _ => format!("notify-secs | {}", prefs.notify_secs),
    }
}

fn managed_key_index(line: &str) -> Option<usize> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let (key, _) = trimmed.split_once('|')?;
    let key = key.trim();
    MANAGED_PREF_KEYS.iter().position(|&k| k == key)
}

pub fn update_config_content(existing: &str, prefs: &UserPrefs) -> String {
    let norm = normalize_prefs(prefs);
    let mut seen = [false; MANAGED_PREF_KEYS.len()];
    let mut lines = Vec::new();
    for raw_line in existing.lines() {
        if let Some(idx) = managed_key_index(raw_line) {
            if !seen[idx] {
                seen[idx] = true;
                lines.push(format_pref_line(MANAGED_PREF_KEYS[idx], &norm));
            }
        } else {
            lines.push(raw_line.to_owned());
        }
    }
    for (idx, &key) in MANAGED_PREF_KEYS.iter().enumerate() {
        if !seen[idx] {
            lines.push(format_pref_line(key, &norm));
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn write_config_atomic(path: &Path, content: &str) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let staged = path.with_extension(format!("conf.{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(&staged)?;
    if let Err(err) = file.write_all(content.as_bytes()).and_then(|()| fs::rename(&staged, path)) {
        let _ = fs::remove_file(&staged);
        return Err(err);
    }
    Ok(())
}

pub fn save_user_preferences(path: &Path, prefs: &UserPrefs) -> io::Result<()> {
    let existing = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err),
    };
    let updated = update_config_content(&existing, prefs);
    write_config_atomic(path, &updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_config_uses_local_shell_without_ssh_and_has_v1_defaults() {
        let config = WorkspaceConfig::default();
        assert_eq!(config.new_tab(), Tab::local("shell"));
        assert!(config.startup.is_empty() && config.watch.is_empty());
        assert_eq!(config.font_desc, DEFAULT_FONT_DESC);
        assert_eq!(config.scrollback_lines, 15_000);
        assert_eq!(config.locale, UiLocale::Auto);
        assert!(config.osc52_enabled);
        assert!(!config.ssh_mux_enabled && !config.pr_ci_enabled);
        assert!(config.ssh_mux_hosts.is_empty());
        assert_eq!(config.notify_secs, 15);
    }

    #[test]
    fn config_preserves_startup_order_and_requires_explicit_watch() {
        let text = concat!(
            "local | work | Workspace | ◇ | /work folder\n",
            "new-tab | work\n",
            "startup | work\n",
            "startup-ssh | devbox | work queue\n",
            "watch | monitored\n",
            "ssh-mux-host | bastion\n",
        );
        let config = WorkspaceConfig::parse(text, Path::new("test.conf"));
        assert_eq!(config.profile("work").directory, "/work folder");
        assert_eq!(config.new_tab(), Tab::local("work"));
        assert_eq!(config.startup, [Tab::local("work"), Tab::remote("devbox", Some("work queue"))]);
        assert_eq!(config.watch, ["monitored"]);
        assert_eq!(config.ssh_mux_hosts, ["bastion"]);
    }

    #[test]
    fn parses_optional_theme_setting_and_rejects_unknown_modes() {
        let light = WorkspaceConfig::parse("theme | light\n", Path::new("test.conf"));
        assert_eq!(light.theme, Some(ThemeMode::Light));
        let dark = WorkspaceConfig::parse("theme | dark\n", Path::new("test.conf"));
        assert_eq!(dark.theme, Some(ThemeMode::Dark));
        let invalid = WorkspaceConfig::parse("theme | solarized\n", Path::new("test.conf"));
        assert_eq!(invalid.theme, None);
    }

    #[test]
    fn parses_v1_pipe_preferences_with_clamping_and_validation() {
        let text = "font | JetBrains Mono 11\nscrollback | 999999\nlocale | ru\nosc52 | off\nssh-mux | on\ngh-pr-poll | on\nnotify-secs | 9999\n";
        let cfg = WorkspaceConfig::parse(text, Path::new("test.conf"));
        assert_eq!(cfg.font_desc, "JetBrains Mono 11");
        assert_eq!(cfg.scrollback_lines, MAX_SCROLLBACK_LINES);
        assert_eq!(cfg.locale, UiLocale::Ru);
        assert!(!cfg.osc52_enabled && cfg.ssh_mux_enabled && cfg.pr_ci_enabled && cfg.notify_secs == MAX_NOTIFY_SECS);
    }

    #[test]
    fn validates_lower_bounds_and_invalid_pipe_preferences() {
        let low = WorkspaceConfig::parse("scrollback | 10\nosc52 | 1\nssh-mux | 0\nnotify-secs | 0\n", Path::new("test.conf"));
        assert_eq!(low.scrollback_lines, MIN_SCROLLBACK_LINES);
        assert!(low.osc52_enabled && !low.ssh_mux_enabled && low.notify_secs == 0);

        let bad = WorkspaceConfig::parse("font |   \nscrollback | abc\nlocale | fr\nosc52 | maybe\nssh-mux | invalid\n", Path::new("test.conf"));
        assert_eq!(bad.font_desc, DEFAULT_FONT_DESC);
        assert_eq!(bad.scrollback_lines, DEFAULT_SCROLLBACK_LINES);
        assert!(bad.locale == UiLocale::Auto && bad.osc52_enabled && !bad.ssh_mux_enabled);
    }

    fn assert_preserved_config_lines(saved: &str) {
        for expected in [
            "# Top comment\n", "local | work | Workspace | ◇ | ~/projects\n",
            "monitor | mon | Top | 📈 | ~\n", "startup | work\n",
            "startup-ssh | devbox | main\n", "watch | devbox\n",
            "ssh-mux-host | bastion\n", "briefs | ~/notes\n", "mi-root | ~/code\n",
            "# theme | dark\n",
        ] {
            assert!(saved.contains(expected), "missing {expected}");
        }
    }

    fn assert_reparsed_roundtrip(saved: &str, path: &Path) {
        let reparsed = WorkspaceConfig::parse(saved, path);
        assert_eq!(reparsed.theme, Some(ThemeMode::Light));
        assert_eq!(reparsed.locale, UiLocale::En);
        assert_eq!(reparsed.font_desc, "IBM Plex Mono 11");
        assert_eq!(reparsed.scrollback_lines, 30_000);
        assert!(!reparsed.osc52_enabled && reparsed.ssh_mux_enabled && reparsed.pr_ci_enabled);
        assert_eq!(reparsed.ssh_mux_hosts, ["bastion"]);
        assert_eq!(reparsed.notify_secs, 45);
        assert_eq!(reparsed.watch, ["devbox"]);
    }

    #[test]
    fn save_user_preferences_preserves_comments_and_profiles_verbatim() {
        let dir = std::env::temp_dir().join(format!("akhterm_cfg_rt_{}", std::process::id()));
        let path = dir.join("config.conf");
        let _ = fs::remove_file(&path);
        let initial = concat!(
            "# Top comment\nlocal | work | Workspace | ◇ | ~/projects\n",
            "monitor | mon | Top | 📈 | ~\nstartup | work\nstartup-ssh | devbox | main\n",
            "watch | devbox\nssh-mux-host | bastion\nbriefs | ~/notes\nmi-root | ~/code\n",
            "# theme | dark\ntheme | dark\n",
        );
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, initial).unwrap();
        let prefs = UserPrefs {
            theme: ThemeMode::Light, locale: UiLocale::En, font_desc: "IBM Plex Mono 11".into(),
            scrollback_lines: 30_000, osc52_enabled: false, ssh_mux_enabled: true, pr_ci_enabled: true,
            notify_secs: 45,
        };
        save_user_preferences(&path, &prefs).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert_preserved_config_lines(&saved);
        assert_reparsed_roundtrip(&saved, &path);
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&dir);
    }

    #[test]
    fn config_module_maintains_baseline_mi() {
        let (_, _, mi) = crate::mi::compute_file_mi(include_str!("config.rs"));
        assert!(mi >= 60.49, "config.rs MI {mi:.2} < 60.49");
    }
}
