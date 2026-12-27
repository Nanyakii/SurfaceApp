//! Clean native installer / uninstaller for SurfaceApp v0.4.4.
//! Installs both `surfaceapp.exe` (GUI) and ultra-light `surfaceapp-guardian.exe` (~2 MB RAM)
//! into C:\Program Files\SurfaceApp, configures the 3 Scheduled Tasks, removes legacy tasks,
//! unhides processor power options, and registers Start Menu + Uninstall entry.

use crate::config::{install_dir, Config, PersistentState};
use crate::{gpu_prefs, gtx, power, to_wide, vive, APP_VERSION};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE,
    KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const UNINSTALL_REG_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\SurfaceApp";

const LEGACY_TASKS: &[&str] = &[
    "VigiaSoltarTela",
    "SurfaceGTX-Vigia",
    "SurfaceGTX-Boot",
    "SurfaceGTX-Limpar",
];

const CURRENT_TASKS: &[&str] = &["SurfaceApp-Vigia", "SurfaceApp-Boot", "SurfaceApp-Limpar"];

pub fn is_installed() -> bool {
    install_dir().join("surfaceapp-guardian.exe").exists()
        && query_task_exists("SurfaceApp-Vigia")
}

fn query_task_exists(name: &str) -> bool {
    Command::new("schtasks.exe")
        .args(["/Query", "/TN", name])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn resolve_install_user_id(
    target_user: Option<&str>,
    user_domain: Option<&str>,
    computer_name: Option<&str>,
    user_name: Option<&str>,
) -> Result<String, String> {
    if let Some(u) = target_user.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(u.to_string());
    }
    let user = user_name.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("");
    if user.is_empty() || user.eq_ignore_ascii_case("SYSTEM") || user.ends_with('$') {
        return Err("Executando em conta de sistema; informe --user <usuario>.".to_string());
    }
    let dom = user_domain.map(str::trim).unwrap_or("");
    let comp = computer_name.map(str::trim).unwrap_or("");
    if dom.is_empty() || dom.eq_ignore_ascii_case("WORKGROUP") {
        if !comp.is_empty() {
            Ok(format!("{comp}\\{user}"))
        } else {
            Ok(user.to_string())
        }
    } else {
        Ok(format!("{dom}\\{user}"))
    }
}

fn copy_exe_with_retry(src: &Path, dst: &Path, label: &str) -> Result<(), String> {
    if same_path(src, dst) {
        return Ok(());
    }
    let mut last_err = String::new();
    for attempt in 0..10 {
        match fs::copy(src, dst) {
            Ok(_) => return Ok(()),
            Err(e) => {
                last_err = e.to_string();
                if attempt < 9 {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            }
        }
    }
    Err(format!("erro copiando {label}: {last_err}"))
}

pub fn install_all(on_progress: impl FnMut(&str)) -> Result<String, String> {
    install_all_for_user(None, on_progress)
}

pub fn install_all_for_user(
    target_user: Option<&str>,
    mut on_progress: impl FnMut(&str),
) -> Result<String, String> {
    if !crate::is_elevated() {
        return Err("Precisa de permissão de Administrador para instalar.".to_string());
    }

    let user_id = resolve_install_user_id(
        target_user,
        std::env::var("USERDOMAIN").ok().as_deref(),
        std::env::var("COMPUTERNAME").ok().as_deref(),
        std::env::var("USERNAME").ok().as_deref(),
    )?;

    let cur_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let src_dir = cur_exe
        .parent()
        .ok_or("não encontrei a pasta do executável")?
        .to_path_buf();
    let dst_dir = install_dir();

    on_progress("Parando versões antigas...");
    stop_running_instances();
    for t in LEGACY_TASKS.iter().chain(CURRENT_TASKS.iter()) {
        let _ = run_schtasks(&["/End", "/TN", t]);
        let _ = run_schtasks(&["/Delete", "/TN", t, "/F"]);
    }

    on_progress("Copiando SurfaceApp e Guardião nativo para Arquivos de Programas...");
    fs::create_dir_all(&dst_dir)
        .map_err(|e| format!("não consegui criar {}: {e}", dst_dir.display()))?;

    let src_gui = src_dir.join("surfaceapp.exe");
    let src_guard = src_dir.join("surfaceapp-guardian.exe");
    if !src_gui.exists() || !src_guard.exists() {
        return Err(format!(
            "Arquivos surfaceapp.exe e surfaceapp-guardian.exe devem estar juntos em {}",
            src_dir.display()
        ));
    }

    let dst_gui = dst_dir.join("surfaceapp.exe");
    let dst_guard = dst_dir.join("surfaceapp-guardian.exe");

    copy_exe_with_retry(&src_gui, &dst_gui, "surfaceapp.exe")?;
    copy_exe_with_retry(&src_guard, &dst_guard, "surfaceapp-guardian.exe")?;

    let src_tools = src_dir.join("tools");
    let dst_tools = dst_dir.join("tools");
    if src_tools.exists() && !same_path(&src_tools, &dst_tools) {
        copy_dir_recursive(&src_tools, &dst_tools)
            .map_err(|e| format!("erro copiando tools: {e}"))?;
    }

    on_progress("Preparando permissões da pasta de configurações...");
    crate::config::ensure_common_dir_writable();
    // Sync latest user config (if any was saved to fallback before install) into ProgramData
    let cur_cfg = Config::load();
    let _ = cur_cfg.save();

    on_progress("Liberando opções ocultas de energia...");
    let _ = power::unhide_power_settings();

    on_progress("Criando as 3 tarefas do Windows (usando o Guardião ultra-leve)...");
    let guard_str = dst_guard.to_string_lossy().to_string();
    create_task_xml(
        "SurfaceApp-Vigia",
        &format!("SurfaceApp v{APP_VERSION}: guardião nativo da GTX (soltar tela)"),
        &guard_str,
        "--guardian",
        TaskTrigger::Logon(&user_id),
    )?;
    // Remove optional non-admin HKCU Run fallback once elevated Task Scheduler autostart is active
    let _ = crate::reg::delete_value(
        crate::reg::Root::Hkcu,
        r"Software\Microsoft\Windows\CurrentVersion\Run",
        "SurfaceAppGuardian",
    );
    create_task_xml(
        "SurfaceApp-Boot",
        &format!("SurfaceApp v{APP_VERSION}: reativa a GTX ao ligar o PC"),
        &guard_str,
        "--boot-fix",
        TaskTrigger::Boot,
    )?;
    create_task_xml(
        "SurfaceApp-Limpar",
        &format!("SurfaceApp v{APP_VERSION}: limpa ConfigFlags da GTX (SYSTEM)"),
        &guard_str,
        "--clear-flag",
        TaskTrigger::OnDemand,
    )?;

    on_progress("Criando atalho no Menu Iniciar e entrada em Aplicativos...");
    let _ = create_start_menu_shortcut(&dst_gui, &dst_dir);
    let _ = write_uninstall_entry(&dst_gui, &dst_dir);

    on_progress("Iniciando o Guardião nativo...");
    let _ = run_schtasks(&["/Run", "/TN", "SurfaceApp-Vigia"]);

    // Alt+Apps: esta versao vira a principal/superior e as anteriores somem.
    let mut extra = String::new();
    if cur_cfg.alt_apps_principal {
        match make_principal_and_remove_previous(&dst_gui) {
            Ok(msg) => extra = format!(" {msg}"),
            Err(e) => extra = format!(" (Alt+Apps principal: {e})"),
        }
    }
    crate::log::append(
        "INSTALADOR",
        &format!("SurfaceApp v{APP_VERSION} instalado em {}", dst_dir.display()),
    );
    Ok(format!("Instalado em {} e Guardião nativo iniciado!{extra}", dst_dir.display()))
}

pub fn uninstall_all(mut on_progress: impl FnMut(&str)) -> Result<String, String> {
    if !crate::is_elevated() {
        return Err("Precisa de permissão de Administrador para desinstalar.".to_string());
    }

    on_progress("Parando o Guardião e removendo tarefas...");
    for t in CURRENT_TASKS.iter().chain(LEGACY_TASKS.iter()) {
        let _ = run_schtasks(&["/End", "/TN", t]);
        let _ = run_schtasks(&["/Delete", "/TN", t, "/F"]);
    }
    stop_running_instances();

    on_progress("Garantindo que a GTX fique ativa...");
    let st = PersistentState::load();
    let info = gtx::detect_gtx(if st.gtx_id.is_empty() {
        None
    } else {
        Some(&st.gtx_id)
    });
    if info.state == gtx::GtxState::Disabled && !info.instance_id.is_empty() {
        let _ = gtx::enable_gtx(&info.instance_id);
    }

    on_progress("Restaurando GPU, energia e ViVeTool...");
    let mut cfg = Config::load();
    let _ = gpu_prefs::undo_all_and_disable(&mut cfg);
    let _ = power::restore_all_power(&mut cfg);
    let _ = vive::reset_all_activated(&mut cfg);

    on_progress("Removendo atalho e entrada de desinstalação...");
    let _ = remove_start_menu_shortcut();
    let _ = delete_uninstall_entry();

    // Schedule removal of C:\Program Files\SurfaceApp after exit
    let dst = install_dir();
    if dst.exists() {
        let cmd = format!(
            "(ping -n 4 127.0.0.1 >nul & rmdir /s /q \"{}\")",
            dst.display()
        );
        let _ = Command::new("cmd.exe")
            .args(["/C", &cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }

    crate::log::append("INSTALADOR", "SurfaceApp desinstalado e configurações restauradas.");
    Ok("SurfaceApp desinstalado e valores originais restaurados.".to_string())
}

fn stop_running_instances() {
    let _ = crate::dtx::kill_processes_by_names(&[
        "surfaceapp-guardian.exe".to_string(),
        "surfaceapp.exe".to_string(),
    ]);
}

enum TaskTrigger<'a> {
    Logon(&'a str),
    Boot,
    OnDemand,
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn create_task_xml(
    name: &str,
    desc: &str,
    cmd: &str,
    args: &str,
    trigger: TaskTrigger<'_>,
) -> Result<(), String> {
    let (principal_xml, triggers_xml) = match trigger {
        TaskTrigger::Logon(uid) => {
            let u = xml_escape(uid);
            (
                format!(
                    "<Principal id=\"Author\"><UserId>{u}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal>"
                ),
                format!(
                    "<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{u}</UserId></LogonTrigger></Triggers>"
                ),
            )
        }
        TaskTrigger::Boot => (
            "<Principal id=\"Author\"><UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel></Principal>".to_string(),
            "<Triggers><BootTrigger><Enabled>true</Enabled></BootTrigger></Triggers>".to_string(),
        ),
        TaskTrigger::OnDemand => (
            "<Principal id=\"Author\"><UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel></Principal>".to_string(),
            "<Triggers/>".to_string(),
        ),
    };

    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
        <Task version=\"1.4\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
          <RegistrationInfo><Description>{}</Description></RegistrationInfo>\r\n\
          {triggers_xml}\r\n\
          <Principals>{principal_xml}</Principals>\r\n\
          <Settings>\r\n\
            <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\r\n\
            <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\r\n\
            <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\r\n\
            <AllowHardTerminate>true</AllowHardTerminate>\r\n\
            <StartWhenAvailable>true</StartWhenAvailable>\r\n\
            <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\r\n\
            <Enabled>true</Enabled>\r\n\
            <Hidden>true</Hidden>\r\n\
          </Settings>\r\n\
          <Actions Context=\"Author\"><Exec><Command>{}</Command><Arguments>{}</Arguments></Exec></Actions>\r\n\
        </Task>",
        xml_escape(desc),
        xml_escape(cmd),
        xml_escape(args),
    );

    // Encode UTF-16LE with BOM for schtasks /XML
    let mut bytes = Vec::with_capacity(2 + xml.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }

    let tmp_path = std::env::temp_dir().join(format!("{name}.xml"));
    fs::write(&tmp_path, bytes).map_err(|e| format!("erro criando XML {name}: {e}"))?;
    let res = run_schtasks(&[
        "/Create",
        "/TN",
        name,
        "/XML",
        &tmp_path.to_string_lossy(),
        "/F",
    ]);
    let _ = fs::remove_file(&tmp_path);
    res
}

fn run_schtasks(args: &[&str]) -> Result<(), String> {
    let out = Command::new("schtasks.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("schtasks falhou: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "schtasks {:?}: {}",
            args,
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

fn start_menu_lnk_path() -> PathBuf {
    let pd = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".to_string());
    PathBuf::from(pd).join(r"Microsoft\Windows\Start Menu\Programs\SurfaceApp.lnk")
}

fn create_start_menu_shortcut(target: &Path, workdir: &Path) -> Result<(), String> {
    let lnk = start_menu_lnk_path();
    let script = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.WorkingDirectory='{}';$s.Description='SurfaceApp v{}';$s.Save()",
        lnk.display(),
        target.display(),
        workdir.display(),
        APP_VERSION
    );
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    Ok(())
}

fn remove_start_menu_shortcut() -> Result<(), String> {
    let _ = fs::remove_file(start_menu_lnk_path());
    Ok(())
}

fn write_uninstall_entry(exe: &Path, dir: &Path) -> Result<(), u32> {
    let key = to_wide(UNINSTALL_REG_KEY);
    unsafe {
        let mut h: HKEY = std::ptr::null_mut();
        let mut disp: u32 = 0;
        let rc = RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            std::ptr::null(),
            &mut h,
            &mut disp,
        );
        if rc != 0 {
            return Err(rc);
        }
        let set_sz = |name: &str, val: &str| {
            let n = to_wide(name);
            let v = to_wide(val);
            RegSetValueExW(h, n.as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32);
        };
        let set_dw = |name: &str, val: u32| {
            let n = to_wide(name);
            RegSetValueExW(h, n.as_ptr(), 0, REG_DWORD, &val as *const u32 as *const u8, 4);
        };
        set_sz("DisplayName", "SurfaceApp");
        set_sz("DisplayVersion", APP_VERSION);
        set_sz("Publisher", "SurfaceApp (Rust Nativo)");
        set_sz("DisplayIcon", &exe.to_string_lossy());
        set_sz("UninstallString", &format!("\"{}\" --uninstall", exe.display()));
        set_sz("InstallLocation", &dir.to_string_lossy());
        set_dw("NoModify", 1);
        set_dw("NoRepair", 1);
        RegCloseKey(h);
        Ok(())
    }
}

fn delete_uninstall_entry() -> Result<(), u32> {
    let key = to_wide(UNINSTALL_REG_KEY);
    unsafe {
        let rc = RegDeleteTreeW(HKEY_LOCAL_MACHINE, key.as_ptr());
        if rc == 0 { Ok(()) } else { Err(rc) }
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), &to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::resolve_install_user_id;

    #[test]
    fn test_resolve_install_user_id() {
        assert_eq!(
            resolve_install_user_id(Some("peter"), Some("WORKGROUP"), Some("SURFACEPETER"), Some("SYSTEM")),
            Ok("peter".to_string())
        );
        assert_eq!(
            resolve_install_user_id(None, Some("WORKGROUP"), Some("SURFACEPETER"), Some("peter")),
            Ok("SURFACEPETER\\peter".to_string())
        );
        assert_eq!(
            resolve_install_user_id(None, Some("SURFACEPETER"), Some("SURFACEPETER"), Some("peter")),
            Ok("SURFACEPETER\\peter".to_string())
        );
        assert!(resolve_install_user_id(None, Some("WORKGROUP"), Some("SURFACEPETER"), Some("SYSTEM")).is_err());
        assert!(resolve_install_user_id(None, Some("WORKGROUP"), Some("SURFACEPETER"), Some("SURFACEPETER$")).is_err());
    }
}

/// Alt+Apps abre ESTA versao: grava o ponteiro em C:\ProgramData\SurfaceApp\AltApps
/// e apaga pastas/zips de versoes anteriores (Downloads e prontos), nunca a atual.
pub fn make_principal_and_remove_previous(dst_gui: &Path) -> Result<String, String> {
    let dir = Path::new(r"C:\ProgramData\SurfaceApp\AltApps");
    let _ = fs::create_dir_all(dir);
    let pointer = dir.join("surfaceapp-principal.txt");
    fs::write(&pointer, format!("{}\r\nv{}\r\n", dst_gui.display(), APP_VERSION))
        .map_err(|e| format!("ponteiro Alt+Apps: {e}"))?;
    let removed = cleanup_previous_versions();
    Ok(format!(
        "Alt+Apps agora abre a v{APP_VERSION} (principal); {removed} item(ns) de versao anterior apagado(s)."
    ))
}

fn cleanup_previous_versions() -> usize {
    let mut removed = 0usize;
    let mut roots: Vec<PathBuf> = vec![PathBuf::from(r"C:\ProgramData\SurfaceApp\releases")];
    if let Ok(home) = std::env::var("USERPROFILE") {
        roots.push(Path::new(&home).join("Downloads"));
    }
    for root in roots {
        let Ok(entries) = fs::read_dir(&root) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let is_old_surfaceapp = name.contains("surfaceapp-v")
                && !name.contains(&format!("v{APP_VERSION}"));
            if !is_old_surfaceapp {
                continue;
            }
            let path = entry.path();
            let ok = if path.is_dir() {
                fs::remove_dir_all(&path).is_ok()
            } else {
                fs::remove_file(&path).is_ok()
            };
            if ok {
                removed += 1;
            }
        }
    }
    removed
}
