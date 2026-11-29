use std::path::Path;

use super::*;
use crate::config::WorkspaceConfig;
use crate::telemetry::mi::compute_file_mi;
use crate::theme_mode::ThemeMode;

#[test]
fn parses_and_matches_custom_keybindings() {
    let mut km = KeymapConfig::default();
    assert!(km.apply_field("new-tab", "Alt+T"));
    assert!(km.apply_field("fullscreen", "F12"));
    assert!(!km.apply_field("unknown-action", "Ctrl+T"));
    assert!(!km.apply_field("new-tab", "Ctrl+UnknownKey"));

    let alt_t = km.bindings[&ShortcutAction::NewTab];
    assert!(alt_t.matches(u32::from(b't'), GDK_MOD1_MASK));
    assert!(alt_t.matches(u32::from(b'T'), GDK_MOD1_MASK));
    assert!(!alt_t.matches(u32::from(b't'), GDK_CONTROL_MASK));

    let f12 = km.bindings[&ShortcutAction::Fullscreen];
    assert!(f12.matches(0xffc9, 0));
    sync_global_keymaps(&km);
    assert_eq!(match_custom_action(u32::from(b'T'), GDK_MOD1_MASK), Some(ShortcutAction::NewTab));
    sync_global_keymaps(&KeymapConfig::default());
}

#[test]
fn parses_color_presets_hex_overrides_and_config_lines() {
    let raw_cfg = "\
        files-rsync | on\n\
        scrollback-restore | off\n\
        keymap | toggle-files | Ctrl+Alt+F\n\
        color-scheme | tokyo-night\n\
        color-bg | #112233\n\
        color-1 | #aa00bb\n";
    let cfg = WorkspaceConfig::parse(raw_cfg, Path::new("/tmp/test.conf"));
    assert!(cfg.custom.files_rsync && !cfg.custom.scrollback_restore);
    assert!(cfg.custom.keymaps.bindings.contains_key(&ShortcutAction::ToggleFiles));
    assert_eq!(cfg.custom.color_scheme.preset, "tokyo-night");

    sync_global_color_scheme(&cfg.custom.color_scheme);
    let (_fg, bg, _cur, pal) = resolve_vte_colors(ThemeMode::Dark);
    assert!((bg.red - (17.0 / 255.0)).abs() < 1e-6);
    assert!((pal[1].red - (170.0 / 255.0)).abs() < 1e-6);
    sync_global_color_scheme(&ColorSchemeConfig::default());
}

#[test]
fn all_builtin_color_presets_resolve() {
    for name in ["tokyo-night", "catppuccin-mocha", "gruvbox-dark", "nord", "dracula"] {
        assert!(preset_colors(name).is_some(), "missing preset {name}");
    }
    assert!(parse_hex_rgba("#12345z").is_none());
}

#[test]
fn custom_prefs_modules_meet_grade_b_mi() {
    for path in ["src/sys/color_presets.rs", "src/sys/custom_actions.rs", "src/sys/custom_prefs.rs"] {
        let raw = std::fs::read_to_string(path).unwrap();
        let (sloc, cc, mi) = compute_file_mi(&raw);
        assert!(mi >= 60.0, "{path} MI {mi:.2} < 60.0 (SLOC={sloc}, CC={cc})");
    }
}
