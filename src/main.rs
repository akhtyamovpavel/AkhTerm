//! AkhTerm binary entry point and GTK application bootstrap.

mod app;
#[path = "ui/diff_review.rs"]
mod diff_review;
pub(crate) mod files;
#[path = "ui/markdown.rs"]
mod markdown;
#[path = "telemetry/port_radar.rs"]
pub(crate) mod port_radar;
#[path = "telemetry/budget_guard.rs"]
pub(crate) mod budget_guard;
#[path = "telemetry/loop_guard.rs"]
pub(crate) mod loop_guard;
#[path = "telemetry/policy_config.rs"]
pub(crate) mod policy_config;
#[path = "telemetry/policy_gates.rs"]
pub(crate) mod policy_gates;
#[path = "telemetry/policy_engine.rs"]
pub(crate) mod policy_engine;
#[path = "telemetry/autopilot.rs"]
pub(crate) mod autopilot;
#[path = "telemetry/policy_report.rs"]
pub(crate) mod policy_report;
#[path = "ui/hypervisor_hud.rs"]
pub(crate) mod hypervisor_hud;
#[path = "ui/ports_ui.rs"]
pub(crate) mod ports_ui;
#[path = "terminal/gutter_ticks.rs"]
pub(crate) mod gutter_ticks;
#[path = "terminal/cast_recorder.rs"]
pub(crate) mod cast_recorder;
#[path = "terminal/osc_ext.rs"]
pub(crate) mod osc_ext;
#[path = "terminal/paste_guard.rs"]
pub(crate) mod paste_guard;
#[path = "terminal/scrollback_restore.rs"]
pub(crate) mod scrollback_restore;
#[path = "terminal/snippets.rs"]
pub(crate) mod snippets;
#[path = "terminal/sync_input.rs"]
pub(crate) mod sync_input;
#[path = "swarm/pr_ci.rs"]
pub(crate) mod pr_ci;
#[path = "swarm/pr_ci_ui.rs"]
pub(crate) mod pr_ci_ui;
#[path = "swarm/migrate_extract.rs"]
pub(crate) mod migrate_extract;
#[path = "swarm/session_migrate.rs"]
pub(crate) mod session_migrate;
#[path = "sys/color_presets.rs"]
pub(crate) mod color_presets;
#[path = "sys/custom_actions.rs"]
pub(crate) mod custom_actions;
#[path = "sys/custom_prefs.rs"]
pub(crate) mod custom_prefs;
#[path = "sys/secret_redact.rs"]
pub(crate) mod secret_redact;
#[path = "terminal/shell_integration.rs"]
pub(crate) mod shell_integration;
#[path = "ui/shell_section.rs"]
pub(crate) mod shell_section;
pub(crate) mod remote;
#[path = "remote/api_v2.rs"]
pub(crate) mod remote_api_v2;
mod swarm;
mod sys;
mod telemetry;
mod terminal;
mod ui;
mod workspace;

pub(crate) use app::{app_state, ctl_wire, hook_installer, session_ops, shortcuts, updater_wire};
#[cfg(test)]
pub(crate) use app::app_tests as tests;
pub(crate) use swarm::{
    agent_handoff, conflict_radar, git_checkpoints, git_review, git_status, git_wt, handoff,
    swarm_view, task_dispatch, worktree_mgr, worktree_setup, worktree_ui,
};
pub(crate) use sys::{
    config, ctl_cli, ctl_protocol, ctl_socket, ffi, paths, platform, ssh_config, ssh_mux,
    ssh_tunnel, updater,
};
pub(crate) use telemetry::{
    agent_detect, approval, mi, mi_watch, pane_radar, proc_radar, remote_telemetry, ssh_detect,
    sys_monitor, telemetry_agy, tmux_local,
};
pub(crate) use terminal::{
    clipboard_paste, cmd_marks, file_drop, osc_parser, pane_actions, pane_header, pane_registry,
    paste_route, pty_tap, session, split_pane, tmux_copy,
};
pub(crate) use ui::{
    about, context_menu, i18n, palette, search_bar, settings_dialog, ssh_ui, sys_monitor_ui, theme,
    theme_mode, topbar, ui_font, ui_text, update_banner,
};
pub(crate) use workspace::{
    pane_restore, pane_restore_proc, sidebar, sidebar_folders, tab_order, tab_strip, tabs,
};

use std::cell::Cell;
use std::ffi::{c_int, c_void, CString};
use std::ptr;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use app_state::{focus_active_vte, AppState, APP};
use config::WorkspaceConfig;
use ffi::*;
use git_status::{GitMenu, GitStatusScheduler};
use handoff::HandoffMenu;
use mi_watch::MiScheduler;
use proc_radar::{query_ssh_servers, BoxTelemetry};
use remote_telemetry::RemoteTelemetryScheduler;
use session::{register_link_cwd_lookup, register_link_open_hook, register_vte_menu_hook};

pub use app_state::{connect_click, connect_entry_changed};
#[cfg(test)]
pub(crate) use pane_actions::find_live_drop_vte;
pub(crate) use pane_actions::install_file_drop_hooks;
pub use session_ops::select_session;
pub use topbar::{adjust_zoom, refresh_ui, set_zoom};

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if let Some(version_line) = about::check_version_arg(&args) {
        println!("{version_line}");
        return std::process::ExitCode::SUCCESS;
    }
    if let Some(code) = ctl_cli::try_run(&args) {
        return code;
    }
    let workspace = match tabs::lock_workspace() {
        Ok(file) => file,
        Err(error) => {
            eprintln!("AkhTerm: cannot lock workspace: {error}");
            return std::process::ExitCode::FAILURE;
        }
    };
    run_app();
    drop(workspace);
    updater_wire::finish_pending_restart()
}

fn init_app_hooks() -> Option<std::fs::File> {
    if let Err(err) = telemetry::opencode::prepare_tui() {
        eprintln!("AkhTerm: OpenCode telemetry: {err}");
    }
    platform::init_process_identity();
    let ui_font = ui_font::load().inspect_err(|e| eprintln!("AkhTerm: {e}")).ok();
    register_link_cwd_lookup(session_ops::lookup_vte_link_cwd);
    register_link_open_hook(ports_ui::intercept_vte_link_open);
    install_file_drop_hooks();
    files::manager::register_transfer_hooks(files::manager::TransferHooks {
        on_insert_paths: file_drop::insert_shell_paths,
        on_status: app_state::set_footer_message,
    });
    register_vte_menu_hook(pane_actions::open_vte_context_menu);
    pane_header::register_pane_close_hook(pane_actions::close_pane_by_vte);
    updater_wire::init_hooks();
    ui_font
}

fn init_gtk_theme(initial_theme: theme_mode::ThemeMode) {
    unsafe {
        gtk_init(ptr::null_mut(), ptr::null_mut());
        theme::apply_gtk_theme_mode(initial_theme);
        const SIGTERM: c_int = 15;
        g_unix_signal_add(SIGTERM, session_ops::terminate_cb(), ptr::null_mut());
    }
}

fn create_main_window() -> (*mut GtkWidget, *mut GtkWidget) {
    let backend = platform::detect_display_backend();
    let desktop = platform::detect_desktop_environment();
    unsafe {
        let win = gtk_window_new(GTK_WINDOW_TOPLEVEL);
        gtk_window_set_title(win, ui_text::APP_NAME.as_ptr());
        platform::configure_window_identity(win, backend, desktop);
        configure_window_chrome(win)
    }
}

fn configure_window_chrome(win: *mut GtkWidget) -> (*mut GtkWidget, *mut GtkWidget) {
    unsafe {
        gtk_window_set_decorated(win, 1);
        gtk_window_set_resizable(win, 1);
        gtk_window_set_default_size(win, 1480, 900);
        add_class(win, "main-bg");
        connect_window_signals(win);
        let root_vbox = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
        gtk_container_add(win, root_vbox);
        topbar::build_header_bar(win);
        (win, root_vbox)
    }
}

fn connect_window_signals(win: *mut GtkWidget) {
    let sig_destroy = CString::new("destroy").unwrap();
    let sig_key = CString::new("key-press-event").unwrap();
    let on_destroy = session_ops::window_destroy_cb() as *const c_void;
    let on_key = shortcuts::window_key_press_cb() as *const c_void;
    unsafe {
        g_signal_connect_data(win, sig_destroy.as_ptr(), on_destroy, ptr::null_mut(), ptr::null(), 0);
        g_signal_connect_data(win, sig_key.as_ptr(), on_key, ptr::null_mut(), ptr::null(), 0);
    }
}

fn build_workspace_area(
    root_vbox: *mut GtkWidget,
) -> (sidebar::Sidebar, search_bar::SearchBar, *mut GtkWidget, *mut GtkWidget) {
    unsafe {
        let hbox = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
        gtk_box_pack_start(root_vbox, hbox, 1, 1, 0);
        let sidebar = sidebar::Sidebar::new(hbox, session_ops::sidebar_search_cb());
        sidebar.set_new_folder_tab_handler(session_ops::new_tab_in_folder_cb());
        let term_vbox = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
        let work_hbox = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
        markdown::mount(work_hbox, term_vbox);
        let files_wrap = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
        diff_review::mount(files_wrap, work_hbox);
        files::drawer::mount(hbox, files_wrap);
        let search_bar = search_bar::SearchBar::new(shortcuts::active_search_vte, shortcuts::collect_close_search_vtes);
        gtk_box_pack_start(term_vbox, search_bar.widget(), 0, 1, 0);
        let stack = gtk_stack_new();
        let overlay = updater_wire::wrap_stack_overlay(term_vbox, stack);
        (sidebar, search_bar, overlay, stack)
    }
}

fn build_footer_bar(root_vbox: *mut GtkWidget) -> (*mut GtkWidget, sys_monitor_ui::SysMonitorWidget) {
    unsafe {
        let footer_box = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
        add_class(footer_box, "footer-bar");
        let lbl = gtk_label_new(ui_text::boot_footer().as_ptr());
        gtk_label_set_xalign(lbl, 0.0);
        gtk_box_pack_start(footer_box, lbl, 1, 1, 0);
        let sys_mon = sys_monitor_ui::SysMonitorWidget::new(session_ops::sys_mon_open_cb());
        gtk_box_pack_end(footer_box, sys_mon.button(), 0, 0, 0);
        gtk_box_pack_start(root_vbox, footer_box, 0, 1, 0);
        (lbl, sys_mon)
    }
}

struct Schedulers {
    mi: MiScheduler,
    git: GitStatusScheduler,
    remote: RemoteTelemetryScheduler,
    remote_ports: port_radar::RemotePortScheduler,
    box_state: Arc<Mutex<BoxTelemetry>>,
    enabled_hosts: Arc<Mutex<Vec<String>>>,
}

fn make_schedulers(config: &WorkspaceConfig, ssh_hosts: &[proc_radar::SshHostEntry]) -> Schedulers {
    let enabled: Vec<String> = ssh_hosts.iter().filter(|h| h.enabled).map(|h| h.alias.clone()).collect();
    let mi = MiScheduler::default();
    mi.sync_targets(&config.mi_directories(), &[], &paths::home_dir());
    Schedulers {
        mi, git: GitStatusScheduler::default(), remote: RemoteTelemetryScheduler::default(),
        remote_ports: port_radar::RemotePortScheduler::default(),
        box_state: Arc::new(Mutex::new(BoxTelemetry::default())), enabled_hosts: Arc::new(Mutex::new(enabled)),
    }
}

fn spawn_mi_worker(mi_bg: MiScheduler) {
    thread::spawn(move || loop {
        if mi_bg.refresh_due(Instant::now()) > 0 { unsafe { g_idle_add(topbar::mi_ready_cb(), ptr::null_mut()) }; }
        mi_bg.wait_for_turn(Duration::from_secs(5));
    });
}

fn spawn_git_worker(git_bg: GitStatusScheduler) {
    thread::spawn(move || loop {
        if git_bg.refresh_due(Instant::now()) > 0 { unsafe { g_idle_add(pane_actions::git_status_ready_cb(), ptr::null_mut()) }; }
        git_bg.wait_for_turn(Duration::from_secs(4));
    });
}

fn spawn_remote_worker(remote_bg: RemoteTelemetryScheduler) {
    thread::spawn(move || loop {
        if remote_bg.refresh_due(Instant::now()) > 0 { unsafe { g_idle_add(session_ops::remote_telemetry_cb(), ptr::null_mut()) }; }
        remote_bg.wait_for_turn(Duration::from_secs(2));
    });
}

fn spawn_ssh_worker(box_bg: Arc<Mutex<BoxTelemetry>>, hosts_bg: Arc<Mutex<Vec<String>>>) {
    thread::spawn(move || loop {
        let hosts = hosts_bg.lock().ok().map(|g| g.clone()).unwrap_or_default();
        let telem = query_ssh_servers(&hosts);
        if let Ok(mut g) = box_bg.lock() { *g = telem; }
        thread::sleep(Duration::from_secs(3));
    });
}

fn spawn_remote_ports_worker(ports_bg: port_radar::RemotePortScheduler) {
    thread::spawn(move || loop {
        if ports_bg.refresh_due(Instant::now()) > 0 {
            unsafe { g_idle_add(ports_ui::remote_ports_ready_cb(), ptr::null_mut()) };
        }
        ports_bg.wait_for_turn(Duration::from_secs(3));
    });
}

fn spawn_background_workers(sched: &Schedulers) {
    spawn_mi_worker(sched.mi.clone());
    spawn_git_worker(sched.git.clone());
    pr_ci::spawn_worker();
    spawn_remote_worker(sched.remote.clone());
    spawn_remote_ports_worker(sched.remote_ports.clone());
    spawn_ssh_worker(Arc::clone(&sched.box_state), Arc::clone(&sched.enabled_hosts));
}

struct AppAssembly {
    config: WorkspaceConfig,
    win: *mut GtkWidget,
    initial_theme: theme_mode::ThemeMode,
    tb: topbar::TopbarWidgets,
    settings_pop: ssh_ui::SettingsPopoverWidgets,
    box_pop: ssh_ui::BoxPopoverWidgets,
    sidebar: sidebar::Sidebar,
    search_bar: search_bar::SearchBar,
    overlay: *mut GtkWidget,
    stack: *mut GtkWidget,
    footer_status: *mut GtkWidget,
    sys_monitor: sys_monitor_ui::SysMonitorWidget,
    ssh_hosts: Vec<proc_radar::SshHostEntry>,
    ssh_fingerprint: ssh_config::SshConfigFingerprint,
    sched: Schedulers,
}

fn install_app_state(a: AppAssembly) {
    let git_menu = GitMenu::new(a.tb.git_btn, pane_actions::git_open_cb(), pane_actions::git_key_cb());
    let handoff = HandoffMenu::new(a.tb.handoff_btn, pane_actions::handoff_open_cb());
    let palette = palette::CommandPalette::new(a.tb.topbar, shortcuts::execute_palette_action, focus_active_vte);
    let pin_pop = tab_order::TabPinPopover::new(a.tb.topbar, session_ops::apply_pinned_tab_title, focus_active_vte);
    let swarm_cb = swarm_view::build_app_swarm_callbacks();
    let swarm_pop = swarm_view::SwarmPopover::new(a.tb.swarm_btn, swarm_cb.clone(), i18n::current_locale());
    let swarm_view = swarm_view::SwarmView::new(swarm_cb, i18n::current_locale());
    swarm_view.mount_in_stack(a.stack.cast());
    let update_banner = updater_wire::build_update_banner();
    update_banner.mount_in_overlay(a.overlay);
    let transfer_banner = files::transfer_banner::TransferBanner::new();
    transfer_banner.mount_in_overlay(a.overlay);
    APP.with(|cell| *cell.borrow_mut() = Some(build_app_state(
        a, git_menu, handoff, palette, pin_pop, swarm_pop, swarm_view, update_banner,
        transfer_banner,
    )));
}

fn build_app_state(
    a: AppAssembly,
    git_menu: GitMenu,
    handoff: HandoffMenu,
    palette: palette::CommandPalette,
    pin_pop: tab_order::TabPinPopover,
    swarm_pop: swarm_view::SwarmPopover,
    swarm_view: swarm_view::SwarmView,
    update_banner: update_banner::UpdateBanner,
    transfer_banner: files::transfer_banner::TransferBanner,
) -> AppState {
    let sys_sampler = sys_monitor::SysSampler::new();
    a.sys_monitor.update(sys_sampler.snapshot());
    AppState {
        config: a.config, win: a.win, is_fullscreen: false, sidebar: a.sidebar,
        sidebar_visible: true, theme_mode: a.initial_theme, theme_btn: a.tb.theme_btn,
        box_btn: a.tb.box_btn, servers_btn: a.tb.settings_btn, handoff_btn: a.tb.handoff_btn,
        agents_btn: a.tb.agents_btn, prefs_btn: a.tb.prefs_btn, swarm_btn: a.tb.swarm_btn,
        font_scale: 1.0, zoom_btn: a.tb.zoom_btn, reconnect_btn: a.tb.reconnect_btn,
        split_vert_btn: a.tb.split_vert_btn, split_horiz_btn: a.tb.split_horiz_btn,
        next_id: 1, active_id: 1, sessions: Vec::new(), tab_store: None, stack: a.stack,
        tab_strip: a.tb.tab_strip, mi_btn: a.tb.mi_btn, mi_pop: a.tb.mi_pop,
        mi_pop_label: a.tb.mi_pop_label, mi_refactor_btn: a.tb.mi_refactor_btn,
        tokens_menu: a.tb.tokens_menu, agents_pop: a.tb.agents_pop, box_pop: a.box_pop.box_pop,
        box_gpu_label: a.box_pop.box_gpu_label, box_tmux_pop_box: a.box_pop.box_tmux_pop_box,
        box_ssh_list_vbox: a.box_pop.box_ssh_list_vbox, box_search_entry: a.box_pop.box_search_entry,
        settings_pop: a.settings_pop.settings_pop, settings_list_vbox: a.settings_pop.settings_list_vbox,
        settings_search_entry: a.settings_pop.settings_search_entry,
        ssh_count_label: a.settings_pop.ssh_count_label,
        git_menu, handoff, footer_status: a.footer_status, footer_hold_until: Cell::new(None),
        ssh_hosts: a.ssh_hosts, ssh_fingerprint: a.ssh_fingerprint,
        ssh_toggle_btns: a.settings_pop.ssh_toggle_btns,
        ssh_rows: a.settings_pop.ssh_rows, box_ssh_rows: a.box_pop.box_ssh_rows,
        sidebar_filter: String::new(), box_filter: String::new(),
        enabled_hosts_shared: a.sched.enabled_hosts, tmux_jump_btns: Vec::new(),
        last_tmux_keys: Vec::new(), mi_scheduler: a.sched.mi, git_scheduler: a.sched.git,
        remote_telemetry: a.sched.remote, box_state: a.sched.box_state,
        palette, search_bar: a.search_bar, pin_pop, swarm_pop, swarm_view,
        update_scheduler: updater::UpdateScheduler::new(), update_banner,
        sys_monitor: a.sys_monitor, sys_sampler,
        ports_menu: a.tb.ports_menu, remote_menu: a.tb.remote_menu,
        ssh_tunnels: ssh_tunnel::SshTunnelManager::new(),
        remote_ports: a.sched.remote_ports, local_ports_by_sid: Default::default(),
        remote_url_ports_by_sid: Default::default(),
        transfer_manager: files::manager::TransferManager::default(),
        transfer_banner,
    }
}

fn assemble_and_install(config: WorkspaceConfig, initial_theme: theme_mode::ThemeMode) {
    let (win, root_vbox) = create_main_window();
    let tb = topbar::build_topbar_widgets(root_vbox, initial_theme);
    let (ssh_hosts, ssh_fingerprint) =
        ssh_config::load_ssh_hosts_with_fingerprint(&config.watch, &config.startup);
    let settings_pop = ssh_ui::build_settings_popover(tb.settings_btn, &ssh_hosts);
    let box_pop = ssh_ui::build_box_popover(tb.box_btn, &config, &ssh_hosts);
    let (sidebar, search_bar, overlay, stack) = build_workspace_area(root_vbox);
    let (footer_status, sys_monitor) = build_footer_bar(root_vbox);
    let sched = make_schedulers(&config, &ssh_hosts);
    spawn_background_workers(&sched);
    install_app_state(AppAssembly {
        config, win, initial_theme, tb, settings_pop, box_pop, sidebar,
        search_bar, overlay, stack, footer_status, sys_monitor, ssh_hosts, ssh_fingerprint, sched,
    });
    finish_startup(win);
}

extern "C" fn on_main_radar_tick(data: *mut c_void) -> c_int {
    app_state::with_app_mut(ssh_ui::refresh_ssh_hosts_if_changed);
    let res = (session_ops::radar_tick_cb())(data);
    remote::wire::tick_broadcast();
    res
}

fn finish_startup(win: *mut GtkWidget) {
    ctl_wire::start_server();
    let remote_cfg = remote::settings_io::load_remote_settings();
    if let Err(err) = remote::wire::apply_settings(&remote_cfg) {
        eprintln!("AkhTerm: remote server startup failed: {err}");
    }
    session_ops::restore_tabs();
    updater_wire::trigger_startup_check();
    unsafe {
        gtk_widget_show_all(win);
        g_timeout_add(900, on_main_radar_tick, ptr::null_mut());
        gtk_main();
    }
    remote::wire::stop_server();
    ctl_wire::shutdown_server();
    ssh_mux::cleanup_all_masters_sync();
}

fn run_app() {
    let _ui_font = init_app_hooks();
    let config = WorkspaceConfig::load();
    i18n::set_locale(config.locale);
    pty_tap::set_osc52_enabled(config.osc52_enabled);
    pty_tap::set_notify_threshold_secs(config.notify_secs);
    ssh_mux::set_enabled(config.ssh_mux_enabled);
    ssh_mux::set_hosts(&config.ssh_mux_hosts);
    pr_ci::apply_global_pref(config.pr_ci_enabled);
    budget_guard::sync_global_config(&config.guard);
    files::rsync::set_rsync_enabled(config.custom.files_rsync);
    scrollback_restore::set_enabled(config.custom.scrollback_restore);
    custom_prefs::sync_global_keymaps(&config.custom.keymaps);
    custom_prefs::sync_global_color_scheme(&config.custom.color_scheme);
    let initial_theme = theme_mode::load_initial_theme(config.theme);
    init_gtk_theme(initial_theme);
    assemble_and_install(config, initial_theme);
}
