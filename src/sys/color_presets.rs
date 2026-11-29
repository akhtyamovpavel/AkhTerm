//! Built-in terminal color scheme presets, `#RRGGBB` parser, and runtime color resolution.

use std::sync::{OnceLock, RwLock};

use crate::ffi::GdkRGBA;
use crate::theme::vte_colors_for;
use crate::theme_mode::ThemeMode;

const PRESET_SPECS: &[(&str, &str)] = &[
    ("tokyo-night", "#c0caf5 #1a1b26 #7aa2f7 #15161e #f7768e #9ece6a #e0af68 #7aa2f7 #bb9af7 #7dcfff #a9b1d6 #414868 #f7768e #9ece6a #e0af68 #7aa2f7 #bb9af7 #7dcfff #c0caf5"),
    ("catppuccin-mocha", "#cdd6f4 #1e1e2e #f5e0dc #45475a #f38ba8 #a6e3a1 #f9e2af #89b4fa #f5c2e7 #94e2d5 #bac2de #585b70 #f38ba8 #a6e3a1 #f9e2af #89b4fa #f5c2e7 #94e2d5 #a6adc8"),
    ("gruvbox-dark", "#ebdbb2 #282828 #fabd2f #282828 #cc241d #98971a #d79921 #458588 #b16286 #689d6a #a89984 #928374 #fb4934 #b8bb26 #fabd2f #83a598 #d3869b #8ec07c #ebdbb2"),
    ("nord", "#d8dee9 #2e3440 #88c0d0 #3b4252 #bf616a #a3be8c #ebcb8b #81a1c1 #b48ead #88c0d0 #e5e9f0 #4c566a #bf616a #a3be8c #ebcb8b #81a1c1 #b48ead #8fbcbb #eceff4"),
    ("dracula", "#f8f8f2 #282a36 #ff79c6 #21222c #ff5555 #50fa7b #f1fa8c #bd93f9 #ff79c6 #8be9fd #f8f8f2 #6272a4 #ff6e6e #69ff94 #ffffa5 #d6acff #ff92df #a4ffff #ffffff"),
];

pub fn parse_hex_rgba(raw: &str) -> Option<GdkRGBA> {
    let hex = raw.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(GdkRGBA::rgb(r, g, b))
}

fn unpack_spec(spec: &str) -> Option<(GdkRGBA, GdkRGBA, GdkRGBA, [GdkRGBA; 16])> {
    let mut vals = Vec::with_capacity(19);
    for tok in spec.split_whitespace() { vals.push(parse_hex_rgba(tok)?); }
    if vals.len() != 19 { return None; }
    let mut ansi = [GdkRGBA::rgb(0, 0, 0); 16];
    ansi.copy_from_slice(&vals[3..19]);
    Some((vals[0], vals[1], vals[2], ansi))
}

pub fn preset_colors(name: &str) -> Option<(GdkRGBA, GdkRGBA, GdkRGBA, [GdkRGBA; 16])> {
    let needle = name.trim().to_ascii_lowercase();
    let (_, spec) = PRESET_SPECS.iter().find(|(k, _)| *k == needle)?;
    unpack_spec(spec)
}

#[derive(Clone, Debug)]
pub struct ColorSchemeConfig { pub preset: String, pub bg: Option<GdkRGBA>, pub fg: Option<GdkRGBA>, pub cursor: Option<GdkRGBA>, pub ansi: [Option<GdkRGBA>; 16] }

impl Default for ColorSchemeConfig {
    fn default() -> Self { Self { preset: "zinc".into(), bg: None, fg: None, cursor: None, ansi: [None; 16] } }
}

fn apply_ansi_slot(cfg: &mut ColorSchemeConfig, key: &str, rgba: GdkRGBA) -> bool {
    let Some(i) = key.strip_prefix("color-").and_then(|s| s.parse::<usize>().ok()).filter(|&i| i < 16) else {
        return false;
    };
    cfg.ansi[i] = Some(rgba);
    true
}

fn apply_color_token(cfg: &mut ColorSchemeConfig, key: &str, rgba: GdkRGBA) -> bool {
    match key {
        "color-bg" => cfg.bg = Some(rgba),
        "color-fg" => cfg.fg = Some(rgba),
        "color-cursor" => cfg.cursor = Some(rgba),
        _ => return apply_ansi_slot(cfg, key, rgba),
    }
    true
}

pub fn apply_color_field(cfg: &mut ColorSchemeConfig, key: &str, val: &str) -> bool {
    if key == "color-scheme" {
        let low = val.trim().to_ascii_lowercase();
        let valid = low == "zinc" || preset_colors(&low).is_some();
        if valid { cfg.preset = low; }
        return valid;
    }
    parse_hex_rgba(val).is_some_and(|rgba| apply_color_token(cfg, key, rgba))
}

fn apply_overrides(g: &ColorSchemeConfig, fg: &mut GdkRGBA, bg: &mut GdkRGBA, cur: &mut GdkRGBA, pal: &mut [GdkRGBA; 16]) {
    if let Some(v) = g.fg { *fg = v; }
    if let Some(v) = g.bg { *bg = v; }
    if let Some(v) = g.cursor { *cur = v; }
    for (slot, ov) in pal.iter_mut().zip(g.ansi) { if let Some(v) = ov { *slot = v; } }
}

static GLOBAL_COLORS: OnceLock<RwLock<ColorSchemeConfig>> = OnceLock::new();

pub fn sync_global_color_scheme(cfg: &ColorSchemeConfig) {
    if let Ok(mut g) = GLOBAL_COLORS.get_or_init(|| RwLock::new(ColorSchemeConfig::default())).write() { *g = cfg.clone(); }
}

pub fn resolve_vte_colors(mode: ThemeMode) -> (GdkRGBA, GdkRGBA, GdkRGBA, [GdkRGBA; 16]) {
    let (dfg, dbg, dcur, dpal) = vte_colors_for(mode);
    let (mut fg, mut bg, mut cur, mut pal) = (*dfg, *dbg, *dcur, *dpal);
    if let Some(g) = GLOBAL_COLORS.get().and_then(|l| l.read().ok()) {
        if let Some((pfg, pbg, pcur, ppal)) = preset_colors(&g.preset) { (fg, bg, cur, pal) = (pfg, pbg, pcur, ppal); }
        apply_overrides(&g, &mut fg, &mut bg, &mut cur, &mut pal);
    }
    (fg, bg, cur, pal)
}
