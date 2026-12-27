use std::collections::BTreeSet;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use surfaceapp_core::config::Config;
use surfaceapp_core::screen_off::{
    hotkey_label, macro_134_sequence, sanitize_hotkey_vk, sanitize_macro_trigger_vk,
    sanitize_save_pos_vk, save_pos_key_label, AutomationSettings, HOTKEY_KEYS,
    ScreenAutomationHandle, DEFAULT_SAVE_POS_VK,
};
use surfaceapp_core::{battery, gaming, god, gpu_prefs, gtx, power};

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn test_lock() -> MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
fn test_config_v030_backwards_compatibility() {
    let legacy_json = r#"{
      "janela": "SurfaceDTX",
      "graca_segundos": 12,
      "ignorar_apos_reconexao_seg": 15,
      "estabilidade_seg": 2,
      "limpar_flag_ao_soltar": true,
      "exigir_texto": "",
      "bateria_minima_tela_pct": 12,
      "plano_b": ["StartMenuExperienceHost", "msedgewebview2"],
      "diagnostico": true,
      "gpu_modo_tudo": false,
      "gpu_intervalo_min": 10,
      "gpu_excecoes": [],
      "power_originais": { "max100": [99, 100] },
      "vive_ativados": [60716524],
      "reiniciar_pendente": true,
      "tema_escuro": true
    }"#;

    let cfg: Config = serde_json::from_str(legacy_json).expect("v0.3.0 config must deserialize");
    assert_eq!(cfg.janela, "SurfaceDTX");
    assert!(!cfg.gpu_modo_tudo, "Modo Tudo na GTX must stay OFF by default");
    assert!(!cfg.cool_mode_active);
    assert!(cfg.cool_backup_dc.is_empty());
    assert!(cfg.hotkey_alt_p_enabled);
    assert!(!cfg.screen_off_physical_panel);
    assert!(!cfg.game_automation_enabled);
    assert!(!cfg.macro_134_enabled);
    assert_eq!(cfg.macro_134_last_key, 4, "sequencia padrao 3->4->1");
    assert_eq!(cfg.game_save_pos_vk, 0x7C, "tecla de marcar posicao padrao F13");
    assert_eq!(cfg.click_cursor_interval_ms, 50);
    assert_eq!(cfg.click_pos_interval_ms, 60_000);
}

#[test]
fn test_config_defaults_and_temp_save_load() {
    let _test_lock = test_lock();
    let tmp = std::env::temp_dir().join(format!(
        "surfaceapp-test-cfg-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::set_var("SURFACEAPP_COMMON_DIR", &tmp);

    let def = Config::load();
    assert!(!def.gpu_modo_tudo);
    assert!(!def.cool_mode_active);
    assert!(def.tema_escuro);

    let mut modified = def.clone();
    modified.click_pos_interval_ms = 5_000;
    modified.hotkey_alt_p_enabled = false;
    modified.save().expect("save to temp dir must succeed");

    let reloaded = Config::load();
    assert_eq!(reloaded.click_pos_interval_ms, 5_000);
    assert!(!reloaded.hotkey_alt_p_enabled);

    std::fs::write(tmp.join("config.json"), "{ invalid json !!!").unwrap();
    let recovered = Config::load();
    assert_eq!(recovered.janela, "SurfaceDTX");
    assert!(!recovered.gpu_modo_tudo);

    let _ = std::fs::remove_dir_all(&tmp);
    std::env::remove_var("SURFACEAPP_COMMON_DIR");
}

#[test]
fn test_cool_mode_apply_and_exact_restore() {
    let _test_lock = test_lock();
    let tmp = std::env::temp_dir().join(format!(
        "surfaceapp-test-cool-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::set_var("SURFACEAPP_COMMON_DIR", &tmp);

    let before = power::read_power_snapshot();
    let orig_max100 = before.readings.iter().find(|r| r.id == "max100").and_then(|r| r.ac_value);
    let orig_boost = before.readings.iter().find(|r| r.id == "boost").and_then(|r| r.ac_value);
    let orig_cool = before.readings.iter().find(|r| r.id == "resfriamento").and_then(|r| r.ac_value);
    let orig_epp = before.readings.iter().find(|r| r.id == "epp").and_then(|r| r.ac_value);
    let orig_overlay = before.overlay_mode;

    let mut cfg = Config::default();

    let msg_on = power::set_cool_mode(true, &mut cfg).expect("set_cool_mode(true) must work");
    assert!(msg_on.contains("Esfriar"));
    assert!(cfg.cool_mode_active);
    assert!(!cfg.cool_backup_ac.is_empty());

    let during = power::read_power_snapshot();
    assert_eq!(
        during.readings.iter().find(|r| r.id == "max100").and_then(|r| r.ac_value),
        Some(99),
        "Cool mode must cap CPU max state to 99%"
    );
    assert_eq!(
        during.readings.iter().find(|r| r.id == "resfriamento").and_then(|r| r.ac_value),
        Some(1),
        "Cool mode must enforce Active Cooling"
    );
    assert_eq!(
        during.readings.iter().find(|r| r.id == "boost").and_then(|r| r.ac_value),
        Some(0),
        "Cool mode must disable processor boost"
    );
    assert_eq!(
        during.readings.iter().find(|r| r.id == "epp").and_then(|r| r.ac_value),
        Some(80),
        "Cool mode must set EPP = 80"
    );
    assert_eq!(
        during.overlay_mode,
        power::WinPowerMode::BestEfficiency,
        "Cool mode must switch overlay to BestEfficiency"
    );

    // Calling set_cool_mode(true) twice must NOT overwrite original backup
    let backup_before_double = cfg.cool_backup_ac.clone();
    let _ = power::set_cool_mode(true, &mut cfg).expect("idempotent cool mode on");
    assert_eq!(cfg.cool_backup_ac, backup_before_double);

    // Turn Cool Mode OFF -> must restore EXACT previous settings
    let msg_off = power::set_cool_mode(false, &mut cfg).expect("set_cool_mode(false) must work");
    assert!(msg_off.contains("desativado"));
    assert!(!cfg.cool_mode_active);
    assert!(cfg.cool_backup_ac.is_empty());

    let after = power::read_power_snapshot();
    assert_eq!(
        after.readings.iter().find(|r| r.id == "max100").and_then(|r| r.ac_value),
        orig_max100
    );
    assert_eq!(
        after.readings.iter().find(|r| r.id == "boost").and_then(|r| r.ac_value),
        orig_boost
    );
    assert_eq!(
        after.readings.iter().find(|r| r.id == "resfriamento").and_then(|r| r.ac_value),
        orig_cool
    );
    assert_eq!(
        after.readings.iter().find(|r| r.id == "epp").and_then(|r| r.ac_value),
        orig_epp
    );
    assert_eq!(after.overlay_mode, orig_overlay);

    let _ = std::fs::remove_dir_all(&tmp);
    std::env::remove_var("SURFACEAPP_COMMON_DIR");
}

#[test]
fn test_cool_mode_then_boost_does_not_poison_power_originais() {
    let _test_lock = test_lock();
    let tmp = std::env::temp_dir().join(format!(
        "surfaceapp-test-cool-boost-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::set_var("SURFACEAPP_COMMON_DIR", &tmp);

    let before = power::read_power_snapshot();
    let orig_max100 = before.readings.iter().find(|r| r.id == "max100").and_then(|r| r.ac_value);
    let orig_overlay = before.overlay_mode;

    let mut cfg = Config::default();

    power::set_cool_mode(true, &mut cfg).expect("cool mode on");
    assert!(cfg.cool_mode_active);

    power::apply_optimal_ac(&mut cfg).expect("apply_optimal_ac after cool mode");
    assert!(!cfg.cool_mode_active);

    if let Some(orig) = orig_max100 {
        if orig == 100 {
            let backed = cfg.power_originais.get("max100").map(|v| v[0]);
            assert_ne!(
                backed,
                Some(99),
                "apply_optimal_ac poisoned power_originais with Cool Mode's 99%!"
            );
        }
    }

    power::restore_all_power(&mut cfg).expect("restore_all_power");
    let _ = power::set_win_power_mode(orig_overlay);

    let after = power::read_power_snapshot();
    assert_eq!(
        after.readings.iter().find(|r| r.id == "max100").and_then(|r| r.ac_value),
        orig_max100
    );

    let _ = std::fs::remove_dir_all(&tmp);
    std::env::remove_var("SURFACEAPP_COMMON_DIR");
}

#[test]
fn test_gaming_and_god_definitions_and_snapshots() {
    let _test_lock = test_lock();
    let mut game_ids = BTreeSet::new();
    for def in gaming::GAME_TWEAKS {
        assert!(game_ids.insert(def.id), "duplicate gaming tweak id: {}", def.id);
    }
    let gsnap = gaming::read_gaming_snapshot();
    for id in &game_ids {
        assert!(gsnap.states.contains_key(*id), "missing gaming state for {id}");
    }
    let mut cfg = Config::default();
    assert!(gaming::set_tweak("nonexistent_id", true, &mut cfg).is_err());
    assert!(gaming::set_app_gpu_pref("   ", gaming::AppGpuPref::NvidiaGtx).is_err());

    let mut god_ids = BTreeSet::new();
    for def in god::GOD_TWEAKS {
        assert!(god_ids.insert(def.id), "duplicate god tweak id: {}", def.id);
    }
    let dsnap = god::read_god_snapshot();
    for id in &god_ids {
        assert!(dsnap.states.contains_key(*id), "missing god state for {id}");
    }
    assert!(god::set_tweak("nonexistent_id", true, &mut cfg).is_err());
}

#[test]
fn test_gaming_gpu_pref_preserves_other_directx_flags() {
    let _test_lock = test_lock();
    let dummy_exe = r"C:\SurfaceAppTestDummy\FakeGame.exe";
    let subkey = r"Software\Microsoft\DirectX\UserGpuPreferences";

    surfaceapp_core::reg::write_sz(
        surfaceapp_core::reg::Root::Hkcu,
        subkey,
        dummy_exe,
        "AutoHDREnable=0;SwapEffectUpgradeEnable=1;",
    )
    .expect("seed dummy gpu pref");

    gaming::set_app_gpu_pref(dummy_exe, gaming::AppGpuPref::NvidiaGtx)
        .expect("set NvidiaGtx");
    let after_gtx = surfaceapp_core::reg::read_sz(
        surfaceapp_core::reg::Root::Hkcu,
        subkey,
        dummy_exe,
    )
    .unwrap_or_default();
    assert!(after_gtx.contains("AutoHDREnable=0"));
    assert!(after_gtx.contains("SwapEffectUpgradeEnable=1"));
    assert!(after_gtx.contains("GpuPreference=2"));

    gaming::set_app_gpu_pref(dummy_exe, gaming::AppGpuPref::Auto).expect("set Auto");
    let after_auto = surfaceapp_core::reg::read_sz(
        surfaceapp_core::reg::Root::Hkcu,
        subkey,
        dummy_exe,
    )
    .unwrap_or_default();
    assert!(after_auto.contains("AutoHDREnable=0"));
    assert!(after_auto.contains("SwapEffectUpgradeEnable=1"));
    assert!(!after_auto.contains("GpuPreference="));

    let _ = surfaceapp_core::reg::delete_value(
        surfaceapp_core::reg::Root::Hkcu,
        subkey,
        dummy_exe,
    );
}

#[test]
fn test_gaming_scanner_filters_crash_handlers_and_installers() {
    let _test_lock = test_lock();
    let entries = gaming::list_game_gpu_entries();
    for e in &entries {
        let low = e.exe_path.to_ascii_lowercase();
        if e.pref == gaming::AppGpuPref::Auto {
            assert!(
                !low.contains("crs-handler.exe"),
                "scanner must not suggest crash reporter: {}",
                e.exe_path
            );
            assert!(
                !low.ends_with("\\installer.exe"),
                "scanner must not suggest installer.exe: {}",
                e.exe_path
            );
        }
    }
}

#[test]
fn test_screen_automation_lifecycle_and_safe_drop() {
    let _test_lock = test_lock();
    assert!(!AutomationSettings::default().physical_panel_off);
    let handle = ScreenAutomationHandle::start(AutomationSettings {
        hotkey_alt_p_enabled: true,
        physical_panel_off: true,
        game_auto_enabled: false,
        click_cursor_interval_ms: 0,
        click_pos_interval_ms: 5,
        click_right_button: false,
        silent_when_screen_off: false,
        macro_134_enabled: false,
        macro_134_interval_ms: 0,
        macro_134_last_key: 4,
        game_save_pos_vk: DEFAULT_SAVE_POS_VK,
        ..AutomationSettings::default()
    });

    std::thread::sleep(Duration::from_millis(120));
    let snap = handle.snapshot();
    assert!(!snap.screen_off, "screen must start ON");
    assert!(snap.hook_installed, "WH_KEYBOARD_LL hook should install on desktop session");
    assert!(!snap.game_auto_enabled);
    assert!(!snap.click_cursor_active);
    assert!(!snap.click_pos_active);
    assert!(!snap.macro_134_active);

    handle.update_settings(&AutomationSettings {
        hotkey_alt_p_enabled: false,
        physical_panel_off: false,
        game_auto_enabled: true,
        click_cursor_interval_ms: 100,
        click_pos_interval_ms: 10_000,
        click_right_button: true,
        silent_when_screen_off: true,
        macro_134_enabled: false,
        macro_134_interval_ms: 100,
        macro_134_last_key: 4,
        game_save_pos_vk: DEFAULT_SAVE_POS_VK,
        ..AutomationSettings::default()
    });
    handle.stop_all_macros();

    let snap2 = handle.snapshot();
    assert!(!snap2.hotkey_alt_p_enabled);
    assert!(snap2.game_auto_enabled);
    assert!(snap2.silent_when_screen_off);

    let t0 = Instant::now();
    drop(handle);
    assert!(
        t0.elapsed() < Duration::from_millis(1500),
        "ScreenAutomationHandle::drop hung for {:?}",
        t0.elapsed()
    );
}

#[test]
fn test_screen_off_enter_exit_and_brightness_restore() {
    let _test_lock = test_lock();
    let orig_bri = surfaceapp_core::screen_off::read_lcd_brightness_percent();
    let handle = ScreenAutomationHandle::start(AutomationSettings {
        hotkey_alt_p_enabled: true,
        physical_panel_off: false, // Pure-black overlay + real LCD brightness 0 -> restore
        game_auto_enabled: false,
        ..Default::default()
    });
    std::thread::sleep(Duration::from_millis(120));
    assert!(handle.snapshot().hook_installed);

    handle.enter_screen_off();
    std::thread::sleep(Duration::from_millis(380));
    let during = handle.snapshot();
    assert!(during.screen_off, "screen_off must become active");
    assert!(during.hook_installed, "hook must stay installed during screen_off");

    handle.wake_screen();
    std::thread::sleep(Duration::from_millis(420));
    let after = handle.snapshot();
    assert!(!after.screen_off, "screen_off must turn off on wake_screen");

    if let Some(orig) = orig_bri {
        let restored = surfaceapp_core::screen_off::read_lcd_brightness_percent();
        assert_eq!(
            restored,
            Some(orig.clamp(5, 100)),
            "LCD brightness must restore cleanly back to original level"
        );
    }

    let t0 = Instant::now();
    drop(handle);
    assert!(t0.elapsed() < Duration::from_millis(1500));
}

#[test]
fn test_native_hardware_sensors_smoke() {
    let cpu = power::read_cpu_clocks();
    assert!(cpu.logical_cores >= 1);
    let bat = battery::read_batteries();
    assert!(bat.total_percent <= 100);
    let gi = gtx::detect_gtx(None);
    assert!(!gi.friendly_name.is_empty());
    let _sum = gpu_prefs::summarize();
}

#[test]
fn test_lid_no_sleep_ac_roundtrip() {
    let _test_lock = test_lock();
    let tmp = std::env::temp_dir().join(format!(
        "surfaceapp-test-lid-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::set_var("SURFACEAPP_COMMON_DIR", &tmp);

    let orig = power::read_power_snapshot().no_sleep_lid_ac;
    let mut cfg = Config::default();

    power::set_no_sleep_lid_ac(true, &mut cfg).expect("enable lid no-sleep");
    assert!(power::read_power_snapshot().no_sleep_lid_ac);

    if !orig {
        power::set_no_sleep_lid_ac(false, &mut cfg).expect("restore lid action");
        assert!(!power::read_power_snapshot().no_sleep_lid_ac);
    }

    let _ = std::fs::remove_dir_all(&tmp);
    std::env::remove_var("SURFACEAPP_COMMON_DIR");
}

#[test]
fn test_god_fast_menus_roundtrip_exact_restore() {
    let _test_lock = test_lock();
    let tmp = std::env::temp_dir().join(format!(
        "surfaceapp-test-god-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::set_var("SURFACEAPP_COMMON_DIR", &tmp);

    let orig_val = surfaceapp_core::reg::read_sz(
        surfaceapp_core::reg::Root::Hkcu,
        r"Control Panel\Desktop",
        "MenuShowDelay",
    );
    let mut cfg = Config::default();

    god::set_tweak("fast_menus", true, &mut cfg).expect("enable fast_menus");
    assert!(god::is_tweak_active("fast_menus"));

    god::set_tweak("fast_menus", false, &mut cfg).expect("disable fast_menus");
    assert!(!god::is_tweak_active("fast_menus"));

    if let Some(v) = orig_val {
        let _ = surfaceapp_core::reg::write_sz(
            surfaceapp_core::reg::Root::Hkcu,
            r"Control Panel\Desktop",
            "MenuShowDelay",
            &v,
        );
    }

    let _ = std::fs::remove_dir_all(&tmp);
    std::env::remove_var("SURFACEAPP_COMMON_DIR");
}

#[test]
fn test_god_backup_restores_custom_menu_delay() {
    let _test_lock = test_lock();
    let tmp = std::env::temp_dir().join(format!(
        "surfaceapp-test-god-custom-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::set_var("SURFACEAPP_COMMON_DIR", &tmp);

    let orig_val = surfaceapp_core::reg::read_sz(
        surfaceapp_core::reg::Root::Hkcu,
        r"Control Panel\Desktop",
        "MenuShowDelay",
    );
    surfaceapp_core::reg::write_sz(
        surfaceapp_core::reg::Root::Hkcu,
        r"Control Panel\Desktop",
        "MenuShowDelay",
        "250",
    )
    .expect("seed custom delay 250");

    let mut cfg = Config::default();
    god::set_tweak("fast_menus", true, &mut cfg).expect("enable fast_menus");
    assert_eq!(
        surfaceapp_core::reg::read_sz(
            surfaceapp_core::reg::Root::Hkcu,
            r"Control Panel\Desktop",
            "MenuShowDelay"
        )
        .as_deref(),
        Some("10")
    );

    god::set_tweak("fast_menus", false, &mut cfg).expect("disable fast_menus");
    assert_eq!(
        surfaceapp_core::reg::read_sz(
            surfaceapp_core::reg::Root::Hkcu,
            r"Control Panel\Desktop",
            "MenuShowDelay"
        )
        .as_deref(),
        Some("250"),
        "must restore user's original MenuShowDelay=250 rather than hardcoded 400"
    );

    if let Some(v) = orig_val {
        let _ = surfaceapp_core::reg::write_sz(
            surfaceapp_core::reg::Root::Hkcu,
            r"Control Panel\Desktop",
            "MenuShowDelay",
            &v,
        );
    }
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::remove_var("SURFACEAPP_COMMON_DIR");
}

#[test]
fn test_log_rotation_utf8_safe() {
    let _test_lock = test_lock();
    let tmp = std::env::temp_dir().join(format!(
        "surfaceapp-test-logrot-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::env::set_var("SURFACEAPP_COMMON_DIR", &tmp);

    let line = "2026-12-15 20:00:00 [ESFRIAR] Otimização concluída com acentuação: çãõéíóú!\n";
    let big = line.repeat(8000);
    std::fs::write(tmp.join("surfaceapp.log"), big).unwrap();

    surfaceapp_core::log::append("TESTE", "Linha após rotação UTF-8 segura");
    let tail = surfaceapp_core::log::read_tail(5);
    assert!(tail.iter().any(|l| l.contains("rotação UTF-8 segura")));

    let _ = std::fs::remove_dir_all(&tmp);
    std::env::remove_var("SURFACEAPP_COMMON_DIR");
}

#[test]
fn test_config_game_resolutions_roundtrip_and_defaults() {
    use std::collections::BTreeMap;
    use surfaceapp_core::config::GameResolutionRule;

    let legacy = r#"{"janela": "SurfaceDTX"}"#;
    let cfg_old: Config = serde_json::from_str(legacy).expect("legacy config deserializes");
    assert!(cfg_old.game_res_auto_enabled, "auto resolution defaults to true");
    assert!(cfg_old.game_resolutions.is_empty());

    let rule = GameResolutionRule {
        exe_path: r"C:\Program Files (x86)\Steam\steamapps\common\Helldivers 2\bin\helldivers2.exe"
            .to_string(),
        display_name: "Helldivers 2 (helldivers2)".to_string(),
        width: 1620,
        height: 1080,
        preset_tag: "1/2".to_string(),
        restore_on_exit: true,
    };
    assert_eq!(rule.exe_name_lower(), "helldivers2.exe");

    let mut cfg = Config::default();
    let mut map = BTreeMap::new();
    map.insert(rule.exe_path.to_ascii_lowercase(), rule.clone());
    cfg.game_resolutions = map;

    let json = serde_json::to_string_pretty(&cfg).expect("serialize config with game_resolutions");
    let reloaded: Config = serde_json::from_str(&json).expect("deserialize config");
    assert_eq!(reloaded.game_resolutions.len(), 1);
    let r2 = reloaded
        .game_resolutions
        .get(&rule.exe_path.to_ascii_lowercase())
        .expect("rule must persist");
    assert_eq!(r2, &rule);
}

#[test]
fn test_display_build_presets_surface_book_3_15_and_13_and_1080p_and_edges() {
    use std::collections::BTreeSet;
    use surfaceapp_core::display::{build_presets, DisplayMode};

    let m = |w, h| DisplayMode {
        width: w,
        height: h,
        refresh_hz: 60,
        bits_per_pel: 32,
    };

    // 1. Surface Book 3 15" (3240x2160 native, exact driver mode table)
    let sb3_15 = vec![
        m(3240, 2160),
        m(2560, 1600),
        m(1920, 1200),
        m(1920, 1080),
        m(1872, 1248),
        m(1620, 1080),
        m(1280, 720),
        m(1248, 832),
        m(1024, 768),
        m(800, 600),
        m(640, 480),
    ];
    let p15 = build_presets(m(3240, 2160), &sb3_15);
    let mut seen_wh = BTreeSet::new();
    for pr in &p15 {
        assert!(
            seen_wh.insert((pr.width, pr.height)),
            "duplicate preset resolution {}x{}",
            pr.width,
            pr.height
        );
    }
    let find = |id: &str| p15.iter().find(|p| p.id == id).cloned();
    assert_eq!(find("native").map(|p| (p.width, p.height)), Some((3240, 2160)));
    assert_eq!(find("high").map(|p| (p.width, p.height)), Some((1872, 1248)));
    let half = find("half").expect("half preset must exist");
    assert_eq!((half.width, half.height), (1620, 1080));
    assert!(half.is_exact_fraction);
    assert_eq!(find("three_eighths").map(|p| (p.width, p.height)), Some((1248, 832)));
    // 1/4 800x600 e minima sairam (baixa demais, nao serve); 3/4 entra quando o driver aceita
    assert!(find("quarter").is_none());
    assert!(find("min").is_none());
    assert_eq!(find("1080p").map(|p| (p.width, p.height)), Some((1920, 1080)));
    assert_eq!(find("720p").map(|p| (p.width, p.height)), Some((1280, 720)));

    // 2. Surface Book 3 13.5" (3000x2000 with exact 1/2 and 1/4)
    let sb3_13 = vec![
        m(3000, 2000),
        m(1500, 1000),
        m(1125, 750),
        m(750, 500),
        m(640, 480),
    ];
    let p13 = build_presets(m(3000, 2000), &sb3_13);
    assert!(p13.iter().all(|p| p.id != "quarter"));

    // 3. Standard 1080p monitor (must not duplicate 1080p with native!)
    let fhd = vec![m(1920, 1080), m(1280, 720), m(960, 540), m(640, 480)];
    let pfhd = build_presets(m(1920, 1080), &fhd);
    assert_eq!(
        pfhd.iter().filter(|p| p.width == 1920 && p.height == 1080).count(),
        1
    );

    // 4. Edge cases: zero native & empty supported list
    assert!(build_presets(m(0, 0), &[]).is_empty());
    let single = build_presets(m(1920, 1080), &[]);
    assert_eq!(single.len(), 1);
    assert_eq!((single[0].width, single[0].height), (1920, 1080));
}

#[test]
fn test_display_live_enumeration_and_cds_test_all_presets() {
    let _test_lock = test_lock();
    use surfaceapp_core::display;

    let snap = display::read_display_snapshot();
    let cur = snap.current.expect("must detect live current display mode");
    let nat = snap.native.expect("must detect live native display mode");
    assert!(cur.width >= 640 && cur.height >= 480);
    assert!(nat.width >= cur.width && nat.height >= cur.height);
    assert!(!snap.supported_modes.is_empty());
    assert!(snap.presets.iter().any(|p| p.id == "native"));
    assert!(snap.presets.iter().any(|p| p.id == "half"));
    assert!(snap.presets.iter().all(|p| p.width >= 1024));

    // EVERY generated preset MUST pass Windows CDS_TEST cleanly!
    for pr in &snap.presets {
        assert!(
            display::test_display_mode(pr.width, pr.height),
            "preset '{}' ({}x{}) failed Windows CDS_TEST!",
            pr.id,
            pr.width,
            pr.height
        );
    }

    // Invalid / unsupported dimensions MUST be cleanly rejected
    assert!(!display::test_display_mode(0, 0));
    assert!(!display::test_display_mode(320, 200));
    assert!(!display::test_display_mode(9999, 9999));
    assert!(display::set_display_mode(9999, 9999, None).is_err());
    assert!(display::set_display_mode(320, 200, None).is_err());
}

#[test]
fn test_display_live_mode_switch_and_exact_restore() {
    let _test_lock = test_lock();
    use surfaceapp_core::display;

    let snap = display::read_display_snapshot();
    let orig = snap.current.expect("current mode");
    let half = snap
        .presets
        .iter()
        .find(|p| p.id == "half")
        .cloned()
        .expect("half preset");

    // Panic-safe guard so resolution is ALWAYS restored even if an assertion fails
    struct RestoreGuard(display::DisplayMode);
    impl Drop for RestoreGuard {
        fn drop(&mut self) {
            let _ = display::set_display_mode(self.0.width, self.0.height, Some(self.0.refresh_hz));
        }
    }
    let _guard = RestoreGuard(orig);

    let applied = display::set_display_mode(half.width, half.height, None)
        .expect("switching to 1/2 preset must succeed");
    assert_eq!((applied.width, applied.height), (half.width, half.height));
    let cur_after = display::current_display_mode().expect("cur after switch");
    assert_eq!((cur_after.width, cur_after.height), (half.width, half.height));

    let restored = display::set_display_mode(orig.width, orig.height, Some(orig.refresh_hz))
        .expect("restoring original mode must succeed");
    assert_eq!((restored.width, restored.height), (orig.width, orig.height));
}

#[test]
fn test_game_res_state_machine_full_lifecycle_and_edge_cases() {
    use std::collections::BTreeMap;
    use surfaceapp_core::config::GameResolutionRule;
    use surfaceapp_core::display::{DisplayMode, GameResStateMachine, WatcherAction};

    let m = |w, h| DisplayMode {
        width: w,
        height: h,
        refresh_hz: 60,
        bits_per_pel: 32,
    };
    let native = m(3240, 2160);
    let half = m(1620, 1080);
    let quarter = m(800, 600);

    let hd_path = r"C:\Program Files (x86)\Steam\steamapps\common\Helldivers 2\bin\helldivers2.exe";
    let mut rules = BTreeMap::new();
    rules.insert(
        hd_path.to_ascii_lowercase(),
        GameResolutionRule {
            exe_path: hd_path.to_string(),
            display_name: "Helldivers 2".to_string(),
            width: 1620,
            height: 1080,
            preset_tag: "1/2".to_string(),
            restore_on_exit: true,
        },
    );

    let mut sm = GameResStateMachine::new();

    // 1. Idle with no matching process -> None
    assert_eq!(
        sm.step(true, &rules, &[("notepad.exe".into(), None)], native),
        None
    );

    // 2. Disabled auto-switch ignores game launch
    assert_eq!(
        sm.step(false, &rules, &[("helldivers2.exe".into(), None)], native),
        None
    );

    // 3. Anti-cheat protected Helldivers 2 (full_path = None!) launches -> SwitchTo 1620x1080
    let act1 = sm.step(true, &rules, &[("helldivers2.exe".into(), None)], native);
    assert_eq!(
        act1,
        Some(WatcherAction::SwitchTo {
            rule_key: hd_path.to_ascii_lowercase(),
            exe_name: "helldivers2.exe".to_string(),
            display_name: "Helldivers 2".to_string(),
            width: 1620,
            height: 1080,
            pre_game_mode: native,
        })
    );

    // 4. While running -> None
    assert_eq!(
        sm.step(true, &rules, &[("helldivers2.exe".into(), None)], half),
        None
    );

    // 5. Single missed tick (debounce!) -> None; process reappears -> stays active
    assert_eq!(sm.step(true, &rules, &[], half), None);
    assert_eq!(
        sm.step(true, &rules, &[("helldivers2.exe".into(), None)], half),
        None
    );

    // 6. User updates rule mid-game to 1/4 (800x600) -> switches immediately!
    rules.get_mut(&hd_path.to_ascii_lowercase()).unwrap().width = 800;
    rules.get_mut(&hd_path.to_ascii_lowercase()).unwrap().height = 600;
    let act_upd = sm.step(true, &rules, &[("helldivers2.exe".into(), None)], half);
    assert_eq!(
        act_upd,
        Some(WatcherAction::SwitchTo {
            rule_key: hd_path.to_ascii_lowercase(),
            exe_name: "helldivers2.exe".to_string(),
            display_name: "Helldivers 2".to_string(),
            width: 800,
            height: 600,
            pre_game_mode: native,
        })
    );

    // 7. Game closes: 1st miss debounced, 2nd miss restores original 3240x2160!
    assert_eq!(sm.step(true, &rules, &[], quarter), None);
    let act_restore = sm.step(true, &rules, &[], quarter);
    assert_eq!(
        act_restore,
        Some(WatcherAction::Restore {
            exe_name: "helldivers2.exe".to_string(),
            display_name: "Helldivers 2".to_string(),
            restore_mode: native,
        })
    );
    assert!(sm.active.is_none());

    // 8. Already manually at target resolution -> no switch and no spurious restore on exit
    assert_eq!(
        sm.step(true, &rules, &[("helldivers2.exe".into(), None)], quarter),
        None
    );
    assert!(sm.active.is_some());
    assert_eq!(sm.step(true, &rules, &[], quarter), None);
    assert_eq!(sm.step(true, &rules, &[], quarter), None);
    assert!(sm.active.is_none());

    // 9. Simultaneous two games + path disambiguation
    let g_a = r"C:\GamesA\game.exe";
    let g_b = r"C:\GamesB\game.exe";
    let mut rules2 = BTreeMap::new();
    rules2.insert(
        g_a.to_ascii_lowercase(),
        GameResolutionRule {
            exe_path: g_a.to_string(),
            display_name: "Game A".to_string(),
            width: 1620,
            height: 1080,
            preset_tag: "1/2".to_string(),
            restore_on_exit: true,
        },
    );
    rules2.insert(
        g_b.to_ascii_lowercase(),
        GameResolutionRule {
            exe_path: g_b.to_string(),
            display_name: "Game B".to_string(),
            width: 800,
            height: 600,
            preset_tag: "1/4".to_string(),
            restore_on_exit: true,
        },
    );
    let mut sm2 = GameResStateMachine::new();
    // Only Game B running -> matches Game B by exact path (not Game A!)
    let b_act = sm2.step(
        true,
        &rules2,
        &[("game.exe".into(), Some(g_b.to_ascii_lowercase()))],
        native,
    );
    assert_eq!(
        b_act,
        Some(WatcherAction::SwitchTo {
            rule_key: g_b.to_ascii_lowercase(),
            exe_name: "game.exe".to_string(),
            display_name: "Game B".to_string(),
            width: 800,
            height: 600,
            pre_game_mode: native,
        })
    );
    // Game A also launches, then Game B closes -> seamlessly transitions to Game A instead of native!
    let _ = sm2.step(
        true,
        &rules2,
        &[
            ("game.exe".into(), Some(g_b.to_ascii_lowercase())),
            ("game.exe".into(), Some(g_a.to_ascii_lowercase())),
        ],
        quarter,
    );
    // Miss 1 for Game B
    assert_eq!(
        sm2.step(
            true,
            &rules2,
            &[("game.exe".into(), Some(g_a.to_ascii_lowercase()))],
            quarter,
        ),
        None
    );
    // Miss 2 for Game B -> switches to Game A (1620x1080), preserving pre_game_mode = native!
    let a_act = sm2.step(
        true,
        &rules2,
        &[("game.exe".into(), Some(g_a.to_ascii_lowercase()))],
        quarter,
    );
    assert_eq!(
        a_act,
        Some(WatcherAction::SwitchTo {
            rule_key: g_a.to_ascii_lowercase(),
            exe_name: "game.exe".to_string(),
            display_name: "Game A".to_string(),
            width: 1620,
            height: 1080,
            pre_game_mode: native,
        })
    );
    // Game A exits -> restores original native 3240x2160!
    assert_eq!(sm2.step(true, &rules2, &[], half), None);
    assert_eq!(
        sm2.step(true, &rules2, &[], half),
        Some(WatcherAction::Restore {
            exe_name: "game.exe".to_string(),
            display_name: "Game A".to_string(),
            restore_mode: native,
        })
    );
}

#[test]
fn test_game_res_watcher_handle_lifecycle_and_safe_drop() {
    let _test_lock = test_lock();
    use std::collections::BTreeMap;
    use surfaceapp_core::display::GameResWatcherHandle;

    let handle = GameResWatcherHandle::start(true, BTreeMap::new());
    std::thread::sleep(Duration::from_millis(120));
    let snap = handle.snapshot();
    assert!(snap.enabled);
    assert_eq!(snap.rules_count, 0);
    assert!(snap.active_game.is_none());

    handle.update_config(false, BTreeMap::new());
    assert!(!handle.snapshot().enabled);

    let t0 = Instant::now();
    drop(handle);
    assert!(
        t0.elapsed() < Duration::from_millis(1000),
        "GameResWatcherHandle::drop took too long: {:?}",
        t0.elapsed()
    );
}

#[test]
fn test_game_res_watcher_end_to_end_real_process_switch_and_restore() {
    let _test_lock = test_lock();
    use std::collections::BTreeMap;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use surfaceapp_core::config::GameResolutionRule;
    use surfaceapp_core::display::{self, DisplayMode, GameResWatcherHandle};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let tmp_common = std::env::temp_dir().join(format!(
        "surfaceapp-test-e2e-res-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_common);
    std::env::set_var("SURFACEAPP_COMMON_DIR", &tmp_common);

    let snap = display::read_display_snapshot();
    let orig = snap.current.expect("current mode");
    let quarter = snap
        .presets
        .iter()
        .find(|p| p.id == "half")
        .cloned()
        .expect("half (1/2) preset");

    let dummy_exe = std::env::temp_dir().join(format!(
        "SurfaceAppResTestGame_{}.exe",
        std::process::id()
    ));
    std::fs::copy(r"C:\Windows\System32\PING.EXE", &dummy_exe)
        .expect("copy ping.exe as harmless dummy game binary");

    struct CleanupGuard {
        orig: DisplayMode,
        exe: std::path::PathBuf,
        child: Option<std::process::Child>,
    }
    impl Drop for CleanupGuard {
        fn drop(&mut self) {
            if let Some(mut c) = self.child.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            let _ = display::set_display_mode(
                self.orig.width,
                self.orig.height,
                Some(self.orig.refresh_hz),
            );
            let _ = std::fs::remove_file(&self.exe);
        }
    }

    let mut guard = CleanupGuard {
        orig,
        exe: dummy_exe.clone(),
        child: None,
    };

    let exe_str = dummy_exe.to_string_lossy().to_string();
    let mut rules = BTreeMap::new();
    rules.insert(
        exe_str.to_ascii_lowercase(),
        GameResolutionRule {
            exe_path: exe_str,
            display_name: "Teste 1/4".to_string(),
            width: quarter.width,
            height: quarter.height,
            preset_tag: "1/4".to_string(),
            restore_on_exit: true,
        },
    );

    let handle = GameResWatcherHandle::start(true, rules);

    // Spawn harmless dummy "game" process (hidden ping sleeping ~15s)
    let child = Command::new(&dummy_exe)
        .args(["127.0.0.1", "-n", "16"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .expect("spawn dummy game process");
    guard.child = Some(child);

    // Wait up to 4.5s for watcher to detect process & switch live screen to 1/4 preset
    let deadline = Instant::now() + Duration::from_millis(4500);
    let mut switched = false;
    while Instant::now() < deadline {
        if let Some(cur) = display::current_display_mode() {
            if cur.width == quarter.width && cur.height == quarter.height {
                switched = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    assert!(
        switched,
        "Watcher must automatically switch display to 1/4 ({}x{}) when configured game launches!",
        quarter.width,
        quarter.height
    );
    assert!(handle.snapshot().active_game.is_some());

    // Close the dummy "game" process
    if let Some(mut c) = guard.child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }

    // Wait up to 5.5s (2-tick exit debounce) for watcher to automatically restore native resolution!
    let deadline2 = Instant::now() + Duration::from_millis(5500);
    let mut restored = false;
    while Instant::now() < deadline2 {
        if let Some(cur) = display::current_display_mode() {
            if cur.width == orig.width && cur.height == orig.height {
                restored = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    assert!(
        restored,
        "Watcher must automatically restore display to {}x{} after game exits!",
        orig.width,
        orig.height
    );
    assert!(handle.snapshot().active_game.is_none());

    drop(handle);
    drop(guard);
    let _ = std::fs::remove_dir_all(&tmp_common);
    std::env::remove_var("SURFACEAPP_COMMON_DIR");
}

#[test]
fn test_power_schemes_list_cleanup_and_overlay_roundtrip() {
    let _test_lock = test_lock();
    let orig = power::read_power_snapshot();
    let schemes = power::list_power_schemes();
    assert!(
        schemes.iter().any(|s| s.is_balanced),
        "Balanced power scheme must be enumerated"
    );

    // Switch overlay Balanced -> BestPerformance -> Balanced -> original and verify each takes effect!
    power::set_win_power_mode(power::WinPowerMode::Balanced)
        .expect("set Balanced overlay must succeed");
    assert_eq!(power::get_win_power_mode(), power::WinPowerMode::Balanced);

    power::set_win_power_mode(power::WinPowerMode::BestPerformance)
        .expect("set BestPerformance overlay must succeed");
    assert_eq!(
        power::get_win_power_mode(),
        power::WinPowerMode::BestPerformance
    );

    // Cleanup must never create extra plans and must leave Equilibrado intact
    let msg = power::cleanup_extra_power_schemes().expect("cleanup must succeed");
    assert!(!msg.is_empty());
    let after = power::read_power_snapshot();
    assert!(after.is_balanced_scheme);
    assert_eq!(after.extra_schemes_count, 0);

    // Restore original overlay mode
    if orig.overlay_mode != power::WinPowerMode::Unknown {
        let _ = power::set_win_power_mode(orig.overlay_mode);
    }
}

#[test]
fn test_gpu_prefs_override_from_gpu0_to_gpu1_and_preserve_flags() {
    let _test_lock = test_lock();
    let tmp_dir = std::env::temp_dir().join(format!(
        "surfaceapp-test-gpuprefs-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let dummy_exe = tmp_dir.join("DummyGpu1TestApp.exe");
    std::fs::write(&dummy_exe, b"MZ").unwrap();
    let dummy_str = dummy_exe.to_string_lossy().to_string();
    let subkey = r"Software\Microsoft\DirectX\UserGpuPreferences";

    // Seed entry explicitly stuck on GPU 0 (Intel = 1) with an extra DirectX flag
    surfaceapp_core::reg::write_sz(
        surfaceapp_core::reg::Root::Hkcu,
        subkey,
        &dummy_str,
        "AutoHDREnable=0;GpuPreference=1;",
    )
    .expect("seed GPU 0 entry");

    let changed = gpu_prefs::force_exe_to_gpu1_preserving_flags(&dummy_str)
        .expect("override GPU 0 -> GPU 1 must succeed");
    assert!(changed, "must report updated when overriding GPU 0 -> GPU 1");

    let after = surfaceapp_core::reg::read_sz(
        surfaceapp_core::reg::Root::Hkcu,
        subkey,
        &dummy_str,
    )
    .unwrap_or_default();
    assert!(
        after.contains("GpuPreference=2"),
        "Must unconditionally override GPU 0 (1) -> GPU 1 (2), got: {after}"
    );
    assert!(
        after.contains("AutoHDREnable=0"),
        "Must preserve unrelated DirectX flags, got: {after}"
    );
    assert!(
        !after.contains("GpuPreference=1"),
        "Must remove stale GpuPreference=1, got: {after}"
    );

    // Calling again when already on GPU 1 must be an idempotent no-op
    assert_eq!(
        gpu_prefs::force_exe_to_gpu1_preserving_flags(&dummy_str),
        Ok(false)
    );

    // Clean up dummy registry key and temp dir cleanly
    let _ = surfaceapp_core::reg::delete_value(
        surfaceapp_core::reg::Root::Hkcu,
        subkey,
        &dummy_str,
    );
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_game_res_state_machine_midgame_restore_toggle_and_versioned_paths() {
    use std::collections::BTreeMap;
    use surfaceapp_core::config::GameResolutionRule;
    use surfaceapp_core::display::{DisplayMode, GameResStateMachine, WatcherAction};

    let m = |w, h| DisplayMode {
        width: w,
        height: h,
        refresh_hz: 60,
        bits_per_pel: 32,
    };
    let native = m(3240, 2160);
    let half = m(1620, 1080);

    // 1. Mid-game restore_on_exit uncheck WITHOUT changing width/height must take effect!
    let hd_path = r"C:\Games\helldivers2.exe";
    let mut rules = BTreeMap::new();
    rules.insert(
        hd_path.to_ascii_lowercase(),
        GameResolutionRule {
            exe_path: hd_path.to_string(),
            display_name: "Helldivers 2".to_string(),
            width: 1620,
            height: 1080,
            preset_tag: "1/2".to_string(),
            restore_on_exit: true,
        },
    );

    let mut sm = GameResStateMachine::new();
    assert!(matches!(
        sm.step(true, &rules, &[("helldivers2.exe".into(), None)], native),
        Some(WatcherAction::SwitchTo { width: 1620, height: 1080, .. })
    ));

    // User unchecks "Restaurar ao fechar" mid-game while keeping 1620x1080
    rules.get_mut(&hd_path.to_ascii_lowercase()).unwrap().restore_on_exit = false;
    assert_eq!(
        sm.step(true, &rules, &[("helldivers2.exe".into(), None)], half),
        None
    );

    // Game closes -> MUST NOT emit Restore because restore_on_exit was unchecked!
    assert_eq!(sm.step(true, &rules, &[], half), None);
    assert_eq!(sm.step(true, &rules, &[], half), None);
    assert!(sm.active.is_none());

    // 2. Versioned folder update (Roblox auto-update) still matches uniquely configured game
    let old_roblox = r"C:\Users\usuario\AppData\Local\Roblox\Versions\version-111111\RobloxPlayerBeta.exe";
    let new_roblox = r"C:\Users\usuario\AppData\Local\Roblox\Versions\version-222222\RobloxPlayerBeta.exe";
    let mut r_rules = BTreeMap::new();
    r_rules.insert(
        old_roblox.to_ascii_lowercase(),
        GameResolutionRule {
            exe_path: old_roblox.to_string(),
            display_name: "Roblox Player".to_string(),
            width: 1620,
            height: 1080,
            preset_tag: "1/2".to_string(),
            restore_on_exit: true,
        },
    );
    let mut sm_r = GameResStateMachine::new();
    let act = sm_r.step(
        true,
        &r_rules,
        &[("robloxplayerbeta.exe".into(), Some(new_roblox.to_ascii_lowercase()))],
        native,
    );
    assert!(
        matches!(act, Some(WatcherAction::SwitchTo { width: 1620, height: 1080, .. })),
        "Versioned Roblox path update must still trigger auto-resolution"
    );
}

#[test]
fn test_game_res_watcher_cross_handle_mutex_handoff_preserves_restore() {
    let _test_lock = test_lock();
    use std::collections::BTreeMap;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use surfaceapp_core::config::GameResolutionRule;
    use surfaceapp_core::display::{self, DisplayMode, GameResWatcherHandle};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let tmp_common = std::env::temp_dir().join(format!(
        "surfaceapp-test-handoff-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_common);
    std::env::set_var("SURFACEAPP_COMMON_DIR", &tmp_common);

    let snap = display::read_display_snapshot();
    let orig = snap.current.expect("current mode");
    let quarter = snap
        .presets
        .iter()
        .find(|p| p.id == "half")
        .cloned()
        .expect("half preset");

    let dummy_exe = std::env::temp_dir().join(format!(
        "SurfaceAppHandoffGame_{}.exe",
        std::process::id()
    ));
    std::fs::copy(r"C:\Windows\System32\PING.EXE", &dummy_exe).expect("copy ping.exe");

    struct Guard {
        orig: DisplayMode,
        exe: std::path::PathBuf,
        tmp: std::path::PathBuf,
        child: Option<std::process::Child>,
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            if let Some(mut c) = self.child.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            let _ = display::set_display_mode(
                self.orig.width,
                self.orig.height,
                Some(self.orig.refresh_hz),
            );
            let _ = std::fs::remove_file(&self.exe);
            let _ = std::fs::remove_dir_all(&self.tmp);
            std::env::remove_var("SURFACEAPP_COMMON_DIR");
        }
    }

    let mut guard = Guard {
        orig,
        exe: dummy_exe.clone(),
        tmp: tmp_common.clone(),
        child: None,
    };

    let exe_str = dummy_exe.to_string_lossy().to_string();
    let mut rules = BTreeMap::new();
    rules.insert(
        exe_str.to_ascii_lowercase(),
        GameResolutionRule {
            exe_path: exe_str,
            display_name: "Handoff Game".to_string(),
            width: quarter.width,
            height: quarter.height,
            preset_tag: "1/4".to_string(),
            restore_on_exit: true,
        },
    );

    let mutex_name = format!(r"Local\SurfaceAppTestHandoffMutex_{}", std::process::id());

    // 1. Watcher A (simulating GUI) acquires mutex first
    let watcher_a = GameResWatcherHandle::start_with_mutex_name(
        true,
        rules.clone(),
        mutex_name.clone(),
    );
    let t_lock = Instant::now() + Duration::from_secs(2);
    while !watcher_a.snapshot().owns_watcher_lock && Instant::now() < t_lock {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(watcher_a.snapshot().owns_watcher_lock);

    // 2. Watcher B (simulating Guardian) starts as standby while Watcher A holds mutex
    let watcher_b = GameResWatcherHandle::start_with_mutex_name(
        true,
        rules.clone(),
        mutex_name,
    );
    std::thread::sleep(Duration::from_millis(200));
    assert!(!watcher_b.snapshot().owns_watcher_lock);

    // 3. Launch dummy game -> Watcher A switches display to 1/4
    let child = Command::new(&dummy_exe)
        .args(["127.0.0.1", "-n", "25"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .expect("spawn dummy game");
    guard.child = Some(child);

    let deadline = Instant::now() + Duration::from_millis(4500);
    let mut switched = false;
    while Instant::now() < deadline {
        if let Some(cur) = display::current_display_mode() {
            if cur.width == quarter.width && cur.height == quarter.height {
                switched = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    assert!(switched, "Watcher A must switch display to 1/4");

    // Verify standby Watcher B can ALREADY see active_game via shared persisted state!
    let b_snap_standby = watcher_b.snapshot();
    assert!(
        b_snap_standby.active_game.is_some(),
        "Standby watcher must see active_game from persisted state"
    );

    // 4. Watcher A exits mid-game (user closes GUI while Guardian stays running!)
    drop(watcher_a);

    let t_takeover = Instant::now() + Duration::from_secs(3);
    while !watcher_b.snapshot().owns_watcher_lock && Instant::now() < t_takeover {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        watcher_b.snapshot().owns_watcher_lock,
        "Watcher B must seamlessly acquire OS mutex after Watcher A exits"
    );
    assert!(
        watcher_b.snapshot().active_game.is_some(),
        "Watcher B must recover active_game & pre_game_mode across handoff"
    );

    // 5. Game exits -> Watcher B MUST restore the original pre-game resolution!
    if let Some(mut c) = guard.child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }

    let deadline2 = Instant::now() + Duration::from_millis(5500);
    let mut restored = false;
    while Instant::now() < deadline2 {
        if let Some(cur) = display::current_display_mode() {
            if cur.width == orig.width && cur.height == orig.height {
                restored = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    assert!(
        restored,
        "Watcher B must automatically restore {}x{} after taking over from Watcher A!",
        orig.width,
        orig.height
    );

    drop(watcher_b);
    drop(guard);
}

#[test]
fn test_power_live_duplicate_scheme_activation_and_cleanup() {
    let _test_lock = test_lock();
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let orig = power::read_power_snapshot();

    // Create a real temporary duplicate power plan (reproducing the user's exact bug!)
    let dup_out = Command::new("powercfg.exe")
        .args(["/duplicatescheme", "381b4222-f694-41f0-9685-ff5bb260df2e"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .expect("powercfg /duplicatescheme must execute");
    assert!(dup_out.status.success(), "duplicatescheme must succeed");
    let stdout = String::from_utf8_lossy(&dup_out.stdout);
    let dup_guid = stdout
        .split_whitespace()
        .find(|w| w.len() == 36 && w.chars().filter(|&c| c == '-').count() == 4)
        .expect("must parse created duplicate scheme GUID")
        .to_string();

    struct PowerCleanupGuard {
        dup_guid: String,
        orig_overlay: power::WinPowerMode,
    }
    impl Drop for PowerCleanupGuard {
        fn drop(&mut self) {
            let _ = power::ensure_balanced_scheme();
            let _ = Command::new("powercfg.exe")
                .args(["/delete", &self.dup_guid])
                .creation_flags(0x0800_0000)
                .output();
            if self.orig_overlay != power::WinPowerMode::Unknown {
                let _ = power::set_win_power_mode(self.orig_overlay);
            }
        }
    }
    let _guard = PowerCleanupGuard {
        dup_guid: dup_guid.clone(),
        orig_overlay: orig.overlay_mode,
    };

    // Switch Windows onto the duplicate scheme (the exact state where BestPerformance used to fail!)
    let set_out = Command::new("powercfg.exe")
        .args(["/setactive", &dup_guid])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .expect("powercfg /setactive");
    assert!(set_out.status.success());

    let broken = power::read_power_snapshot();
    assert!(!broken.is_balanced_scheme, "duplicate scheme should be active");
    assert!(
        broken.extra_schemes_count >= 1,
        "must detect at least 1 extra power plan"
    );

    // Activating BestPerformance MUST switch back to native Balanced and activate the overlay!
    power::set_win_power_mode(power::WinPowerMode::BestPerformance)
        .expect("set_win_power_mode(BestPerformance) must recover from duplicate plan");
    assert_eq!(power::get_win_power_mode(), power::WinPowerMode::BestPerformance);
    assert!(power::read_power_snapshot().is_balanced_scheme);

    // 1-click cleanup MUST actually delete the duplicate plan even without Admin!
    let msg = power::cleanup_extra_power_schemes()
        .expect("cleanup_extra_power_schemes must delete the duplicate scheme");
    assert!(
        msg.contains("apagado"),
        "cleanup message must confirm deletion, got: {msg}"
    );
    let clean = power::read_power_snapshot();
    assert!(clean.is_balanced_scheme);
    assert_eq!(clean.extra_schemes_count, 0, "all extra plans must be deleted");
}

#[test]
fn test_gaming_discovery_and_running_snapshot_disambiguation_and_restart_validation() {
    let _test_lock = test_lock();
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    // 1. Game discovery never suggests crash handlers / installers / unittest binaries
    let discovered = gaming::discover_installed_game_exes();
    for (_, p) in &discovered {
        let low = p.to_string_lossy().to_ascii_lowercase();
        assert!(!low.contains("crs-handler.exe"), "bad discovery: {low}");
        assert!(!low.contains("unittest"), "bad discovery: {low}");
        assert!(!low.ends_with("\\installer.exe"), "bad discovery: {low}");
        assert!(!low.contains("gamelaunchhelper.exe"), "bad discovery: {low}");
    }
    // If Helldivers 2 / Minecraft / League of Legends are installed on this host, verify they are found!
    if std::path::Path::new(r"C:\Program Files (x86)\Steam\steamapps\common\Helldivers 2\bin\helldivers2.exe").exists() {
        assert!(
            discovered.iter().any(|(_, p)| p.to_string_lossy().to_ascii_lowercase().ends_with("helldivers2.exe")),
            "Must discover Helldivers 2"
        );
    }
    if std::path::Path::new(r"C:\JogosAll\Minecraft for Windows\Content\Minecraft.Windows.exe").exists() {
        assert!(
            discovered.iter().any(|(_, p)| p.to_string_lossy().to_ascii_lowercase().ends_with("minecraft.windows.exe")),
            "Must discover Minecraft for Windows in Content\\"
        );
    }
    if std::path::Path::new(r"C:\JogosAll\Riot Games\League of Legends\Game\League of Legends.exe").exists() {
        assert!(
            discovered.iter().any(|(_, p)| p.to_string_lossy().to_ascii_lowercase().ends_with("league of legends.exe")),
            "Must discover League of Legends in Riot Games\\League of Legends\\Game\\"
        );
    }

    // 2. RunningAppsSnapshot must NOT falsely match a different folder with the same exe name
    let cur_exe = std::env::current_exe().expect("current_exe");
    let cur_str = cur_exe.to_string_lossy().to_string();
    let cur_name = cur_exe.file_name().unwrap().to_string_lossy().to_string();
    let fake_other = format!(r"C:\NonExistentOtherFolder\{cur_name}");
    let snap = gpu_prefs::snapshot_running_apps();
    assert!(snap.is_exe_running(&cur_str), "current test exe must be detected as running");
    assert!(
        !snap.is_exe_running(&fake_other),
        "same exe name in a different folder must NOT falsely show as running when path is readable"
    );

    // 3. pin_self_to_igpu must be a strict no-op (never writes GpuPreference=1 for current exe)
    let subkey = r"Software\Microsoft\DirectX\UserGpuPreferences";
    let before_self = surfaceapp_core::reg::read_sz(
        surfaceapp_core::reg::Root::Hkcu,
        subkey,
        &cur_str,
    );
    gpu_prefs::pin_self_to_igpu();
    let after_self = surfaceapp_core::reg::read_sz(
        surfaceapp_core::reg::Root::Hkcu,
        subkey,
        &cur_str,
    );
    assert_eq!(before_self, after_self, "pin_self_to_igpu must NEVER alter GPU registry!");

    // 4. restart_app_exe validation & live terminate+relaunch on harmless temp binary
    assert!(gpu_prefs::restart_app_exe(r"C:\DoesNotExist\nope.exe").is_err());
    assert!(gpu_prefs::restart_app_exe(r"C:\Windows\System32\dwm.exe").is_err());

    let dummy_exe = std::env::temp_dir().join(format!(
        "SurfaceAppRestartTest_{}.exe",
        std::process::id()
    ));
    std::fs::copy(r"C:\Windows\System32\PING.EXE", &dummy_exe).expect("copy ping.exe");
    let dummy_str = dummy_exe.to_string_lossy().to_string();

    let mut child = Command::new(&dummy_exe)
        .args(["127.0.0.1", "-n", "25"])
        .creation_flags(0x0800_0000)
        .spawn()
        .expect("spawn dummy app");
    let old_pid = child.id();
    std::thread::sleep(Duration::from_millis(120));
    assert!(gpu_prefs::snapshot_running_apps().is_exe_running(&dummy_str));

    let msg = gpu_prefs::restart_app_exe(&dummy_str)
        .expect("restart_app_exe must cleanly terminate old PID and relaunch");
    assert!(msg.contains("reiniciado"), "expected restart confirmation, got: {msg}");

    // Confirm old PID is actually gone!
    let _ = child.wait();
    let after_snap = gpu_prefs::snapshot_running_apps();
    let old_still_alive = after_snap
        .by_path
        .get(&dummy_str.to_ascii_lowercase())
        .map(|(_, pids)| pids.contains(&old_pid))
        .unwrap_or(false);
    assert!(!old_still_alive, "old PID must be terminated by restart_app_exe");

    for _ in 0..10 {
        if std::fs::remove_file(&dummy_exe).is_ok() || !dummy_exe.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    assert!(!dummy_exe.exists(), "temp restart test binary must be cleaned up");
}

#[test]
fn test_uwp_aumid_gpu1_override_and_listing() {
    let _test_lock = test_lock();
    let dummy_aumid = "SurfaceAppTest.DummyStoreApp_8wekyb3d8bbwe!App";
    let subkey = r"Software\Microsoft\DirectX\UserGpuPreferences";

    struct RegGuard<'a>(&'a str, &'a str);
    impl<'a> Drop for RegGuard<'a> {
        fn drop(&mut self) {
            let _ = surfaceapp_core::reg::delete_value(
                surfaceapp_core::reg::Root::Hkcu,
                self.0,
                self.1,
            );
        }
    }
    let _guard = RegGuard(subkey, dummy_aumid);

    // Seed UWP Store app stuck on GPU 0 (1)
    surfaceapp_core::reg::write_sz(
        surfaceapp_core::reg::Root::Hkcu,
        subkey,
        dummy_aumid,
        "AutoHDREnable=1;GpuPreference=1;",
    )
    .expect("seed UWP AUMID on GPU 0");

    // Must unconditionally override UWP AUMID to GPU 1 (2) preserving AutoHDREnable
    assert_eq!(
        gpu_prefs::force_exe_to_gpu1_preserving_flags(dummy_aumid),
        Ok(true)
    );
    let val = surfaceapp_core::reg::read_sz(
        surfaceapp_core::reg::Root::Hkcu,
        subkey,
        dummy_aumid,
    )
    .unwrap_or_default();
    assert!(val.contains("GpuPreference=2"));
    assert!(val.contains("AutoHDREnable=1"));
    assert!(!val.contains("GpuPreference=1"));

    // Must be visible in gaming::list_game_gpu_entries_with_options as NvidiaGtx with friendly "(Store)" name
    let entries = gaming::list_game_gpu_entries_with_options(&Config::default(), false);
    let found = entries
        .iter()
        .find(|e| e.exe_path.eq_ignore_ascii_case(dummy_aumid))
        .expect("UWP AUMID entry must appear in per-game GPU list");
    assert_eq!(found.pref, gaming::AppGpuPref::NvidiaGtx);
    assert!(found.display_name.contains("(Store)"));
    assert!(found.exists);
}

#[test]
fn test_config_v042_fields_and_customized_zero_one_widgets() {
    let _test_lock = test_lock();
    use surfaceapp_core::config::HomeWidgetKind;

    let tmp = std::env::temp_dir().join(format!(
        "surfaceapp-test-v042-cfg-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::set_var("SURFACEAPP_COMMON_DIR", &tmp);

    // Legacy JSON without v0.4.2 fields gets clean defaults
    let legacy = r#"{"janela": "SurfaceDTX"}"#;
    let cfg: Config = serde_json::from_str(legacy).expect("legacy JSON deserializes");
    assert!(!cfg.sidebar_collapsed);
    assert_eq!(cfg.home_widgets.len(), 4);
    assert!(!cfg.home_widgets_customized);
    assert!(cfg.safe_studio_guard);
    assert!(cfg.kbd_led_sync_enabled);
    assert_eq!(cfg.kbd_led_level, 2);

    // Customized 0 widgets stays 0 widgets across save & load
    let mut c0 = Config::default();
    c0.sidebar_collapsed = true;
    c0.home_widgets_customized = true;
    c0.home_widgets.clear();
    c0.kbd_led_level = 9; // should clamp to 3
    c0.save().expect("save 0 widgets");
    let r0 = Config::load();
    assert!(r0.sidebar_collapsed);
    assert!(r0.home_widgets_customized);
    assert!(r0.home_widgets.is_empty(), "0 customized widgets must stay 0");
    assert_eq!(r0.kbd_led_level, 3, "kbd_led_level must clamp to 0..=3");

    // Customized 1 widget stays 1 widget across save & load
    let mut c1 = Config::default();
    c1.home_widgets_customized = true;
    c1.home_widgets = vec![HomeWidgetKind::QuickRes32];
    c1.save().expect("save 1 widget");
    let r1 = Config::load();
    assert!(r1.home_widgets_customized);
    assert_eq!(r1.home_widgets, vec![HomeWidgetKind::QuickRes32]);

    let _ = std::fs::remove_dir_all(&tmp);
    std::env::remove_var("SURFACEAPP_COMMON_DIR");
}

#[test]
fn test_display_3_2_aspect_and_build_presets_3_2() {
    let _test_lock = test_lock();
    use surfaceapp_core::display::{build_presets_3_2, is_aspect_3_2, read_display_snapshot, DisplayMode};

    assert!(is_aspect_3_2(3240, 2160));
    assert!(is_aspect_3_2(1872, 1248));
    assert!(is_aspect_3_2(1620, 1080));
    assert!(is_aspect_3_2(1248, 832));
    assert!(is_aspect_3_2(3000, 2000));
    assert!(is_aspect_3_2(750, 500));

    assert!(!is_aspect_3_2(1920, 1080));
    assert!(!is_aspect_3_2(1280, 720));
    assert!(!is_aspect_3_2(2560, 1600));
    assert!(!is_aspect_3_2(1920, 1200));
    assert!(!is_aspect_3_2(800, 600));
    assert!(!is_aspect_3_2(640, 480));
    assert!(!is_aspect_3_2(1920, 0));

    let m = |w, h| DisplayMode {
        width: w,
        height: h,
        refresh_hz: 60,
        bits_per_pel: 32,
    };

    let sb3_15 = vec![
        m(3240, 2160),
        m(2560, 1600),
        m(1920, 1200),
        m(1920, 1080),
        m(1872, 1248),
        m(1620, 1080),
        m(1280, 720),
        m(1248, 832),
        m(1024, 768),
        m(800, 600),
        m(640, 480),
    ];
    let p32 = build_presets_3_2(m(3240, 2160), &sb3_15);
    let whs: Vec<(u32, u32)> = p32.iter().map(|p| (p.width, p.height)).collect();
    assert_eq!(
        whs,
        vec![(3240, 2160), (1872, 1248), (1620, 1080), (1248, 832)]
    );
    assert!(p32.iter().all(|p| is_aspect_3_2(p.width, p.height)));

    // 16:9-only display produces empty 3:2 preset list
    let fhd_only = vec![m(1920, 1080), m(1280, 720), m(640, 480)];
    assert!(build_presets_3_2(m(1920, 1080), &fhd_only).is_empty());

    let live = read_display_snapshot();
    for m32 in live.supported_modes_3_2() {
        assert!(is_aspect_3_2(m32.width, m32.height));
    }
    for p in &live.presets_3_2 {
        assert!(is_aspect_3_2(p.width, p.height));
    }
}

#[test]
fn test_kbd_cleaning_lock_state_and_drop_resets() {
    let _test_lock = test_lock();
    let handle = ScreenAutomationHandle::start(AutomationSettings::default());
    std::thread::sleep(Duration::from_millis(120));
    assert!(!handle.is_kbd_cleaning_locked());
    assert!(!handle.snapshot().kbd_cleaning_locked);

    handle.set_kbd_cleaning_lock(true);
    assert!(handle.is_kbd_cleaning_locked());
    assert!(handle.snapshot().kbd_cleaning_locked);

    handle.set_kbd_cleaning_lock(false);
    assert!(!handle.is_kbd_cleaning_locked());
    assert!(!handle.snapshot().kbd_cleaning_locked);

    // Ensure Drop resets lock cleanly without hanging
    handle.set_kbd_cleaning_lock(true);
    let t0 = Instant::now();
    drop(handle);
    assert!(t0.elapsed() < Duration::from_millis(1500));
}

#[test]
fn test_kbd_led_config_sync_and_cycle() {
    let _test_lock = test_lock();
    use surfaceapp_core::kbd_led;

    let tmp = std::env::temp_dir().join(format!(
        "surfaceapp-test-kbdled-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::set_var("SURFACEAPP_COMMON_DIR", &tmp);

    let mut cfg = Config::default();
    assert_eq!(cfg.kbd_led_level, 2);

    let s3 = kbd_led::cycle_keyboard_led_level(&mut cfg);
    assert_eq!(s3.level, 3);
    assert!(s3.is_on);

    let s0 = kbd_led::cycle_keyboard_led_level(&mut cfg);
    assert_eq!(s0.level, 0);
    assert!(!s0.is_on);

    let st = kbd_led::toggle_keyboard_led(&mut cfg);
    assert_eq!(st.level, 2);
    assert!(st.is_on);

    let _read = kbd_led::read_keyboard_led(&cfg);

    let _ = std::fs::remove_dir_all(&tmp);
    std::env::remove_var("SURFACEAPP_COMMON_DIR");
}

#[test]
fn test_god_restore_all_clears_backups_without_reinserting() {
    let _test_lock = test_lock();
    let tmp = std::env::temp_dir().join(format!(
        "surfaceapp-test-god-restore-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::set_var("SURFACEAPP_COMMON_DIR", &tmp);

    let orig_delay = surfaceapp_core::reg::read_sz(
        surfaceapp_core::reg::Root::Hkcu,
        r"Control Panel\Desktop",
        "MenuShowDelay",
    );

    let mut cfg = Config::default();
    god::set_tweak("fast_menus", true, &mut cfg).expect("enable fast_menus");
    assert!(cfg.tweak_backups.contains_key("god:fast_menus"));

    god::restore_all_god(&mut cfg).expect("restore_all_god must succeed");
    assert!(
        !cfg.tweak_backups.contains_key("god:fast_menus"),
        "restore_all_god must remove god:* backup keys without re-inserting them"
    );

    if let Some(v) = orig_delay {
        let _ = surfaceapp_core::reg::write_sz(
            surfaceapp_core::reg::Root::Hkcu,
            r"Control Panel\Desktop",
            "MenuShowDelay",
            &v,
        );
    }
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::remove_var("SURFACEAPP_COMMON_DIR");
}

#[test]
fn test_macro_134_sequence_add_remove_keys() {
    // VKs: '0'=0x30, '1'=0x31, '3'=0x33, ...
    assert_eq!(macro_134_sequence(3), vec![0x33, 0x31]); // 3 -> 1
    assert_eq!(macro_134_sequence(4), vec![0x33, 0x34, 0x31]); // 3 -> 4 -> 1
    assert_eq!(macro_134_sequence(5), vec![0x33, 0x34, 0x35, 0x31]); // 3 -> 4 -> 5 -> 1
    assert_eq!(macro_134_sequence(6), vec![0x33, 0x34, 0x35, 0x36, 0x31]);
    assert_eq!(macro_134_sequence(7), vec![0x33, 0x34, 0x35, 0x36, 0x37, 0x31]);
    assert_eq!(
        macro_134_sequence(10),
        vec![0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x30, 0x31]
    ); // 3..9 -> 0 -> 1
    // Fora da faixa limita em 3..=10
    assert_eq!(macro_134_sequence(0), macro_134_sequence(3));
    assert_eq!(macro_134_sequence(99), macro_134_sequence(10));
}

#[test]
fn test_save_pos_key_configurable() {
    assert_eq!(DEFAULT_SAVE_POS_VK, 0x7C); // F13
    assert_eq!(sanitize_save_pos_vk(0x77), 0x77); // F8 continua opcao
    assert_eq!(sanitize_save_pos_vk(0x7C), 0x7C);
    assert_eq!(sanitize_save_pos_vk(0x41), 0x41); // qualquer tecla: 'A' vale
    assert_eq!(sanitize_save_pos_vk(0), DEFAULT_SAVE_POS_VK);
    assert_eq!(save_pos_key_label(0x7C), "F13");
    assert_eq!(save_pos_key_label(0x77), "F8");
    assert_eq!(AutomationSettings::default().game_save_pos_vk, 0x7C);
}

#[test]
fn test_all_automation_keys_configurable() {
    // F3 e todos os F1-F24 sao opcoes validas
    assert_eq!(hotkey_label(0x72), "F3");
    assert_eq!(hotkey_label(0x87), "F24");
    assert_eq!(sanitize_hotkey_vk(0x72, 0x75), 0x72);
    assert_eq!(sanitize_hotkey_vk(0x41, 0x75), 0x41); // qualquer tecla
    assert_eq!(sanitize_hotkey_vk(0x11, 0x75), 0x11); // Ctrl
    assert_eq!(sanitize_hotkey_vk(0x2E, 0x75), 0x2E); // Delete
    assert_eq!(hotkey_label(0x11), "Ctrl");
    assert_eq!(hotkey_label(0x5A), "Z");
    assert!(HOTKEY_KEYS.len() >= 32);
    let d = AutomationSettings::default();
    assert_eq!((d.game_click_cursor_vk, d.game_click_pos_vk, d.game_silent_vk, d.game_macro_trigger_vk), (0x75, 0x76, 0x78, 0x31));
    assert_eq!(sanitize_macro_trigger_vk(0x7C), 0x7C); // F13
    assert_eq!(sanitize_macro_trigger_vk(0x75), 0x75); // qualquer tecla e gatilho
    assert_eq!(sanitize_macro_trigger_vk(0x41), 0x41);
}

#[test]
fn test_fractional_candidates_sb3() {
    use surfaceapp_core::display::{fractional_candidates, DisplayMode};
    let nat = DisplayMode { width: 3240, height: 2160, refresh_hz: 60, bits_per_pel: 32 };
    let wh: Vec<(u32,u32)> = fractional_candidates(nat).iter().map(|m| (m.width, m.height)).collect();
    assert!(wh.contains(&(2430, 1620)), "3/4: {wh:?}");
    assert!(wh.contains(&(2160, 1440)), "2/3: {wh:?}");
    assert!(wh.contains(&(1872, 1248)), "alta: {wh:?}");
    assert!(wh.contains(&(1620, 1080)), "1/2 metade: {wh:?}");
    assert!(wh.contains(&(1248, 832)), "leve: {wh:?}");
    assert!(!wh.contains(&(800, 600)));
    // build_presets com pool incluindo 3/4 sondado
    let m = |w,h| DisplayMode{width:w,height:h,refresh_hz:60,bits_per_pel:32};
    let pool = vec![m(3240,2160),m(2430,1620),m(1872,1248),m(1620,1080),m(1248,832),m(800,600),m(640,480)];
    let presets = surfaceapp_core::display::build_presets_3_2(nat, &pool);
    let ids: Vec<&str> = presets.iter().map(|p| p.id).collect();
    assert_eq!(ids, vec!["native","three_quarters","high","half","three_eighths"]);
    assert!(surfaceapp_core::vdisplay::is_virtual_display_id(r"ROOT\DISPLAY\0000", ""));
    assert!(!surfaceapp_core::vdisplay::is_virtual_display_id(r"PCI\VEN_8086&DEV_8A56", "Intel Iris Plus"));
}

#[test]
fn test_click_sequence_config_defaults_and_cap() {
    let mut cfg = surfaceapp_core::config::Config::default();
    assert_eq!(cfg.game_click_seq_vk, 0x7D); // F14
    assert!(cfg.click_seq_positions.is_empty());
    assert_eq!(cfg.click_seq_interval_ms, 250);
    for i in 0..60 { cfg.click_seq_positions.push(surfaceapp_core::config::ClickPoint { x: i, y: i * 2 }); }
    cfg.normalize();
    assert_eq!(cfg.click_seq_positions.len(), 50);
    assert_eq!(cfg.click_seq_positions[1], surfaceapp_core::config::ClickPoint { x: 1, y: 2 });
}
