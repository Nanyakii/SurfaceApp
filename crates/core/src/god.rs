//! Curated, 100% honest & reversible "Modo God" Windows 11 Power-User Tweaks!
//! Only real tweaks that genuinely work on Windows 11 + Surface Book 3 (zero placebo RAM cleaners,
//! zero conflicting power plans). Every toggle reads live registry state and can be undone cleanly.

use crate::config::Config;
use crate::reg::{self, Root};
use std::collections::BTreeMap;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy)]
pub struct GodTweakDef {
    pub id: &'static str,
    pub category: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub note: &'static str,
    pub needs_admin: bool,
    pub needs_explorer_restart: bool,
}

pub const GOD_TWEAKS: &[GodTweakDef] = &[
    // --- Interface & Agilidade ---
    GodTweakDef {
        id: "classic_context_menu",
        category: "Interface & Agilidade",
        title: "Menu completo do botão direito",
        description: "Mostra todas as opções logo no primeiro clique, sem precisar abrir 'Mostrar mais opções'.",
        note: "Clique em 'Reiniciar Explorer' para ver na hora.",
        needs_admin: false,
        needs_explorer_restart: true,
    },
    GodTweakDef {
        id: "fast_menus",
        category: "Interface & Agilidade",
        title: "Menus instantâneos",
        description: "Remove o atraso padrão do Windows ao abrir submenus, deixando a navegação mais ágil.",
        note: "",
        needs_admin: false,
        needs_explorer_restart: false,
    },
    GodTweakDef {
        id: "no_startup_delay",
        category: "Interface & Agilidade",
        title: "Abrir programas sem espera ao ligar o PC",
        description: "Remove a pausa artificial de cerca de 10 segundos que o Windows coloca ao iniciar seus aplicativos.",
        note: "Passa a valer na próxima vez que ligar.",
        needs_admin: false,
        needs_explorer_restart: false,
    },
    GodTweakDef {
        id: "taskbar_end_task",
        category: "Interface & Agilidade",
        title: "'Finalizar tarefa' direto na Barra de Tarefas",
        description: "Permite fechar programas travados clicando com o botão direito no ícone da barra.",
        note: "Recurso nativo oculto do Windows 11.",
        needs_admin: false,
        needs_explorer_restart: false,
    },
    GodTweakDef {
        id: "show_extensions",
        category: "Interface & Agilidade",
        title: "Mostrar extensões dos arquivos (.exe, .zip, .pdf)",
        description: "Exibe sempre o tipo real de cada arquivo nas pastas para mais clareza e segurança.",
        note: "",
        needs_admin: false,
        needs_explorer_restart: true,
    },
    GodTweakDef {
        id: "show_hidden",
        category: "Interface & Agilidade",
        title: "Mostrar arquivos e pastas ocultas",
        description: "Deixa visíveis pastas do sistema como AppData e ProgramData no Explorador de Arquivos.",
        note: "",
        needs_admin: false,
        needs_explorer_restart: true,
    },
    // --- Limpeza & Privacidade ---
    GodTweakDef {
        id: "disable_bing_search",
        category: "Limpeza & Privacidade",
        title: "Pesquisa do Menu Iniciar somente no PC",
        description: "Tira os resultados da web (Bing) da busca do Iniciar, deixando a pesquisa muito mais rápida.",
        note: "Reinicie o Explorer ou o PC para aplicar.",
        needs_admin: false,
        needs_explorer_restart: true,
    },
    GodTweakDef {
        id: "disable_ads_tips",
        category: "Limpeza & Privacidade",
        title: "Desativar anúncios, dicas e sugestões",
        description: "Remove propagandas e recomendações no Menu Iniciar, na tela de bloqueio e nas Configurações.",
        note: "Seguro — não afeta atualizações nem a Loja.",
        needs_admin: false,
        needs_explorer_restart: false,
    },
    GodTweakDef {
        id: "disable_widgets",
        category: "Limpeza & Privacidade",
        title: "Desativar barra de Widgets e Notícias",
        description: "Evita processos extras rodando na barra de tarefas, economizando memória e ajudando a soltar a tela.",
        note: "",
        needs_admin: false,
        needs_explorer_restart: false,
    },
    GodTweakDef {
        id: "disable_telemetry",
        category: "Limpeza & Privacidade",
        title: "Reduzir coleta de dados ao mínimo",
        description: "Limita o envio de dados de diagnóstico do Windows ao nível mínimo seguro.",
        note: "Requer Administrador.",
        needs_admin: true,
        needs_explorer_restart: false,
    },
    // --- Sistema & Surface Book 3 ---
    GodTweakDef {
        id: "disable_fast_startup",
        category: "Sistema & Surface Book 3",
        title: "Desligamento completo do computador",
        description: "Garante que ao desligar o PC ele realmente reinicie limpo — evita bugs da GTX e da tela ao ligar.",
        note: "Requer Administrador. No SSD do Surface continua bem rápido.",
        needs_admin: true,
        needs_explorer_restart: false,
    },
    GodTweakDef {
        id: "long_paths",
        category: "Sistema & Surface Book 3",
        title: "Permitir nomes de pastas muito longos",
        description: "Remove o antigo limite de 260 caracteres em nomes de arquivos e pastas.",
        note: "Requer Administrador.",
        needs_admin: true,
        needs_explorer_restart: false,
    },
];

#[derive(Debug, Clone, Default)]
pub struct GodSnapshot {
    pub states: BTreeMap<String, bool>,
    pub hvci_enabled: Option<bool>,
}

const CLASSIC_CTX_KEY: &str = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}";
const CLASSIC_CTX_INPROC: &str =
    r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32";

pub fn read_god_snapshot() -> GodSnapshot {
    let mut states = BTreeMap::new();
    for def in GOD_TWEAKS {
        states.insert(def.id.to_string(), is_tweak_active(def.id));
    }
    let hvci_enabled = reg::read_dword(
        Root::Hklm,
        r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity",
        "Enabled",
    )
    .map(|v| v != 0);

    GodSnapshot {
        states,
        hvci_enabled,
    }
}

pub fn is_tweak_active(id: &str) -> bool {
    match id {
        "classic_context_menu" => reg::key_exists(Root::Hkcu, CLASSIC_CTX_INPROC),
        "fast_menus" => reg::read_sz(Root::Hkcu, r"Control Panel\Desktop", "MenuShowDelay")
            .and_then(|s| s.trim().parse::<u32>().ok())
            .map(|ms| ms <= 20)
            .unwrap_or(false),
        "no_startup_delay" => reg::read_dword(
            Root::Hkcu,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize",
            "StartupDelayInMSec",
        ) == Some(0),
        "taskbar_end_task" => reg::read_dword(
            Root::Hkcu,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings",
            "TaskbarEndTask",
        ) == Some(1),
        "show_extensions" => reg::read_dword(
            Root::Hkcu,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
            "HideFileExt",
        ) == Some(0),
        "show_hidden" => reg::read_dword(
            Root::Hkcu,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
            "Hidden",
        ) == Some(1),
        "disable_bing_search" => reg::read_dword(
            Root::Hkcu,
            r"Software\Policies\Microsoft\Windows\Explorer",
            "DisableSearchBoxSuggestions",
        ) == Some(1),
        "disable_ads_tips" => {
            let k = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
            reg::read_dword(Root::Hkcu, k, "SystemPaneSuggestionsEnabled") == Some(0)
                && reg::read_dword(Root::Hkcu, k, "SubscribedContent-338388Enabled") == Some(0)
        }
        "disable_widgets" => reg::read_dword(
            Root::Hkcu,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
            "TaskbarDa",
        ) == Some(0),
        "disable_telemetry" => reg::read_dword(
            Root::Hklm,
            r"SOFTWARE\Policies\Microsoft\Windows\DataCollection",
            "AllowTelemetry",
        ) == Some(0),
        "disable_fast_startup" => reg::read_dword(
            Root::Hklm,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
            "HiberbootEnabled",
        ) == Some(0),
        "long_paths" => reg::read_dword(
            Root::Hklm,
            r"SYSTEM\CurrentControlSet\Control\FileSystem",
            "LongPathsEnabled",
        ) == Some(1),
        _ => false,
    }
}

fn apply_tweak_registry(
    def: &GodTweakDef,
    enable: bool,
    fast_menus_val: Option<&str>,
) -> Result<(), String> {
    match def.id {
        "classic_context_menu" => {
            if enable {
                reg::write_sz(Root::Hkcu, CLASSIC_CTX_INPROC, "", "")
                    .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
            } else {
                let _ = reg::delete_tree(Root::Hkcu, CLASSIC_CTX_KEY);
            }
        }
        "fast_menus" => {
            let val = if enable {
                "10"
            } else {
                fast_menus_val.unwrap_or("400")
            };
            reg::write_sz(Root::Hkcu, r"Control Panel\Desktop", "MenuShowDelay", val)
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
        }
        "no_startup_delay" => {
            let k = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize";
            if enable {
                reg::write_dword(Root::Hkcu, k, "StartupDelayInMSec", 0)
                    .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
            } else {
                let _ = reg::delete_value(Root::Hkcu, k, "StartupDelayInMSec");
            }
        }
        "taskbar_end_task" => {
            let k = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings";
            reg::write_dword(Root::Hkcu, k, "TaskbarEndTask", if enable { 1 } else { 0 })
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
        }
        "show_extensions" => {
            let k = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
            reg::write_dword(Root::Hkcu, k, "HideFileExt", if enable { 0 } else { 1 })
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
        }
        "show_hidden" => {
            let k = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
            reg::write_dword(Root::Hkcu, k, "Hidden", if enable { 1 } else { 2 })
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
        }
        "disable_bing_search" => {
            let k = r"Software\Policies\Microsoft\Windows\Explorer";
            if enable {
                reg::write_dword(Root::Hkcu, k, "DisableSearchBoxSuggestions", 1)
                    .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
            } else {
                let _ = reg::delete_value(Root::Hkcu, k, "DisableSearchBoxSuggestions");
            }
        }
        "disable_ads_tips" => {
            let k = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
            let v = if enable { 0 } else { 1 };
            let mut ok_n = 0usize;
            for name in [
                "SystemPaneSuggestionsEnabled",
                "SubscribedContent-338388Enabled",
                "SubscribedContent-338389Enabled",
                "SubscribedContent-310093Enabled",
                "SoftLandingEnabled",
            ] {
                if reg::write_dword(Root::Hkcu, k, name, v).is_ok() {
                    ok_n += 1;
                }
            }
            if ok_n == 0 {
                return Err("Não foi possível salvar as opções de sugestões do Windows.".to_string());
            }
        }
        "disable_widgets" => {
            let k = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
            reg::write_dword(Root::Hkcu, k, "TaskbarDa", if enable { 0 } else { 1 })
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
        }
        "disable_telemetry" => {
            let k = r"SOFTWARE\Policies\Microsoft\Windows\DataCollection";
            if enable {
                reg::write_dword(Root::Hklm, k, "AllowTelemetry", 0)
                    .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
            } else {
                let _ = reg::delete_value(Root::Hklm, k, "AllowTelemetry");
            }
        }
        "disable_fast_startup" => {
            let k = r"SYSTEM\CurrentControlSet\Control\Session Manager\Power";
            reg::write_dword(Root::Hklm, k, "HiberbootEnabled", if enable { 0 } else { 1 })
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
        }
        "long_paths" => {
            let k = r"SYSTEM\CurrentControlSet\Control\FileSystem";
            reg::write_dword(Root::Hklm, k, "LongPathsEnabled", if enable { 1 } else { 0 })
                .map_err(|e| format!("Não foi possível alterar '{}' (código {e}).", def.title))?;
        }
        _ => return Err("ajuste inválido".to_string()),
    }
    Ok(())
}

pub fn set_tweak(id: &str, enable: bool, cfg: &mut Config) -> Result<String, String> {
    let def = GOD_TWEAKS
        .iter()
        .find(|d| d.id == id)
        .ok_or_else(|| format!("ajuste God desconhecido: {id}"))?;

    if def.needs_admin && !crate::is_elevated() {
        return Err(format!(
            "'{}' precisa do Modo Administrador (botão no rodapé esquerdo).",
            def.title
        ));
    }

    // Back up original state once before modifying so restore returns the user's real previous value
    let backup_key = format!("god:{id}");
    if !cfg.tweak_backups.contains_key(&backup_key) {
        if id == "fast_menus" {
            let orig_ms = reg::read_sz(Root::Hkcu, r"Control Panel\Desktop", "MenuShowDelay")
                .unwrap_or_else(|| "400".to_string());
            cfg.tweak_backups.insert(backup_key.clone(), orig_ms);
        } else {
            let orig_active = is_tweak_active(id);
            cfg.tweak_backups
                .insert(backup_key.clone(), if orig_active { "1" } else { "0" }.to_string());
        }
    }

    let fast_val = if id == "fast_menus" && !enable {
        Some(
            cfg.tweak_backups
                .get("god:fast_menus")
                .cloned()
                .filter(|s| s.trim().parse::<u32>().map(|ms| ms > 20).unwrap_or(false))
                .unwrap_or_else(|| "400".to_string()),
        )
    } else {
        None
    };

    apply_tweak_registry(def, enable, fast_val.as_deref())?;

    let _ = cfg.save();
    crate::log::append(
        "GOD",
        &format!(
            "{}: {}",
            def.title,
            if enable { "ATIVADO" } else { "PADRÃO" }
        ),
    );
    Ok(format!(
        "{} {}{}",
        def.title,
        if enable { "ativado!" } else { "restaurado." },
        if def.needs_explorer_restart {
            " (Clique em 'Reiniciar Explorer' para ver na hora.)"
        } else {
            ""
        }
    ))
}

pub fn restore_all_god(cfg: &mut Config) -> Result<String, String> {
    let elevated = crate::is_elevated();
    let mut n = 0usize;
    for def in GOD_TWEAKS {
        if def.needs_admin && !elevated {
            continue;
        }
        let backup_key = format!("god:{}", def.id);
        let backed = cfg.tweak_backups.remove(&backup_key);
        if def.id == "fast_menus" {
            let orig = backed
                .filter(|s| s.trim().parse::<u32>().map(|ms| ms > 20).unwrap_or(false))
                .unwrap_or_else(|| "400".to_string());
            if apply_tweak_registry(def, false, Some(&orig)).is_ok() {
                n += 1;
            }
            continue;
        }
        let target = matches!(backed.as_deref(), Some("1"));
        if apply_tweak_registry(def, target, None).is_ok() {
            n += 1;
        }
    }
    if elevated {
        cfg.tweak_backups.retain(|k, _| !k.starts_with("god:"));
    }
    let _ = cfg.save();
    crate::log::append(
        "GOD",
        &format!("{n} ajuste(s) do Modo God restaurados ao estado anterior."),
    );
    Ok(format!("{n} ajuste(s) do Modo God restaurados ao estado anterior."))
}

/// Open Windows' hidden Master Control Panel (GodMode)!
pub fn open_windows_god_mode() -> Result<(), String> {
    Command::new("explorer.exe")
        .arg("shell:::{ED7BA470-8E54-465E-825C-99712043E01C}")
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Falha ao abrir GodMode: {e}"))
}

/// Cleanly restart explorer.exe to apply shell tweaks immediately.
pub fn restart_explorer() -> Result<String, String> {
    let _ = Command::new("taskkill.exe")
        .args(["/F", "/IM", "explorer.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    std::thread::sleep(std::time::Duration::from_millis(350));
    Command::new("explorer.exe")
        .spawn()
        .map_err(|e| format!("Falha ao reiniciar Explorer: {e}"))?;
    crate::log::append("GOD", "Windows Explorer reiniciado.");
    Ok("Windows Explorer reiniciado com sucesso!".to_string())
}

/// Flush Windows DNS resolver cache.
pub fn flush_dns() -> Result<String, String> {
    let out = Command::new("ipconfig.exe")
        .arg("/flushdns")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Não foi possível limpar o cache DNS: {e}"))?;
    if out.status.success() {
        crate::log::append("GOD", "Cache DNS limpo.");
        Ok("Cache DNS limpo com sucesso!".to_string())
    } else {
        Err("Falha ao limpar cache DNS.".to_string())
    }
}

/// Safely clean unlocked files in user `%TEMP%` (never fails on in-use files).
pub fn clean_user_temp() -> Result<String, String> {
    let temp_dir = std::env::temp_dir();
    let mut files_removed = 0usize;
    let mut bytes_freed = 0u64;

    clean_dir_safe(&temp_dir, &mut files_removed, &mut bytes_freed, 0);
    let mb = bytes_freed as f64 / (1024.0 * 1024.0);
    crate::log::append(
        "GOD",
        &format!("Limpeza segura %TEMP%: {files_removed} itens removidos ({mb:.1} MB liberados)."),
    );
    Ok(format!(
        "Limpeza segura concluída: {files_removed} arquivo(s) removido(s), {mb:.1} MB liberados!"
    ))
}

fn clean_dir_safe(dir: &Path, count: &mut usize, bytes: &mut u64, depth: usize) {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if let Ok(ft) = entry.file_type() {
            if ft.is_symlink() {
                continue;
            }
        }
        if let Ok(meta) = std::fs::symlink_metadata(&p) {
            if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                continue;
            }
            if meta.is_dir() {
                clean_dir_safe(&p, count, bytes, depth + 1);
                let _ = std::fs::remove_dir(&p);
            } else {
                let sz = meta.len();
                if std::fs::remove_file(&p).is_ok() {
                    *count += 1;
                    *bytes += sz;
                }
            }
        }
    }
}
