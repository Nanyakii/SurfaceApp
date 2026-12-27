#![windows_subsystem = "windows"]

//! Ultra-lightweight 100% Native Windows GTX Guardian Daemon (`surfaceapp-guardian.exe`).
//! - Zero GUI / OpenGL / egui / fonts / PowerShell / WMI dependencies.
//! - Target footprint: ~1.5 - 3 MB Working Set, < 1.5 MB Private Bytes, 0.0% idle CPU.
//! - Instant event-driven SurfaceDTX detection via `SetWinEventHook(EVENT_OBJECT_SHOW)`
//!   + `MsgWaitForMultipleObjectsEx` kernel sleep.
//! - Native `CM_Disable_DevNode` / `CM_Enable_DevNode` (~50-200 ms vs 8,000 ms PowerShell).
//! - Native Battery IOCTL (< 1 ms vs 3,100 ms PowerShell).
//! - Native COM `IUIAutomation` for WPF popup text inspection.

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use surfaceapp_core::config::{unix_now_secs, Config, GuardianStatus, PersistentState};
use surfaceapp_core::display::GameResWatcherHandle;
use surfaceapp_core::gtx::{GtxInfo, GtxState};
use surfaceapp_core::{battery, dtx, gpu_prefs, gtx, log, power, proc_mem, to_wide, APP_VERSION};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HWND,
};
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW, TranslateMessage,
    EVENT_OBJECT_SHOW, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, WINEVENT_OUTOFCONTEXT,
};

static WINDOW_EVENT_HINT: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn win_event_cb(
    _hook: *mut core::ffi::c_void,
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    // OBJID_WINDOW == 0 -> top-level window shown
    if id_object == 0 && !hwnd.is_null() {
        WINDOW_EVENT_HINT.store(true, Ordering::Relaxed);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(|s| s.as_str()).unwrap_or("--guardian");

    match mode {
        "--boot-fix" => run_boot_fix(),
        "--clear-flag" => run_clear_flag(),
        "--bench" => run_bench(),
        _ => run_guardian(),
    }
}

fn run_boot_fix() {
    let mut st = PersistentState::load();
    let info = gtx::detect_gtx(if st.gtx_id.is_empty() {
        None
    } else {
        Some(&st.gtx_id)
    });
    if !info.instance_id.is_empty() && st.gtx_id != info.instance_id {
        st.gtx_id = info.instance_id.clone();
        st.save();
    }

    match info.state {
        GtxState::Detached => {
            log::append("BOOT", "GTX não está conectada (tela solta ou sem GPU dedicada).");
        }
        GtxState::Active => {
            log::append("BOOT", "GTX já estava ativa.");
        }
        GtxState::Disabled | GtxState::Problem(_) => {
            if !info.instance_id.is_empty() {
                let _ = gtx::clear_config_flags_direct(&info.instance_id);
                match gtx::enable_gtx(&info.instance_id) {
                    Ok(ms) => {
                        log::append("BOOT", &format!("GTX estava desativada: reativada nativamente em {ms} ms."));
                    }
                    Err(e) => {
                        log::append("BOOT", &format!("Falha ao reativar GTX no boot: {e}"));
                    }
                }
            }
        }
    }
}

fn run_clear_flag() {
    let st = PersistentState::load();
    if st.gtx_id.is_empty() {
        log::append("LIMPAR", "Sem id da GTX salvo.");
        return;
    }
    let info = gtx::query_gtx_by_id(&st.gtx_id);
    if info.state != GtxState::Detached {
        log::append("LIMPAR", "GTX está conectada: não limpei a marca.");
        return;
    }
    match gtx::clear_config_flags_direct(&st.gtx_id) {
        Ok(msg) => log::append("LIMPAR", &format!("ConfigFlags limpo: {msg}")),
        Err(e) => log::append("LIMPAR", &format!("Falha ao limpar ConfigFlags: {e}")),
    }
}

/// Non-destructive self-benchmark writing a concise report to `%TEMP%\surfaceapp-bench.txt`.
fn run_bench() {
    let t_gtx = Instant::now();
    let gi = gtx::detect_gtx(None);
    let ms_gtx = t_gtx.elapsed().as_secs_f64() * 1000.0;

    let t_bat = Instant::now();
    let bat = battery::read_batteries();
    let ms_bat = t_bat.elapsed().as_secs_f64() * 1000.0;

    let t_pwr = Instant::now();
    let pwr = power::read_power_snapshot();
    let ms_pwr = t_pwr.elapsed().as_secs_f64() * 1000.0;

    let t_cpu = Instant::now();
    let cpu = power::read_cpu_clocks();
    let ms_cpu = t_cpu.elapsed().as_secs_f64() * 1000.0;

    let t_pop = Instant::now();
    let pop = dtx::find_visible_popup("SurfaceDTX", false);
    let ms_pop = t_pop.elapsed().as_secs_f64() * 1000.0;

    let mem_before = proc_mem::current_process_memory();
    proc_mem::trim_working_set();
    std::thread::sleep(Duration::from_millis(50));
    let mem_after = proc_mem::current_process_memory();

    let gtx_d0 = if !gi.instance_id.is_empty() {
        gtx::query_device_d0(&gi.instance_id)
    } else {
        None
    };

    let report = format!(
        "=== SurfaceApp Guardian v{APP_VERSION} Native Benchmark ===\n\
         GTX detect (cfgmgr32):     {ms_gtx:.2} ms -> {} ({}) D0={gtx_d0:?}\n\
         Battery IOCTL (SetupDi):   {ms_bat:.2} ms -> AC={} total={}% tablet={:?} base={:?}\n\
         Power snapshot (powrprof): {ms_pwr:.2} ms -> scheme={} overlay={:?} turbo_capped_99={}\n\
         CPU clocks (NtPowerInfo):  {ms_cpu:.2} ms -> cur={}MHz nom={}MHz lim={}MHz throttled={}\n\
         Popup scan (EnumWindows):  {ms_pop:.2} ms -> visible={}\n\
         RAM before trim:           WorkingSet={} KB ({:.2} MB) | Private={} KB ({:.2} MB)\n\
         RAM after trim:            WorkingSet={} KB ({:.2} MB) | Private={} KB ({:.2} MB)\n",
        gi.friendly_name,
        gi.state.label(),
        bat.ac_online,
        bat.total_percent,
        bat.tablet_battery.as_ref().map(|b| (b.percent, b.voltage_mv)),
        bat.base_battery.as_ref().map(|b| (b.percent, b.voltage_mv)),
        pwr.active_scheme_guid,
        pwr.overlay_mode,
        pwr.turbo_capped_99,
        cpu.current_mhz,
        cpu.nominal_mhz,
        cpu.limit_mhz,
        cpu.is_throttled,
        pop.is_some(),
        mem_before.working_set_kb,
        mem_before.working_set_kb as f64 / 1024.0,
        mem_before.private_kb,
        mem_before.private_kb as f64 / 1024.0,
        mem_after.working_set_kb,
        mem_after.working_set_kb as f64 / 1024.0,
        mem_after.private_kb,
        mem_after.private_kb as f64 / 1024.0,
    );

    let out = std::env::temp_dir().join("surfaceapp-bench.txt");
    let _ = fs::write(&out, &report);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuardPhase {
    Monitoring,
    PopupOpen,
    DisabledWaitingDetach,
    Detached,
    Reattaching,
}

impl GuardPhase {
    fn label(self) -> &'static str {
        match self {
            GuardPhase::Monitoring => "Monitorando",
            GuardPhase::PopupOpen => "Janela do SurfaceDTX aberta",
            GuardPhase::DisabledWaitingDetach => "Preparando o soltar",
            GuardPhase::Detached => "Tela solta",
            GuardPhase::Reattaching => "Reconectando GTX",
        }
    }
}

fn run_guardian() {
    // Single-instance named mutex (also treat ERROR_ACCESS_DENIED as already owned by elevated instance)
    let mutex_name = to_wide(r"Global\SurfaceAppGuardian");
    let hmutex = unsafe { CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr()) };
    let last_err = unsafe { GetLastError() };
    if (hmutex.is_null() && last_err == ERROR_ACCESS_DENIED)
        || (!hmutex.is_null() && last_err == ERROR_ALREADY_EXISTS)
    {
        if !hmutex.is_null() {
            unsafe { CloseHandle(hmutex) };
        }
        return;
    }

    let mut cfg = Config::load();
    let mut cfg_mtime = Config::latest_mtime();
    let mut pstate = PersistentState::load();

    // Per-game automatic screen resolution watcher (coordinated via OS mutex with GUI)
    let res_watcher =
        GameResWatcherHandle::start(cfg.game_res_auto_enabled, cfg.game_resolutions.clone());

    let mut gtx_info = gtx::detect_gtx(if pstate.gtx_id.is_empty() {
        None
    } else {
        Some(&pstate.gtx_id)
    });
    if !gtx_info.instance_id.is_empty() && pstate.gtx_id != gtx_info.instance_id {
        pstate.gtx_id = gtx_info.instance_id.clone();
        pstate.save();
    }

    log::append(
        "GUARDIAO",
        &format!(
            "Guardião nativo v{APP_VERSION} iniciado (janela='{}', espera={}s, ignorar encaixe={}s, estabilidade={}s, bat_min={}%, gtx={})",
            cfg.janela,
            cfg.graca_segundos,
            cfg.ignorar_apos_reconexao_seg,
            cfg.estabilidade_seg,
            cfg.bateria_minima_tela_pct,
            gtx_info.state.label()
        ),
    );

    let mut last_event = "Guardião nativo iniciado.".to_string();
    let mut last_action_ms: Option<u64> = None;

    // Recover if GTX was left disabled before start
    if gtx_info.state == GtxState::Disabled && !gtx_info.instance_id.is_empty() {
        match gtx::enable_gtx(&gtx_info.instance_id) {
            Ok(ms) => {
                last_action_ms = Some(ms);
                last_event = format!("GTX estava desativada ao iniciar: reativada em {ms} ms.");
                log::append("GUARDIAO", &last_event);
                gtx_info = gtx::query_gtx_by_id(&gtx_info.instance_id);
            }
            Err(e) => {
                last_event = format!("GTX desativada ao iniciar e falha ao reativar: {e}");
                log::append("GUARDIAO", &last_event);
            }
        }
    }

    // Scope WinEventHook strictly to SurfaceDTX.exe PID (avoids cross-process wakeups!)
    let mut hooked_dtx_pid: Option<u32> = None;
    let mut hook: HWINEVENTHOOK = std::ptr::null_mut();
    let mut last_pid_scan: Option<Instant> = None;

    let mut phase = if gtx_info.state == GtxState::Detached {
        GuardPhase::Detached
    } else {
        GuardPhase::Monitoring
    };
    let mut disabled_by_us = false;
    let mut popup_was_visible = false;
    let mut disabled_at: Option<Instant> = None;
    let mut reattached_seen_at: Option<Instant> = None;
    let mut last_reconnect_done_at: Option<Instant> = None;
    let mut reenable_failures: u32 = 0;
    let mut next_reenable_retry_at: Option<Instant> = None;
    let mut grace_reenable_failures: u32 = 0;
    let mut next_grace_retry_at: Option<Instant> = None;

    let mut last_cfg_check = Instant::now();
    let mut last_gtx_check: Option<Instant> = None;
    let mut last_popup_poll: Option<Instant> = None;
    let mut last_safety_check = Instant::now();
    let mut last_gpu_scan = Instant::now();
    let gpu_scan_in_flight = Arc::new(AtomicBool::new(false));
    let mut last_status_write: Option<Instant> = None;
    let mut last_trim = Instant::now();

    // Trim unused pages right after init so RAM starts ultra-low (~1.5-2.5 MB!)
    proc_mem::trim_working_set();

    let pid = unsafe { GetCurrentProcessId() };

    loop {
        let now_pre = Instant::now();
        // Refresh SurfaceDTX.exe PID every 3s and keep WinEventHook scoped to it
        if last_pid_scan.map_or(true, |t| now_pre.duration_since(t) >= Duration::from_secs(3)) {
            last_pid_scan = Some(now_pre);
            let cur_dtx_pid = dtx::find_process_pid("surfacedtx.exe");
            if cur_dtx_pid != hooked_dtx_pid {
                unsafe {
                    if !hook.is_null() {
                        UnhookWinEvent(hook);
                        hook = std::ptr::null_mut();
                    }
                    if let Some(dpid) = cur_dtx_pid {
                        hook = SetWinEventHook(
                            EVENT_OBJECT_SHOW,
                            EVENT_OBJECT_SHOW,
                            std::ptr::null_mut(),
                            Some(win_event_cb),
                            dpid,
                            0,
                            WINEVENT_OUTOFCONTEXT,
                        );
                    }
                }
                hooked_dtx_pid = cur_dtx_pid;
            }
        }

        // Pump Win32 messages for SetWinEventHook & sleep in kernel (0% CPU!)
        let wait_ms = if phase == GuardPhase::Monitoring && hooked_dtx_pid.is_some() {
            1000
        } else if phase == GuardPhase::Monitoring {
            2000
        } else {
            500
        };
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            MsgWaitForMultipleObjectsEx(0, std::ptr::null(), wait_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let woke_by_event = WINDOW_EVENT_HINT.swap(false, Ordering::Relaxed);
        let now = Instant::now();
        let mut state_changed = false;

        // 1. Hot-reload config.json if modified (checked every 2s across ProgramData & user fallback)
        if now.duration_since(last_cfg_check) >= Duration::from_secs(2) {
            last_cfg_check = now;
            let mt = Config::latest_mtime();
            if mt != cfg_mtime {
                cfg_mtime = mt;
                let new_cfg = Config::load();
                if new_cfg != cfg {
                    let res_changed = new_cfg.game_res_auto_enabled != cfg.game_res_auto_enabled
                        || new_cfg.game_resolutions != cfg.game_resolutions;
                    let relevant = guardian_relevant_changed(&cfg, &new_cfg);
                    cfg = new_cfg;
                    if res_changed {
                        res_watcher.update_config(
                            cfg.game_res_auto_enabled,
                            cfg.game_resolutions.clone(),
                        );
                    }
                    if relevant {
                        log::append("GUARDIAO", "Configuração recarregada.");
                        state_changed = true;
                    }
                }
            }
        }

        // 2. Query GTX state via cached cfgmgr32 (throttled to >= 1s while Monitoring)
        let gtx_due = phase != GuardPhase::Monitoring
            || woke_by_event
            || last_gtx_check.map_or(true, |t| now.duration_since(t) >= Duration::from_secs(1));
        if gtx_due {
            last_gtx_check = Some(now);
            let prev_state = gtx_info.state.clone();
            gtx_info = if !pstate.gtx_id.is_empty() {
                gtx::query_gtx_by_id(&pstate.gtx_id)
            } else {
                gtx::detect_gtx(None)
            };
            if !gtx_info.instance_id.is_empty() && pstate.gtx_id != gtx_info.instance_id {
                pstate.gtx_id = gtx_info.instance_id.clone();
                pstate.save();
            }
            if gtx_info.state != prev_state {
                state_changed = true;
            }
        }

        // 3. Detect SurfaceDTX popup natively (event-driven + slow fallback poll; skip while Detached)
        let need_wpf_text = !cfg.exigir_texto.trim().is_empty() || cfg.diagnostico;
        let popup_poll_due = woke_by_event
            || popup_was_visible
            || (phase != GuardPhase::Monitoring && phase != GuardPhase::Detached)
            || last_popup_poll.map_or(true, |t| now.duration_since(t) >= Duration::from_secs(2));
        let popup = if popup_poll_due
            && (phase != GuardPhase::Detached || popup_was_visible)
            && (hooked_dtx_pid.is_some() || popup_was_visible || woke_by_event)
        {
            last_popup_poll = Some(now);
            dtx::find_visible_popup(&cfg.janela, false)
        } else {
            None
        };
        let popup_visible = popup.is_some();

        // Rising edge: SurfaceDTX popup just appeared!
        if popup_visible && !popup_was_visible {
            popup_was_visible = true;
            let full_popup = if need_wpf_text {
                dtx::find_visible_popup(&cfg.janela, true).or(popup)
            } else {
                popup
            };

            if let Some(p) = full_popup {
                let was_disabled = disabled_by_us;
                handle_popup_appeared(
                    &cfg,
                    &mut pstate,
                    &mut gtx_info,
                    &p,
                    &mut phase,
                    &mut disabled_by_us,
                    &mut disabled_at,
                    last_reconnect_done_at,
                    &mut last_event,
                    &mut last_action_ms,
                );
                if !was_disabled && disabled_by_us {
                    reenable_failures = 0;
                    next_reenable_retry_at = None;
                    grace_reenable_failures = 0;
                    next_grace_retry_at = None;
                }
                state_changed = true;
            }
        } else if !popup_visible && popup_was_visible {
            popup_was_visible = false;
            if phase == GuardPhase::PopupOpen {
                phase = GuardPhase::Monitoring;
                state_changed = true;
            }
            if cfg.diagnostico {
                log::append("GUARDIAO", "Janela do SurfaceDTX fechou.");
            }
        }

        // 4. State machine transitions for Detach / Reattach / Grace timeout
        if disabled_by_us {
            match gtx_info.state {
                GtxState::Detached => {
                    if phase != GuardPhase::Detached {
                        phase = GuardPhase::Detached;
                        reattached_seen_at = None;
                        reenable_failures = 0;
                        next_reenable_retry_at = None;
                        grace_reenable_failures = 0;
                        next_grace_retry_at = None;
                        last_event = "Tela solta (GTX desconectada).".to_string();
                        log::append("GUARDIAO", &last_event);
                        if cfg.limpar_flag_ao_soltar && !pstate.gtx_id.is_empty() {
                            match gtx::trigger_clear_flag_task(&pstate.gtx_id) {
                                Ok(m) => log::append("GUARDIAO", &format!("Limpar marca: {m}")),
                                Err(e) => log::append("GUARDIAO", &format!("Limpar marca falhou: {e}")),
                            }
                        }
                        state_changed = true;
                    }
                }
                GtxState::Disabled => {
                    if phase == GuardPhase::Detached || phase == GuardPhase::Reattaching {
                        // GTX just reconnected on the Surface Connect pins!
                        phase = GuardPhase::Reattaching;
                        let first_seen = *reattached_seen_at.get_or_insert(now);
                        if now.duration_since(first_seen) >= Duration::from_secs(cfg.estabilidade_seg) {
                            let retry_ready =
                                next_reenable_retry_at.map_or(true, |t| now >= t);
                            if reenable_failures < 10 && retry_ready {
                                match gtx::enable_gtx(&pstate.gtx_id) {
                                    Ok(ms) => {
                                        disabled_by_us = false;
                                        disabled_at = None;
                                        reattached_seen_at = None;
                                        reenable_failures = 0;
                                        next_reenable_retry_at = None;
                                        grace_reenable_failures = 0;
                                        next_grace_retry_at = None;
                                        last_reconnect_done_at = Some(now);
                                        phase = GuardPhase::Monitoring;
                                        last_action_ms = Some(ms);
                                        pstate.last_enable_ms = Some(ms);
                                        pstate.save();
                                        last_event = format!("GTX reativada nativamente (tela reconectada) em {ms} ms.");
                                        log::append("GUARDIAO", &last_event);
                                        state_changed = true;
                                    }
                                    Err(e) => {
                                        reenable_failures += 1;
                                        let backoff_s = (1u64 << reenable_failures.min(5)).min(30);
                                        next_reenable_retry_at = Some(now + Duration::from_secs(backoff_s));
                                        log::append("GUARDIAO", &format!("Tentativa {reenable_failures}/10 reativar GTX falhou: {e} (próxima em {backoff_s}s)"));
                                        if reenable_failures >= 10 {
                                            disabled_by_us = false;
                                            reenable_failures = 0;
                                            next_reenable_retry_at = None;
                                            grace_reenable_failures = 0;
                                            next_grace_retry_at = None;
                                            phase = GuardPhase::Monitoring;
                                            last_event = "Desisti de reativar após 10 falhas. Use 'Reativar GTX agora'.".to_string();
                                            log::append("GUARDIAO", &last_event);
                                            state_changed = true;
                                        }
                                    }
                                }
                            }
                        }
                    } else if let Some(t_dis) = disabled_at {
                        // Detach cancelled or took too long -> re-enable GTX after grace window (with backoff/limit)
                        let grace_ready = next_grace_retry_at.map_or(true, |t| now >= t);
                        if !popup_visible
                            && grace_ready
                            && grace_reenable_failures < 10
                            && now.duration_since(t_dis) >= Duration::from_secs(cfg.graca_segundos)
                        {
                            match gtx::enable_gtx(&pstate.gtx_id) {
                                Ok(ms) => {
                                    disabled_by_us = false;
                                    disabled_at = None;
                                    grace_reenable_failures = 0;
                                    next_grace_retry_at = None;
                                    phase = GuardPhase::Monitoring;
                                    last_action_ms = Some(ms);
                                    pstate.last_enable_ms = Some(ms);
                                    pstate.save();
                                    last_event = format!("GTX reativada em {ms} ms (soltar cancelado ou demorou).");
                                    log::append("GUARDIAO", &last_event);
                                    state_changed = true;
                                }
                                Err(e) => {
                                    grace_reenable_failures += 1;
                                    let backoff_s = (1u64 << grace_reenable_failures.min(5)).min(30);
                                    next_grace_retry_at = Some(now + Duration::from_secs(backoff_s));
                                    log::append("GUARDIAO", &format!("Falha {grace_reenable_failures}/10 ao reativar após espera: {e} (próxima em {backoff_s}s)"));
                                    if grace_reenable_failures >= 10 {
                                        disabled_by_us = false;
                                        disabled_at = None;
                                        reenable_failures = 0;
                                        next_reenable_retry_at = None;
                                        grace_reenable_failures = 0;
                                        next_grace_retry_at = None;
                                        phase = GuardPhase::Monitoring;
                                        last_event = "Desisti de reativar após espera (10 falhas). Use 'Reativar GTX agora'.".to_string();
                                        log::append("GUARDIAO", &last_event);
                                        state_changed = true;
                                    }
                                }
                            }
                        }
                    }
                }
                GtxState::Active => {
                    // GTX came back already active (e.g. thanks to ConfigFlags -> 0!)
                    disabled_by_us = false;
                    disabled_at = None;
                    reattached_seen_at = None;
                    reenable_failures = 0;
                    next_reenable_retry_at = None;
                    grace_reenable_failures = 0;
                    next_grace_retry_at = None;
                    last_reconnect_done_at = Some(now);
                    phase = GuardPhase::Monitoring;
                    last_event = "GTX voltou já ativa automaticamente.".to_string();
                    log::append("GUARDIAO", &last_event);
                    state_changed = true;
                }
                GtxState::Problem(code) => {
                    disabled_by_us = false;
                    disabled_at = None;
                    reenable_failures = 0;
                    next_reenable_retry_at = None;
                    grace_reenable_failures = 0;
                    next_grace_retry_at = None;
                    phase = GuardPhase::Monitoring;
                    last_event = format!("GTX voltou com problema ({code}).");
                    log::append("GUARDIAO", &last_event);
                    state_changed = true;
                }
            }
        } else {
            // Normal monitoring mode: track dock/detach cleanly
            if gtx_info.state == GtxState::Detached {
                if phase != GuardPhase::Detached {
                    phase = GuardPhase::Detached;
                    last_event = "Tela solta (GTX desconectada).".to_string();
                    log::append("GUARDIAO", &last_event);
                    state_changed = true;
                }
            } else if phase == GuardPhase::Detached {
                phase = GuardPhase::Monitoring;
                last_reconnect_done_at = Some(now);
                last_event = "GTX voltou (tela encaixada).".to_string();
                log::append("GUARDIAO", &last_event);
                state_changed = true;
            }

            // Periodic safety net (every 30s): recover unexpectedly disabled GTX
            if now.duration_since(last_safety_check) >= Duration::from_secs(30) {
                last_safety_check = now;
                if gtx_info.state == GtxState::Disabled && !popup_visible && !pstate.gtx_id.is_empty() {
                    if let Ok(ms) = gtx::enable_gtx(&pstate.gtx_id) {
                        last_action_ms = Some(ms);
                        last_event = format!("GTX reativada em {ms} ms (checagem periódica).");
                        log::append("GUARDIAO", &last_event);
                        state_changed = true;
                    }
                }
            }
        }

        // 5. Periodic GPU preference maintenance in background thread (never blocks DTX detection!)
        let gpu_every = Duration::from_secs(cfg.gpu_intervalo_min.max(1) * 60);
        if now.duration_since(last_gpu_scan) >= gpu_every
            && !gpu_scan_in_flight.swap(true, Ordering::AcqRel)
        {
            last_gpu_scan = now;
            let cfg_bg = cfg.clone();
            let flag = Arc::clone(&gpu_scan_in_flight);
            if std::thread::Builder::new()
                .name("surfaceapp-gpuprefs".to_string())
                .spawn(move || {
                    let _ = gpu_prefs::scan_and_apply(&cfg_bg);
                    flag.store(false, Ordering::Release);
                })
                .is_err()
            {
                gpu_scan_in_flight.store(false, Ordering::Release);
            }
        }

        // 6. Periodic working-set trim (every 60s when idle) to keep RAM at absolute minimum
        if phase == GuardPhase::Monitoring && now.duration_since(last_trim) >= Duration::from_secs(60) {
            last_trim = now;
            proc_mem::trim_working_set();
        }

        // 7. Write lightweight status.json only on state change or every 30s heartbeat
        if state_changed
            || last_status_write.map_or(true, |t| now.duration_since(t) >= Duration::from_secs(30))
        {
            last_status_write = Some(now);
            let mem = proc_mem::current_process_memory();
            let status = GuardianStatus {
                pid,
                versao: APP_VERSION.to_string(),
                atualizado_epoch_s: unix_now_secs(),
                situacao: phase.label().to_string(),
                gtx: gtx_info.state.label(),
                desativada_por_nos: disabled_by_us,
                ultimo_evento: last_event.clone(),
                ultimo_tempo_acao_ms: last_action_ms,
                ram_kb: mem.working_set_kb,
                ram_privada_kb: mem.private_kb,
                motor: "API Nativa (CfgMgr32 + IOCTL + UIA)".to_string(),
            };
            status.save();
        }
    }

    #[allow(unreachable_code)]
    unsafe {
        if !hook.is_null() {
            UnhookWinEvent(hook);
        }
        if !hmutex.is_null() {
            CloseHandle(hmutex);
        }
    }
}

fn guardian_relevant_changed(old: &Config, new: &Config) -> bool {
    old.janela != new.janela
        || old.graca_segundos != new.graca_segundos
        || old.ignorar_apos_reconexao_seg != new.ignorar_apos_reconexao_seg
        || old.estabilidade_seg != new.estabilidade_seg
        || old.limpar_flag_ao_soltar != new.limpar_flag_ao_soltar
        || old.exigir_texto != new.exigir_texto
        || old.bateria_minima_tela_pct != new.bateria_minima_tela_pct
        || old.plano_b != new.plano_b
        || old.diagnostico != new.diagnostico
        || old.gpu_modo_tudo != new.gpu_modo_tudo
        || old.gpu_intervalo_min != new.gpu_intervalo_min
        || old.gpu_excecoes != new.gpu_excecoes
        || old.game_res_auto_enabled != new.game_res_auto_enabled
        || old.game_resolutions != new.game_resolutions
}

#[allow(clippy::too_many_arguments)]
fn handle_popup_appeared(
    cfg: &Config,
    pstate: &mut PersistentState,
    gtx_info: &mut GtxInfo,
    popup: &dtx::PopupInfo,
    phase: &mut GuardPhase,
    disabled_by_us: &mut bool,
    disabled_at: &mut Option<Instant>,
    last_reconnect_done_at: Option<Instant>,
    last_event: &mut String,
    last_action_ms: &mut Option<u64>,
) {
    let bat = battery::read_batteries();
    let idle = dtx::idle_seconds();
    let bat_summary: String = bat
        .batteries
        .iter()
        .map(|b| format!("{}%@{}", b.percent, b.voltage_mv))
        .collect::<Vec<_>>()
        .join(", ");

    let mut reject_reason: Option<String> = None;

    if !popup.exe_name.eq_ignore_ascii_case("surfacedtx.exe") {
        log::append(
            "GUARDIAO",
            &format!(
                "Ignorado popup de processo não-SurfaceDTX: exe='{}' pid={} titulo='{}'",
                popup.exe_name, popup.pid, popup.title
            ),
        );
        return;
    }

    if gtx_info.state == GtxState::Detached || pstate.gtx_id.is_empty() {
        reject_reason = Some("sem a GTX conectada".to_string());
    } else if let Some(t_rec) = last_reconnect_done_at {
        let elapsed = t_rec.elapsed().as_secs();
        if elapsed < cfg.ignorar_apos_reconexao_seg {
            reject_reason = Some(format!("aviso de encaixe ({elapsed}s depois da GTX voltar)"));
        }
    }

    if reject_reason.is_none() && cfg.bateria_minima_tela_pct > 0 {
        if let Some(tb) = &bat.tablet_battery {
            if tb.percent < cfg.bateria_minima_tela_pct {
                reject_reason = Some(format!(
                    "bateria da tela em {}% (mínimo configurado: {}%)",
                    tb.percent, cfg.bateria_minima_tela_pct
                ));
            }
        }
    }

    if reject_reason.is_none() && !cfg.exigir_texto.trim().is_empty() {
        let text_low = popup.full_text.to_ascii_lowercase();
        let matched = cfg
            .exigir_texto
            .split('|')
            .map(|w| w.trim().to_ascii_lowercase())
            .filter(|w| !w.is_empty())
            .any(|w| text_low.contains(&w));
        if !matched {
            reject_reason = Some("texto do aviso não bate com o filtro configurado".to_string());
        }
    }

    let decision = match &reject_reason {
        Some(r) => format!("IGNORADA: {r}"),
        None => "PEDIDO DE SOLTAR".to_string(),
    };

    if cfg.diagnostico || reject_reason.is_some() {
        log::append(
            "GUARDIAO",
            &format!(
                "Janela apareceu: classe={} tamanho={}x{} pos={},{} | inativo={}s | baterias=[{}] | texto='{}' -> {}",
                popup.class_name,
                popup.width,
                popup.height,
                popup.x,
                popup.y,
                idle,
                bat_summary,
                popup.full_text,
                decision
            ),
        );
    }

    if reject_reason.is_some() {
        *phase = GuardPhase::PopupOpen;
        return;
    }

    // Native GTX disable (~50-150 ms!)
    match gtx::disable_gtx(&pstate.gtx_id) {
        Ok(ms) => {
            *disabled_by_us = true;
            *disabled_at = Some(Instant::now());
            *phase = GuardPhase::DisabledWaitingDetach;
            *last_action_ms = Some(ms);
            pstate.last_disable_ms = Some(ms);
            pstate.save();
            *last_event = format!("GTX desativada nativamente em {ms} ms.");
            log::append("GUARDIAO", last_event);
        }
        Err(e) => {
            log::append(
                "GUARDIAO",
                &format!("Falha ao desativar GTX ({e}). Plano B nativo: fechando processos que seguram a GPU."),
            );
            let killed = dtx::kill_processes_by_names(&cfg.plano_b);
            if !killed.is_empty() {
                log::append("GUARDIAO", &format!("Plano B fechou: {}", killed.join(", ")));
            }
            // Retry native disable immediately after Plano B
            match gtx::disable_gtx(&pstate.gtx_id) {
                Ok(ms) => {
                    *disabled_by_us = true;
                    *disabled_at = Some(Instant::now());
                    *phase = GuardPhase::DisabledWaitingDetach;
                    *last_action_ms = Some(ms);
                    pstate.last_disable_ms = Some(ms);
                    pstate.save();
                    *last_event = format!("GTX desativada após Plano B em {ms} ms.");
                    log::append("GUARDIAO", last_event);
                }
                Err(e2) => {
                    *last_event = format!("Falha ao desativar GTX mesmo após Plano B: {e2}");
                    log::append("GUARDIAO", last_event);
                }
            }
        }
    }

    *gtx_info = gtx::query_gtx_by_id(&pstate.gtx_id);
}
