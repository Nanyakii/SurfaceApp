//! SurfaceApp v0.4.0 — Apple Finder & macOS Sequoia-inspired GUI with Windows 11 logos,
//! interactive 3D Surface Book 3, Cool Down Mode ("Esfriar"), Native Pixels Off ("Tela Apagada"),
//! Gaming & Automation Hub ("Modo Jogo"), and Honest Power-User Hub ("Modo God").

use crate::model3d::{Surface3DState, Surface3DTelemetry};
use crate::theme::{
    self, banner_card, control_center_tile, danger_button, draw_icon, glass_card, hairline,
    mac_setting_row_id, nav_section_label, nav_sidebar_row, pill_badge, primary_button,
    secondary_button, IconKind, Palette,
};
use eframe::egui::{self, Color32, CornerRadius, Margin, Pos2, Sense, Stroke, Ui, Vec2};
use std::collections::{BTreeMap, BTreeSet};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use surfaceapp_core::battery::BatterySnapshot;
use surfaceapp_core::config::{
    common_dir, default_home_widgets, install_dir, ClickPoint, Config, GameResolutionRule, GuardianStatus,
    HomeWidgetKind, PersistentState,
};
use surfaceapp_core::desktop_cap::DesktopFrame;
use surfaceapp_core::display::{DisplaySnapshot, GameResWatcherHandle, GameResWatcherSnapshot};
use surfaceapp_core::gaming::{AppGpuPref, GamingSnapshot, GAME_TWEAKS};
use surfaceapp_core::god::{GodSnapshot, GOD_TWEAKS};
use surfaceapp_core::gpu_prefs::GpuPrefsSummary;
use surfaceapp_core::gtx::{GtxInfo, GtxState, NvmlTelemetry};
use surfaceapp_core::kbd_led::KeyboardLedState;
use surfaceapp_core::power::{CpuClockInfo, PowerSnapshot, WinPowerMode, POWER_TWEAKS};
use surfaceapp_core::api::{self, ApiCommand, ApiServer, ApiSharedState};
use surfaceapp_core::screen_off::{
    hotkey_label, AutomationSettings, AutomationSnapshot, ScreenAutomationHandle,
    HOTKEY_KEYS, MACRO_TRIGGER_KEYS,
};
use surfaceapp_core::vive::{ViveState, ViveStatus, VIVETOOL_BUNDLED_VERSION, VIVE_FEATURES};
use surfaceapp_core::vdisplay;
use surfaceapp_core::compat::{detected_book, windows11_only_note, windows_kind};
use surfaceapp_core::{
    api as core_api, battery, desktop_cap, display, gaming, god, gpu_prefs, gtx, install, kbd_led, log, power,
    proc_mem, screen_off, vive, APP_VERSION,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Gaming,
    God,
    Guardian,
    Power,
    WindowsFeatures,
    ToolsAndLogs,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Home => "Início",
            Page::Gaming => "Modo Jogo",
            Page::God => "Modo God",
            Page::Guardian => "Guardião GTX",
            Page::Power => "Energia",
            Page::WindowsFeatures => "Windows 11",
            Page::ToolsAndLogs => "Sistema & Logs",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GamingSubTab {
    Optimizations,
    PerGameGpu,
    Automation,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToolsSubTab {
    Diagnostics,
    Logs,
    About,
}

enum BgMsg {
    Telemetry {
        gtx_info: GtxInfo,
        nvml: Option<NvmlTelemetry>,
        bat: BatterySnapshot,
        cpu: CpuClockInfo,
        pwr: PowerSnapshot,
        gpu_summary: Option<GpuPrefsSummary>,
        guardian: Option<GuardianStatus>,
        guardian_live_mem: Option<proc_mem::ProcessMemory>,
        installed: Option<bool>,
        display_snap: Option<DisplaySnapshot>,
        kbd_led: KeyboardLedState,
    },
    GamingSnap(GamingSnapshot),
    DisplaySnap(DisplaySnapshot),
    GodSnap(GodSnapshot),
    ViveMap(Result<BTreeMap<u32, ViveStatus>, String>),
    Toast {
        msg: String,
        is_error: bool,
    },
    ToolOutput {
        title: String,
        output: String,
    },
    FilePickDone {
        added_running_key: Option<String>,
    },
    DesktopFrame(Option<DesktopFrame>),
    BusyDone {
        updated_cfg: Option<Config>,
        pwr: Option<PowerSnapshot>,
        gaming: Option<GamingSnapshot>,
        god: Option<GodSnapshot>,
    },
}

pub struct SurfaceGuiApp {
    page: Page,
    nav_history: Vec<Page>,
    nav_index: usize,
    gaming_tab: GamingSubTab,
    tools_tab: ToolsSubTab,
    search_query: String,

    cfg: Config,
    is_admin: bool,
    installed: bool,
    model3d: Surface3DState,
    window_fx_applied: bool,
    was_minimized: bool,
    backdrop_suspended: bool,
    backdrop_apply_at: Option<Instant>,
    last_trim_at: Option<Instant>,
    started_at: Instant,
    startup_trimmed: bool,
    allow_capture: bool,
    quit_after_ms: Option<u64>,

    // Home widget edit mode & safe-guard confirmations
    editing_home_widgets: bool,
    god_restore_armed_at: Option<Instant>,

    // Optimistic pending toggle cache (prevents snap-back/flicker while worker applies changes)
    pending_toggles: BTreeMap<String, (bool, Instant)>,

    // Live desktop texture for 3D Clipboard screen projection (single persistent worker)
    desktop_tex: Option<egui::TextureHandle>,
    last_desktop_cap: Option<Instant>,
    desktop_cap_in_flight: bool,
    desktop_cap_tx: Sender<bool>,
    kbd_led_state: KeyboardLedState,

    // Native Win32 Screen Off & Game Automation Engine (guarantees cleanup on Drop!)
    screen_auto: std::sync::Arc<ScreenAutomationHandle>,
    // Ponte/API local (127.0.0.1 + token) para qualquer IA controlar sem tecla fisica
    api_server: Option<ApiServer>,
    api_state: ApiSharedState,
    api_cmd_rx: Receiver<ApiCommand>,
    api_cmd_tx: Sender<ApiCommand>,
    api_error: Option<String>,
    auto_snap: AutomationSnapshot,

    // Native Per-Game Automatic Screen Resolution Watcher (coordinated with Guardian via OS mutex)
    res_watcher: GameResWatcherHandle,
    res_watcher_snap: GameResWatcherSnapshot,
    display_snap: DisplaySnapshot,
    show_running_apps: bool,
    pending_gpu_restart: BTreeSet<String>,
    poll_tick: u32,

    // Live hardware & system telemetry
    gtx_info: GtxInfo,
    nvml: Option<NvmlTelemetry>,
    bat: BatterySnapshot,
    cpu: CpuClockInfo,
    pwr: PowerSnapshot,
    gpu_summary: GpuPrefsSummary,
    guardian: Option<GuardianStatus>,
    guardian_live_mem: Option<proc_mem::ProcessMemory>,
    gaming_snap: GamingSnapshot,
    god_snap: GodSnapshot,

    // ViVeTool state
    vive_found: bool,
    vive_loading: bool,
    vive_loaded_once: bool,
    vive_map: BTreeMap<u32, ViveStatus>,

    // Editable inputs
    plano_b_buf: String,
    gpu_exc_buf: String,
    custom_pos_sec_buf: String,
    custom_cursor_ms_buf: String,
    custom_seq_ms_buf: String,
    capturing_key: Option<&'static str>,
    picking_exe: bool,

    // Tools & Logs
    tool_running: bool,
    tool_title: String,
    tool_output: String,
    log_filter: String,
    logs: Vec<String>,

    // Worker & Toast
    busy_label: Option<String>,
    toast: Option<(String, bool, Instant)>,
    last_poll: Option<Instant>,
    telemetry_in_flight: bool,
    pending_telemetry_opts: Option<(bool, bool, bool, bool)>,
    tx: Sender<BgMsg>,
    rx: Receiver<BgMsg>,
}

fn automation_settings_from_cfg(cfg: &Config) -> AutomationSettings {
    AutomationSettings {
        hotkey_alt_p_enabled: cfg.hotkey_alt_p_enabled,
        physical_panel_off: cfg.screen_off_physical_panel,
        game_auto_enabled: cfg.game_automation_enabled,
        click_cursor_interval_ms: cfg.click_cursor_interval_ms,
        click_pos_interval_ms: cfg.click_pos_interval_ms,
        click_right_button: cfg.click_right_button,
        silent_when_screen_off: cfg.click_silent_when_screen_off,
        macro_134_enabled: cfg.macro_134_enabled,
        macro_134_interval_ms: cfg.macro_134_interval_ms,
        macro_134_last_key: cfg.macro_134_last_key,
        game_save_pos_vk: cfg.game_save_pos_vk,
        game_click_cursor_vk: cfg.game_click_cursor_vk,
        game_click_pos_vk: cfg.game_click_pos_vk,
        game_silent_vk: cfg.game_silent_vk,
        game_macro_trigger_vk: cfg.game_macro_trigger_vk,
        game_click_seq_vk: cfg.game_click_seq_vk,
        click_seq_positions: cfg.click_seq_positions.iter().map(|p| (p.x, p.y)).collect(),
        click_seq_interval_ms: cfg.click_seq_interval_ms,
    }
}

fn egui_key_to_vk(key: egui::Key) -> Option<u32> {
    use egui::Key::*;
    Some(match key {
        ArrowLeft => 0x25, ArrowUp => 0x26, ArrowRight => 0x27, ArrowDown => 0x28,
        Escape => 0x1B, Tab => 0x09, Backspace => 0x08, Enter => 0x0D, Space => 0x20,
        Insert => 0x2D, Delete => 0x2E, Home => 0x24, End => 0x23,
        PageUp => 0x21, PageDown => 0x22,
        Colon | Semicolon => 0xBA, Comma => 0xBC, Backslash | Pipe => 0xDC,
        Slash | Questionmark => 0xBF, OpenBracket | OpenCurlyBracket => 0xDB,
        CloseBracket | CloseCurlyBracket => 0xDD, Backtick => 0xC0,
        Minus => 0xBD, Period => 0xBE, Plus | Equals => 0xBB, Quote => 0xDE,
        Num0 => 0x30, Num1 => 0x31, Num2 => 0x32, Num3 => 0x33, Num4 => 0x34,
        Num5 => 0x35, Num6 => 0x36, Num7 => 0x37, Num8 => 0x38, Num9 => 0x39,
        A => 0x41, B => 0x42, C => 0x43, D => 0x44, E => 0x45, F => 0x46,
        G => 0x47, H => 0x48, I => 0x49, J => 0x4A, K => 0x4B, L => 0x4C,
        M => 0x4D, N => 0x4E, O => 0x4F, P => 0x50, Q => 0x51, R => 0x52,
        S => 0x53, T => 0x54, U => 0x55, V => 0x56, W => 0x57, X => 0x58,
        Y => 0x59, Z => 0x5A,
        F1 => 0x70, F2 => 0x71, F3 => 0x72, F4 => 0x73, F5 => 0x74, F6 => 0x75,
        F7 => 0x76, F8 => 0x77, F9 => 0x78, F10 => 0x79, F11 => 0x7A, F12 => 0x7B,
        F13 => 0x7C, F14 => 0x7D, F15 => 0x7E, F16 => 0x7F, F17 => 0x80, F18 => 0x81,
        F19 => 0x82, F20 => 0x83, F21 => 0x84, F22 => 0x85, F23 => 0x86, F24 => 0x87,
        _ => return None,
    })
}

impl SurfaceGuiApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        mut cfg: Config,
        allow_capture: bool,
        quit_after_ms: Option<u64>,
    ) -> Self {
        // Auto-clear reiniciar_pendente if the machine has rebooted since it was flagged
        let boot_s = surfaceapp_core::current_boot_epoch_secs();
        if cfg.reiniciar_pendente {
            match cfg.reiniciar_pendente_boot_s {
                Some(flagged_boot) if boot_s.abs_diff(flagged_boot) > 60 => {
                    cfg.reiniciar_pendente = false;
                    cfg.reiniciar_pendente_boot_s = None;
                    let _ = cfg.save();
                }
                None => {
                    cfg.reiniciar_pendente_boot_s = Some(boot_s);
                    let _ = cfg.save();
                }
                _ => {}
            }
        }
        theme::configure_fonts_and_style(&cc.egui_ctx, cfg.tema_escuro);

        let screen_auto = std::sync::Arc::new(ScreenAutomationHandle::start(automation_settings_from_cfg(&cfg)));
        let auto_snap = screen_auto.snapshot();
        let api_state = api::new_shared_state();
        let (api_cmd_tx, api_cmd_rx) = mpsc::channel::<ApiCommand>();
        let (api_server, api_error) = if cfg.api_enabled {
            match api::load_or_create_token().and_then(|tok| {
                ApiServer::start(cfg.api_port, tok, std::sync::Arc::clone(&screen_auto), api_state.clone(), api_cmd_tx.clone())
            }) {
                Ok(s) => (Some(s), None),
                Err(e) => (None, Some(e)),
            }
        } else { (None, None) };


        let res_watcher =
            GameResWatcherHandle::start(cfg.game_res_auto_enabled, cfg.game_resolutions.clone());
        let res_watcher_snap = res_watcher.snapshot();
        let display_snap = display::read_display_snapshot();

        let (tx, rx) = mpsc::channel();
        let (cap_tx, cap_rx) = mpsc::channel::<bool>();
        let cap_out = tx.clone();
        let _ = std::thread::Builder::new()
            .name("surfaceapp-desktopcap".to_string())
            .spawn(move || {
                while let Ok(do_capture) = cap_rx.recv() {
                    if do_capture {
                        let frame = desktop_cap::capture_desktop_rgba_3_2(192, 128);
                        if cap_out.send(BgMsg::DesktopFrame(frame)).is_err() {
                            break;
                        }
                    } else {
                        desktop_cap::release_capture_scratch();
                    }
                }
                desktop_cap::release_capture_scratch();
            });

        let plano_b_buf = cfg.plano_b.join("\n");
        let gpu_exc_buf = cfg.gpu_excecoes.join("\n");
        let custom_pos_sec_buf = format!("{:.2}", cfg.click_pos_interval_ms as f64 / 1000.0);
        let custom_cursor_ms_buf = cfg.click_cursor_interval_ms.to_string();
        let custom_seq_ms_buf = cfg.click_seq_interval_ms.to_string();
        let initial_gaming = gaming::read_gaming_snapshot_with_options(&cfg, false);
        // Avoid synchronous HID enumeration on frame 1; refreshed in background telemetry worker
        let initial_kbd_led = kbd_led::KeyboardLedState::from_level(cfg.kbd_led_level, false);

        let mut app = Self {
            page: Page::Home,
            nav_history: vec![Page::Home],
            nav_index: 0,
            gaming_tab: GamingSubTab::Optimizations,
            tools_tab: ToolsSubTab::Diagnostics,
            search_query: String::new(),
            cfg,
            is_admin: surfaceapp_core::is_elevated(),
            installed: false,
            model3d: Surface3DState::default(),
            window_fx_applied: false,
            was_minimized: false,
            backdrop_suspended: !allow_capture,
            backdrop_apply_at: if allow_capture {
                None
            } else {
                Some(Instant::now() + Duration::from_millis(110))
            },
            last_trim_at: None,
            started_at: Instant::now(),
            startup_trimmed: false,
            allow_capture,
            quit_after_ms,
            editing_home_widgets: false,
            god_restore_armed_at: None,
            pending_toggles: BTreeMap::new(),
            desktop_tex: None,
            last_desktop_cap: None,
            desktop_cap_in_flight: false,
            desktop_cap_tx: cap_tx,
            kbd_led_state: initial_kbd_led,
            screen_auto,
            api_server,
            api_state,
            api_cmd_rx,
            api_cmd_tx,
            api_error,
            auto_snap,
            res_watcher,
            res_watcher_snap,
            display_snap,
            show_running_apps: false,
            pending_gpu_restart: BTreeSet::new(),
            poll_tick: 0,
            gtx_info: GtxInfo {
                state: GtxState::Active,
                instance_id: String::new(),
                friendly_name: "Detectando GPU...".to_string(),
                config_flags: None,
            },
            nvml: None,
            bat: BatterySnapshot::default(),
            cpu: CpuClockInfo::default(),
            pwr: power::read_power_snapshot(),
            gpu_summary: gpu_prefs::summarize(),
            guardian: GuardianStatus::load(),
            guardian_live_mem: None,
            gaming_snap: initial_gaming,
            god_snap: god::read_god_snapshot(),
            vive_found: vive::find_vivetool_exe().is_some(),
            vive_loading: false,
            vive_loaded_once: false,
            vive_map: BTreeMap::new(),
            plano_b_buf,
            gpu_exc_buf,
            custom_pos_sec_buf,
            custom_cursor_ms_buf,
            custom_seq_ms_buf,
            capturing_key: None,
            picking_exe: false,
            tool_running: false,
            tool_title: String::new(),
            tool_output: "Nada executado ainda.".to_string(),
            log_filter: String::new(),
            logs: log::read_tail(300),
            busy_label: None,
            toast: None,
            last_poll: None,
            telemetry_in_flight: false,
            pending_telemetry_opts: None,
            tx,
            rx,
        };

        app.spawn_telemetry_refresh_opts(true, true, true, true);
        app.last_poll = Some(Instant::now());
        app
    }

    fn navigate_to(&mut self, target: Page) {
        if self.page == target {
            return;
        }
        self.page = target;
        self.nav_history.truncate(self.nav_index + 1);
        self.nav_history.push(target);
        self.nav_index = self.nav_history.len() - 1;
        self.on_page_entered(target);
    }

    fn navigate_back(&mut self) {
        if self.nav_index > 0 {
            self.nav_index -= 1;
            let target = self.nav_history[self.nav_index];
            self.page = target;
            self.on_page_entered(target);
        }
    }

    fn navigate_forward(&mut self) {
        if self.nav_index + 1 < self.nav_history.len() {
            self.nav_index += 1;
            let target = self.nav_history[self.nav_index];
            self.page = target;
            self.on_page_entered(target);
        }
    }

    fn on_page_entered(&mut self, page: Page) {
        match page {
            Page::Gaming => {
                self.spawn_gaming_refresh();
                self.spawn_telemetry_refresh_opts(false, true, false, true);
            }
            Page::God => self.spawn_god_refresh(),
            Page::Guardian => self.spawn_telemetry_refresh_opts(false, true, true, false),
            Page::WindowsFeatures => {
                if !self.vive_loaded_once {
                    self.spawn_vive_refresh();
                }
            }
            Page::ToolsAndLogs => {
                self.logs = log::read_tail(300);
                self.spawn_telemetry_refresh_opts(false, false, true, false);
            }
            _ => {}
        }
    }

    fn restart_api(&mut self) {
        self.api_server = None;
        self.api_error = None;
        if self.cfg.api_enabled {
            match api::load_or_create_token().and_then(|tok| {
                ApiServer::start(self.cfg.api_port, tok, std::sync::Arc::clone(&self.screen_auto), self.api_state.clone(), self.api_cmd_tx.clone())
            }) {
                Ok(s) => self.api_server = Some(s),
                Err(e) => self.api_error = Some(e),
            }
        }
    }

    fn drain_api_commands(&mut self) {
        let mut changed = false;
        while let Ok(cmd) = self.api_cmd_rx.try_recv() {
            match cmd {
                ApiCommand::SetAutomationEnabled(on) => { self.cfg.game_automation_enabled = on; changed = true; }
                ApiCommand::SetMacroEnabled(on) => { self.cfg.macro_134_enabled = on; changed = true; }
                ApiCommand::SetRightButton(on) => { self.cfg.click_right_button = on; changed = true; }
                ApiCommand::SetIntervals { cursor_ms, pos_ms, macro_ms } => {
                    if let Some(v) = cursor_ms { self.cfg.click_cursor_interval_ms = v.clamp(15, 600_000); self.custom_cursor_ms_buf = self.cfg.click_cursor_interval_ms.to_string(); }
                    if let Some(v) = pos_ms { self.cfg.click_pos_interval_ms = v.clamp(15, 3_600_000); self.custom_pos_sec_buf = format!("{:.2}", self.cfg.click_pos_interval_ms as f64 / 1000.0); }
                    if let Some(v) = macro_ms { self.cfg.macro_134_interval_ms = v.clamp(25, 10_000); }
                    changed = true;
                }
                ApiCommand::SetKeys { cursor, pos, save, silent, macro_trigger } => {
                    if let Some(v) = cursor { self.cfg.game_click_cursor_vk = v; }
                    if let Some(v) = pos { self.cfg.game_click_pos_vk = v; }
                    if let Some(v) = save { self.cfg.game_save_pos_vk = v; }
                    if let Some(v) = silent { self.cfg.game_silent_vk = v; }
                    if let Some(v) = macro_trigger { self.cfg.game_macro_trigger_vk = v; }
                    changed = true;
                }
            }
        }
        if changed {
            self.sync_automation_cfg();
            self.save_cfg_checked();
        }
        // Publica estado pra API (sem token, sem dado sensivel)
        if let Ok(mut st) = self.api_state.lock() {
            *st = serde_json::json!({
                "page": self.page.title(),
                "api_enabled": self.cfg.api_enabled,
                "api_port": self.cfg.api_port,
                "keys": {
                    "click_cursor": hotkey_label(self.cfg.game_click_cursor_vk),
                    "click_pos": hotkey_label(self.cfg.game_click_pos_vk),
                    "save_pos": hotkey_label(self.cfg.game_save_pos_vk),
                    "silent": hotkey_label(self.cfg.game_silent_vk),
                    "macro_trigger": hotkey_label(self.cfg.game_macro_trigger_vk),
                    "click_seq": hotkey_label(self.cfg.game_click_seq_vk),
                },
                "intervals_ms": {
                    "click_cursor": self.cfg.click_cursor_interval_ms,
                    "click_pos": self.cfg.click_pos_interval_ms,
                    "click_seq": self.cfg.click_seq_interval_ms,
                    "macro": self.cfg.macro_134_interval_ms,
                },
                "right_button": self.cfg.click_right_button,
            });
        }
    }

    fn sync_automation_cfg(&self) {
        self.screen_auto
            .update_settings(&automation_settings_from_cfg(&self.cfg));
    }

    fn sync_res_watcher_cfg(&self) {
        self.res_watcher
            .update_config(self.cfg.game_res_auto_enabled, self.cfg.game_resolutions.clone());
    }

    fn push_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.toast = Some((msg.into(), is_error, Instant::now()));
    }

    fn spawn_telemetry_refresh(&mut self, include_nvml: bool) {
        self.spawn_telemetry_refresh_opts(include_nvml, false, false, false);
    }

    fn spawn_telemetry_refresh_opts(
        &mut self,
        include_nvml: bool,
        include_gpu_summary: bool,
        include_installed: bool,
        include_display: bool,
    ) {
        if self.telemetry_in_flight {
            if include_nvml || include_gpu_summary || include_installed || include_display {
                let prev = self.pending_telemetry_opts.unwrap_or((false, false, false, false));
                self.pending_telemetry_opts = Some((
                    prev.0 || include_nvml,
                    prev.1 || include_gpu_summary,
                    prev.2 || include_installed,
                    prev.3 || include_display,
                ));
            }
            return;
        }
        self.telemetry_in_flight = true;
        let tx = self.tx.clone();
        let cfg_clone = self.cfg.clone();
        std::thread::spawn(move || {
            let pst = PersistentState::load();
            let gtx_info = gtx::detect_gtx(if pst.gtx_id.is_empty() {
                None
            } else {
                Some(&pst.gtx_id)
            });
            // Guard NVML behind PowerDeviceD0 check so we never wake a GTX sleeping in D3cold!
            let nvml = if include_nvml && gtx_info.state == GtxState::Active {
                gtx::read_nvml_telemetry_if_d0(&gtx_info.instance_id)
            } else {
                None
            };
            let bat = battery::read_batteries();
            let cpu = power::read_cpu_clocks();
            let pwr = power::read_power_snapshot();
            let gpu_summary = if include_gpu_summary {
                Some(gpu_prefs::summarize())
            } else {
                None
            };
            let guardian = GuardianStatus::load();
            let guardian_live_mem = guardian
                .as_ref()
                .filter(|g| g.is_fresh())
                .and_then(|g| proc_mem::process_memory_by_pid(g.pid));
            let installed = if include_installed {
                Some(install::is_installed())
            } else {
                None
            };
            let display_snap = if include_display {
                Some(display::read_display_snapshot())
            } else {
                None
            };
            let kbd_led = kbd_led::read_keyboard_led(&cfg_clone);

            let _ = tx.send(BgMsg::Telemetry {
                gtx_info,
                nvml,
                bat,
                cpu,
                pwr,
                gpu_summary,
                guardian,
                guardian_live_mem,
                installed,
                display_snap,
                kbd_led,
            });
        });
    }

    fn spawn_gaming_refresh(&mut self) {
        let tx = self.tx.clone();
        let cfg = self.cfg.clone();
        let show_running = self.show_running_apps;
        std::thread::spawn(move || {
            let _ = tx.send(BgMsg::GamingSnap(gaming::read_gaming_snapshot_with_options(
                &cfg,
                show_running,
            )));
            let _ = tx.send(BgMsg::DisplaySnap(display::read_display_snapshot()));
        });
    }

    fn spawn_god_refresh(&mut self) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(BgMsg::GodSnap(god::read_god_snapshot()));
        });
    }

    fn spawn_vive_refresh(&mut self) {
        if self.vive_loading || !self.vive_found || self.busy_label.is_some() {
            return;
        }
        self.vive_loading = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = vive::query_all_parallel();
            let _ = tx.send(BgMsg::ViveMap(res));
        });
    }

    fn save_cfg_checked(&mut self) {
        if let Err(e) = self.cfg.save() {
            self.push_toast(format!("Não foi possível salvar: {e}"), true);
        }
    }

    fn effective_toggle(&self, key: &str, actual: bool) -> bool {
        if let Some((val, when)) = self.pending_toggles.get(key) {
            if when.elapsed() < Duration::from_secs(6) {
                return *val;
            }
        }
        actual
    }

    fn set_pending_toggle(&mut self, key: impl Into<String>, val: bool) {
        self.pending_toggles.insert(key.into(), (val, Instant::now()));
    }

    fn spawn_action(
        &mut self,
        label: &str,
        f: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) {
        if self.busy_label.is_some() {
            self.push_toast("Aguarde a ação atual terminar...", false);
            return;
        }
        self.busy_label = Some(label.to_string());
        let tx = self.tx.clone();
        let show_running = self.show_running_apps;
        std::thread::spawn(move || {
            match f() {
                Ok(msg) => {
                    let _ = tx.send(BgMsg::Toast {
                        msg,
                        is_error: false,
                    });
                }
                Err(err) => {
                    let _ = tx.send(BgMsg::Toast {
                        msg: err,
                        is_error: true,
                    });
                }
            }
            let fresh_cfg = Config::load();
            let _ = tx.send(BgMsg::BusyDone {
                updated_cfg: Some(fresh_cfg.clone()),
                pwr: Some(power::read_power_snapshot()),
                gaming: Some(gaming::read_gaming_snapshot_with_options(
                    &fresh_cfg,
                    show_running,
                )),
                god: Some(god::read_god_snapshot()),
            });
        });
    }

    fn spawn_cfg_action(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Config) -> Result<String, String> + Send + 'static,
    ) {
        if self.busy_label.is_some() {
            self.push_toast("Aguarde a ação atual terminar...", false);
            return;
        }
        self.busy_label = Some(label.to_string());
        let mut cfg = self.cfg.clone();
        let tx = self.tx.clone();
        let show_running = self.show_running_apps;
        std::thread::spawn(move || {
            match f(&mut cfg) {
                Ok(msg) => {
                    let _ = tx.send(BgMsg::Toast {
                        msg,
                        is_error: false,
                    });
                    let pwr = power::read_power_snapshot();
                    let gsnap = gaming::read_gaming_snapshot_with_options(&cfg, show_running);
                    let godsnap = god::read_god_snapshot();
                    let _ = tx.send(BgMsg::BusyDone {
                        updated_cfg: Some(cfg),
                        pwr: Some(pwr),
                        gaming: Some(gsnap),
                        god: Some(godsnap),
                    });
                }
                Err(err) => {
                    let _ = tx.send(BgMsg::Toast {
                        msg: err,
                        is_error: true,
                    });
                    let fresh = Config::load();
                    let pwr = power::read_power_snapshot();
                    let gsnap = gaming::read_gaming_snapshot_with_options(&fresh, show_running);
                    let godsnap = god::read_god_snapshot();
                    let _ = tx.send(BgMsg::BusyDone {
                        updated_cfg: None,
                        pwr: Some(pwr),
                        gaming: Some(gsnap),
                        god: Some(godsnap),
                    });
                }
            }
        });
    }

    fn drain_bg(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                BgMsg::Telemetry {
                    gtx_info,
                    nvml,
                    bat,
                    cpu,
                    pwr,
                    gpu_summary,
                    guardian,
                    guardian_live_mem,
                    installed,
                    display_snap,
                    kbd_led,
                } => {
                    self.telemetry_in_flight = false;
                    self.gtx_info = gtx_info;
                    if nvml.is_some() || self.gtx_info.state != GtxState::Active {
                        self.nvml = nvml;
                    }
                    self.bat = bat;
                    self.cpu = cpu;
                    self.pwr = pwr;
                    if let Some(gs) = gpu_summary {
                        self.gpu_summary = gs;
                    }
                    self.guardian = guardian;
                    self.guardian_live_mem = guardian_live_mem;
                    if let Some(ins) = installed {
                        self.installed = ins;
                    }
                    if let Some(ds) = display_snap {
                        self.display_snap = ds;
                    }
                    self.kbd_led_state = kbd_led;
                    if let Some((nv, gs, ins, disp)) = self.pending_telemetry_opts.take() {
                        self.last_poll = Some(Instant::now());
                        self.spawn_telemetry_refresh_opts(nv, gs, ins, disp);
                    }
                }
                BgMsg::GamingSnap(snap) => {
                    // Drop any pending-restart flags for apps that have already closed
                    self.pending_gpu_restart.retain(|k| {
                        snap.per_game_entries
                            .iter()
                            .any(|e| e.exe_path.eq_ignore_ascii_case(k) && e.is_running)
                    });
                    self.gaming_snap = snap;
                }
                BgMsg::DisplaySnap(snap) => self.display_snap = snap,
                BgMsg::GodSnap(snap) => self.god_snap = snap,
                BgMsg::ViveMap(res) => {
                    self.vive_loading = false;
                    self.vive_loaded_once = true;
                    match res {
                        Ok(m) => self.vive_map = m,
                        Err(e) => self.push_toast(e, true),
                    }
                }
                BgMsg::Toast { msg, is_error } => self.push_toast(msg, is_error),
                BgMsg::ToolOutput { title, output } => {
                    self.tool_running = false;
                    self.tool_title = title;
                    self.tool_output = output;
                }
                BgMsg::FilePickDone { added_running_key } => {
                    self.picking_exe = false;
                    if let Some(k) = added_running_key {
                        self.pending_gpu_restart.insert(k);
                    }
                    self.spawn_telemetry_refresh(false);
                }
                BgMsg::DesktopFrame(frame_opt) => {
                    self.desktop_cap_in_flight = false;
                    if let Some(frame) = frame_opt {
                        let img = egui::ColorImage::from_rgba_unmultiplied(
                            [frame.width as usize, frame.height as usize],
                            &frame.rgba,
                        );
                        if let Some(ref mut tex) = self.desktop_tex {
                            tex.set(img, egui::TextureOptions::LINEAR);
                        } else {
                            self.desktop_tex = Some(ctx.load_texture(
                                "desktop_proj",
                                img,
                                egui::TextureOptions::LINEAR,
                            ));
                        }
                    }
                }
                BgMsg::BusyDone {
                    updated_cfg,
                    pwr,
                    gaming,
                    god,
                } => {
                    self.busy_label = None;
                    self.pending_toggles.clear();
                    if let Some(c) = updated_cfg {
                        self.cfg = c;
                    } else {
                        self.cfg = Config::load();
                    }
                    if let Some(p) = pwr {
                        self.pwr = p;
                    }
                    if let Some(g) = gaming {
                        self.gaming_snap = g;
                    }
                    if let Some(gd) = god {
                        self.god_snap = gd;
                    }
                    self.kbd_led_state = kbd_led::read_keyboard_led(&self.cfg);
                    self.sync_automation_cfg();
                    self.sync_res_watcher_cfg();
                    self.logs = log::read_tail(300);
                    self.spawn_telemetry_refresh_opts(true, true, true, true);
                }
            }
        }
    }

    fn guardian_running(&self) -> bool {
        self.guardian
            .as_ref()
            .map(|g| g.is_fresh())
            .unwrap_or(false)
    }

    fn guardian_ram_mb(&self) -> Option<f64> {
        if let Some(m) = self.guardian_live_mem {
            return Some(m.working_set_kb as f64 / 1024.0);
        }
        self.guardian
            .as_ref()
            .filter(|g| g.is_fresh() && g.ram_kb > 0)
            .map(|g| g.ram_kb as f64 / 1024.0)
    }

    fn is_boost_active(&self) -> bool {
        !self.cfg.cool_mode_active
            && self.pwr.overlay_mode == WinPowerMode::BestPerformance
            && !self.pwr.turbo_capped_99
    }

    fn matches_search(&self, haystack: &str) -> bool {
        let q = self.search_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return true;
        }
        haystack.to_ascii_lowercase().contains(&q)
    }
}

impl eframe::App for SurfaceGuiApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if !self.backdrop_suspended && crate::windows_transparency_enabled() {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            theme::Palette::from_dark(self.cfg.tema_escuro)
                .bg_canvas
                .to_normalized_gamma_f32()
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.window_fx_applied {
            self.window_fx_applied = crate::init_main_window_effects(
                self.cfg.tema_escuro,
                self.cfg.live_desktop_capture,
                self.allow_capture,
            );
            if self.window_fx_applied && self.backdrop_suspended && !self.allow_capture {
                self.backdrop_apply_at = Some(Instant::now() + Duration::from_millis(110));
            }
        }
        if let Some(ms) = self.quit_after_ms {
            if self.started_at.elapsed() >= Duration::from_millis(ms) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if !self.startup_trimmed && self.started_at.elapsed() >= Duration::from_secs(2) {
            self.startup_trimmed = true;
            proc_mem::trim_working_set();
            self.last_trim_at = Some(Instant::now());
        }

        self.drain_bg(ctx);
        self.drain_api_commands();
        self.pending_toggles
            .retain(|_, (_, when)| when.elapsed() < Duration::from_secs(6));
        if self
            .god_restore_armed_at
            .is_some_and(|t| t.elapsed() >= Duration::from_secs(5))
        {
            self.god_restore_armed_at = None;
        }

        // Consume 3D interaction requests (keyboard cleaning hold-to-lock + studio guard)
        if self.model3d.toggle_kbd_lock_requested {
            self.model3d.toggle_kbd_lock_requested = false;
            let next = !self.screen_auto.is_kbd_cleaning_locked();
            self.screen_auto.set_kbd_cleaning_lock(next);
            screen_off::play_soft_lock_chime(next);
            self.push_toast(
                if next {
                    "Teclado travado para limpeza (mouse livre). Use 'Destravar Teclado' ou segure no teclado 3D para liberar."
                } else {
                    "Teclado destravado!"
                },
                false,
            );
        }
        if self.model3d.unlock_kbd_requested {
            self.model3d.unlock_kbd_requested = false;
            self.screen_auto.set_kbd_cleaning_lock(false);
            screen_off::play_soft_lock_chime(false);
            self.push_toast("Teclado destravado!", false);
        }
        if self.model3d.studio_guard_blocked {
            self.model3d.studio_guard_blocked = false;
            self.push_toast(
                "Proteção Modo Estúdio ativa: não dobre a tela enquanto a GTX estiver solta ou com problema.",
                true,
            );
        }

        self.auto_snap = self.screen_auto.snapshot();
        self.res_watcher_snap = self.res_watcher.snapshot();

        // Posicoes marcadas pela tecla entram na sequencia e sao salvas.
        {
            let snap_pts: Vec<ClickPoint> = self.auto_snap.click_seq_positions.iter().map(|(x, y)| ClickPoint { x: *x, y: *y }).collect();
            if snap_pts != self.cfg.click_seq_positions {
                self.cfg.click_seq_positions = snap_pts;
                self.save_cfg_checked();
            }
        }
        // Captura "aperte qualquer tecla" pros atalhos.
        if let Some(action) = self.capturing_key {
            let pressed = ctx.input(|i| i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, .. } => Some(*key),
                _ => None,
            }));
            if let Some(key) = pressed {
                if let Some(vk) = egui_key_to_vk(key) {
                    self.capturing_key = None;
                    self.set_automation_key(action, vk);
                    self.push_toast(format!("Tecla {} salva.", hotkey_label(vk)), false);
                }
            }
            ctx.request_repaint();
        }

        // Sync back F9 silent mode toggle if user pressed F9 globally
        if self.auto_snap.silent_when_screen_off != self.cfg.click_silent_when_screen_off {
            self.cfg.click_silent_when_screen_off = self.auto_snap.silent_when_screen_off;
            self.save_cfg_checked();
        }

        let minimized = ctx.input(|i| i.viewport().minimized).unwrap_or(false);
        if minimized {
            if !self.backdrop_suspended {
                let hwnd = crate::find_main_hwnd();
                if !hwnd.is_null() {
                    crate::set_win11_backdrop_suspended(hwnd, self.cfg.tema_escuro, true);
                }
                self.backdrop_suspended = true;
                self.backdrop_apply_at = None;
            }
            if !self.was_minimized
                || self
                    .last_trim_at
                    .map_or(true, |t| t.elapsed() >= Duration::from_secs(30))
            {
                self.desktop_tex = None;
                let _ = self.desktop_cap_tx.send(false);
                proc_mem::trim_working_set();
                self.last_trim_at = Some(Instant::now());
            }
        } else {
            if self.was_minimized && !self.allow_capture {
                self.backdrop_suspended = true;
                self.backdrop_apply_at = Some(Instant::now() + Duration::from_millis(110));
            }
            if let Some(when) = self.backdrop_apply_at {
                if Instant::now() >= when {
                    let hwnd = crate::find_main_hwnd();
                    if !hwnd.is_null() {
                        crate::set_win11_backdrop_suspended(hwnd, self.cfg.tema_escuro, false);
                        self.backdrop_suspended = false;
                        self.backdrop_apply_at = None;
                        ctx.request_repaint();
                    }
                } else {
                    ctx.request_repaint_after(Duration::from_millis(115));
                }
            }
        }
        self.was_minimized = minimized;

        // Throttled Live Desktop Capture (~3.5 FPS) via single persistent worker, ONLY when:
        // enabled by user, on Home, not minimized, !screen_off, 3D front screen facing camera, & affinity applied.
        if self.cfg.live_desktop_capture
            && self.page == Page::Home
            && !minimized
            && !self.auto_snap.screen_off
            && self.model3d.is_front_screen_visible()
            && desktop_cap::is_self_exclude_attempted()
            && !self.desktop_cap_in_flight
            && self
                .last_desktop_cap
                .map_or(true, |t| t.elapsed() >= Duration::from_millis(280))
        {
            self.desktop_cap_in_flight = true;
            self.last_desktop_cap = Some(Instant::now());
            if self.desktop_cap_tx.send(true).is_err() {
                self.desktop_cap_in_flight = false;
            }
        }

        // Low-overhead periodic telemetry refresh (every 2.5s; skips schtasks/gpu_prefs/display when not needed)
        if !self.telemetry_in_flight
            && self
                .last_poll
                .map_or(true, |t| t.elapsed() >= Duration::from_millis(2500))
        {
            self.last_poll = Some(Instant::now());
            self.poll_tick = self.poll_tick.wrapping_add(1);
            let want_nvml = !minimized && (self.page == Page::Home || self.page == Page::Power);
            let want_gpu_sum = !minimized && self.page == Page::Gaming && self.poll_tick % 2 == 0;
            let want_disp = !minimized && self.page == Page::Gaming && self.poll_tick % 2 == 0;
            self.spawn_telemetry_refresh_opts(want_nvml, want_gpu_sum, false, want_disp);
            if self.page == Page::Gaming
                && self.gaming_tab == GamingSubTab::PerGameGpu
                && self.poll_tick % 2 == 0
            {
                self.spawn_gaming_refresh();
            }
            if self.page == Page::ToolsAndLogs && self.tools_tab == ToolsSubTab::Logs {
                self.logs = log::read_tail(300);
            }
        }
        ctx.request_repaint_after(Duration::from_millis(if minimized {
            2500
        } else if self.auto_snap.screen_off
            || self.auto_snap.click_cursor_active
            || self.auto_snap.click_pos_active
            || self.auto_snap.click_seq_active
        {
            250
        } else if self.page == Page::Home
            && self.cfg.live_desktop_capture
            && self.model3d.is_front_screen_visible()
        {
            280
        } else {
            1000
        }));

        let p = Palette::from_dark(self.cfg.tema_escuro);

        // =====================================================================
        // 1. MENU LATERAL APPLE HIG (RECOLHÍVEL)
        // =====================================================================
        if !self.cfg.sidebar_collapsed {
            let sidebar_resp = egui::SidePanel::left("wintoys_sidebar")
                .resizable(false)
                .exact_width(208.0)
                .frame(
                    egui::Frame::new()
                        .fill(p.bg_sidebar)
                        .stroke(Stroke::NONE)
                        .inner_margin(Margin {
                            left: 10,
                            right: 10,
                            top: 12,
                            bottom: 12,
                        }),
                )
                .show(ctx, |ui| {
                    // Clean native Windows 11 brand mark + live telemetry (zero "Surface Book 3" redundancy!) + Collapse button
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        let (icon_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                        ui.painter().rect_filled(
                            icon_rect,
                            CornerRadius::same(8),
                            if p.dark {
                                Color32::from_rgba_unmultiplied(34, 42, 56, 220)
                            } else {
                                Color32::from_rgba_unmultiplied(225, 236, 250, 220)
                            },
                        );
                        theme::draw_windows_logo(ui.painter(), icon_rect.shrink(6.5), p.dark);

                        let info_w = (ui.available_width() - 32.0).max(90.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(info_w, 28.0),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.set_max_width(info_w);
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.label(
                                    egui::RichText::new("SurfaceApp")
                                        .size(13.0)
                                        .strong()
                                        .color(p.text_primary),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!(
                                            "i7-1065G7 · v{APP_VERSION}"
                                        ))
                                        .size(10.0)
                                        .color(p.text_muted),
                                    )
                                    .truncate(),
                                );
                            },
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let cbtn = egui::Button::new(
                                egui::RichText::new("«").size(14.0).color(p.text_secondary),
                            )
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(6));
                            if ui
                                .add(cbtn)
                                .on_hover_text("Recolher menu lateral")
                                .clicked()
                            {
                                self.cfg.sidebar_collapsed = true;
                                self.save_cfg_checked();
                            }
                        });
                    });

                // --- PRINCIPAL ---
                nav_section_label(ui, "Principal", &p);
                if nav_sidebar_row(ui, IconKind::Home, "Início", self.page == Page::Home, None, &p)
                    .clicked()
                {
                    self.navigate_to(Page::Home);
                }

                let game_badge = if self.res_watcher_snap.active_game.is_some() {
                    Some(("Tela", p.cyan))
                } else if self.auto_snap.click_cursor_active
                    || self.auto_snap.click_pos_active
                    || self.auto_snap.macro_134_active
                {
                    Some(("Ativo", p.green))
                } else {
                    None
                };
                if nav_sidebar_row(
                    ui,
                    IconKind::Game,
                    "Modo Jogo",
                    self.page == Page::Gaming,
                    game_badge,
                    &p,
                )
                .clicked()
                {
                    self.navigate_to(Page::Gaming);
                }

                if nav_sidebar_row(
                    ui,
                    IconKind::God,
                    "Modo God",
                    self.page == Page::God,
                    None,
                    &p,
                )
                .clicked()
                {
                    self.navigate_to(Page::God);
                }

                // --- DISPOSITIVO ---
                nav_section_label(ui, "Dispositivo", &p);
                // Only show badge on Guardião nav row when GTX is disabled (bottom pill already shows active status)
                let guard_badge = if self.gtx_info.state == GtxState::Disabled {
                    Some(("Inativa", p.amber))
                } else {
                    None
                };
                if nav_sidebar_row(
                    ui,
                    IconKind::Shield,
                    "Guardião GTX",
                    self.page == Page::Guardian,
                    guard_badge,
                    &p,
                )
                .clicked()
                {
                    self.navigate_to(Page::Guardian);
                }

                let pwr_badge = if self.cfg.cool_mode_active {
                    Some(("Frio", p.cyan))
                } else if self.pwr.turbo_capped_99 {
                    Some(("99%", p.amber))
                } else {
                    None
                };
                if nav_sidebar_row(
                    ui,
                    IconKind::Power,
                    "Energia",
                    self.page == Page::Power,
                    pwr_badge,
                    &p,
                )
                .clicked()
                {
                    self.navigate_to(Page::Power);
                }

                // --- SISTEMA ---
                nav_section_label(ui, "Sistema", &p);
                let vive_badge = if self.cfg.reiniciar_pendente {
                    Some(("Reinício", p.accent))
                } else {
                    None
                };
                if windows_kind().shows_windows11_only() && nav_sidebar_row(
                    ui,
                    IconKind::Windows,
                    "Windows 11",
                    self.page == Page::WindowsFeatures,
                    vive_badge,
                    &p,
                )
                .clicked()
                {
                    self.navigate_to(Page::WindowsFeatures);
                }

                if nav_sidebar_row(
                    ui,
                    IconKind::Tools,
                    "Sistema & Logs",
                    self.page == Page::ToolsAndLogs,
                    None,
                    &p,
                )
                .clicked()
                {
                    self.navigate_to(Page::ToolsAndLogs);
                }

                // Bottom pinned minimalist Guardian status & quiet Admin button
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(2.0);
                    if !self.is_admin {
                        let btn = egui::Button::new(
                            egui::RichText::new("Modo Administrador")
                                .size(12.0)
                                .color(p.text_primary),
                        )
                        .fill(p.bg_card)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(7))
                        .min_size(Vec2::new(ui.available_width(), 29.0));
                        if ui
                            .add(btn)
                            .on_hover_text("Reabre o app com permissão de Administrador para ajustes avançados.")
                            .clicked()
                        {
                            if surfaceapp_core::relaunch_as_admin(None).is_ok() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            } else {
                                self.push_toast("Permissão de Administrador cancelada.", true);
                            }
                        }
                        ui.add_space(6.0);
                    }

                    let running = self.guardian_running();
                    let (dot_col, txt) = if running {
                        let mb = self
                            .guardian_ram_mb()
                            .map(|m| format!("Guardião · {:.1} MB", m))
                            .unwrap_or_else(|| "Guardião ativo".to_string());
                        (p.green, mb)
                    } else if self.installed {
                        (p.amber, "Guardião iniciando".to_string())
                    } else {
                        (p.text_muted, "Guardião não instalado".to_string())
                    };

                    egui::Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (dr, _) =
                                    ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                ui.painter().circle_filled(dr.center(), 3.4, dot_col);
                                ui.label(
                                    egui::RichText::new(txt)
                                        .size(11.3)
                                        .color(p.text_secondary),
                                );
                            });
                            if self.is_admin {
                                ui.label(
                                    egui::RichText::new("Administrador ativo")
                                        .size(10.2)
                                        .color(p.green),
                                );
                            }
                        });
                });
                });
            // Single crisp opaque right hairline divider on sidebar
            let sr = sidebar_resp.response.rect;
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Middle,
                egui::Id::new("sidebar_div"),
            ))
            .line_segment(
                [Pos2::new(sr.right(), sr.top()), Pos2::new(sr.right(), sr.bottom())],
                Stroke::new(1.0_f32, p.panel_divider),
            );
        }

        // =====================================================================
        // 2. SEAMLESS MINIMALIST TOP HEADER (Sidebar toggle, Back/Forward, Title, Search, Refresh)
        // =====================================================================
        let top_resp = egui::TopBottomPanel::top("wintoys_toolbar")
            .exact_height(52.0)
            .frame(
                egui::Frame::new()
                    .fill(p.bg_toolbar)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if self.cfg.sidebar_collapsed {
                        let ebtn = egui::Button::new(
                            egui::RichText::new("☰").size(14.5).color(p.text_primary),
                        )
                        .fill(p.bg_card)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6));
                        if ui
                            .add(ebtn)
                            .on_hover_text("Mostrar menu lateral")
                            .clicked()
                        {
                            self.cfg.sidebar_collapsed = false;
                            self.save_cfg_checked();
                        }
                        ui.add_space(4.0);
                    }

                    let can_back = self.nav_index > 0;
                    let can_fwd = self.nav_index + 1 < self.nav_history.len();

                    let nav_btn = |ui: &mut Ui, glyph: &str, enabled: bool| -> bool {
                        let btn = egui::Button::new(
                            egui::RichText::new(glyph)
                                .size(15.0)
                                .color(if enabled { p.text_primary } else { p.text_muted }),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6));
                        ui.add_enabled(enabled, btn).clicked()
                    };

                    if nav_btn(ui, "‹", can_back) {
                        self.navigate_back();
                    }
                    if nav_btn(ui, "›", can_fwd) {
                        self.navigate_forward();
                    }

                    ui.add_space(6.0);
                    if self.page != Page::Home {
                        let hb = egui::Button::new(
                            egui::RichText::new("Início").size(13.0).color(p.accent),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(hb).on_hover_text("Voltar para o Início").clicked() {
                            self.navigate_to(Page::Home);
                        }
                        ui.label(egui::RichText::new("›").size(13.0).color(p.text_muted));
                    }
                    ui.label(
                        egui::RichText::new(self.page.title())
                            .size(17.0)
                            .strong()
                            .color(p.text_primary),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Refresh button (top-right Sun/color switcher removed cleanly)
                        let (rf_rect, rf_resp) =
                            ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                        if rf_resp.hovered() {
                            ui.painter().rect_filled(rf_rect, CornerRadius::same(7), p.bg_card_hover);
                        }
                        draw_icon(
                            ui.painter(),
                            rf_rect.shrink(7.0),
                            IconKind::Refresh,
                            p.text_secondary,
                        );
                        if rf_resp.on_hover_text("Atualizar informações agora").clicked() {
                            self.spawn_telemetry_refresh(true);
                            self.spawn_gaming_refresh();
                            self.spawn_god_refresh();
                        }

                        ui.add_space(4.0);

                        // Minimalist Search Pill
                        egui::Frame::new()
                            .fill(p.bg_card)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if !self.search_query.is_empty() {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("×")
                                                        .size(13.0)
                                                        .color(p.text_muted),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            self.search_query.clear();
                                        }
                                    }
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.search_query)
                                            .frame(false)
                                            .hint_text("Buscar ajustes...")
                                            .desired_width(155.0),
                                    );
                                    let (sr, _) = ui.allocate_exact_size(
                                        Vec2::splat(13.0),
                                        Sense::hover(),
                                    );
                                    draw_icon(ui.painter(), sr, IconKind::Search, p.text_muted);
                                });
                            });
                    });
                });
            });
        {
            let tr = top_resp.response.rect;
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Middle,
                egui::Id::new("top_div"),
            ))
            .line_segment(
                [Pos2::new(tr.left(), tr.bottom()), Pos2::new(tr.right(), tr.bottom())],
                Stroke::new(1.0_f32, p.panel_divider),
            );
        }

        // =====================================================================
        // 3. CLEAN RESPONSIVE BOTTOM STATUS BAR (never overlaps on narrow widths!)
        // =====================================================================
        let bot_resp = egui::TopBottomPanel::bottom("wintoys_statusbar")
            .exact_height(26.0)
            .frame(
                egui::Frame::new()
                    .fill(p.bg_toolbar)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin::symmetric(16, 4)),
            )
            .show(ctx, |ui| {
                let avail_w = ui.available_width();
                ui.horizontal_centered(|ui| {
                    ui.label(
                        egui::RichText::new(self.page.title())
                            .size(11.0)
                            .color(p.text_muted),
                    );
                    if self.cfg.hotkey_alt_p_enabled && avail_w >= 760.0 {
                        ui.label(
                            egui::RichText::new("  ·  Alt+P apaga tela sem bloquear")
                                .size(10.8)
                                .color(p.text_muted),
                        );
                    }
                    if self.page != Page::Home {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let t_pct = self
                                .bat
                                .tablet_battery
                                .as_ref()
                                .map(|b| b.percent)
                                .unwrap_or(self.bat.total_percent);
                            let b_str = self
                                .bat
                                .base_battery
                                .as_ref()
                                .map(|b| format!("Base {}%", b.percent))
                                .unwrap_or_else(|| "Base solta".to_string());
                            let gtx_str = match &self.nvml {
                                Some(n) => format!("GTX {} °C", n.temp_c),
                                None => format!("GTX {}", self.gtx_info.state.label()),
                            };
                            let status_line = if avail_w >= 680.0 {
                                format!(
                                    "CPU {:.2} GHz  ·  {}  ·  Tela {}% · {}  ·  {}",
                                    self.cpu.current_mhz as f32 / 1000.0,
                                    gtx_str,
                                    t_pct,
                                    b_str,
                                    if self.bat.ac_online { "Tomada" } else { "Bateria" }
                                )
                            } else {
                                format!(
                                    "CPU {:.1} GHz · {} · {}%",
                                    self.cpu.current_mhz as f32 / 1000.0,
                                    gtx_str,
                                    self.bat.total_percent
                                )
                            };
                            ui.label(
                                egui::RichText::new(status_line)
                                    .size(11.0)
                                    .color(p.text_secondary),
                            );
                        });
                    }
                });
            });
        {
            let br = bot_resp.response.rect;
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Middle,
                egui::Id::new("bot_div"),
            ))
            .line_segment(
                [Pos2::new(br.left(), br.top()), Pos2::new(br.right(), br.top())],
                Stroke::new(1.0_f32, p.panel_divider),
            );
        }

        // =====================================================================
        // 4. MAIN CONTENT CANVAS
        // =====================================================================
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(p.bg_canvas)
                    .inner_margin(Margin::symmetric(20, 20)),
            )
            .show(ctx, |ui| {
                // Busy / Toast notification strip
                if let Some(ref b) = self.busy_label {
                    banner_card(ui, p.accent_soft, p.accent, |ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(egui::RichText::new(b).strong().color(p.text_primary));
                        });
                    });
                    ui.add_space(8.0);
                } else if let Some((ref msg, is_err, when)) = self.toast {
                    if when.elapsed() < Duration::from_secs(6) {
                        let (fill, border, col) = if is_err {
                            (p.red_soft, p.red, p.red)
                        } else {
                            (p.green_soft, p.green, p.green)
                        };
                        banner_card(ui, fill, border, |ui| {
                            ui.label(egui::RichText::new(msg).strong().color(col));
                        });
                        ui.add_space(8.0);
                    }
                }

                let hovering_3d = self.page == Page::Home && self.model3d.is_pointer_inside(ctx);
                egui::ScrollArea::vertical()
                    .id_salt(("main_scroll", self.page as u8, self.gaming_tab as u8, self.tools_tab as u8))
                    .enable_scrolling(!hovering_3d)
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        // Largura de leitura (Apple HIG): conteúdo não estica
                        // até a borda em janela larga; grupo fica junto do controle.
                        ui.set_max_width(760.0);
                        match self.page {
                        Page::Home => self.ui_home(ui, &p),
                        Page::Gaming => self.ui_gaming(ui, &p),
                        Page::God => self.ui_god(ui, &p),
                        Page::Guardian => self.ui_guardian(ui, &p),
                        Page::Power => self.ui_power(ui, &p),
                        Page::WindowsFeatures if windows_kind().shows_windows11_only() => self.ui_vive(ui, &p),
                        Page::WindowsFeatures => self.ui_tools_and_logs(ui, &p),
                            Page::ToolsAndLogs => self.ui_tools_and_logs(ui, &p),
                        }
                    });
            });
    }
}

impl SurfaceGuiApp {
    // =========================================================================
    // PAGE 1: INÍCIO — SIMPLES, LIMPO, 3D EM DESTAQUE + WIDGETS EDITÁVEIS + 3:2/JOGO
    // =========================================================================
    fn ui_ponte_card(&mut self, ui: &mut Ui, p: &Palette) {
        glass_card(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Conectar qualquer IA").size(13.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (txt, col) = if self.api_server.is_some() {
                        ("Ativa", p.green)
                    } else if self.cfg.api_enabled {
                        ("Erro", p.red)
                    } else {
                        ("Desligada", p.text_secondary)
                    };
                    ui.label(egui::RichText::new(txt).size(11.0).color(col));
                });
            });
            ui.add(egui::Label::new(egui::RichText::new(
                "API local com token pra qualquer IA controlar clique, macro e tela.",
            ).size(11.0).color(p.text_secondary)).wrap());
            if let Some(err) = &self.api_error {
                ui.label(egui::RichText::new(err).size(11.0).color(p.red));
            }
            ui.add_space(8.0);
            let mut api_on = self.cfg.api_enabled;
            if mac_setting_row_id(ui, "api_enabled", "API local (127.0.0.1)", &format!("Porta {}. Token em surfaceapp-api-token.txt, nunca sai deste PC.", self.cfg.api_port), None, &mut api_on, true, p) {
                self.cfg.api_enabled = api_on;
                self.save_cfg_checked();
                self.restart_api();
            }
            ui.horizontal_wrapped(|ui| {
                if secondary_button(ui, "Abrir Automação", p).clicked() {
                    self.gaming_tab = GamingSubTab::Automation;
                    self.navigate_to(Page::Gaming);
                }
                if secondary_button(ui, "Parar cliques e macro", p).clicked() {
                    self.screen_auto.stop_all_macros();
                    self.push_toast("Cliques e macro parados.", false);
                }
                if secondary_button(ui, "Copiar endereço", p).clicked() {
                    let addr = format!("http://127.0.0.1:{}", self.cfg.api_port);
                    if surfaceapp_core::copy_to_clipboard(&addr) {
                        self.push_toast(format!("Copiado: {addr}"), false);
                    }
                }
                if secondary_button(ui, "Trocar token", p).clicked() {
                    match core_api::regenerate_token() {
                        Ok(_) => { self.restart_api(); self.push_toast("Token novo gerado. O antigo não vale mais.", false); }
                        Err(e) => self.push_toast(format!("Não consegui trocar o token: {e}"), true),
                    }
                }
            });
        });
        ui.add_space(16.0);
    }

    fn ui_home(&mut self, ui: &mut Ui, p: &Palette) {
        // Finder Quick-Search jump strip if user typed in search bar on Home
        if !self.search_query.trim().is_empty() {
            self.ui_home_search_results(ui, p);
            ui.add_space(10.0);
        }

        // Contextual slim status banner (Keyboard Cleaning Lock, Cool Mode, OR 99% Turbo cap)
        if self.auto_snap.kbd_cleaning_locked {
            banner_card(ui, p.amber_soft, p.amber, |ui| {
                let lw = (ui.available_width() - 165.0).max(140.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(lw, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_max_width(lw);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new("Teclado travado para limpeza — teclas bloqueadas e mouse livre.")
                                        .size(12.2)
                                        .strong()
                                        .color(p.amber),
                                )
                                .wrap(),
                            );
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, "Destravar Teclado", p).clicked() {
                            self.screen_auto.set_kbd_cleaning_lock(false);
                            screen_off::play_soft_lock_chime(false);
                            self.auto_snap = self.screen_auto.snapshot();
                            self.push_toast("Teclado destravado!", false);
                        }
                    });
                });
            });
            ui.add_space(10.0);
        }

        if self.cfg.cool_mode_active {
            banner_card(ui, p.cyan_soft, p.cyan, |ui| {
                let lw = (ui.available_width() - 140.0).max(140.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(lw, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_max_width(lw);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new("Modo Esfriar ativo — ventoinhas priorizadas e aquecimento reduzido.")
                                        .size(12.2)
                                        .strong()
                                        .color(p.text_primary),
                                )
                                .wrap(),
                            );
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if secondary_button(ui, "Voltar ao normal", p).clicked() {
                            self.spawn_cfg_action("Desativando Modo Esfriar...", |cfg| {
                                power::set_cool_mode(false, cfg)
                            });
                        }
                    });
                });
            });
            ui.add_space(10.0);
        } else if self.pwr.turbo_capped_99 {
            banner_card(ui, p.amber_soft, p.amber, |ui| {
                let lw = (ui.available_width() - 140.0).max(140.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(lw, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_max_width(lw);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new("Turbo do processador limitado (99%) — a velocidade está reduzida.")
                                        .size(12.2)
                                        .strong()
                                        .color(p.amber),
                                )
                                .wrap(),
                            );
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, "Destravar 100%", p).clicked() {
                            self.spawn_cfg_action("Liberando Turbo para 100%...", |cfg| {
                                power::set_tweak_enabled("max100", true, cfg)
                            });
                        }
                    });
                });
            });
            ui.add_space(10.0);
        }

        // HERO 3D INTERACTIVE SURFACE BOOK 3 (Centerpiece!)
        let status_label = self.gtx_info.state.label();
        let boost_active = self.is_boost_active();
        let gtx_temp_c = self.nvml.as_ref().map(|n| n.temp_c);
        let prochot_active = power::is_prochot_active(&self.cpu, gtx_temp_c);
        let tel = Surface3DTelemetry {
            gtx_active: self.gtx_info.state == GtxState::Active,
            gtx_disabled: self.gtx_info.state == GtxState::Disabled,
            gtx_detached: self.gtx_info.state == GtxState::Detached,
            gtx_problem: matches!(self.gtx_info.state, GtxState::Problem(_)),
            gtx_temp_c,
            cpu_mhz: self.cpu.current_mhz,
            turbo_capped: self.pwr.turbo_capped_99 && !self.cfg.cool_mode_active,
            cooling_active: self.cfg.cool_mode_active,
            pixels_off: self.auto_snap.screen_off,
            boost_active,
            prochot_active,
            safe_studio_guard: self.cfg.safe_studio_guard,
            kbd_led: self.kbd_led_state,
            kbd_cleaning_locked: self.auto_snap.kbd_cleaning_locked,
            desktop_tex_id: self.desktop_tex.as_ref().map(|t| t.id()),
            tablet_bat_pct: self
                .bat
                .tablet_battery
                .as_ref()
                .map(|b| b.percent)
                .unwrap_or(self.bat.total_percent),
            base_bat_pct: self
                .bat
                .base_battery
                .as_ref()
                .map(|b| b.percent)
                .unwrap_or(self.bat.total_percent),
            ac_online: self.bat.ac_online,
            status_label: &status_label,
        };
        self.model3d.draw(ui, p, &tel, 272.0);

        // Compact Keyboard LED Sync & Cleaning Lock control strip
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            let led_lbl = format!("LED Teclado: {}", self.kbd_led_state.level_label());
            let led_btn = egui::Button::new(
                egui::RichText::new(led_lbl).size(11.3).color(if self.kbd_led_state.is_on {
                    p.accent
                } else {
                    p.text_secondary
                }),
            )
            .fill(if self.kbd_led_state.is_on { p.accent_soft } else { p.bg_card })
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(10));
            if ui
                .add(led_btn)
                .on_hover_text("Alterna o brilho da retroiluminação 3D do teclado (0 = apagado, 1..3 = baixo/médio/alto).")
                .clicked()
            {
                self.kbd_led_state = kbd_led::cycle_keyboard_led_level(&mut self.cfg);
            }

            let sync_lbl = if self.cfg.kbd_led_sync_enabled {
                if self.kbd_led_state.hardware_read {
                    "Sync LED: Hardware"
                } else {
                    "Sync LED: Ativo"
                }
            } else {
                "Sync LED: Manual"
            };
            let sync_btn = egui::Button::new(
                egui::RichText::new(sync_lbl).size(11.3).color(if self.cfg.kbd_led_sync_enabled {
                    p.text_primary
                } else {
                    p.text_muted
                }),
            )
            .fill(p.bg_card)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(10));
            if ui.add(sync_btn).clicked() {
                self.cfg.kbd_led_sync_enabled = !self.cfg.kbd_led_sync_enabled;
                self.save_cfg_checked();
                self.kbd_led_state = kbd_led::read_keyboard_led(&self.cfg);
            }

            let lock_lbl = if self.auto_snap.kbd_cleaning_locked {
                "Destravar Teclado"
            } else {
                "Travar Teclado (Limpeza)"
            };
            let lock_btn = egui::Button::new(
                egui::RichText::new(lock_lbl).size(11.3).color(if self.auto_snap.kbd_cleaning_locked {
                    p.amber
                } else {
                    p.text_secondary
                }),
            )
            .fill(if self.auto_snap.kbd_cleaning_locked {
                p.amber_soft
            } else {
                p.bg_card
            })
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(10));
            if ui
                .add(lock_btn)
                .on_hover_text("Você também pode segurar 0.85s sobre o teclado 3D acima para travar/destravar.")
                .clicked()
            {
                let next = !self.screen_auto.is_kbd_cleaning_locked();
                self.screen_auto.set_kbd_cleaning_lock(next);
                screen_off::play_soft_lock_chime(next);
                self.auto_snap = self.screen_auto.snapshot();
            }

            let cap_lbl = if self.cfg.live_desktop_capture {
                "Captura ao vivo: On"
            } else {
                "Captura ao vivo: Off"
            };
            let cap_btn = egui::Button::new(
                egui::RichText::new(cap_lbl).size(11.3).color(if self.cfg.live_desktop_capture {
                    p.accent
                } else {
                    p.text_secondary
                }),
            )
            .fill(if self.cfg.live_desktop_capture { p.accent_soft } else { p.bg_card })
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(10));
            if ui
                .add(cap_btn)
                .on_hover_text("Projeta a área de trabalho na tela 3D (usa WDA_EXCLUDEFROMCAPTURE). Desligue para permitir tirar print do SurfaceApp com Lightshot.")
                .clicked()
            {
                self.cfg.live_desktop_capture = !self.cfg.live_desktop_capture;
                self.save_cfg_checked();
                crate::set_live_capture_affinity(self.cfg.live_desktop_capture, self.allow_capture);
                if !self.cfg.live_desktop_capture {
                    self.desktop_tex = None;
                    let _ = self.desktop_cap_tx.send(false);
                } else {
                    self.last_desktop_cap = None;
                }
            }
        });

        ui.add_space(12.0);

        // =====================================================================
        // EDITABLE, MOVABLE HOME WIDGETS (SUPPORTS 0, 1, OR N WIDGETS!)
        // =====================================================================
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Widgets rápidos")
                    .size(13.2)
                    .strong()
                    .color(p.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let edit_lbl = if self.editing_home_widgets {
                    "Concluir"
                } else {
                    "Personalizar"
                };
                let ebtn = egui::Button::new(
                    egui::RichText::new(edit_lbl).size(11.3).color(if self.editing_home_widgets {
                        p.accent_text
                    } else {
                        p.text_secondary
                    }),
                )
                .fill(if self.editing_home_widgets { p.accent } else { p.bg_card })
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(10));
                if ui.add(ebtn).clicked() {
                    self.editing_home_widgets = !self.editing_home_widgets;
                }
            });
        });

        if self.editing_home_widgets {
            ui.add_space(6.0);
            glass_card(ui, p, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "Ativos: {} widget(s) — reordene, remova (até 0 ou 1) ou adicione abaixo",
                            self.cfg.home_widgets.len()
                        ))
                        .size(11.5)
                        .color(p.text_secondary),
                    );
                    if secondary_button(ui, "Restaurar padrão", p).clicked() {
                        self.cfg.home_widgets = default_home_widgets();
                        self.cfg.home_widgets_customized = false;
                        self.save_cfg_checked();
                    }
                    if !self.cfg.home_widgets.is_empty()
                        && danger_button(ui, "Remover todos (0)", p).clicked()
                    {
                        self.cfg.home_widgets.clear();
                        self.cfg.home_widgets_customized = true;
                        self.save_cfg_checked();
                    }
                });
                let missing: Vec<HomeWidgetKind> = HomeWidgetKind::ALL
                    .iter()
                    .copied()
                    .filter(|w| !self.cfg.home_widgets.contains(w))
                    .collect();
                if !missing.is_empty() {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new("Adicionar:")
                                .size(11.3)
                                .color(p.text_muted),
                        );
                        for w in missing {
                            let abtn = egui::Button::new(
                                egui::RichText::new(format!("+ {}", w.label()))
                                    .size(11.2)
                                    .color(p.text_primary),
                            )
                            .fill(p.bg_elevated)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(10));
                            if ui.add(abtn).clicked() {
                                self.cfg.home_widgets.push(w);
                                self.cfg.home_widgets_customized = true;
                                self.save_cfg_checked();
                            }
                        }
                    });
                }
            });
        }

        ui.add_space(8.0);

        let widgets_snapshot = self.cfg.home_widgets.clone();
        let mut clicked_widget: Option<HomeWidgetKind> = None;
        let mut move_left: Option<usize> = None;
        let mut move_right: Option<usize> = None;
        let mut remove_idx: Option<usize> = None;

        if widgets_snapshot.is_empty() {
            glass_card(ui, p, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(
                            "Nenhum widget na tela inicial. Clique em 'Personalizar' para adicionar widgets quando quiser.",
                        )
                        .size(12.0)
                        .color(p.text_muted),
                    );
                });
            });
        } else {
            let max_cols = if ui.available_width() >= 710.0 { 4 } else { 2 };
            let total = widgets_snapshot.len();
            let mut idx = 0usize;
            while idx < total {
                let row_count = (total - idx).min(max_cols);
                let cols_n = match total {
                    1 => 1,
                    2 => 2,
                    3 if max_cols >= 3 => 3,
                    _ => max_cols,
                };
                if idx > 0 {
                    ui.add_space(7.0);
                }
                ui.columns(cols_n, |cols| {
                    for c in 0..row_count {
                        let w_idx = idx + c;
                        let kind = widgets_snapshot[w_idx];
                        let (icon, title, sub, active, accent) = self.home_widget_spec(kind, p);
                        let col_ui = &mut cols[c];
                        col_ui.push_id(("home_widget", w_idx, kind), |ui| {
                            if control_center_tile(ui, icon, &title, &sub, active, accent, p).clicked()
                                && !self.editing_home_widgets
                            {
                                clicked_widget = Some(kind);
                            }
                            if self.editing_home_widgets {
                                ui.add_space(3.0);
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(
                                            w_idx > 0,
                                            egui::Button::new(egui::RichText::new("◀").size(10.5))
                                                .corner_radius(CornerRadius::same(6)),
                                        )
                                        .clicked()
                                    {
                                        move_left = Some(w_idx);
                                    }
                                    if ui
                                        .add_enabled(
                                            w_idx + 1 < total,
                                            egui::Button::new(egui::RichText::new("▶").size(10.5))
                                                .corner_radius(CornerRadius::same(6)),
                                        )
                                        .clicked()
                                    {
                                        move_right = Some(w_idx);
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new("Remover")
                                                            .size(10.5)
                                                            .color(p.red),
                                                    )
                                                    .fill(p.red_soft)
                                                    .corner_radius(CornerRadius::same(6)),
                                                )
                                                .clicked()
                                            {
                                                remove_idx = Some(w_idx);
                                            }
                                        },
                                    );
                                });
                            }
                        });
                    }
                });
                idx += row_count;
            }
        }

        if let Some(i) = move_left {
            if i > 0 && i < self.cfg.home_widgets.len() {
                self.cfg.home_widgets.swap(i - 1, i);
                self.cfg.home_widgets_customized = true;
                self.save_cfg_checked();
            }
        }
        if let Some(i) = move_right {
            if i + 1 < self.cfg.home_widgets.len() {
                self.cfg.home_widgets.swap(i, i + 1);
                self.cfg.home_widgets_customized = true;
                self.save_cfg_checked();
            }
        }
        if let Some(i) = remove_idx {
            if i < self.cfg.home_widgets.len() {
                self.cfg.home_widgets.remove(i);
                self.cfg.home_widgets_customized = true;
                self.save_cfg_checked();
            }
        }

        if let Some(kind) = clicked_widget {
            self.activate_home_widget(kind);
        }

        ui.add_space(14.0);

    }

    /// Proximo preset 3:2 abaixo do atual (ciclo: ... 1/2 -> 3/8 -> Nativa -> 3/4).
    fn next_resolution_preset(&self) -> Option<surfaceapp_core::display::ResolutionPreset> {
        let presets = &self.display_snap.presets_3_2;
        if presets.len() < 2 { return None; }
        let cur = self.display_snap.current?;
        let idx = presets.iter().position(|pr| pr.width == cur.width && pr.height == cur.height);
        Some(match idx {
            Some(i) => presets[(i + 1) % presets.len()].clone(),
            None => presets[0].clone(),
        })
    }

    fn home_widget_spec(
        &self,
        kind: HomeWidgetKind,
        p: &Palette,
    ) -> (IconKind, String, String, bool, Color32) {
        match kind {
            HomeWidgetKind::CoolMode => {
                let on = self.cfg.cool_mode_active;
                let sub = if on { "Ativo · Mais frio" } else { "Baixar temperatura" };
                (IconKind::Snowflake, "Esfriar".to_string(), sub.to_string(), on, p.cyan)
            }
            HomeWidgetKind::PixelsOff => {
                let on = self.auto_snap.screen_off;
                let sub = if on {
                    if self.cfg.game_automation_enabled {
                        "Apagada (Esc 2x)"
                    } else {
                        "Apagada (tecla acende)"
                    }
                } else if self.cfg.screen_off_physical_panel {
                    "Sinal OFF · Alt+P"
                } else {
                    "Sem bloquear · Alt+P"
                };
                (IconKind::MoonPixels, "Desligar Pixels".to_string(), sub.to_string(), on, p.purple)
            }
            HomeWidgetKind::BoostMode => {
                let on = self.is_boost_active();
                let sub = if on { "Ativo · Máximo" } else { "Velocidade máxima" };
                (IconKind::Rocket, "Modo Boost".to_string(), sub.to_string(), on, p.accent)
            }
            HomeWidgetKind::GuardianStatus => {
                let guard_ok = self.guardian_running();
                let gtx_dis = self.gtx_info.state == GtxState::Disabled;
                if gtx_dis {
                    (IconKind::Shield, "Reativar GTX".to_string(), "Placa desativada".to_string(), true, p.amber)
                } else if guard_ok {
                    (IconKind::Shield, "Guardião GTX".to_string(), "Proteção ativa".to_string(), true, p.green)
                } else if self.installed {
                    (IconKind::Shield, "Guardião GTX".to_string(), "Iniciando...".to_string(), false, p.amber)
                } else {
                    (IconKind::Shield, "Instalar Guardião".to_string(), "Soltar tela sem erro".to_string(), false, p.green)
                }
            }
            HomeWidgetKind::QuickRes32 => {
                let cur = self
                    .display_snap
                    .current
                    .map(|m| format!("{}×{}", m.width, m.height))
                    .unwrap_or_else(|| "3:2".to_string());
                let nat = self.display_snap.is_at_native();
                (
                    IconKind::Display,
                    "Resolução 3:2".to_string(),
                    if nat { format!("{cur} · Nativa") } else { format!("{cur} · Reduzida") },
                    !nat,
                    p.cyan,
                )
            }
            HomeWidgetKind::LiveTelemetry => {
                let gtx_s = self
                    .nvml
                    .as_ref()
                    .map(|n| format!("GTX {}°C", n.temp_c))
                    .unwrap_or_else(|| format!("GTX {}", self.gtx_info.state.label()));
                (
                    IconKind::Cpu,
                    format!("CPU {:.2} GHz", self.cpu.current_mhz as f32 / 1000.0),
                    gtx_s,
                    self.cpu.prochot_active,
                    if self.cpu.prochot_active { p.red } else { p.accent },
                )
            }
            HomeWidgetKind::BatteryDual => {
                let tp = self
                    .bat
                    .tablet_battery
                    .as_ref()
                    .map(|b| b.percent)
                    .unwrap_or(self.bat.total_percent);
                let bp = self
                    .bat
                    .base_battery
                    .as_ref()
                    .map(|b| format!("Base {0}%", b.percent))
                    .unwrap_or_else(|| "Base solta".to_string());
                (
                    IconKind::Battery,
                    format!("Tela {tp}% · {bp}"),
                    if self.bat.ac_online { "Conectado na tomada".to_string() } else { "Na bateria".to_string() },
                    self.bat.ac_online,
                    p.green,
                )
            }
            HomeWidgetKind::GameHub => {
                // Widget era "Modo Jogo"; pedido de mudar a resolucao aqui.
                let next = self.next_resolution_preset();
                let sub = match &next {
                    Some(pr) => format!("Próxima: {}×{} · {}", pr.width, pr.height, pr.short_tag),
                    None => "Sem preset disponível".to_string(),
                };
                (IconKind::Display, "Mudar resolução".to_string(), sub, next.is_some(), p.purple)
            }
            HomeWidgetKind::CleanMemory => {
                let ws_mb = proc_mem::current_process_memory().working_set_kb as f64 / 1024.0;
                (
                    IconKind::Memory,
                    "Limpar Memória".to_string(),
                    format!("App {:.1} MB · Otimizar", ws_mb),
                    false,
                    p.cyan,
                )
            }
        }
    }

    fn activate_home_widget(&mut self, kind: HomeWidgetKind) {
        match kind {
            HomeWidgetKind::CoolMode => {
                let next = !self.cfg.cool_mode_active;
                self.spawn_cfg_action(
                    if next { "Ativando Modo Esfriar..." } else { "Voltando ao desempenho normal..." },
                    move |cfg| power::set_cool_mode(next, cfg),
                );
            }
            HomeWidgetKind::PixelsOff => {
                let pix_on = self.auto_snap.screen_off;
                self.screen_auto.toggle_screen_off();
                self.push_toast(
                    if pix_on {
                        "Acendendo a tela..."
                    } else if self.cfg.game_automation_enabled {
                        "Desligando a tela... Pressione Esc 2x ou Alt+P para acender."
                    } else {
                        "Tela apagada (sem bloquear nem suspender). Aperte Alt+P, Esc ou qualquer tecla para acender."
                    },
                    false,
                );
            }
            HomeWidgetKind::BoostMode => {
                if self.is_boost_active() {
                    self.spawn_action("Voltando ao modo Equilibrado...", move || {
                        power::set_win_power_mode(WinPowerMode::Balanced)?;
                        Ok("Modo Equilibrado restaurado.".to_string())
                    });
                } else {
                    self.spawn_cfg_action("Ativando Modo Boost...", |cfg| power::apply_optimal_ac(cfg));
                }
            }
            HomeWidgetKind::GuardianStatus => {
                if self.gtx_info.state == GtxState::Disabled {
                    let id = self.gtx_info.instance_id.clone();
                    self.spawn_action("Reativando a GTX...", move || {
                        let target = if id.is_empty() {
                            PersistentState::load().gtx_id
                        } else {
                            id
                        };
                        gtx::enable_gtx(&target).map(|ms| format!("GTX reativada em {ms} ms!"))
                    });
                } else if !self.installed {
                    if !self.is_admin {
                        let _ = surfaceapp_core::relaunch_as_admin(Some("--install"));
                    } else {
                        self.spawn_action("Instalando o Guardião GTX...", || {
                            install::install_all(|_| {})
                        });
                    }
                } else {
                    self.navigate_to(Page::Guardian);
                }
            }
            HomeWidgetKind::QuickRes32 => {
                if self.display_snap.is_at_native() {
                    if let Some(half) = self
                        .display_snap
                        .presets_3_2
                        .iter()
                        .find(|pr| pr.id == "half")
                        .or_else(|| {
                            self.display_snap
                                .presets_3_2
                                .iter()
                                .find(|pr| pr.id != "native")
                        })
                        .cloned()
                    {
                        self.spawn_action(
                            &format!("Alternando para {}×{} (3:2)...", half.width, half.height),
                            move || {
                                let applied = display::set_display_mode(half.width, half.height, None)?;
                                Ok(format!("Resolução 3:2 alterada para {}!", applied.label()))
                            },
                        );
                    }
                } else {
                    self.spawn_action("Restaurando resolução nativa 3:2...", || {
                        let m = display::restore_native_mode()?;
                        Ok(format!("Resolução nativa restaurada ({})!", m.label()))
                    });
                }
            }
            HomeWidgetKind::LiveTelemetry => {
                self.spawn_telemetry_refresh(true);
                self.navigate_to(Page::Power);
            }
            HomeWidgetKind::BatteryDual => {
                self.navigate_to(Page::Power);
            }
            HomeWidgetKind::GameHub => {
                if let Some(pr) = self.next_resolution_preset() {
                    let (w, h) = (pr.width, pr.height);
                    self.spawn_action(&format!("Alterando tela para {w}×{h}..."), move || {
                        let applied = display::set_display_mode(w, h, None)?;
                        Ok(format!("Resolução alterada para {}!", applied.label()))
                    });
                }
            }
            HomeWidgetKind::CleanMemory => {
                proc_mem::trim_working_set();
                self.spawn_action("Otimizando memória e arquivos temporários...", god::clean_user_temp);
            }
        }
    }

    fn ui_home_search_results(&mut self, ui: &mut Ui, p: &Palette) {
        let q = self.search_query.trim().to_ascii_lowercase();
        let mut hits: Vec<(&str, &str, Page)> = Vec::new();
        for (title, section, page, keywords) in [
            (
                "Resolução da tela por jogo (1/2, 3/8, 1/4, automática)",
                "Modo Jogo",
                Page::Gaming,
                "resolucao tela metade 1/2 1/4 3/8 helldivers fps jogo",
            ),
            (
                "Forçar apps na GPU 1 (GTX 1660 Ti) + Reiniciar app",
                "Modo Jogo",
                Page::Gaming,
                "gpu 1 gtx nvidia placa video jogos reiniciar",
            ),
            (
                "Limpar planos de energia duplicados / Melhor Desempenho",
                "Energia",
                Page::Power,
                "plano energia duplicado desempenho maximo equilibrado boost",
            ),
        ] {
            if title.to_ascii_lowercase().contains(&q) || keywords.contains(&q) {
                hits.push((title, section, page));
            }
        }
        for def in GAME_TWEAKS {
            if def.title.to_ascii_lowercase().contains(&q)
                || def.description.to_ascii_lowercase().contains(&q)
            {
                hits.push((def.title, "Modo Jogo", Page::Gaming));
            }
        }
        for def in GOD_TWEAKS {
            if def.title.to_ascii_lowercase().contains(&q)
                || def.description.to_ascii_lowercase().contains(&q)
            {
                hits.push((def.title, "Modo God", Page::God));
            }
        }
        for def in POWER_TWEAKS {
            if def.title.to_ascii_lowercase().contains(&q)
                || def.description.to_ascii_lowercase().contains(&q)
            {
                hits.push((def.title, "Energia", Page::Power));
            }
        }
        for def in VIVE_FEATURES {
            if def.title.to_ascii_lowercase().contains(&q)
                || def.description.to_ascii_lowercase().contains(&q)
            {
                if windows_kind().shows_windows11_only() { hits.push((def.title, "Windows 11", Page::WindowsFeatures)); }
            }
        }

        glass_card(ui, p, |ui| {
            ui.label(
                egui::RichText::new(format!("Resultados da busca ({})", hits.len()))
                    .size(13.0)
                    .strong()
                    .color(p.accent),
            );
            ui.add_space(4.0);
            if hits.is_empty() {
                ui.label(
                    egui::RichText::new("Nenhum ajuste encontrado com esse termo.")
                        .size(12.0)
                        .color(p.text_muted),
                );
            } else {
                for (title, section, page) in hits.into_iter().take(8) {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(title).size(12.5).color(p.text_primary));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_button(ui, &format!("Abrir em {section} ›"), p).clicked() {
                                if page == Page::Gaming
                                    && (title.contains("Resolução") || title.contains("GPU 1"))
                                {
                                    self.gaming_tab = GamingSubTab::PerGameGpu;
                                }
                                self.navigate_to(page);
                            }
                        });
                    });
                }
            }
        });
    }

    // =========================================================================
    // PAGE 2: MODO JOGO — OTIMIZAÇÕES REAIS + GPU POR JOGO + AUTOMAÇÃO SURFACE
    // =========================================================================
    fn ui_gaming(&mut self, ui: &mut Ui, p: &Palette) {
        // Seletor segmentado Apple HIG
        ui.horizontal_wrapped(|ui| {
            egui::Frame::new()
                .fill(p.bg_card)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let tabs = [
                            (GamingSubTab::Optimizations, "Desempenho"),
                            (GamingSubTab::PerGameGpu, "Resolução & GPU por Jogo"),
                            (GamingSubTab::Automation, "Tela Apagada & Automação"),
                        ];
                        for (t, lbl) in tabs {
                            let active = self.gaming_tab == t;
                            let act_t = ui.ctx().animate_bool_responsive(ui.id().with(("gaming_tab", lbl)), active);
                            let btn = egui::Button::new(
                                egui::RichText::new(lbl).size(12.3).strong().color(if active {
                                    p.accent
                                } else {
                                    p.text_secondary
                                }),
                            )
                            .fill(theme::lerp_color(Color32::TRANSPARENT, p.accent_soft, act_t))
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(6));
                            if ui.add(btn).clicked() {
                                self.gaming_tab = t;
                                if t == GamingSubTab::PerGameGpu {
                                    self.spawn_gaming_refresh();
                                }
                            }
                        }
                    });
                });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(ref ts_path) = self.gaming_snap.throttlestop_path {
                    let path_str = ts_path.to_string_lossy().to_string();
                    if secondary_button(ui, "Abrir ThrottleStop", p).clicked() {
                        let _ = surfaceapp_core::shell_open(&path_str, None, true);
                    }
                }
            });
        });

        ui.add_space(12.0);

        match self.gaming_tab {
            GamingSubTab::Optimizations => self.ui_gaming_optimizations(ui, p),
            GamingSubTab::PerGameGpu => self.ui_gaming_per_game_gpu(ui, p),
            GamingSubTab::Automation => self.ui_gaming_automation(ui, p),
        }
    }

    fn ui_gaming_optimizations(&mut self, ui: &mut Ui, p: &Palette) {
        glass_card(ui, p, |ui| {
            ui.horizontal_wrapped(|ui| {
                if primary_button(ui, "Ativar Perfil Jogo Completo", p).clicked() {
                    self.spawn_cfg_action("Aplicando otimizações recomendadas de jogo...", |cfg| {
                        let gmsg = gaming::apply_recommended_gaming(cfg)?;
                        match power::apply_optimal_ac(cfg) {
                            Ok(pmsg) => Ok(format!("{gmsg} · {pmsg}")),
                            Err(perr) => Ok(format!("{gmsg} (aviso de energia: {perr})")),
                        }
                    });
                }
                if secondary_button(ui, "Restaurar Padrões", p).clicked() {
                    self.spawn_cfg_action("Restaurando padrões de jogo...", |cfg| {
                        gaming::restore_default_gaming(cfg)
                    });
                }
                if secondary_button(ui, "Resolução & GPU por Jogo ›", p).clicked() {
                    self.gaming_tab = GamingSubTab::PerGameGpu;
                    self.spawn_gaming_refresh();
                }
                if secondary_button(ui, "Configurações de Gráficos", p).clicked() {
                    let _ = surfaceapp_core::shell_open(
                        "ms-settings:display-advancedgraphics",
                        None,
                        false,
                    );
                }
            });
        });

        ui.add_space(10.0);

        glass_card(ui, p, |ui| {
            ui.label(
                egui::RichText::new("Ajustes de fluidez, resposta e mira")
                    .size(14.0)
                    .strong(),
            );
            ui.label(
                egui::RichText::new(
                    "Opções seguras do próprio Windows para deixar jogos mais suaves e estáveis — tudo pode ser desfeito em 1 clique.",
                )
                .size(11.6)
                .color(p.text_secondary),
            );
            ui.add_space(8.0);

            let mut first = true;
            for def in GAME_TWEAKS {
                if !self.matches_search(&format!("{} {} {}", def.title, def.description, def.note))
                {
                    continue;
                }
                if !first {
                    hairline(ui, p);
                }
                first = false;

                let actual_on = *self.gaming_snap.states.get(def.id).unwrap_or(&false);
                let pending_key = format!("game:{}", def.id);
                let mut is_on = self.effective_toggle(&pending_key, actual_on);
                let badge = if def.needs_admin && !self.is_admin {
                    Some(("Admin", p.amber, p.amber_soft))
                } else if def.needs_reboot {
                    Some(("Reinício", p.accent, p.accent_soft))
                } else if def.recommended {
                    Some(("Recomendado", p.green, p.green_soft))
                } else {
                    Some(("Opcional", p.text_secondary, p.bg_elevated))
                };

                let sub = if def.note.is_empty() {
                    def.description.to_string()
                } else {
                    format!("{} {}", def.description, def.note)
                };

                if mac_setting_row_id(
                    ui,
                    ("game_tweak", def.id),
                    def.title,
                    &sub,
                    badge,
                    &mut is_on,
                    true,
                    p,
                ) {
                    if def.needs_admin && !self.is_admin {
                        self.push_toast(
                            "Clique em 'Modo Administrador' no canto inferior esquerdo para alterar este ajuste.",
                            true,
                        );
                    } else {
                        self.set_pending_toggle(pending_key, is_on);
                        let id = def.id;
                        self.spawn_cfg_action("Aplicando ajuste de jogo...", move |cfg| {
                            gaming::set_tweak(id, is_on, cfg)
                        });
                    }
                }
            }
        });
    }

    fn ui_gaming_per_game_gpu(&mut self, ui: &mut Ui, p: &Palette) {
        // =====================================================================
        // CARD 1: RESOLUÇÃO DA TELA (TROCA RÁPIDA 1/2, 3/8, 1/4 + AUTO POR JOGO)
        // =====================================================================
        glass_card(ui, p, |ui| {
            let cur_mode = self.display_snap.current;
            let nat_mode = self.display_snap.native;
            let is_native = self.display_snap.is_at_native();

            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("Resolução da Tela")
                        .size(14.5)
                        .strong()
                        .color(p.text_primary),
                );
                if let Some(c) = cur_mode {
                    let lbl = if is_native {
                        format!("Atual: {} (Nativa)", c.label())
                    } else {
                        format!("Atual: {} (Reduzida)", c.label())
                    };
                    pill_badge(
                        ui,
                        &lbl,
                        if is_native { p.green } else { p.cyan },
                        if is_native { p.green_soft } else { p.cyan_soft },
                    );
                }
                if let Some(ref act) = self.res_watcher_snap.active_game {
                    pill_badge(
                        ui,
                        &format!(
                            "Auto ativo: {} → {}×{}",
                            act.display_name, act.target_width, act.target_height
                        ),
                        p.purple,
                        p.purple_soft,
                    );
                }
            });

            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "Menos resolução = mais FPS. Por jogo, muda sozinho ao abrir.",
                    )
                    .size(11.6)
                    .color(p.text_secondary),
                )
                .wrap(),
            );
            ui.add_space(8.0);

            // Quick fractional resolution presets (dynamically computed & driver-verified!)
            let presets = self.display_snap.presets.clone();
            let supported = self.display_snap.supported_modes.clone();
            ui.horizontal_wrapped(|ui| {
                for pr in &presets {
                    let active = cur_mode
                        .map(|c| c.width == pr.width && c.height == pr.height)
                        .unwrap_or(false);
                    let lbl = format!("{} · {}×{}", pr.short_tag, pr.width, pr.height);
                    let btn = egui::Button::new(
                        egui::RichText::new(lbl)
                            .size(11.6)
                            .strong()
                            .color(if active { p.accent_text } else { p.text_primary }),
                    )
                    .fill(if active { p.accent } else { p.bg_elevated })
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(7));

                    let hover = if pr.id == "quarter" && !pr.is_exact_fraction {
                        format!(
                            "{}\nResolução suportada pelo driver mais próxima de 1/4 da tela.",
                            pr.detail
                        )
                    } else {
                        pr.detail.clone()
                    };

                    if ui.add(btn).on_hover_text(hover).clicked() && !active {
                        let (w, h) = (pr.width, pr.height);
                        self.spawn_action(&format!("Alterando tela para {w}×{h}..."), move || {
                            let applied = display::set_display_mode(w, h, None)?;
                            Ok(format!("Resolução alterada para {}!", applied.label()))
                        });
                    }
                }

                // Full list ComboBox for any other verified resolution supported by the monitor
                egui::ComboBox::from_id_salt("quick_res_all_modes")
                    .selected_text("Outra resolução...")
                    .width(155.0)
                    .show_ui(ui, |ui| {
                        for m in &supported {
                            let is_cur = cur_mode
                                .map(|c| c.width == m.width && c.height == m.height)
                                .unwrap_or(false);
                            let pct_txt = nat_mode
                                .map(|n| {
                                    let (lp, pp) = m.scale_pct_of(n);
                                    format!("{}×{} ({} · {}% / {}% px)", m.width, m.height, m.aspect_label(), lp, pp)
                                })
                                .unwrap_or_else(|| m.label());
                            if ui.selectable_label(is_cur, pct_txt).clicked() && !is_cur {
                                let (w, h) = (m.width, m.height);
                                self.spawn_action(
                                    &format!("Alterando tela para {w}×{h}..."),
                                    move || {
                                        let applied = display::set_display_mode(w, h, None)?;
                                        Ok(format!("Resolução alterada para {}!", applied.label()))
                                    },
                                );
                            }
                        }
                    });

                if !is_native {
                    if let Some(nat) = nat_mode {
                        if primary_button(
                            ui,
                            &format!("Restaurar Nativa ({}×{})", nat.width, nat.height),
                            p,
                        )
                        .clicked()
                        {
                            self.spawn_action("Restaurando resolução nativa...", || {
                                let m = display::restore_native_mode()?;
                                Ok(format!("Resolução nativa restaurada ({})!", m.label()))
                            });
                        }
                    }
                }
            });

            hairline(ui, p);

            let auto_badge = if !self.cfg.game_res_auto_enabled {
                ("Desligado", p.text_muted, p.bg_elevated)
            } else if self.res_watcher_snap.active_game.is_some() {
                ("Em jogo", p.purple, p.purple_soft)
            } else if !self.res_watcher_snap.owns_watcher_lock && self.guardian_running() {
                ("Ativo (Guardião)", p.green, p.green_soft)
            } else if !self.cfg.game_resolutions.is_empty() {
                ("Monitorando", p.green, p.green_soft)
            } else {
                ("Pronto", p.accent, p.accent_soft)
            };

            let mut res_auto = self.cfg.game_res_auto_enabled;
            if mac_setting_row_id(
                ui,
                "gaming_res_auto",
                "Trocar resolução automaticamente ao iniciar cada jogo",
                "Muda ao abrir o jogo, volta ao fechar.",
                Some(auto_badge),
                &mut res_auto,
                true,
                p,
            ) {
                self.cfg.game_res_auto_enabled = res_auto;
                self.sync_res_watcher_cfg();
                self.save_cfg_checked();
            }

            if let Some(ref ev) = self.res_watcher_snap.last_event {
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(format!("Última troca automática: {ev}"))
                        .size(11.0)
                        .color(p.text_muted),
                );
            }
        });

        ui.add_space(10.0);

        // =====================================================================
        // CARD 2: CONTROLES POR JOGO / APP (GPU 1 GTX + RESOLUÇÃO INDIVIDUAL)
        // =====================================================================
        glass_card(ui, p, |ui| {
            ui.label(
                egui::RichText::new("Configuração Individual por Jogo (GPU 1 GTX & Resolução)")
                    .size(14.5)
                    .strong(),
            );
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "GPU e resolução por jogo. App aberto: reinicie pra migrar.",
                    )
                    .size(11.6)
                    .color(p.text_secondary),
                )
                .wrap(),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if primary_button(ui, "+ Adicionar .exe de jogo / app", p).clicked() {
                    if self.picking_exe {
                        self.push_toast("A janela de seleção de arquivo já está aberta.", false);
                    } else {
                        self.picking_exe = true;
                        let tx = self.tx.clone();
                        let show_running = self.show_running_apps;
                        std::thread::spawn(move || {
                            let mut added_running_key = None;
                            if let Some(path) = gaming::pick_exe_dialog() {
                                let is_run =
                                    gpu_prefs::snapshot_running_apps().is_exe_running(&path);
                                match gaming::set_app_gpu_pref(&path, AppGpuPref::NvidiaGtx) {
                                    Ok(mut msg) => {
                                        if is_run {
                                            added_running_key = Some(path.to_ascii_lowercase());
                                            msg.push_str(
                                                " Clique em 'Reiniciar app' para migrar agora.",
                                            );
                                        }
                                        let fresh_cfg = Config::load();
                                        let _ = tx.send(BgMsg::Toast {
                                            msg,
                                            is_error: false,
                                        });
                                        let _ = tx.send(BgMsg::GamingSnap(
                                            gaming::read_gaming_snapshot_with_options(
                                                &fresh_cfg,
                                                show_running,
                                            ),
                                        ));
                                    }
                                    Err(e) => {
                                        let _ = tx.send(BgMsg::Toast {
                                            msg: e,
                                            is_error: true,
                                        });
                                    }
                                }
                            }
                            let _ = tx.send(BgMsg::FilePickDone { added_running_key });
                        });
                    }
                }

                let running_btn = egui::Button::new(
                    egui::RichText::new(if self.show_running_apps {
                        "Apps abertos: Visíveis"
                    } else {
                        "Mostrar apps abertos agora"
                    })
                    .size(12.2)
                    .color(if self.show_running_apps {
                        p.accent
                    } else {
                        p.text_primary
                    }),
                )
                .fill(if self.show_running_apps {
                    p.accent_soft
                } else {
                    p.bg_elevated
                })
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(7))
                .min_size(Vec2::new(0.0, 29.0));
                if ui
                    .add(running_btn)
                    .on_hover_text("Mostra todos os programas abertos agora para forçar qualquer um na GPU 1 (GTX) e reiniciar em 1 clique.")
                    .clicked()
                {
                    self.show_running_apps = !self.show_running_apps;
                    self.spawn_gaming_refresh();
                }

                if secondary_button(ui, "Atualizar lista", p).clicked() {
                    self.spawn_gaming_refresh();
                }
                if secondary_button(ui, "Limpar removidos", p).clicked() {
                    self.spawn_action("Limpando programas removidos...", || {
                        let n = gpu_prefs::clean_orphans_only();
                        Ok(format!("{n} entrada(s) de programas removidos foram limpas."))
                    });
                }
            });
        });

        ui.add_space(10.0);

        // =====================================================================
        // CARD 3: LISTA DE JOGOS / APPS COM GPU 1 + RESOLUÇÃO POR JOGO
        // =====================================================================
        glass_card(ui, p, |ui| {
            let entries = self.gaming_snap.per_game_entries.clone();
            let game_presets: Vec<_> = self
                .display_snap
                .presets
                .iter()
                .filter(|pr| pr.id != "native")
                .cloned()
                .collect();
            let supported = self.display_snap.supported_modes.clone();
            let nat_mode = self.display_snap.native;

            let mut shown = 0usize;
            for entry in entries {
                if !self.matches_search(&format!("{} {}", entry.display_name, entry.exe_path)) {
                    continue;
                }
                if shown > 0 {
                    hairline(ui, p);
                }
                shown += 1;

                let low_key = entry.exe_path.to_ascii_lowercase();
                let current_rule = self.cfg.game_resolutions.get(&low_key).cloned();
                let is_uwp = !entry.exe_path.contains('\\') && entry.exe_path.contains('!');
                let can_restart = entry.is_running && entry.exists && !is_uwp;
                let needs_restart =
                    entry.is_running && self.pending_gpu_restart.contains(&low_key);

                // Row A: Responsive Name + status pills + GPU 1 / GPU 0 / Auto + Restart App
                // Never overlaps at 880x600 minimum width or 225% DPI!
                let mut clicked_restart = false;
                let mut clicked_pref: Option<AppGpuPref> = None;

                let draw_title_block = |ui: &mut Ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(&entry.display_name)
                                .size(13.0)
                                .strong()
                                .color(p.text_primary),
                        );
                        if needs_restart {
                            pill_badge(ui, "Reinicie p/ migrar GPU", p.amber, p.amber_soft);
                        } else if entry.is_running {
                            pill_badge(
                                ui,
                                "Rodando · reinicie p/ trocar GPU",
                                p.green,
                                p.green_soft,
                            );
                        }
                        if let Some(ref r) = current_rule {
                            let rlbl = if !r.preset_tag.is_empty() {
                                format!("Tela: {} ({}×{})", r.preset_tag, r.width, r.height)
                            } else {
                                format!("Tela: {}×{}", r.width, r.height)
                            };
                            pill_badge(ui, &rlbl, p.cyan, p.cyan_soft);
                        }
                        if !entry.exists {
                            pill_badge(ui, "Removido", p.red, p.red_soft);
                        }
                    });
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&entry.exe_path)
                                .size(10.8)
                                .color(p.text_muted),
                        )
                        .truncate(),
                    );
                };

                let mut draw_gpu_controls = |ui: &mut Ui, reverse: bool| {
                    let order: [(AppGpuPref, &str, Color32); 3] = if reverse {
                        [
                            (AppGpuPref::NvidiaGtx, "GPU 1 (GTX)", p.green),
                            (AppGpuPref::IntelIgpu, "GPU 0 (Intel)", p.accent),
                            (AppGpuPref::Auto, "Auto", p.text_secondary),
                        ]
                    } else {
                        [
                            (AppGpuPref::Auto, "Auto", p.text_secondary),
                            (AppGpuPref::IntelIgpu, "GPU 0 (Intel)", p.accent),
                            (AppGpuPref::NvidiaGtx, "GPU 1 (GTX)", p.green),
                        ]
                    };

                    let mut draw_restart_btn = |ui: &mut Ui| {
                        if can_restart {
                            let rbtn = egui::Button::new(
                                egui::RichText::new("Reiniciar app")
                                    .size(11.0)
                                    .strong()
                                    .color(if needs_restart { p.amber } else { p.text_primary }),
                            )
                            .fill(if needs_restart {
                                p.amber_soft
                            } else {
                                p.bg_elevated
                            })
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(7));
                            if ui
                                .add(rbtn)
                                .on_hover_text("Fecha e reabre este app agora para migrar imediatamente para a GPU escolhida.")
                                .clicked()
                            {
                                clicked_restart = true;
                            }
                        }
                    };

                    if reverse {
                        draw_restart_btn(ui);
                    }
                    for (pref, lbl, col) in order {
                        let active = entry.pref == pref;
                        let fg = if active {
                            if p.dark && pref != AppGpuPref::Auto {
                                Color32::from_rgb(16, 22, 30)
                            } else {
                                Color32::WHITE
                            }
                        } else {
                            p.text_secondary
                        };
                        let btn = egui::Button::new(egui::RichText::new(lbl).size(11.2).color(fg))
                            .fill(if active { col } else { p.bg_elevated })
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(7));
                        if ui.add(btn).clicked() && !active {
                            clicked_pref = Some(pref);
                        }
                    }
                    if !reverse {
                        draw_restart_btn(ui);
                    }
                };

                let avail_w = ui.available_width();
                if avail_w >= 660.0 {
                    let right_reserve = if can_restart { 385.0 } else { 275.0 };
                    let left_w = (avail_w - right_reserve).max(180.0);
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(left_w, 0.0),
                            egui::Layout::top_down(egui::Align::LEFT),
                            |ui| {
                                ui.set_max_width(left_w);
                                draw_title_block(ui);
                            },
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            draw_gpu_controls(ui, true);
                        });
                    });
                } else {
                    draw_title_block(ui);
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        draw_gpu_controls(ui, false);
                    });
                }

                if clicked_restart {
                    self.pending_gpu_restart.remove(&low_key);
                    let path = entry.exe_path.clone();
                    self.spawn_action("Reiniciando app para aplicar GPU...", move || {
                        gpu_prefs::restart_app_exe(&path)
                    });
                }
                if let Some(pref) = clicked_pref {
                    if entry.is_running {
                        self.pending_gpu_restart.insert(low_key.clone());
                    }
                    let path = entry.exe_path.clone();
                    let is_run = entry.is_running;
                    self.spawn_action("Salvando GPU do app...", move || {
                        let mut msg = gaming::set_app_gpu_pref(&path, pref)?;
                        if is_run {
                            msg.push_str(" Clique em 'Reiniciar app' para migrar agora.");
                        }
                        Ok(msg)
                    });
                }

                // Row B: Per-Game Individual Auto Resolution Selector (1/2, 3/8, 1/4, Min, 720p, 1080p, Custom)
                ui.add_space(4.0);
                if is_uwp {
                    ui.label(
                        egui::RichText::new(
                            "App da Microsoft Store — GPU controlável acima (para resolução automática, selecione o arquivo .exe do jogo).",
                        )
                        .size(10.8)
                        .color(p.text_muted),
                    );
                } else {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("Resolução ao iniciar:")
                            .size(11.1)
                            .color(p.text_muted),
                    );

                    // "Não mudar" button
                    let is_none = current_rule.is_none();
                    let none_btn = egui::Button::new(
                        egui::RichText::new("Não mudar").size(10.8).color(if is_none {
                            p.text_primary
                        } else {
                            p.text_secondary
                        }),
                    )
                    .fill(if is_none { p.bg_card_hover } else { Color32::TRANSPARENT })
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(6));
                    if ui.add(none_btn).clicked() && !is_none {
                        self.cfg.game_resolutions.remove(&low_key);
                        self.sync_res_watcher_cfg();
                        self.save_cfg_checked();
                        self.push_toast(
                            format!("Resolução automática removida de {}.", entry.display_name),
                            false,
                        );
                    }

                    // Compact fractional preset pills for this game
                    for pr in &game_presets {
                        // Keep row crisp: show 1/2, 3/8, 1/4, Mínima, 720p, 1080p directly; Alta is in "Outra ▾"
                        if pr.id == "high" {
                            continue;
                        }
                        let selected = current_rule
                            .as_ref()
                            .map(|r| r.width == pr.width && r.height == pr.height)
                            .unwrap_or(false);
                        let lbl = match pr.id {
                            "half" => format!("1/2 ({}×{})", pr.width, pr.height),
                            "three_eighths" => format!("3/8 ({}×{})", pr.width, pr.height),
                            "quarter" => format!("1/4 ({}×{})", pr.width, pr.height),
                            "min" => format!("Mín ({}×{})", pr.width, pr.height),
                            _ => pr.short_tag.to_string(),
                        };
                        let btn = egui::Button::new(
                            egui::RichText::new(lbl).size(10.8).color(if selected {
                                p.accent_text
                            } else {
                                p.text_secondary
                            }),
                        )
                        .fill(if selected { p.cyan } else { p.bg_elevated })
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(btn).on_hover_text(&pr.detail).clicked() {
                            let restore_keep = current_rule
                                .as_ref()
                                .map(|r| r.restore_on_exit)
                                .unwrap_or(true);
                            self.cfg.game_resolutions.insert(
                                low_key.clone(),
                                GameResolutionRule {
                                    exe_path: entry.exe_path.clone(),
                                    display_name: entry.display_name.clone(),
                                    width: pr.width,
                                    height: pr.height,
                                    preset_tag: pr.short_tag.to_string(),
                                    restore_on_exit: restore_keep,
                                },
                            );
                            self.sync_res_watcher_cfg();
                            self.save_cfg_checked();
                            self.push_toast(
                                format!(
                                    "{}: trocará automaticamente para {}×{} ao abrir!",
                                    entry.display_name, pr.width, pr.height
                                ),
                                false,
                            );
                        }
                    }

                    // Custom resolution dropdown for this game
                    let custom_lbl = match &current_rule {
                        Some(r)
                            if !game_presets
                                .iter()
                                .filter(|pr| pr.id != "high")
                                .any(|pr| pr.width == r.width && pr.height == r.height) =>
                        {
                            format!("{}×{}", r.width, r.height)
                        }
                        _ => "Outra".to_string(),
                    };
                    egui::ComboBox::from_id_salt(("game_res_cb", &low_key))
                        .selected_text(egui::RichText::new(custom_lbl).size(10.8))
                        .width(105.0)
                        .show_ui(ui, |ui| {
                            for m in &supported {
                                let sel = current_rule
                                    .as_ref()
                                    .map(|r| r.width == m.width && r.height == m.height)
                                    .unwrap_or(false);
                                let item_lbl = nat_mode
                                    .map(|n| {
                                        let (lp, _) = m.scale_pct_of(n);
                                        format!("{}×{} ({} · {}%)", m.width, m.height, m.aspect_label(), lp)
                                    })
                                    .unwrap_or_else(|| m.dims_label());
                                if ui.selectable_label(sel, item_lbl).clicked() {
                                    let restore_keep = current_rule
                                        .as_ref()
                                        .map(|r| r.restore_on_exit)
                                        .unwrap_or(true);
                                    self.cfg.game_resolutions.insert(
                                        low_key.clone(),
                                        GameResolutionRule {
                                            exe_path: entry.exe_path.clone(),
                                            display_name: entry.display_name.clone(),
                                            width: m.width,
                                            height: m.height,
                                            preset_tag: m.aspect_label(),
                                            restore_on_exit: restore_keep,
                                        },
                                    );
                                    self.sync_res_watcher_cfg();
                                    self.save_cfg_checked();
                                    self.push_toast(
                                        format!(
                                            "{}: trocará automaticamente para {}×{} ao abrir!",
                                            entry.display_name, m.width, m.height
                                        ),
                                        false,
                                    );
                                }
                            }
                        });

                    if let Some(rule) = current_rule {
                        let mut restore_flag = rule.restore_on_exit;
                        if ui
                            .checkbox(
                                &mut restore_flag,
                                egui::RichText::new("Restaurar ao fechar")
                                    .size(10.8)
                                    .color(p.text_secondary),
                            )
                            .changed()
                        {
                            if let Some(mut_rule) = self.cfg.game_resolutions.get_mut(&low_key) {
                                mut_rule.restore_on_exit = restore_flag;
                            }
                            self.sync_res_watcher_cfg();
                            self.save_cfg_checked();
                        }

                        let test_btn = egui::Button::new(
                            egui::RichText::new("Testar agora")
                                .size(10.6)
                                .color(p.text_primary),
                        )
                        .fill(p.bg_elevated)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(test_btn).clicked() {
                            let (w, h) = (rule.width, rule.height);
                            self.spawn_action(
                                &format!("Testando {w}×{h}..."),
                                move || {
                                    let applied = display::set_display_mode(w, h, None)?;
                                    Ok(format!(
                                        "Resolução alterada para {}! Use 'Restaurar Nativa' acima para voltar.",
                                        applied.label()
                                    ))
                                },
                            );
                        }
                    }
                });
                }
            }

            if shown == 0 {
                ui.label(
                    egui::RichText::new(
                        "Nenhum jogo detectado ainda. Use '+ Adicionar .exe de jogo / app' acima!",
                    )
                    .color(p.text_muted),
                );
            }
        });
    }

    fn key_selector_row(&mut self, ui: &mut Ui, p: &Palette, id: &'static str, label: &str, current: u32, options: &[(u32, &str)]) -> Option<u32> {
        let mut chosen = None;
        let capturing = self.capturing_key == Some(id);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(label).size(13.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(ui, if capturing { "Aperte uma tecla…" } else { "Apertar tecla" }, p).clicked() {
                    self.capturing_key = if capturing { None } else { Some(id) };
                }
                egui::ComboBox::from_id_salt(id)
                    .selected_text(egui::RichText::new(hotkey_label(current)).size(13.0).color(p.accent))
                    .show_ui(ui, |ui| {
                        for (vk, lbl) in options {
                            if ui.selectable_label(*vk == current, *lbl).clicked() && *vk != current {
                                chosen = Some(*vk);
                            }
                        }
                    });
            });
        });
        ui.add_space(6.0);
        chosen
    }

    /// Troca a tecla de uma acao; se outra acao ja usa, elas trocam entre si.
    fn set_automation_key(&mut self, action: &str, vk: u32) {
        let fields: [(&str, u32); 6] = [
            ("cursor", self.cfg.game_click_cursor_vk),
            ("pos", self.cfg.game_click_pos_vk),
            ("save", self.cfg.game_save_pos_vk),
            ("silent", self.cfg.game_silent_vk),
            ("macro", self.cfg.game_macro_trigger_vk),
            ("seq", self.cfg.game_click_seq_vk),
        ];
        let old = fields.iter().find(|(n, _)| *n == action).map(|(_, v)| *v).unwrap_or(vk);
        for (name, cur) in fields {
            if name != action && cur == vk {
                match name {
                    "cursor" => self.cfg.game_click_cursor_vk = old,
                    "pos" => self.cfg.game_click_pos_vk = old,
                    "save" => self.cfg.game_save_pos_vk = old,
                    "silent" => self.cfg.game_silent_vk = old,
                    "seq" => self.cfg.game_click_seq_vk = old,
                    _ => self.cfg.game_macro_trigger_vk = old,
                }
            }
        }
        match action {
            "cursor" => self.cfg.game_click_cursor_vk = vk,
            "pos" => self.cfg.game_click_pos_vk = vk,
            "save" => self.cfg.game_save_pos_vk = vk,
            "silent" => self.cfg.game_silent_vk = vk,
            "seq" => self.cfg.game_click_seq_vk = vk,
            _ => self.cfg.game_macro_trigger_vk = vk,
        }
        self.sync_automation_cfg();
        self.save_cfg_checked();
    }

    fn ui_gaming_automation(&mut self, ui: &mut Ui, p: &Palette) {
        self.ui_ponte_card(ui, p);
        // Card 1: Desligar Pixels (Tela Apagada)
        glass_card(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Tela apagada")
                        .size(13.0)
                        .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.auto_snap.screen_off {
                        ui.label(egui::RichText::new("Apagada").size(11.0).color(p.text_secondary));
                    } else {
                        ui.label(egui::RichText::new("Normal").size(11.0).color(p.text_secondary));
                    }
                });
            });
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "Alt+P apaga e acende. Esc Esc acende com automação ligada.",
                    )
                    .size(11.0)
                    .color(p.text_secondary),
                )
                .wrap(),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let lbl = if self.auto_snap.screen_off {
                    if self.cfg.game_automation_enabled {
                        "Acender tela"
                    } else {
                        "Acender tela"
                    }
                } else {
                    "Apagar tela"
                };
                if primary_button(ui, lbl, p).clicked() {
                    self.screen_auto.toggle_screen_off();
                }
                if secondary_button(ui, "Pausar cliques e macros", p).clicked() {
                    self.screen_auto.stop_all_macros();
                    self.push_toast("Todos os cliques automáticos e macros foram pausados.", false);
                }
            });
        });

        ui.add_space(16.0);

        // Card 2: Native Auto-Clicker & Macro Engine (F6, F7, F8, F9, opt-in Key 1)
        glass_card(ui, p, |ui| {
            let mut auto_on = self.cfg.game_automation_enabled;
            if mac_setting_row_id(
                ui,
                "auto_game_enabled",
                "Automação para jogos",
                &format!("{} clica no cursor. {} marca o ponto, {} clica nele. {} alterna o clique com a tela apagada. Pela API, qualquer IA faz tudo sem tecla.", hotkey_label(self.cfg.game_click_cursor_vk), hotkey_label(self.cfg.game_save_pos_vk), hotkey_label(self.cfg.game_click_pos_vk), hotkey_label(self.cfg.game_silent_vk)),
                None,
                &mut auto_on,
                true,
                p,
            ) {
                self.cfg.game_automation_enabled = auto_on;
                self.sync_automation_cfg();
                self.save_cfg_checked();
            }

            if self.cfg.game_automation_enabled {
                ui.add_space(8.0);
                // Status em uma linha, cor só no que está ligado
                {
                    let save_key = hotkey_label(self.cfg.game_save_pos_vk);
                    let pos = match self.auto_snap.saved_pos {
                        Some((x, y)) => format!("{save_key} em {x}, {y}"),
                        None => format!("{save_key} sem ponto salvo"),
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(if self.auto_snap.click_cursor_active { "Clique no cursor ligado" } else { "Clique no cursor pausado" }).size(11.0).color(if self.auto_snap.click_cursor_active { p.green } else { p.text_secondary }));
                        ui.label(egui::RichText::new("·").size(11.0).color(p.text_muted));
                        ui.label(egui::RichText::new(if self.auto_snap.click_pos_active { "Clique no ponto ligado" } else { "Clique no ponto pausado" }).size(11.0).color(if self.auto_snap.click_pos_active { p.green } else { p.text_secondary }));
                        ui.label(egui::RichText::new("·").size(11.0).color(p.text_muted));
                        ui.label(egui::RichText::new(pos).size(11.0).color(p.text_secondary));
                        if self.auto_snap.total_clicks > 0 {
                            ui.label(egui::RichText::new("·").size(11.0).color(p.text_muted));
                            ui.label(egui::RichText::new(format!("{} cliques", self.auto_snap.total_clicks)).size(11.0).color(p.text_secondary));
                        }
                    });
                }

                hairline(ui, p);

                // Todas as teclas trocaveis (F1-F24...). Conflito troca entre acoes.
                ui.label(egui::RichText::new("Teclas").size(13.0).strong());
                ui.add(egui::Label::new(egui::RichText::new(
                    "Qualquer tecla: aperte Apertar tecla e depois a tecla, ou escolha na lista. F13 a F24 são teclas virtuais pra IA.",
                ).size(11.0).color(p.text_secondary)).wrap());
                ui.add_space(6.0);
                if let Some(vk) = self.key_selector_row(ui, p, "cursor", "Clicar no cursor", self.cfg.game_click_cursor_vk, HOTKEY_KEYS) {
                    self.set_automation_key("cursor", vk);
                }
                if let Some(vk) = self.key_selector_row(ui, p, "save", "Marcar posição", self.cfg.game_save_pos_vk, HOTKEY_KEYS) {
                    self.set_automation_key("save", vk);
                }
                if let Some(vk) = self.key_selector_row(ui, p, "pos", "Clicar na posição", self.cfg.game_click_pos_vk, HOTKEY_KEYS) {
                    self.set_automation_key("pos", vk);
                }
                if let Some(vk) = self.key_selector_row(ui, p, "silent", "Clique silencioso", self.cfg.game_silent_vk, HOTKEY_KEYS) {
                    self.set_automation_key("silent", vk);
                }
                if let Some(vk) = self.key_selector_row(ui, p, "macro", "Gatilho do macro", self.cfg.game_macro_trigger_vk, MACRO_TRIGGER_KEYS) {
                    self.set_automation_key("macro", vk);
                }
                if let Some(vk) = self.key_selector_row(ui, p, "seq", "Clicar na sequência", self.cfg.game_click_seq_vk, HOTKEY_KEYS) {
                    self.set_automation_key("seq", vk);
                }
                hairline(ui, p);

                // F7 Saved Position Interval Presets
                ui.label(
                    egui::RichText::new(format!("Intervalo do clique na posição ({})", hotkey_label(self.cfg.game_click_pos_vk)))
                        .size(13.0),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for (ms, lbl) in [
                        (100u32, "0.1 s"),
                        (500, "0.5 s"),
                        (1_000, "1 s"),
                        (5_000, "5 s"),
                        (10_000, "10 s"),
                        (30_000, "30 s"),
                        (60_000, "60 s (1m)"),
                    ] {
                        let active = self.cfg.click_pos_interval_ms == ms;
                        let btn = egui::Button::new(
                            egui::RichText::new(lbl).size(13.0).color(if active {
                                p.accent
                            } else {
                                p.text_primary
                            }),
                        )
                        .fill(if active { p.accent_soft } else { p.bg_elevated })
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(8));
                        if ui.add(btn).clicked() {
                            self.cfg.click_pos_interval_ms = ms;
                            self.custom_pos_sec_buf = format!("{:.2}", ms as f64 / 1000.0);
                            self.sync_automation_cfg();
                            self.save_cfg_checked();
                        }
                    }

                    ui.label(egui::RichText::new("Outro (s):").size(11.0).color(p.text_secondary));
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.custom_pos_sec_buf)
                                .desired_width(60.0),
                        )
                        .changed()
                    {
                        if let Ok(sec) = self
                            .custom_pos_sec_buf
                            .trim()
                            .replace(',', ".")
                            .parse::<f64>()
                        {
                            if sec >= 0.02 {
                                self.cfg.click_pos_interval_ms =
                                    (sec * 1000.0).clamp(20.0, 3_600_000.0) as u32;
                                self.sync_automation_cfg();
                                self.save_cfg_checked();
                            }
                        }
                    }
                });

                ui.add_space(6.0);

                // F6 Cursor Interval + Mouse Button
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(format!("Intervalo no cursor ({}, ms):", hotkey_label(self.cfg.game_click_cursor_vk)))
                            .size(11.0)
                            .color(p.text_secondary),
                    );
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.custom_cursor_ms_buf)
                                .desired_width(65.0),
                        )
                        .changed()
                    {
                        if let Ok(ms) = self.custom_cursor_ms_buf.trim().parse::<u32>() {
                            if ms >= 15 {
                                self.cfg.click_cursor_interval_ms = ms.clamp(15, 600_000);
                                self.sync_automation_cfg();
                                self.save_cfg_checked();
                            }
                        }
                    }
                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new("Botão do mouse:")
                            .size(11.0)
                            .color(p.text_secondary),
                    );
                    if secondary_button(
                        ui,
                        if self.cfg.click_right_button {
                            "Botão Direito"
                        } else {
                            "Botão Esquerdo"
                        },
                        p,
                    )
                    .clicked()
                    {
                        self.cfg.click_right_button = !self.cfg.click_right_button;
                        self.sync_automation_cfg();
                        self.save_cfg_checked();
                    }
                });

                hairline(ui, p);

                // Click mode when screen is off
                if mac_setting_row_id(
                    ui,
                    "auto_silent_screen_off",
                    &format!("Clique silencioso com a tela apagada ({})", hotkey_label(self.cfg.game_silent_vk)),
                    "Ligado clica direto na janela. Desligado usa clique físico, que funciona em qualquer jogo.",
                    None,
                    &mut self.cfg.click_silent_when_screen_off,
                    true,
                    p,
                ) {
                    self.sync_automation_cfg();
                    self.save_cfg_checked();
                }

                hairline(ui, p);

                // Sequencia de cliques em varias posicoes (v0.6.4)
                ui.label(egui::RichText::new(format!("Sequência de cliques ({})", hotkey_label(self.cfg.game_click_seq_vk))).size(13.0).strong());
                ui.add(egui::Label::new(egui::RichText::new(
                    format!("Mova o cursor e aperte {} em cada lugar, um depois do outro. {} clica 1, 2, 3… e volta ao 1.", hotkey_label(self.cfg.game_save_pos_vk), hotkey_label(self.cfg.game_click_seq_vk)),
                ).size(11.0).color(p.text_secondary)).wrap());
                ui.add_space(6.0);
                {
                    let n = self.cfg.click_seq_positions.len();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(format!("{n} lugar(es)")).size(11.0).color(p.text_secondary));
                        if secondary_button(ui, "+ Adicionar lugar", p).clicked() {
                            if let Some((x, y)) = self.screen_auto.cursor_pos() {
                                if self.cfg.click_seq_positions.len() < 50 {
                                    self.cfg.click_seq_positions.push(ClickPoint { x, y });
                                    self.screen_auto.set_click_seq_positions(self.cfg.click_seq_positions.iter().map(|q| (q.x, q.y)).collect());
                                    self.save_cfg_checked();
                                }
                            }
                        }
                        if secondary_button(ui, "− Remover lugar", p).clicked() {
                            self.cfg.click_seq_positions.pop();
                            self.screen_auto.set_click_seq_positions(self.cfg.click_seq_positions.iter().map(|q| (q.x, q.y)).collect());
                            self.save_cfg_checked();
                        }
                        if n > 0 && secondary_button(ui, "Limpar", p).clicked() {
                            self.cfg.click_seq_positions.clear();
                            self.screen_auto.set_click_seq_positions(Vec::new());
                            self.save_cfg_checked();
                        }
                        let seq_on = self.auto_snap.click_seq_active;
                        if primary_button(ui, if seq_on { "Parar sequência" } else { "Começar sequência" }, p).clicked() {
                            self.screen_auto.set_click_seq_active(!seq_on);
                        }
                    });
                    let mut remove_idx: Option<usize> = None;
                    for (i, pt) in self.cfg.click_seq_positions.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let next = self.auto_snap.click_seq_active && self.auto_snap.click_seq_next == i;
                            ui.label(egui::RichText::new(format!("{}. {}, {}", i + 1, pt.x, pt.y)).size(11.0).color(if next { p.green } else { p.text_secondary }));
                            if secondary_button(ui, "Remover", p).clicked() { remove_idx = Some(i); }
                        });
                    }
                    if let Some(i) = remove_idx {
                        self.cfg.click_seq_positions.remove(i);
                        self.screen_auto.set_click_seq_positions(self.cfg.click_seq_positions.iter().map(|q| (q.x, q.y)).collect());
                        self.save_cfg_checked();
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("Velocidade entre cliques:").size(11.0).color(p.text_secondary));
                        for (ms, lbl) in [(50u32, "50 ms"), (100, "100 ms"), (250, "250 ms"), (500, "0,5 s"), (1_000, "1 s"), (5_000, "5 s"), (30_000, "30 s")] {
                            let active = self.cfg.click_seq_interval_ms == ms;
                            let btn = egui::Button::new(egui::RichText::new(lbl).size(13.0).color(if active { p.accent } else { p.text_primary }))
                                .fill(if active { p.accent_soft } else { p.bg_elevated })
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(8));
                            if ui.add(btn).clicked() {
                                self.cfg.click_seq_interval_ms = ms;
                                self.custom_seq_ms_buf = ms.to_string();
                                self.sync_automation_cfg();
                                self.save_cfg_checked();
                            }
                        }
                        ui.label(egui::RichText::new("Outro (ms):").size(11.0).color(p.text_secondary));
                        if ui.add(egui::TextEdit::singleline(&mut self.custom_seq_ms_buf).desired_width(65.0)).changed() {
                            if let Ok(ms) = self.custom_seq_ms_buf.trim().parse::<u32>() {
                                if ms >= 15 {
                                    self.cfg.click_seq_interval_ms = ms.clamp(15, 3_600_000);
                                    self.sync_automation_cfg();
                                    self.save_cfg_checked();
                                }
                            }
                        }
                    });
                }

                hairline(ui, p);

                // Opt-in Macro na Tecla 1: 3 -> 4 -> ... -> ultima -> 1 (configuravel)
                let macro_last = self.cfg.macro_134_last_key.clamp(3, 10);
                let macro_seq_label = {
                    let mut parts: Vec<String> = (3..=macro_last)
                        .map(|d| if d == 10 { "0".to_string() } else { d.to_string() })
                        .collect();
                    parts.push("1".to_string());
                    parts.join(" → ")
                };
                if mac_setting_row_id(
                    ui,
                    "auto_macro_134",
                    &format!("Macro {macro_seq_label} na tecla {}", hotkey_label(self.cfg.game_macro_trigger_vk)),
                    &format!("Apertar {} repete a sequência a cada 0,1 s. Pausa com a tela apagada.", hotkey_label(self.cfg.game_macro_trigger_vk)),
                    if self.auto_snap.macro_134_active {
                        Some(("Rodando", p.green, p.green_soft))
                    } else {
                        None
                    },
                    &mut self.cfg.macro_134_enabled,
                    true,
                    p,
                ) {
                    self.sync_automation_cfg();
                    self.save_cfg_checked();
                }

                // Adicionar/remover teclas da sequencia (3→1 ate 3→4→5→6→7→8→9→0→1)
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(format!("Sequência: {macro_seq_label}"))
                            .size(11.0)
                            .color(p.text_secondary),
                    );
                    ui.add_space(12.0);
                    if secondary_button(ui, "− Remover tecla", p).clicked() && macro_last > 3 {
                        self.cfg.macro_134_last_key = macro_last - 1;
                        self.sync_automation_cfg();
                        self.save_cfg_checked();
                    }
                    if secondary_button(ui, "+ Adicionar tecla", p).clicked() && macro_last < 10 {
                        self.cfg.macro_134_last_key = macro_last + 1;
                        self.sync_automation_cfg();
                        self.save_cfg_checked();
                    }
                });
            }
        });
    }

    // =========================================================================
    // PAGE 3: MODO GOD — CLEAN POWER-USER HUB + WINDOWS GODMODE LAUNCHER
    // =========================================================================
    fn ui_god(&mut self, ui: &mut Ui, p: &Palette) {
        // Quick GodMaster Launcher & Power Actions (caixa agrupada Apple HIG)
        glass_card(ui, p, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("Modo God — Ajustes avançados úteis")
                        .size(14.0)
                        .strong(),
                );
                pill_badge(
                    ui,
                    if self.cfg.safe_studio_guard {
                        "Proteção Estúdio/God ativa"
                    } else {
                        "Proteção desativada"
                    },
                    if self.cfg.safe_studio_guard { p.green } else { p.amber },
                    if self.cfg.safe_studio_guard { p.green_soft } else { p.amber_soft },
                );
            });
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "Apenas opções reais que deixam o Windows 11 mais ágil, limpo e confiável em todos os Surface Books — tudo reversível com 1 clique.",
                    )
                    .size(11.6)
                    .color(p.text_secondary),
                )
                .wrap(),
            );
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                if primary_button(ui, "Abrir Painel Mestre (GodMode)", p).clicked() {
                    if let Err(e) = god::open_windows_god_mode() {
                        self.push_toast(e, true);
                    } else {
                        self.push_toast("Windows GodMode aberto!", false);
                    }
                }
                if secondary_button(ui, "Reiniciar Explorer", p).clicked() {
                    self.spawn_action("Reiniciando Windows Explorer...", god::restart_explorer);
                }
                if secondary_button(ui, "Limpar arquivos temporários", p).clicked() {
                    self.spawn_action("Limpando arquivos temporários...", god::clean_user_temp);
                }
                if secondary_button(ui, "Limpar cache da internet", p).clicked() {
                    self.spawn_action("Limpando cache DNS...", god::flush_dns);
                }
                let armed = self
                    .god_restore_armed_at
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(5));
                let restore_lbl = if armed {
                    "Confirmar restaurar padrões"
                } else {
                    "Restaurar padrões"
                };
                if danger_button(ui, restore_lbl, p).clicked() {
                    if self.cfg.safe_studio_guard && !armed {
                        self.god_restore_armed_at = Some(Instant::now());
                        self.push_toast(
                            "Proteção ativa: clique novamente em 'Confirmar restaurar padrões' para restaurar.",
                            false,
                        );
                    } else {
                        self.god_restore_armed_at = None;
                        self.pending_toggles.retain(|k, _| !k.starts_with("god:"));
                        self.spawn_cfg_action("Restaurando ajustes do Modo God...", |cfg| {
                            god::restore_all_god(cfg)
                        });
                    }
                }
            });
            hairline(ui, p);
            if mac_setting_row_id(
                ui,
                "god_safe_studio_guard",
                "Proteção Modo Estúdio / God",
                "Exige confirmação ao restaurar padrões do Modo God, protege ajustes Admin sem elevação e bloqueia dobra em Modo Estúdio se a GTX estiver solta ou com erro.",
                None,
                &mut self.cfg.safe_studio_guard,
                true,
                p,
            ) {
                self.god_restore_armed_at = None;
                self.save_cfg_checked();
            }
        });

        ui.add_space(10.0);

        // Live Core Isolation (HVCI) status — bounded left column so button NEVER covers text!
        glass_card(ui, p, |ui| {
            let left_w = (ui.available_width() - 205.0).max(160.0);
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_max_width(left_w);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new("Integridade de Memória (Segurança do Windows)")
                                    .size(13.3)
                                    .strong(),
                            );
                            match self.god_snap.hvci_enabled {
                                Some(true) => pill_badge(ui, "Ativo", p.amber, p.amber_soft),
                                Some(false) => pill_badge(ui, "Desativado", p.green, p.green_soft),
                                None => pill_badge(ui, "Indisponível", p.text_muted, p.bg_elevated),
                            }
                        });
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(
                                    "Proteção extra do Windows que pode custar alguns FPS em jogos pesados. Você pode ajustar direto na Segurança do Windows.",
                                )
                                .size(11.5)
                                .color(p.text_secondary),
                            )
                            .wrap(),
                        );
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(ui, "Abrir Isolamento de Núcleo", p).clicked() {
                        let _ = surfaceapp_core::shell_open(
                            "windowsdefender://coreisolation",
                            None,
                            false,
                        );
                    }
                });
            });
        });

        ui.add_space(10.0);

        // 3 Clean Grouped Settings Cards
        for cat in [
            "Interface & Agilidade",
            "Limpeza & Privacidade",
            "Sistema & Surface Book",
        ] {
            let items: Vec<_> = GOD_TWEAKS
                .iter()
                .filter(|d| {
                    d.category == cat
                        && self.matches_search(&format!(
                            "{} {} {}",
                            d.title, d.description, d.note
                        ))
                })
                .collect();
            if items.is_empty() {
                continue;
            }

            glass_card(ui, p, |ui| {
                ui.label(
                    egui::RichText::new(cat)
                        .size(13.0)
                        .strong()
                        .color(p.accent),
                );
                ui.add_space(6.0);

                for (idx, def) in items.iter().enumerate() {
                    if idx > 0 {
                        hairline(ui, p);
                    }
                    let actual_on = *self.god_snap.states.get(def.id).unwrap_or(&false);
                    let pending_key = format!("god:{}", def.id);
                    let mut is_on = self.effective_toggle(&pending_key, actual_on);
                    let badge = if def.needs_admin && !self.is_admin {
                        Some(("Admin", p.amber, p.amber_soft))
                    } else if def.needs_explorer_restart {
                        Some(("Explorer", p.accent, p.accent_soft))
                    } else {
                        None
                    };
                    let sub = if def.note.is_empty() {
                        def.description.to_string()
                    } else {
                        format!("{} {}", def.description, def.note)
                    };

                    if mac_setting_row_id(
                        ui,
                        ("god_tweak", def.id),
                        def.title,
                        &sub,
                        badge,
                        &mut is_on,
                        true,
                        p,
                    ) {
                        if def.needs_admin && !self.is_admin {
                            self.push_toast(
                                "Clique em 'Modo Administrador' no canto inferior esquerdo para alterar este ajuste.",
                                true,
                            );
                        } else {
                            self.set_pending_toggle(pending_key, is_on);
                            let id = def.id;
                            self.spawn_cfg_action("Aplicando ajuste...", move |cfg| {
                                god::set_tweak(id, is_on, cfg)
                            });
                        }
                    }
                }
            });
            ui.add_space(10.0);
        }
    }

    // =========================================================================
    // PAGE 4: GUARDIÃO GTX + MODO TUDO NA GTX (SEGURO COM AVISO & RESTAURAR)
    // =========================================================================
    fn ui_guardian(&mut self, ui: &mut Ui, p: &Palette) {
        // Live Guardian status + quick actions
        glass_card(ui, p, |ui| {
            ui.horizontal_wrapped(|ui| {
                if self.guardian_running() {
                    let mb = self.guardian_ram_mb().unwrap_or(0.0);
                    pill_badge(
                        ui,
                        &format!("Guardião ativo · {mb:.2} MB RAM"),
                        p.green,
                        p.green_soft,
                    );
                } else {
                    pill_badge(ui, "Guardião parado", p.amber, p.amber_soft);
                }

                let inst_lbl = if self.installed {
                    "Reinstalar Guardião"
                } else {
                    "Instalar Guardião Nativo"
                };
                if primary_button(ui, inst_lbl, p).clicked() {
                    if !self.is_admin {
                        let _ = surfaceapp_core::relaunch_as_admin(Some("--install"));
                    } else {
                        self.spawn_action("Instalando Guardião Nativo...", || {
                            install::install_all(|_| {})
                        });
                    }
                }
                if secondary_button(ui, "Reativar GTX agora", p).clicked() {
                    let id = self.gtx_info.instance_id.clone();
                    self.spawn_action("Reativando a GTX...", move || {
                        let target = if id.is_empty() {
                            PersistentState::load().gtx_id
                        } else {
                            id
                        };
                        gtx::enable_gtx(&target)
                            .map(|ms| format!("GTX reativada em {ms} ms!"))
                    });
                }
            });
        });

        ui.add_space(10.0);

        // Card 1: Timers & Traps
        glass_card(ui, p, |ui| {
            ui.label(
                egui::RichText::new("Tempos e proteções ao soltar a tela")
                    .size(14.0)
                    .strong(),
            );
            ui.add_space(8.0);

            let mut changed = false;
            changed |= slider_row(
                ui,
                "Espera se o soltar for cancelado",
                "Tempo para religar a placa de vídeo caso você desista de soltar a tela.",
                &mut self.cfg.graca_segundos,
                4..=45,
                "s",
                p,
            );
            changed |= slider_row(
                ui,
                "Ignorar aviso de encaixe",
                "Ignora o aviso verde que aparece logo depois de encaixar a tela na base.",
                &mut self.cfg.ignorar_apos_reconexao_seg,
                0..=45,
                "s",
                p,
            );
            changed |= slider_row(
                ui,
                "Estabilidade ao reconectar",
                "Segundos que a base precisa ficar firme antes de religar a GTX.",
                &mut self.cfg.estabilidade_seg,
                1..=10,
                "s",
                p,
            );

            let mut bat_min = self.cfg.bateria_minima_tela_pct as u64;
            if slider_row(
                ui,
                "Não agir com bateria da tela abaixo de",
                "Ignora avisos quando a bateria do tablet estiver muito baixa (0 desliga).",
                &mut bat_min,
                0..=35,
                "%",
                p,
            ) {
                self.cfg.bateria_minima_tela_pct = bat_min as u32;
                changed = true;
            }

            hairline(ui, p);

            changed |= mac_setting_row_id(
                ui,
                "guard_clear_flag",
                "Garantir retorno da GTX ao desligar solto",
                "Evita que a placa de vídeo fique desativada caso o tablet desligue fora da base.",
                None,
                &mut self.cfg.limpar_flag_ao_soltar,
                true,
                p,
            );
            hairline(ui, p);
            changed |= mac_setting_row_id(
                ui,
                "guard_diag",
                "Salvar detalhes dos avisos nos registros",
                "Ajuda a entender o que aconteceu em cada tentativa de soltar a tela.",
                None,
                &mut self.cfg.diagnostico,
                true,
                p,
            );

            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("Filtro opcional de texto do aviso")
                    .size(12.5)
                    .strong(),
            );
            ui.label(
                egui::RichText::new(
                    "Deixe vazio para funcionar automaticamente com o botão de soltar tela (recomendado).",
                )
                .size(11.2)
                .color(p.text_secondary),
            );
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.cfg.exigir_texto)
                        .hint_text("Vazio = automático (recomendado)")
                        .desired_width(320.0),
                )
                .changed()
            {
                changed = true;
            }

            if changed {
                self.save_cfg_checked();
            }
        });

        ui.add_space(10.0);

        // Card 2: MODO TUDO NA GTX (Off by default + explicit warning + 1-click restore)
        let card_border = if self.cfg.gpu_modo_tudo { Stroke::new(1.0_f32, p.amber) } else { Stroke::NONE }; // borda só = aviso ligado
        let card_w = (ui.available_width() - 30.0).max(160.0);
        egui::Frame::new()
            .fill(p.bg_card)
            .stroke(card_border)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_min_width(card_w);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Modo 'Forçar Tudo na GPU 1 (GTX 1660 Ti)'")
                            .size(14.0)
                            .strong(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.cfg.gpu_modo_tudo {
                            pill_badge(ui, "Ativo (GPU 1)", p.green, p.green_soft);
                        } else {
                            pill_badge(ui, "Individual", p.text_secondary, p.bg_elevated);
                        }
                    });
                });
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            "Força todos os seus programas (inclusive apps anteriormente presos na GPU 0 Intel) para a GPU 1 (GTX 1660 Ti). Programas já abertos migram ao serem reiniciados.",
                        )
                        .size(11.6)
                        .color(p.text_secondary),
                    )
                    .wrap(),
                );

                ui.add_space(8.0);
                let mut cur = self.effective_toggle("guard_gpu_modo_tudo", self.cfg.gpu_modo_tudo);
                let sub = format!(
                    "No Windows agora: {} apps configurados ({} removidos) · {} aplicados por este modo",
                    self.gpu_summary.total_windows_entries,
                    self.gpu_summary.orphaned_entries,
                    self.gpu_summary.registered_by_app
                );
                if mac_setting_row_id(
                    ui,
                    "guard_gpu_modo_tudo",
                    "Forçar Tudo na GPU 1 (GTX 1660 Ti)",
                    &sub,
                    None,
                    &mut cur,
                    true,
                    p,
                ) {
                    self.set_pending_toggle("guard_gpu_modo_tudo", cur);
                    if cur {
                        self.spawn_cfg_action("Forçando todos os apps na GPU 1 (GTX)...", |cfg| {
                            cfg.gpu_modo_tudo = true;
                            cfg.save()?;
                            let rep = gpu_prefs::scan_and_apply(cfg);
                            Ok(format!(
                                "Tudo na GPU 1 (GTX) ativo: {} app(s) movido(s) para GTX 1660 Ti (reinicie apps já abertos).",
                                rep.added_high_perf
                            ))
                        });
                    } else {
                        self.spawn_cfg_action("Voltando ao modo padrão...", |cfg| {
                            let n = gpu_prefs::undo_all_and_disable(cfg);
                            Ok(format!(
                                "Voltou ao modo individual ({n} programa(s) restaurado(s))."
                            ))
                        });
                    }
                }

                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if self.cfg.gpu_modo_tudo {
                        if primary_button(ui, "Aplicar em todos agora (GPU 1)", p).clicked() {
                            self.spawn_cfg_action("Aplicando GPU 1 (GTX) em todos os apps...", |cfg| {
                                let rep = gpu_prefs::scan_and_apply(cfg);
                                Ok(format!(
                                    "Varredura concluída: {} app(s) atualizado(s) para GPU 1 (GTX 1660 Ti).",
                                    rep.added_high_perf
                                ))
                            });
                        }
                    }
                    if self.cfg.gpu_modo_tudo || self.gpu_summary.registered_by_app > 0 {
                        if danger_button(ui, "Desativar e voltar ao padrão", p).clicked() {
                            self.spawn_cfg_action("Restaurando GPU ao padrão...", |cfg| {
                                let n = gpu_prefs::undo_all_and_disable(cfg);
                                Ok(format!(
                                    "Modo padrão restaurado ({n} programa(s) voltaram ao automático)."
                                ))
                            });
                        }
                    }
                    if secondary_button(ui, "Limpar programas removidos", p).clicked() {
                        self.spawn_action("Limpando entradas antigas...", || {
                            let n = gpu_prefs::clean_orphans_only();
                            Ok(format!("{n} entrada(s) de apps já removidos foram limpas."))
                        });
                    }
                });

                if self.cfg.gpu_modo_tudo {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("Exceções (um trecho de caminho por linha):")
                            .size(11.5)
                            .color(p.text_secondary),
                    );
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut self.gpu_exc_buf)
                                .desired_rows(3)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        self.cfg.gpu_excecoes = self
                            .gpu_exc_buf
                            .lines()
                            .map(|l| l.trim().to_string())
                            .filter(|l| !l.is_empty())
                            .collect();
                        self.save_cfg_checked();
                    }
                }
            });

        ui.add_space(10.0);

        // Card 3: Plano B
        glass_card(ui, p, |ui| {
            ui.label(
                egui::RichText::new("Plano B (se algo travar o soltar da tela)")
                    .size(13.0)
                    .strong(),
            );
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "Fecha apenas estes processos do sistema caso a placa de vídeo não possa ser pausada (um por linha).",
                    )
                    .size(11.4)
                    .color(p.text_secondary),
                )
                .wrap(),
            );
            ui.add_space(6.0);
            if ui
                .add(
                    egui::TextEdit::multiline(&mut self.plano_b_buf)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                self.cfg.plano_b = self
                    .plano_b_buf
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect();
                self.save_cfg_checked();
            }
        });
    }

    // =========================================================================
    // PAGE 5: ENERGIA (MODO ESFRIAR + PERFIL NATIVO + AJUSTES NA TOMADA)
    // =========================================================================
    fn ui_power(&mut self, ui: &mut Ui, p: &Palette) {
        if !self.pwr.is_balanced_scheme || self.pwr.extra_schemes_count > 0 {
            banner_card(ui, p.amber_soft, p.amber, |ui| {
                let lw = (ui.available_width() - 235.0).max(150.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(lw, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_max_width(lw);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!(
                                        "Plano extra detectado ({} · {} plano(s) extra) — planos duplicados impedem o modo 'Melhor Desempenho' de ativar.",
                                        self.pwr.active_scheme_name,
                                        self.pwr.extra_schemes_count
                                    ))
                                    .size(12.0)
                                    .strong()
                                    .color(p.amber),
                                )
                                .wrap(),
                            );
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, "Limpar planos extras", p).clicked() {
                            self.spawn_action("Limpando planos de energia duplicados...", || {
                                power::cleanup_extra_power_schemes()
                            });
                        }
                    });
                });
            });
            ui.add_space(10.0);
        }

        glass_card(ui, p, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("Modo de Energia e Temperatura")
                        .size(14.0)
                        .strong(),
                );
                let base_lbl = format!("Plano base: {}", self.pwr.active_scheme_name);
                pill_badge(
                    ui,
                    &base_lbl,
                    if self.pwr.is_balanced_scheme { p.green } else { p.amber },
                    if self.pwr.is_balanced_scheme { p.green_soft } else { p.amber_soft },
                );
            });
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "Usa o controle nativo do Windows 11 para equilibrar temperatura, silêncio e velocidade no Surface Book — sem planos conflitantes.",
                    )
                    .size(11.6)
                    .color(p.text_secondary),
                )
                .wrap(),
            );
            ui.add_space(10.0);

            // Seletor segmentado térmico/energia Apple HIG
            egui::Frame::new()
                .fill(p.bg_elevated)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::same(3))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let cool_active = self.cfg.cool_mode_active;
                        let seg_btn = |ui: &mut Ui, lbl: &str, active: bool, col: Color32, soft: Color32| -> bool {
                            let btn = egui::Button::new(
                                egui::RichText::new(lbl).size(12.2).strong().color(if active {
                                    col
                                } else {
                                    p.text_secondary
                                }),
                            )
                            .fill(if active { soft } else { Color32::TRANSPARENT })
                            .stroke(if active {
                                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 120))
                            } else {
                                Stroke::NONE
                            })
                            .corner_radius(CornerRadius::same(6));
                            ui.add(btn).clicked()
                        };

                        if seg_btn(ui, "Esfriar", cool_active, p.cyan, p.cyan_soft) && !cool_active {
                            self.spawn_cfg_action("Ativando Modo Esfriar...", |cfg| {
                                power::set_cool_mode(true, cfg)
                            });
                        }
                        for (m, lbl) in [
                            (WinPowerMode::BestEfficiency, "Economia"),
                            (WinPowerMode::Balanced, "Equilibrado"),
                            (WinPowerMode::BestPerformance, "Melhor Desempenho"),
                        ] {
                            let active =
                                !cool_active && self.pwr.is_balanced_scheme && self.pwr.overlay_mode == m;
                            if seg_btn(ui, lbl, active, p.accent, p.accent_soft) && !active {
                                self.spawn_cfg_action("Alterando modo de energia...", move |cfg| {
                                    if cfg.cool_mode_active {
                                        let _ = power::set_cool_mode(false, cfg);
                                    }
                                    power::set_win_power_mode(m)?;
                                    Ok(format!("Modo de energia: {}", m.label()))
                                });
                            }
                        }
                    });
                });

            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                if primary_button(ui, "Aplicar Config Ótima na Tomada", p).clicked() {
                    self.spawn_cfg_action("Aplicando configuração ótima na tomada...", |cfg| {
                        power::apply_optimal_ac(cfg)
                    });
                }
                if secondary_button(ui, "Restaurar Originais", p).clicked() {
                    self.spawn_cfg_action("Restaurando energia original...", |cfg| {
                        power::restore_all_power(cfg)
                    });
                }
                if secondary_button(ui, "Limpar planos duplicados", p).clicked() {
                    self.spawn_action("Verificando e limpando planos extras...", || {
                        power::cleanup_extra_power_schemes()
                    });
                }
                let hidden_lbl = if self.pwr.hidden_count > 0 {
                    format!("Liberar {} opções ocultas", self.pwr.hidden_count)
                } else {
                    "Opções ocultas liberadas".to_string()
                };
                if secondary_button(ui, &hidden_lbl, p).clicked() {
                    if !self.is_admin {
                        let _ = surfaceapp_core::relaunch_as_admin(None);
                    } else {
                        self.spawn_action("Liberando opções ocultas...", || {
                            let n = power::unhide_power_settings()?;
                            Ok(format!("{n} opções avançadas liberadas no Windows."))
                        });
                    }
                }
            });
        });

        ui.add_space(10.0);

        glass_card(ui, p, |ui| {
            ui.label(
                egui::RichText::new("Ajustes na tomada (na bateria continua econômico)")
                    .size(14.0)
                    .strong(),
            );
            ui.add_space(8.0);

            let mut shown = 0usize;
            for def in POWER_TWEAKS {
                if !self.matches_search(&format!("{} {} {}", def.title, def.description, def.note))
                {
                    continue;
                }
                if shown > 0 {
                    hairline(ui, p);
                }
                shown += 1;

                let reading = self.pwr.readings.iter().find(|r| r.id == def.id).cloned();
                let actual_on = reading.as_ref().map(|r| r.is_at_target).unwrap_or(false);
                let pending_key = format!("power:{}", def.id);
                let mut is_on = self.effective_toggle(&pending_key, actual_on);
                let avail = reading.as_ref().and_then(|r| r.ac_value).is_some();

                let badge = if def.id == "max100" && self.pwr.turbo_capped_99 {
                    if self.cfg.cool_mode_active {
                        Some(("Modo Esfriar", p.cyan, p.cyan_soft))
                    } else {
                        Some(("Limitado 99%", p.amber, p.amber_soft))
                    }
                } else if def.recommended {
                    Some(("Recomendado", p.green, p.green_soft))
                } else {
                    Some(("Opcional", p.amber, p.amber_soft))
                };

                let sub = if def.note.is_empty() {
                    def.description.to_string()
                } else {
                    format!("{} {}", def.description, def.note)
                };
                if mac_setting_row_id(
                    ui,
                    ("power_tweak", def.id),
                    def.title,
                    &sub,
                    badge,
                    &mut is_on,
                    avail,
                    p,
                ) {
                    self.set_pending_toggle(pending_key, is_on);
                    let id = def.id;
                    self.spawn_cfg_action("Aplicando ajuste de energia...", move |cfg| {
                        power::set_tweak_enabled(id, is_on, cfg)
                    });
                }
            }
        });
    }

    // =========================================================================
    // PAGE 6: RECURSOS DO WINDOWS (VIVETOOL 0.3.4 PARALELO)
    // =========================================================================
    fn ui_vive(&mut self, ui: &mut Ui, p: &Palette) {
        glass_card(ui, p, |ui| {
            ui.horizontal_wrapped(|ui| {
                if self.vive_found {
                    pill_badge(
                        ui,
                        &format!("ViVeTool v{VIVETOOL_BUNDLED_VERSION} (oficial mais recente)"),
                        p.green,
                        p.green_soft,
                    );
                } else {
                    pill_badge(
                        ui,
                        "ViVeTool.exe não encontrado em tools\\ViVeTool",
                        p.red,
                        p.red_soft,
                    );
                }
                if secondary_button(
                    ui,
                    if self.vive_loading {
                        "Consultando..."
                    } else {
                        "Atualizar estados"
                    },
                    p,
                )
                .clicked()
                {
                    self.spawn_vive_refresh();
                }
                if secondary_button(ui, "GitHub ViVeTool", p).clicked() {
                    let _ = surfaceapp_core::shell_open(
                        "https://github.com/thebookisclosed/ViVe/releases",
                        None,
                        false,
                    );
                }
            });

            if self.cfg.reiniciar_pendente {
                ui.add_space(8.0);
                banner_card(ui, p.accent_soft, p.accent, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(
                                "Reinício pendente para aplicar mudanças do ViVeTool.",
                            )
                            .strong(),
                        );
                        if primary_button(ui, "Reiniciar em 15 s", p).clicked() {
                            let _ = Command::new("shutdown.exe")
                                .args([
                                    "/r",
                                    "/t",
                                    "15",
                                    "/c",
                                    "SurfaceApp: reiniciando para aplicar recursos do Windows",
                                ])
                                .creation_flags(CREATE_NO_WINDOW)
                                .spawn();
                            self.push_toast("Reiniciando em 15 s. Cancelar: shutdown /a", false);
                        }
                        if secondary_button(ui, "Já reiniciei", p).clicked() {
                            self.cfg.reiniciar_pendente = false;
                            self.cfg.reiniciar_pendente_boot_s = None;
                            self.save_cfg_checked();
                        }
                    });
                });
            }
        });

        ui.add_space(10.0);

        for cat in [
            "Desempenho",
            "Menu Iniciar",
            "Barra de tarefas",
            "Pesquisa",
            "Menu de contexto",
            "Sistema e pacotes",
        ] {
            let items: Vec<_> = VIVE_FEATURES
                .iter()
                .filter(|f| {
                    f.category == cat
                        && self.matches_search(&format!(
                            "{} {} {} {}",
                            f.title, f.description, f.note, f.id
                        ))
                })
                .collect();
            if items.is_empty() {
                continue;
            }

            glass_card(ui, p, |ui| {
                ui.label(
                    egui::RichText::new(cat)
                        .size(14.0)
                        .strong()
                        .color(p.accent),
                );
                ui.add_space(6.0);

                for (idx, f) in items.iter().enumerate() {
                    if idx > 0 {
                        hairline(ui, p);
                    }
                    let st = self.vive_map.get(&f.id).cloned();
                    let locked = st
                        .as_ref()
                        .map(|s| s.is_locked_higher_priority())
                        .unwrap_or(false);
                    let is_en = st
                        .as_ref()
                        .map(|s| s.state == ViveState::Enabled)
                        .unwrap_or(false);
                    let is_user = st.as_ref().map(|s| s.is_user_override()).unwrap_or(false)
                        || self.cfg.vive_ativados.contains(&f.id);
                    let native_on = is_en && !is_user;

                    let can_toggle = self.vive_found && !self.vive_loading && st.is_some() && !locked;
                    let pending_key = format!("vive:{}", f.id);
                    let mut toggle_val = self.effective_toggle(&pending_key, is_en);

                    let badge_ref: Option<(&'static str, Color32, Color32)> =
                        st.as_ref().map(|s| vive_badge_spec(locked, s.state, native_on, is_en, p));

                    let sub = format!("{} (código {})", f.description, f.id);
                    if mac_setting_row_id(
                        ui,
                        ("vive_feat", f.id),
                        f.title,
                        &sub,
                        badge_ref,
                        &mut toggle_val,
                        can_toggle,
                        p,
                    ) {
                        if let Err((msg, is_err)) = vive_toggle_guard(
                            self.is_admin,
                            self.vive_loading,
                            self.busy_label.is_some(),
                        ) {
                            self.push_toast(msg, is_err);
                        } else {
                            self.set_pending_toggle(pending_key, toggle_val);
                            let id = f.id;
                            let mut cfg = self.cfg.clone();
                            let tx = self.tx.clone();
                            self.busy_label = Some(format!("Aplicando recurso {id}..."));
                            std::thread::spawn(move || {
                                match vive::set_feature(id, toggle_val, &mut cfg) {
                                    Ok(m) => {
                                        let _ = tx.send(BgMsg::Toast {
                                            msg: m,
                                            is_error: false,
                                        });
                                        if let Ok(map) = vive::query_all_parallel() {
                                            let _ = tx.send(BgMsg::ViveMap(Ok(map)));
                                        }
                                        let _ = tx.send(BgMsg::BusyDone {
                                            updated_cfg: Some(cfg),
                                            pwr: None,
                                            gaming: None,
                                            god: None,
                                        });
                                    }
                                    Err(e) => {
                                        let _ = tx.send(BgMsg::Toast {
                                            msg: e,
                                            is_error: true,
                                        });
                                        let _ = tx.send(BgMsg::BusyDone {
                                            updated_cfg: None,
                                            pwr: None,
                                            gaming: None,
                                            god: None,
                                        });
                                    }
                                }
                            });
                        }
                    }
                }
            });
            ui.add_space(10.0);
        }
    }

    // =========================================================================
    // PAGE 7: FERRAMENTAS, REGISTROS & SOBRE (FINDER SEGMENTED SUB-TABS)
    // =========================================================================
    fn ui_tools_and_logs(&mut self, ui: &mut Ui, p: &Palette) {
        egui::Frame::new()
            .fill(p.bg_card)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::same(3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (tab, lbl) in [
                        (ToolsSubTab::Diagnostics, "Ferramentas & Atalhos"),
                        (ToolsSubTab::Logs, "Registros"),
                        (ToolsSubTab::About, "Sobre & Instalar"),
                    ] {
                        let active = self.tools_tab == tab;
                        let act_t = ui.ctx().animate_bool_responsive(ui.id().with(("tools_tab", lbl)), active);
                        let btn = egui::Button::new(
                            egui::RichText::new(lbl).size(12.3).strong().color(if active {
                                p.accent
                            } else {
                                p.text_secondary
                            }),
                        )
                        .fill(theme::lerp_color(Color32::TRANSPARENT, p.accent_soft, act_t))
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(btn).clicked() {
                            self.tools_tab = tab;
                            if tab == ToolsSubTab::Logs {
                                self.logs = log::read_tail(300);
                            }
                        }
                    }
                });
            });

        ui.add_space(12.0);

        match self.tools_tab {
            ToolsSubTab::Diagnostics => {
                // Ponte saiu do Inicio : mora aqui em Sistema & Logs.
                self.ui_ponte_card(ui, p);
                glass_card(ui, p, |ui| {
                    ui.label(egui::RichText::new("Tela e versão principal").size(14.5).strong());
                    ui.add_space(6.0);
                    // Segunda tela virtual: desligar economiza memoria de video.
                    match vdisplay::detect_virtual_display() {
                        Some(vd) => {
                            let mut on = vd.enabled;
                            if mac_setting_row_id(ui, "virtual_display", "Segunda tela virtual",
                                &format!("{} ({}). Desligar libera memória de vídeo/DWM; religar volta igual. Não desliga com o painel físico apagado.", vd.name, vd.instance_id),
                                Some((if on { "Ligada" } else { "Desligada" }, if on { p.green } else { p.text_muted }, if on { p.green_soft } else { p.bg_elevated })),
                                &mut on, true, p) {
                                if !on && self.auto_snap.screen_off {
                                    self.push_toast("Painel físico apagado: acende a tela antes de desligar a virtual, pra não ficar sem imagem.", true);
                                } else {
                                    self.cfg.virtual_display_disabled = !on;
                                    self.save_cfg_checked();
                                    self.spawn_action(if on { "Ligando tela virtual..." } else { "Desligando tela virtual..." },
                                        move || vdisplay::set_virtual_display_enabled(on));
                                }
                            }
                        }
                        None => { ui.label(egui::RichText::new("Segunda tela virtual não encontrada neste PC.").size(11.5).color(p.text_muted)); }
                    }
                    hairline(ui, p);
                    let mut principal = self.cfg.alt_apps_principal;
                    if mac_setting_row_id(ui, "alt_apps_principal", "Alt+Apps abre esta versão (principal)",
                        "Ao instalar, esta versão vira a superior/principal do Alt+Apps e as versões anteriores (Downloads/prontos) são apagadas.",
                        None, &mut principal, true, p) {
                        self.cfg.alt_apps_principal = principal;
                        self.save_cfg_checked();
                    }
                    if primary_button(ui, "Tornar esta a principal e apagar a anterior", p).clicked() {
                        if !self.is_admin {
                            let _ = surfaceapp_core::relaunch_as_admin(Some("--install"));
                        } else {
                            self.spawn_action("Instalando como principal (Alt+Apps)...", || install::install_all(|_| {}));
                        }
                    }
                });
                ui.add_space(10.0);
                glass_card(ui, p, |ui| {
                    ui.label(
                        egui::RichText::new("Diagnóstico do sistema")
                            .size(14.5)
                            .strong(),
                    );
                    ui.add_space(7.0);
                    ui.horizontal_wrapped(|ui| {
                        if secondary_button(ui, "Relatório de bateria", p).clicked() {
                            let _ = Command::new("cmd.exe")
                                .args([
                                    "/C",
                                    r#"powercfg /batteryreport /output "%USERPROFILE%\bateria.html" && start "" "%USERPROFILE%\bateria.html""#,
                                ])
                                .creation_flags(CREATE_NO_WINDOW)
                                .spawn();
                            self.push_toast("Gerando e abrindo bateria.html...", false);
                        }
                        if secondary_button(ui, "Verificar saúde do Windows (DISM)", p).clicked() {
                            self.run_diag_cmd(
                                "Verificar saúde do Windows (DISM)",
                                "dism.exe",
                                &["/Online", "/Cleanup-Image", "/CheckHealth"],
                            );
                        }
                        if secondary_button(ui, "Reparar arquivos do sistema (SFC)", p).clicked() {
                            self.run_diag_cmd(
                                "Reparar arquivos do sistema (SFC)",
                                "sfc.exe",
                                &["/scannow"],
                            );
                        }
                        if secondary_button(ui, "Verificar disco C: (CHKDSK)", p).clicked() {
                            self.run_diag_cmd(
                                "Verificar disco C: (CHKDSK)",
                                "chkdsk.exe",
                                &["C:", "/scan"],
                            );
                        }
                        if secondary_button(ui, "Plano de energia ativo", p).clicked() {
                            self.run_diag_cmd("Plano ativo", "powercfg.exe", &["/getactivescheme"]);
                        }
                    });

                    if self.tool_running {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Executando...");
                        });
                    }

                    ui.add_space(8.0);
                    if !self.tool_title.is_empty() {
                        ui.label(egui::RichText::new(&self.tool_title).strong().color(p.accent));
                    }
                    egui::Frame::new()
                        .fill(p.bg_sidebar)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                egui::RichText::new(&self.tool_output)
                                    .monospace()
                                    .size(11.5)
                                    .color(p.text_secondary),
                            );
                        });
                });

                ui.add_space(10.0);

                glass_card(ui, p, |ui| {
                    ui.label(egui::RichText::new("Atalhos do Windows").size(14.5).strong());
                    ui.add_space(7.0);
                    ui.horizontal_wrapped(|ui| {
                        for (lbl, target, arg) in [
                            ("Energia e bateria", "ms-settings:powersleep", None),
                            ("Gráficos (GPU)", "ms-settings:display-advancedgraphics", None),
                            ("Opções de Energia", "control.exe", Some("powercfg.cpl,,3")),
                            ("Gerenciador de dispositivos", "devmgmt.msc", None),
                            ("Agendador de tarefas", "taskschd.msc", None),
                            ("Gerenciador de tarefas", "taskmgr.exe", None),
                            ("Windows Update", "ms-settings:windowsupdate", None),
                        ] {
                            if secondary_button(ui, lbl, p).clicked() {
                                let _ = surfaceapp_core::shell_open(target, arg, false);
                            }
                        }
                        if secondary_button(ui, "Pasta de dados", p).clicked() {
                            let dir = common_dir();
                            let _ = std::fs::create_dir_all(&dir);
                            let _ =
                                surfaceapp_core::shell_open(&dir.to_string_lossy(), None, false);
                        }
                    });
                });
            }
            ToolsSubTab::Logs => {
                if let Some(note) = windows11_only_note(windows_kind()) {
                    glass_card(ui, p, |ui| {
                        ui.label(egui::RichText::new("Somente Windows 11").size(14.5).strong());
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(note).size(11.5).color(p.text_secondary));
                        ui.label(egui::RichText::new(format!("Detectado: {} · {}", detected_book().label(), windows_kind().label())).size(11.5).color(p.text_muted));
                    });
                    ui.add_space(10.0);
                }
                glass_card(ui, p, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.log_filter)
                                .hint_text("Filtrar (GUARDIAO, RESOLUCAO, ESFRIAR, JOGO, GOD, TELA)")
                                .desired_width(300.0),
                        );
                        if secondary_button(ui, "Atualizar", p).clicked() {
                            self.logs = log::read_tail(300);
                        }
                        if secondary_button(ui, "Copiar tudo", p).clicked() {
                            let joined = self.logs.join("\n");
                            if surfaceapp_core::copy_to_clipboard(&joined) {
                                self.push_toast("Registros copiados!", false);
                            }
                        }
                        if secondary_button(ui, "Abrir pasta", p).clicked() {
                            let d = common_dir();
                            let _ = std::fs::create_dir_all(&d);
                            let _ = surfaceapp_core::shell_open(&d.to_string_lossy(), None, false);
                        }
                    });

                    ui.add_space(8.0);
                    egui::Frame::new()
                        .fill(p.bg_sidebar)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            egui::ScrollArea::vertical()
                                .max_height(380.0)
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    let flt = self.log_filter.trim().to_ascii_lowercase();
                                    let q2 = self.search_query.trim().to_ascii_lowercase();
                                    let mut shown = 0;
                                    for line in &self.logs {
                                        let low = line.to_ascii_lowercase();
                                        if !flt.is_empty() && !low.contains(&flt) {
                                            continue;
                                        }
                                        if !q2.is_empty() && !low.contains(&q2) {
                                            continue;
                                        }
                                        shown += 1;
                                        let col = if low.contains("falha") || low.contains("erro") {
                                            p.red
                                        } else if low.contains("esfriar") || low.contains("tela") {
                                            p.cyan
                                        } else if low.contains("reativada")
                                            || low.contains("desativada nativamente")
                                        {
                                            p.green
                                        } else {
                                            p.text_secondary
                                        };
                                        ui.label(
                                            egui::RichText::new(line)
                                                .monospace()
                                                .size(11.3)
                                                .color(col),
                                        );
                                    }
                                    if shown == 0 {
                                        ui.label(
                                            egui::RichText::new("Sem registros correspondentes.")
                                                .color(p.text_muted),
                                        );
                                    }
                                });
                        });
                });
            }
            ToolsSubTab::About => {
                glass_card(ui, p, |ui| {
                    ui.label(egui::RichText::new("Aparência e Captura").size(14.5).strong());
                    ui.add_space(6.0);
                    if mac_setting_row_id(
                        ui,
                        "about_tema_escuro",
                        "Tema escuro",
                        "Alterna entre a paleta escura (#1C1C1C) e a clara, atualizando a borda DWM da janela.",
                        None,
                        &mut self.cfg.tema_escuro,
                        true,
                        p,
                    ) {
                        self.save_cfg_checked();
                        theme::apply_theme(ui.ctx(), self.cfg.tema_escuro);
                        crate::enable_win11_dark_frame(self.cfg.tema_escuro);
                    }
                    ui.add_space(4.0);
                    if mac_setting_row_id(
                        ui,
                        "about_live_cap",
                        "Captura ao vivo da tela 3D",
                        "Ativa WDA_EXCLUDEFROMCAPTURE para projetar o desktop no modelo 3D. Desligue para tirar print do SurfaceApp com Lightshot.",
                        None,
                        &mut self.cfg.live_desktop_capture,
                        true,
                        p,
                    ) {
                        self.save_cfg_checked();
                        crate::set_live_capture_affinity(self.cfg.live_desktop_capture, self.allow_capture);
                        if !self.cfg.live_desktop_capture {
                            self.desktop_tex = None;
                            let _ = self.desktop_cap_tx.send(false);
                        } else {
                            self.last_desktop_cap = None;
                        }
                    }
                });
                ui.add_space(10.0);
                glass_card(ui, p, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                        theme::draw_windows_logo(ui.painter(), r, p.dark);
                        ui.label(
                            egui::RichText::new(format!(
                                "SurfaceApp v{APP_VERSION}  —  Rust Nativo para Surface Book 1, 2 e 3"
                            ))
                            .size(15.5)
                            .strong(),
                        );
                    });
                    ui.add_space(8.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(
                                "• Guardião GTX em segundo plano (~2 MB).
• 3D interativo do Surface Book.
• Modo Jogo e Modo God, tudo reversível.
• ViVeTool incluído em tools/ViVeTool.",
                            )
                            .size(12.0)
                            .color(p.text_secondary),
                        )
                        .wrap(),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "Dados: {}   ·   Instalação: {}",
                            common_dir().display(),
                            install_dir().display()
                        ))
                        .size(11.0)
                        .color(p.text_muted),
                    );
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        if primary_button(
                            ui,
                            if self.installed {
                                "Reinstalar Guardião Nativo"
                            } else {
                                "Instalar Guardião Nativo"
                            },
                            p,
                        )
                        .clicked()
                        {
                            if !self.is_admin {
                                let _ = surfaceapp_core::relaunch_as_admin(Some("--install"));
                            } else {
                                self.spawn_action("Instalando SurfaceApp...", || {
                                    install::install_all(|_| {})
                                });
                            }
                        }
                        if danger_button(ui, "Desinstalar e restaurar tudo", p).clicked() {
                            if !self.is_admin {
                                let _ = surfaceapp_core::relaunch_as_admin(Some("--uninstall"));
                            } else {
                                self.spawn_action("Desinstalando e restaurando tudo...", || {
                                    install::uninstall_all(|_| {})
                                });
                            }
                        }
                    });
                });
            }
        }
    }

    fn run_diag_cmd(&mut self, title: &str, exe: &'static str, args: &'static [&'static str]) {
        if self.tool_running {
            return;
        }
        self.tool_running = true;
        self.tool_title = title.to_string();
        self.tool_output = "Executando...".to_string();
        let title_owned = title.to_string();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let out = Command::new(exe)
                .args(args)
                .creation_flags(CREATE_NO_WINDOW)
                .output();
            let text = match out {
                Ok(o) => {
                    let so = String::from_utf8_lossy(&o.stdout);
                    let se = String::from_utf8_lossy(&o.stderr);
                    format!(
                        "Código de saída: {}\n{}{}",
                        o.status.code().unwrap_or(-1),
                        so,
                        se
                    )
                }
                Err(e) => format!("Falha ao executar {exe}: {e}"),
            };
            let _ = tx.send(BgMsg::ToolOutput {
                title: title_owned,
                output: text,
            });
        });
    }
}

fn slider_row(
    ui: &mut Ui,
    title: &str,
    desc: &str,
    val: &mut u64,
    range: std::ops::RangeInclusive<u64>,
    unit: &str,
    p: &Palette,
) -> bool {
    let mut changed = false;
    let left_w = (ui.available_width() - 210.0).max(140.0);
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(left_w, 0.0),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                ui.set_max_width(left_w);
                ui.label(egui::RichText::new(title).size(13.0).strong().color(p.text_primary));
                ui.add(
                    egui::Label::new(egui::RichText::new(desc).size(11.3).color(p.text_secondary))
                        .wrap(),
                );
            },
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut v = *val;
            if ui
                .add(egui::Slider::new(&mut v, range).suffix(format!(" {unit}")))
                .changed()
            {
                *val = v;
                changed = true;
            }
        });
    });
    ui.add_space(5.0);
    changed
}


fn vive_toggle_guard(
    is_admin: bool,
    vive_loading: bool,
    is_busy: bool,
) -> Result<(), (&'static str, bool)> {
    if !is_admin {
        Err((
            "Libere o modo Administrador na barra lateral para alterar recursos do Windows.",
            true,
        ))
    } else if vive_loading {
        Err(("Aguarde a leitura dos recursos do Windows terminar...", false))
    } else if is_busy {
        Err(("Aguarde a ação atual terminar...", false))
    } else {
        Ok(())
    }
}

fn vive_badge_spec(
    locked: bool,
    state: ViveState,
    native_on: bool,
    is_en: bool,
    p: &Palette,
) -> (&'static str, Color32, Color32) {
    if locked && state == ViveState::Disabled {
        ("Bloqueado pelo Windows", p.red, p.red_soft)
    } else if locked && state == ViveState::Enabled {
        ("Fixo no Windows", p.green, p.green_soft)
    } else if locked {
        ("Bloqueado pelo Windows", p.red, p.red_soft)
    } else if native_on {
        ("Ativo no Windows", p.green, p.green_soft)
    } else if is_en {
        ("Ativado", p.accent, p.accent_soft)
    } else {
        ("Padrão", p.text_muted, p.bg_elevated)
    }
}

fn alt_p_badge_spec(enabled: bool, hook_installed: bool, p: &Palette) -> (&'static str, Color32, Color32) {
    if !enabled {
        ("Desligado", p.text_muted, p.bg_elevated)
    } else if !hook_installed {
        ("Iniciando", p.amber, p.amber_soft)
    } else {
        ("Ativo", p.green, p.green_soft)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_p_badge_reflects_toggle_and_hook_states() {
        let p = Palette::from_dark(false);
        assert_eq!(alt_p_badge_spec(false, true, &p).0, "Desligado");
        assert_eq!(alt_p_badge_spec(false, false, &p).0, "Desligado");
        assert_eq!(alt_p_badge_spec(true, false, &p).0, "Iniciando");
        assert_eq!(alt_p_badge_spec(true, true, &p).0, "Ativo");
    }

    #[test]
    fn vive_badge_uses_plain_portuguese_labels() {
        let p = Palette::from_dark(true);
        assert_eq!(
            vive_badge_spec(true, ViveState::Disabled, false, false, &p).0,
            "Bloqueado pelo Windows"
        );
        assert_eq!(
            vive_badge_spec(true, ViveState::Default, false, false, &p).0,
            "Bloqueado pelo Windows"
        );
        assert_eq!(
            vive_badge_spec(true, ViveState::Enabled, true, true, &p).0,
            "Fixo no Windows"
        );
        assert_eq!(
            vive_badge_spec(false, ViveState::Enabled, true, true, &p).0,
            "Ativo no Windows"
        );
        assert_eq!(
            vive_badge_spec(false, ViveState::Enabled, false, true, &p).0,
            "Ativado"
        );
        assert_eq!(
            vive_badge_spec(false, ViveState::Default, false, false, &p).0,
            "Padrão"
        );
        assert_eq!(
            vive_badge_spec(false, ViveState::Disabled, false, false, &p).0,
            "Padrão"
        );
    }

    #[test]
    fn vive_toggle_guard_blocks_unprivileged_loading_and_busy_states() {
        assert_eq!(vive_toggle_guard(false, false, false).unwrap_err().1, true);
        assert_eq!(vive_toggle_guard(false, true, true).unwrap_err().1, true);
        assert_eq!(vive_toggle_guard(true, true, false).unwrap_err().1, false);
        assert_eq!(vive_toggle_guard(true, false, true).unwrap_err().1, false);
        assert!(vive_toggle_guard(true, false, false).is_ok());
    }
}
