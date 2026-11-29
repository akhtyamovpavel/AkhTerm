//! Session/daily model & project cost budgets, TSV spend ledger, and token popover enrichment.

use std::{collections::{BTreeMap, HashMap}, fs, path::Path, sync::{Mutex, OnceLock}, time::{SystemTime, UNIX_EPOCH}};
use crate::{app_state::AppState, config::parse_bool_flag, i18n::{current_locale, UiLocale}, paths::{shorten_home, state_dir, write_state_file}, session::TermSession, telemetry::{ContextAlert, TelemetrySource, TokenSnapshot, TokensViewData}};

const WARN_RATIO: f64 = 0.80;
const MIN_PERSIST_DELTA_USD: f64 = 0.0005;
static GUARD_CFG: OnceLock<Mutex<GuardConfig>> = OnceLock::new();
static LEDGER_STATE: OnceLock<Mutex<Option<BudgetLedger>>> = OnceLock::new();
static PANE_SPEND: OnceLock<Mutex<(f64, HashMap<u64, f64>)>> = OnceLock::new();

#[derive(Clone, Debug, PartialEq)]
pub struct GuardConfig {
    pub session_cap_usd: Option<f64>, pub daily_cap_usd: Option<f64>,
    pub loop_burst_limit: u32, pub loop_throttle_secs: u64,
    pub paste_guard_enabled: bool, pub redact_secrets_enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BudgetLedger {
    pub day: String, pub by_project: BTreeMap<String, f64>, pub by_model: BTreeMap<String, f64>,
    pub session_hwm: HashMap<String, f64>, pub last_saved_total: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionCostSample {
    pub key: String, pub pane_ids: Vec<u64>, pub project: String, pub model: String, pub cost_usd: f64, pub is_active: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BudgetSnapshot {
    pub active_session_usd: f64, pub daily_total_usd: f64,
    pub session_cap: Option<f64>, pub daily_cap: Option<f64>,
    pub session_exceeded: bool, pub daily_exceeded: bool,
    pub session_warn: bool, pub daily_warn: bool,
    pub top_models: Vec<(String, f64)>, pub top_projects: Vec<(String, f64)>,
}

impl Default for GuardConfig {
    fn default() -> Self {
        let (session_cap_usd, daily_cap_usd) = (None, None);
        let (loop_burst_limit, loop_throttle_secs) = (8, 5);
        Self { session_cap_usd, daily_cap_usd, loop_burst_limit, loop_throttle_secs, paste_guard_enabled: true, redact_secrets_enabled: true }
    }
}

pub fn current_config() -> GuardConfig {
    let lock = GUARD_CFG.get_or_init(|| Mutex::new(GuardConfig::default()));
    let guard = lock.lock();
    guard.map(|g| g.clone()).unwrap_or_default()
}

pub fn sync_global_config(cfg: &GuardConfig) {
    crate::secret_redact::set_enabled(cfg.redact_secrets_enabled);
    let lock = GUARD_CFG.get_or_init(|| Mutex::new(GuardConfig::default()));
    if let Ok(mut g) = lock.lock() {
        *g = cfg.clone();
    }
}

fn parse_budget_cap(raw: &str) -> Result<Option<f64>, ()> {
    let trimmed = raw.trim();
    if matches!(trimmed.to_ascii_lowercase().as_str(), "off" | "none" | "0" | "0.0" | "0.00") { return Ok(None); }
    let val = trimmed.trim_start_matches('$').parse::<f64>().map_err(|_| ())?;
    if val.is_finite() && val > 0.0 && val <= 100_000.0 { Ok(Some(val)) } else { Err(()) }
}

pub fn apply_guard_config_field(cfg: &mut GuardConfig, key: &str, raw: &str) -> bool {
    match key {
        "session-budget-usd" => parse_budget_cap(raw).map(|v| cfg.session_cap_usd = v).is_ok(),
        "daily-budget-usd" => parse_budget_cap(raw).map(|v| cfg.daily_cap_usd = v).is_ok(),
        "loop-burst-limit" => raw.trim().parse::<u32>().map(|n| cfg.loop_burst_limit = if n == 0 { 0 } else { n.clamp(2, 100) }).is_ok(),
        "loop-throttle-secs" => raw.trim().parse::<u64>().map(|v| cfg.loop_throttle_secs = v.min(300)).is_ok(),
        "paste-guard" => parse_bool_flag(raw).map(|v| cfg.paste_guard_enabled = v).is_some(),
        "redact-secrets" => parse_bool_flag(raw).map(|v| cfg.redact_secrets_enabled = v).is_some(),
        _ => false,
    }
}

fn model_rates_per_m(hint: &str) -> (f64, f64) {
    let low = hint.to_ascii_lowercase();
    if low.contains("opus") { return (15.0, 75.0); }
    if low.contains("haiku") { return (0.8, 4.0); }
    if low.contains("codex") || low.contains("gpt") || low.contains("o3") || low.contains("o4") { return (2.5, 10.0); }
    if low.contains("agy") || low.contains("gemini") { return (1.25, 5.0); }
    (3.0, 15.0)
}

pub fn estimate_snapshot_cost_usd(snap: &TokenSnapshot, agent_hint: &str) -> f64 {
    if let Some(c) = snap.cost_usd.filter(|c| c.is_finite() && *c >= 0.0) { return c; }
    if matches!(snap.source, TelemetrySource::None) && snap.total_tokens() == 0 { return 0.0; }
    let hint = if agent_hint.is_empty() { snap.source.label() } else { agent_hint };
    let (in_r, out_r) = model_rates_per_m(hint);
    let raw = (snap.input_tokens as f64) * in_r + (snap.cache_write_tokens as f64) * (in_r * 1.25)
        + (snap.cache_tokens as f64) * (in_r * 0.10) + (snap.output_tokens as f64) * out_r;
    raw / 1_000_000.0
}

pub fn utc_today_date_for(secs: u64) -> String {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{month:02}-{day:02}", (yoe as i64) + era * 400 + i64::from(month <= 2))
}

fn sanitize_tsv_key(raw: &str) -> String {
    let cleaned: String = raw.chars().map(|c| if matches!(c, '\t' | '\n' | '\r') { ' ' } else { c }).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() { "local".to_owned() } else { trimmed.to_owned() }
}

impl BudgetLedger {
    pub fn for_day(day: String) -> Self {
        let base = BudgetLedger { day, ..Default::default() };
        let empty_ok = base.by_project.is_empty();
        if empty_ok { base } else { base }
    }

    pub fn ensure_day(&mut self, today: &str) {
        if self.day == today { return; }
        self.day = today.to_owned();
        self.by_project.clear();
        self.by_model.clear();
        self.session_hwm.clear();
        self.last_saved_total = 0.0;
    }

    pub fn record_session(&mut self, key: &str, project: &str, model: &str, cost_usd: f64) {
        if !cost_usd.is_finite() || cost_usd <= 0.0 { return; }
        let prev = self.session_hwm.get(key).copied().unwrap_or(0.0);
        if cost_usd <= prev + 1e-9 { return; }
        let delta = cost_usd - prev;
        self.session_hwm.insert(key.to_owned(), cost_usd);
        *self.by_project.entry(sanitize_tsv_key(project)).or_insert(0.0) += delta;
        *self.by_model.entry(sanitize_tsv_key(model)).or_insert(0.0) += delta;
    }

    pub fn daily_total(&self) -> f64 {
        let model_sum: f64 = self.by_model.values().copied().sum();
        let proj_sum: f64 = self.by_project.values().copied().sum();
        let best = model_sum.max(proj_sum);
        best
    }

    pub fn serialize_tsv(&self) -> String {
        let mut lines = vec![format!("day\t{}", self.day)];
        for (proj, usd) in &self.by_project { lines.push(format!("project\t{}\t{usd:.6}", sanitize_tsv_key(proj))); }
        for (model, usd) in &self.by_model { lines.push(format!("model\t{}\t{usd:.6}", sanitize_tsv_key(model))); }
        format!("{}\n", lines.join("\n"))
    }

    pub fn parse_tsv(raw: &str, today: &str) -> Self {
        let (mut out, mut file_day) = (Self::for_day(today.to_owned()), String::new());
        for line in raw.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            match parts.as_slice() {
                ["day", d] => file_day = (*d).trim().to_owned(),
                ["project", k, v] => insert_parsed_usd(&mut out.by_project, k, v),
                ["model", k, v] => insert_parsed_usd(&mut out.by_model, k, v),
                _ => {}
            }
        }
        if file_day != today { Self::for_day(today.to_owned()) } else { out.last_saved_total = out.daily_total(); out }
    }
}

fn insert_parsed_usd(map: &mut BTreeMap<String, f64>, key: &str, raw_val: &str) {
    if let Ok(v) = raw_val.trim().parse::<f64>() {
        if v.is_finite() && v > 0.0 {
            *map.entry(sanitize_tsv_key(key)).or_insert(0.0) += v;
        }
    }
}

pub fn load_ledger(path: &Path, today: &str) -> BudgetLedger {
    let raw = fs::read_to_string(path);
    match raw {
        Ok(content) => BudgetLedger::parse_tsv(&content, today),
        Err(_) => BudgetLedger::for_day(today.to_owned()),
    }
}

pub fn save_ledger(path: &Path, ledger: &mut BudgetLedger) {
    let body = ledger.serialize_tsv();
    if write_state_file(path, &body).is_ok() {
        ledger.last_saved_total = ledger.daily_total();
    }
}

fn sorted_top(map: &BTreeMap<String, f64>, limit: usize) -> Vec<(String, f64)> {
    let mut items: Vec<(String, f64)> = map.iter().map(|(k, v)| (k.clone(), *v)).collect();
    items.sort_by(|a, b| b.1.total_cmp(&a.1));
    items.truncate(limit);
    items
}

fn eval_cap_flags(val: f64, cap: Option<f64>) -> (bool, bool) {
    match cap {
        Some(c) if c > 0.0 => (val >= c, val >= c * WARN_RATIO),
        _ => (false, false),
    }
}

pub fn evaluate_ledger_and_caps(
    today: &str, samples: &[SessionCostSample], cfg: &GuardConfig, ledger: &mut BudgetLedger,
) -> BudgetSnapshot {
    ledger.ensure_day(today);
    let mut active_session_usd = 0.0f64;
    for s in samples {
        ledger.record_session(&s.key, &s.project, &s.model, s.cost_usd);
        if s.is_active { active_session_usd = active_session_usd.max(s.cost_usd); }
    }
    let daily_total_usd = ledger.daily_total();
    let (session_exceeded, session_warn) = eval_cap_flags(active_session_usd, cfg.session_cap_usd);
    let (daily_exceeded, daily_warn) = eval_cap_flags(daily_total_usd, cfg.daily_cap_usd);
    BudgetSnapshot {
        active_session_usd, daily_total_usd, session_cap: cfg.session_cap_usd, daily_cap: cfg.daily_cap_usd,
        session_exceeded, daily_exceeded, session_warn, daily_warn,
        top_models: sorted_top(&ledger.by_model, 3), top_projects: sorted_top(&ledger.by_project, 3),
    }
}

fn budget_labels(locale: UiLocale) -> (&'static str, &'static str, &'static str, &'static str, &'static str) {
    if locale == UiLocale::Ru {
        ("Бюджеты расхода", "Сессия", "Сегодня", "Модели", "Проекты")
    } else {
        ("Spend Budgets", "Session", "Today", "Models", "Projects")
    }
}

pub fn format_budget_markup(snap: &BudgetSnapshot, locale: UiLocale) -> Option<String> {
    if snap.daily_total_usd < 0.005 && snap.active_session_usd < 0.005 && snap.session_cap.is_none() && snap.daily_cap.is_none() {
        return None;
    }
    let (hdr, sess_lbl, day_lbl, mdl_lbl, prj_lbl) = budget_labels(locale);
    let (s_cap, d_cap) = (snap.session_cap.map_or(String::new(), |c| format!(" / ${c:.2}")), snap.daily_cap.map_or(String::new(), |c| format!(" / ${c:.2}")));
    let mut lines = vec![format!("<b>{hdr}</b>: {sess_lbl} ${:.2}{s_cap} · {day_lbl} ${:.2}{d_cap}", snap.active_session_usd, snap.daily_total_usd)];
    let fmt = |xs: &[(String, f64)]| xs.iter().map(|(k, v)| format!("{k} ${v:.2}")).collect::<Vec<_>>().join(", ");
    if !snap.top_models.is_empty() { lines.push(format!("    {mdl_lbl}: {}", fmt(&snap.top_models))); }
    if !snap.top_projects.is_empty() { lines.push(format!("    {prj_lbl}: {}", fmt(&snap.top_projects))); }
    Some(lines.join("\n"))
}

fn make_cost_sample(
    snap: &TokenSnapshot, agent: &str, key: String, pane_ids: Vec<u64>, project: String, is_active: bool,
) -> SessionCostSample {
    let model = if !agent.is_empty() { agent.to_owned() } else { snap.source.label().to_owned() };
    let cost_usd = estimate_snapshot_cost_usd(snap, agent);
    SessionCostSample { key, pane_ids, project, model, cost_usd, is_active }
}

fn push_session_samples(s: &TermSession, project: String, active_id: usize, out: &mut Vec<SessionCostSample>) {
    if s.pane_registry.is_empty() {
        let key = s.telemetry.transcript_key().unwrap_or_else(|| format!("sess:{}", s.id));
        out.push(make_cost_sample(s.telemetry.snapshot(), &s.effective_agent(), key, Vec::new(), project, s.id == active_id));
        return;
    }
    for p in s.pane_registry.panes() {
        let key = p.telemetry.transcript_key().unwrap_or_else(|| format!("pane:{}", p.id.raw()));
        out.push(make_cost_sample(p.telemetry.snapshot(), &p.effective_agent(), key, vec![p.id.raw()], project.clone(), s.id == active_id && p.vte == s.active_vte()));
    }
}

fn collect_app_cost_samples(app: &AppState) -> Vec<SessionCostSample> {
    let mut out = Vec::with_capacity(app.sessions.len());
    for s in &app.sessions {
        let raw_dir = s.active_local_cwd().unwrap_or_else(|| s.cwd.clone());
        let project = if raw_dir.is_empty() { s.title.clone() } else { shorten_home(&raw_dir) };
        push_session_samples(s, project, app.active_id, &mut out);
    }
    out
}

fn apply_cap_badge(snap: &BudgetSnapshot, view: &mut TokensViewData, locale: UiLocale) {
    if snap.session_exceeded || snap.daily_exceeded {
        view.alert = ContextAlert::High;
        let tag = if locale == UiLocale::Ru { "⚠ Лимит" } else { "⚠ Cap" };
        let cur = view.button_label.take().unwrap_or_else(|| "Tokens".to_owned());
        view.button_label = Some(format!("{cur} · {tag}"));
    } else if (snap.session_warn || snap.daily_warn) && view.alert == ContextAlert::Normal {
        view.alert = ContextAlert::Warn;
    }
}

fn escalate_budget_view(snap: &BudgetSnapshot, view: &mut TokensViewData, locale: UiLocale) {
    apply_cap_badge(snap, view, locale);
    if let Some(block) = format_budget_markup(snap, locale) {
        let prev = view.markup.take().unwrap_or_default();
        view.markup = Some(if prev.is_empty() { block } else { format!("{prev}\n\n{block}") });
    }
}

fn cache_pane_spend(daily_total: f64, samples: &[SessionCostSample]) {
    let cell = PANE_SPEND.get_or_init(|| Mutex::new((0.0, HashMap::new())));
    let Ok(mut g) = cell.lock() else { return; };
    g.0 = daily_total;
    g.1.clear();
    for s in samples {
        for &pid in &s.pane_ids { g.1.insert(pid, s.cost_usd); }
    }
}

pub fn check_pane_budget_block(pane_id: u64) -> Option<String> {
    let cfg = current_config();
    let (daily_total, sess_usd) = PANE_SPEND.get()?.lock().ok().map(|g| (g.0, g.1.get(&pane_id).copied().unwrap_or(0.0)))?;
    if let Some(cap) = cfg.session_cap_usd.filter(|&c| sess_usd >= c) {
        return Some(format!("session spend cap reached (${sess_usd:.2} / ${cap:.2})"));
    }
    cfg.daily_cap_usd.filter(|&c| daily_total >= c).map(|cap| format!("daily spend cap reached (${daily_total:.2} / ${cap:.2})"))
}

pub fn apply_app_budgets(app: &AppState, view: &mut TokensViewData) {
    let samples = collect_app_cost_samples(app);
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (today, path) = (utc_today_date_for(secs), state_dir().join("budget_ledger_v1.tsv"));
    let mut guard = LEDGER_STATE.get_or_init(|| Mutex::new(None)).lock().unwrap_or_else(|e| e.into_inner());
    let ledger = guard.get_or_insert_with(|| load_ledger(&path, &today));
    let snap = evaluate_ledger_and_caps(&today, &samples, &current_config(), ledger);
    if (ledger.daily_total() - ledger.last_saved_total).abs() > MIN_PERSIST_DELTA_USD { save_ledger(&path, ledger); }
    cache_pane_spend(snap.daily_total_usd, &samples);
    escalate_budget_view(&snap, view, current_locale());
}

#[cfg(test)]
#[path = "budget_guard_tests.rs"]
mod tests;
