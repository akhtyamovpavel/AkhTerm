//! User-remappable keyboard shortcuts and custom preferences container.

#[cfg(test)]
#[path = "custom_prefs_tests.rs"]
mod tests;

use std::collections::HashMap;
use std::ffi::c_uint;
use std::sync::{OnceLock, RwLock};

use crate::config::parse_bool_flag;
use crate::ffi::{GDK_CONTROL_MASK, GDK_MOD1_MASK, GDK_SHIFT_MASK};

pub use crate::color_presets::{
    apply_color_field, resolve_vte_colors, sync_global_color_scheme, ColorSchemeConfig,
};
#[cfg(test)]
pub use crate::color_presets::{parse_hex_rgba, preset_colors};
pub use crate::custom_actions::{try_dispatch_custom, ShortcutAction};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyBinding { pub ctrl: bool, pub shift: bool, pub alt: bool, pub keyval: u32 }

fn parse_key_token(tok: &str) -> Option<u32> {
    let lower = tok.trim().to_ascii_lowercase();
    if let Some(n) = lower.strip_prefix('f').and_then(|s| s.parse::<u32>().ok()) {
        return (1..=12).contains(&n).then_some(0xffbd + n);
    }
    let mut chars = lower.chars();
    let ch = chars.next()?;
    chars.next().is_none().then_some(u32::from(ch))
}

impl KeyBinding {
    pub fn parse_combo(raw: &str) -> Option<Self> {
        let mut b = Self { ctrl: false, shift: false, alt: false, keyval: 0 };
        for part in raw.split('+').map(str::trim).filter(|s| !s.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => b.ctrl = true,
                "shift" => b.shift = true,
                "alt" | "mod1" => b.alt = true,
                other => b.keyval = parse_key_token(other)?,
            }
        }
        (b.keyval != 0).then_some(b)
    }

    pub fn matches(self, keyval: c_uint, state: c_uint) -> bool {
        let mods = GDK_CONTROL_MASK | GDK_SHIFT_MASK | GDK_MOD1_MASK;
        let want = (if self.ctrl { GDK_CONTROL_MASK } else { 0 })
            | (if self.shift { GDK_SHIFT_MASK } else { 0 })
            | (if self.alt { GDK_MOD1_MASK } else { 0 });
        let norm = char::from_u32(keyval).map(|c| u32::from(c.to_ascii_lowercase())).unwrap_or(keyval);
        (state & mods) == want && norm == self.keyval
    }
}

#[derive(Clone, Debug, Default)]
pub struct KeymapConfig { pub bindings: HashMap<ShortcutAction, KeyBinding> }

impl KeymapConfig {
    pub fn apply_field(&mut self, action: &str, combo: &str) -> bool {
        let (Some(act), Some(kb)) = (ShortcutAction::parse_name(action), KeyBinding::parse_combo(combo)) else { return false };
        self.bindings.insert(act, kb);
        true
    }
}

#[derive(Clone, Debug)]
pub struct CustomPrefs { pub files_rsync: bool, pub scrollback_restore: bool, pub keymaps: KeymapConfig, pub color_scheme: ColorSchemeConfig }

impl Default for CustomPrefs {
    fn default() -> Self { Self { files_rsync: false, scrollback_restore: true, keymaps: KeymapConfig::default(), color_scheme: ColorSchemeConfig::default() } }
}

impl CustomPrefs {
    pub fn apply(&mut self, fields: &[&str]) -> bool {
        match fields {
            ["keymap", act, combo] => self.keymaps.apply_field(act, combo),
            ["files-rsync", raw] => parse_bool_flag(raw).map(|v| self.files_rsync = v).is_some(),
            ["scrollback-restore", raw] => parse_bool_flag(raw).map(|v| self.scrollback_restore = v).is_some(),
            [key, raw] => apply_color_field(&mut self.color_scheme, key, raw),
            _ => false,
        }
    }

    pub fn fallback(&mut self, guard: &mut crate::budget_guard::GuardConfig, fields: &[&str]) -> bool {
        if let [key, raw] = fields {
            if crate::budget_guard::apply_guard_config_field(guard, key, raw) {
                return true;
            }
        }
        self.apply(fields)
    }
}

static GLOBAL_KEYMAPS: OnceLock<RwLock<KeymapConfig>> = OnceLock::new();

pub fn sync_global_keymaps(cfg: &KeymapConfig) {
    if let Ok(mut g) = GLOBAL_KEYMAPS.get_or_init(|| RwLock::new(KeymapConfig::default())).write() { *g = cfg.clone(); }
}

pub fn match_custom_action(keyval: c_uint, state: c_uint) -> Option<ShortcutAction> {
    let g = GLOBAL_KEYMAPS.get()?.read().ok()?;
    g.bindings.iter().find(|(_, kb)| kb.matches(keyval, state)).map(|(act, _)| *act)
}
