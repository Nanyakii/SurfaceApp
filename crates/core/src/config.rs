use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

pub fn common_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("SURFACEAPP_COMMON_DIR") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    let base = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".to_string());
    PathBuf::from(base).join("SurfaceApp")
}

/// User-writable fallback directory (`%LOCALAPPDATA%\SurfaceApp`) used ONLY when
/// `SURFACEAPP_COMMON_DIR` is not overridden and `C:\ProgramData\SurfaceApp` is read-only
/// for a non-elevated user (e.g. files previously created by an Admin installer).
pub fn user_fallback_dir() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var("SURFACEAPP_COMMON_DIR") {
        if !custom.trim().is_empty() {
            return None;
        }
    }
    let local = std::env::var("LOCALAPPDATA").ok()?;
    if local.trim().is_empty() {
        return None;
    }
    Some(PathBuf::from(local).join("SurfaceApp"))
}

pub fn user_fallback_config_path() -> Option<PathBuf> {
    user_fallback_dir().map(|d| d.join("config.json"))
}

pub fn user_fallback_log_path() -> Option<PathBuf> {
    user_fallback_dir().map(|d| d.join("surfaceapp.log"))
}

pub fn user_fallback_gpu_registered_path() -> Option<PathBuf> {
    user_fallback_dir().map(|d| d.join("gpu-registrados.txt"))
}

pub fn user_fallback_state_path() -> Option<PathBuf> {
    user_fallback_dir().map(|d| d.join("estado.json"))
}

pub fn user_fallback_status_path() -> Option<PathBuf> {
    user_fallback_dir().map(|d| d.join("status.json"))
}

pub fn active_res_state_path() -> PathBuf {
    common_dir().join("active-res.json")
}

pub fn user_fallback_active_res_state_path() -> Option<PathBuf> {
    user_fallback_dir().map(|d| d.join("active-res.json"))
}

/// Ensure `C:\ProgramData\SurfaceApp` grants Modify access to `BUILTIN\Users` (`*S-1-5-32-545`)
/// when running elevated, so both the elevated Guardian and non-elevated GUI share config/logs cleanly.
pub fn ensure_common_dir_writable() {
    if !crate::is_elevated() {
        return;
    }
    let dir = common_dir();
    let _ = fs::create_dir_all(&dir);
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new("icacls.exe")
        .args([
            dir.to_string_lossy().as_ref(),
            "/grant",
            "*S-1-5-32-545:(OI)(CI)M",
            "/T",
            "/Q",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

pub fn install_dir() -> PathBuf {
    let base = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());
    PathBuf::from(base).join("SurfaceApp")
}

pub fn config_path() -> PathBuf {
    common_dir().join("config.json")
}

pub fn state_path() -> PathBuf {
    common_dir().join("estado.json")
}

pub fn status_path() -> PathBuf {
    common_dir().join("status.json")
}

pub fn log_path() -> PathBuf {
    common_dir().join("surfaceapp.log")
}

pub fn gpu_registered_path() -> PathBuf {
    common_dir().join("gpu-registrados.txt")
}

fn default_true() -> bool {
    true
}

fn default_kbd_led_level() -> u8 {
    2
}

fn default_macro_134_last_key() -> u8 {
    4
}

/// Tecla padrao de marcar posicao: F13 (0x7C). Nao existe no teclado fisico do
/// Surface e nao abre app de print como o F8; qualquer IA consegue enviar via SendInput.
fn default_game_save_pos_vk() -> u32 {
    crate::screen_off::DEFAULT_SAVE_POS_VK
}
fn default_click_cursor_vk() -> u32 { 0x75 } // F6
fn default_click_pos_vk() -> u32 { 0x76 } // F7
fn default_silent_vk() -> u32 { 0x78 } // F9
fn default_macro_trigger_vk() -> u32 { 0x31 } // tecla 1
fn default_api_port() -> u16 { 38472 }
fn default_click_seq_vk() -> u32 { 0x7D } // F14
fn default_click_seq_interval_ms() -> u32 { 250 }

/// Um lugar da sequencia de cliques (v0.6.4), marcado com a tecla de marcar
/// posicao, um depois do outro, e clicado nessa ordem em loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClickPoint { pub x: i32, pub y: i32 }

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum HomeWidgetKind {
    CoolMode,
    PixelsOff,
    BoostMode,
    GuardianStatus,
    QuickRes32,
    LiveTelemetry,
    BatteryDual,
    GameHub,
    CleanMemory,
}

impl HomeWidgetKind {
    pub const ALL: &'static [HomeWidgetKind] = &[
        HomeWidgetKind::CoolMode,
        HomeWidgetKind::PixelsOff,
        HomeWidgetKind::BoostMode,
        HomeWidgetKind::GuardianStatus,
        HomeWidgetKind::QuickRes32,
        HomeWidgetKind::LiveTelemetry,
        HomeWidgetKind::BatteryDual,
        HomeWidgetKind::GameHub,
        HomeWidgetKind::CleanMemory,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HomeWidgetKind::CoolMode => "Esfriar",
            HomeWidgetKind::PixelsOff => "Desligar Pixels",
            HomeWidgetKind::BoostMode => "Modo Boost",
            HomeWidgetKind::GuardianStatus => "Guardião GTX",
            HomeWidgetKind::QuickRes32 => "Resolução 3:2",
            HomeWidgetKind::LiveTelemetry => "Telemetria ao vivo",
            HomeWidgetKind::BatteryDual => "Bateria Dupla",
            HomeWidgetKind::GameHub => "Atalho Jogos",
            HomeWidgetKind::CleanMemory => "Limpar Memória",
        }
    }
}

pub fn default_home_widgets() -> Vec<HomeWidgetKind> {
    vec![
        HomeWidgetKind::CoolMode,
        HomeWidgetKind::PixelsOff,
        HomeWidgetKind::BoostMode,
        HomeWidgetKind::GuardianStatus,
    ]
}

/// Regra individual de resolucao de tela para um jogo especifico.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameResolutionRule {
    /// Caminho completo (ou nome .exe) do executavel do jogo
    pub exe_path: String,
    /// Nome amigavel exibido na interface
    #[serde(default)]
    pub display_name: String,
    /// Largura alvo em pixels (ex: 1620, 1248, 800, 640)
    pub width: u32,
    /// Altura alvo em pixels (ex: 1080, 832, 600, 480)
    pub height: u32,
    /// Rotulo curto opcional do preset (ex: "1/2", "3/8", "1/4", "Mín", "720p")
    #[serde(default)]
    pub preset_tag: String,
    /// Restaurar automaticamente a resolucao anterior ao fechar o jogo
    #[serde(default = "default_true")]
    pub restore_on_exit: bool,
}

impl GameResolutionRule {
    /// Normalized lowercase filename (e.g. "helldivers2.exe") used for anti-cheat-safe matching.
    pub fn exe_name_lower(&self) -> String {
        std::path::Path::new(&self.exe_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&self.exe_path)
            .trim()
            .to_ascii_lowercase()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Nome da janela do popup do SurfaceDTX
    pub janela: String,
    /// Segundos para reativar a GTX se o soltar for cancelado
    pub graca_segundos: u64,
    /// Segundos apos a GTX voltar durante os quais popups sao ignorados (aviso de encaixe)
    pub ignorar_apos_reconexao_seg: u64,
    /// Segundos que a GTX precisa ficar conectada antes de reativar
    pub estabilidade_seg: u64,
    /// Limpar ConfigFlags (marca de desativada) enquanto a tela estiver solta
    pub limpar_flag_ao_soltar: bool,
    /// Filtro opcional de texto (via UIAutomation WPF). Vazio = desligado.
    pub exigir_texto: String,
    /// Nao agir com bateria da tela abaixo deste percentual (0 = desligado)
    pub bateria_minima_tela_pct: u32,
    /// Processos fechados no Plano B se a GTX nao puder ser desativada
    pub plano_b: Vec<String>,
    /// Registrar "RG" completo de cada popup no log
    pub diagnostico: bool,
    /// Modo "tudo na GTX" — DESLIGADO por padrao (requer opt-in consciente)
    pub gpu_modo_tudo: bool,
    /// Intervalo em minutos para limpeza de entradas orfas (e varredura se modo tudo ativo)
    pub gpu_intervalo_min: u64,
    /// Excecoes (trechos de caminho) para nunca alterar no modo tudo na GTX
    pub gpu_excecoes: Vec<String>,
    /// Backup dos valores originais de energia (id -> [ac, dc])
    pub power_originais: BTreeMap<String, [u32; 2]>,
    /// IDs do ViVeTool ativados por este app
    pub vive_ativados: Vec<u32>,
    /// Flag indicando reinicio pendente para recursos do Windows
    pub reiniciar_pendente: bool,
    /// Epoca aproximada do boot em que reiniciar_pendente foi marcado (para auto-limpar apos reiniciar)
    #[serde(default)]
    pub reiniciar_pendente_boot_s: Option<u64>,
    /// Tema escuro (padrao: true)
    pub tema_escuro: bool,
    /// Captura ao vivo da tela na projecao 3D (ativa WDA_EXCLUDEFROMCAPTURE; desligue para permitir prints do SurfaceApp)
    #[serde(default = "default_true")]
    pub live_desktop_capture: bool,

    // --- v0.4.0: Modo Esfriar, Desligar Pixels & Automacao de Jogos ---
    /// Indica se o "Modo Esfriar" (Cool Down) esta ativo intencionalmente
    pub cool_mode_active: bool,
    /// Backup do overlay WinPowerMode antes de entrar no Modo Esfriar
    pub cool_backup_overlay: Option<String>,
    /// Backup dos valores AC antes de entrar no Modo Esfriar
    pub cool_backup_ac: BTreeMap<String, u32>,
    /// Backup dos valores DC (bateria) antes de entrar no Modo Esfriar
    pub cool_backup_dc: BTreeMap<String, u32>,
    /// Atalho global Alt+P para desligar os pixels (Tela Apagada) enquanto o app esta aberto
    pub hotkey_alt_p_enabled: bool,
    /// Ao desligar os pixels, tambem apaga o backlight fisico do painel (SC_MONITORPOWER=2)
    pub screen_off_physical_panel: bool,
    /// Habilita os atalhos de automacao para jogos (F6/F7/F8/F9) enquanto o app esta aberto
    pub game_automation_enabled: bool,
    /// Intervalo do auto-clicker no cursor (F6) em ms (padrao 50 ms = 0.05 s)
    pub click_cursor_interval_ms: u32,
    /// Intervalo do auto-clicker na posicao salva (F7) em ms (padrao 60000 ms = 60 s)
    pub click_pos_interval_ms: u32,
    /// Usar botao direito do mouse no auto-clicker
    pub click_right_button: bool,
    /// Modo silencioso (PostMessage) em vez de fisico (SendInput) com tela apagada
    pub click_silent_when_screen_off: bool,
    /// Habilita macro 3->4->1 na tecla 1 (desligado por padrao para nao atrapalhar digitacao)
    pub macro_134_enabled: bool,
    /// Intervalo do macro 3->4->1 em ms (padrao 100 ms)
    pub macro_134_interval_ms: u32,
    /// Ultima tecla numerica da sequencia do macro antes de voltar ao 1.
    /// 3 = 3->1, 4 = 3->4->1 (padrao), 5 = 3->4->5->1, ..., 10 = 3->4->5->6->7->8->9->0->1
    #[serde(default = "default_macro_134_last_key")]
    pub macro_134_last_key: u8,
    /// Tecla (VK) de marcar a posicao salva do auto-clicker, trocavel na UI.
    /// Padrao F13; opcoes em screen_off::SAVE_POS_KEYS.
    #[serde(default = "default_game_save_pos_vk")]
    pub game_save_pos_vk: u32,
    /// Todas as teclas da automacao sao trocaveis (v0.6.0): clique no cursor,
    /// clique na posicao, silencioso e gatilho do macro. Opcoes F1-F24 etc.
    /// em screen_off::HOTKEY_KEYS. A API local dispensa tecla fisica/sintetica.
    #[serde(default = "default_click_cursor_vk")]
    pub game_click_cursor_vk: u32,
    #[serde(default = "default_click_pos_vk")]
    pub game_click_pos_vk: u32,
    #[serde(default = "default_silent_vk")]
    pub game_silent_vk: u32,
    #[serde(default = "default_macro_trigger_vk")]
    pub game_macro_trigger_vk: u32,
    /// Tecla que liga/desliga a sequencia de cliques em varias posicoes.
    #[serde(default = "default_click_seq_vk")]
    pub game_click_seq_vk: u32,
    /// Lugares da sequencia, na ordem em que foram marcados (max. 50).
    #[serde(default)]
    pub click_seq_positions: Vec<ClickPoint>,
    /// Velocidade da sequencia: ms entre um clique e o proximo lugar.
    #[serde(default = "default_click_seq_interval_ms")]
    pub click_seq_interval_ms: u32,
    /// Ponte/API local (127.0.0.1 + token) para qualquer IA controlar a automacao
    /// direto, sem depender de F fisico nem de tecla injetada.
    #[serde(default = "default_true")]
    pub api_enabled: bool,
    #[serde(default = "default_api_port")]
    pub api_port: u16,
    /// Alt+Apps abre a versao instalada como principal; ao instalar, apaga versoes anteriores.
    #[serde(default = "default_true")]
    pub alt_apps_principal: bool,
    /// Segunda tela virtual (VDD) desativada pelo usuario p/ economizar memoria de video.
    #[serde(default)]
    pub virtual_display_disabled: bool,
    /// Backups de valores originais dos ajustes da aba Jogo / God
    pub tweak_backups: BTreeMap<String, String>,

    // --- v0.4.0+: Resolucao automatica individual por jogo ---
    /// Trocar resolucao automaticamente quando um jogo configurado abrir e restaurar ao fechar
    #[serde(default = "default_true")]
    pub game_res_auto_enabled: bool,
    /// Mapa (exe_path em minusculas -> regra de resolucao do jogo)
    #[serde(default)]
    pub game_resolutions: BTreeMap<String, GameResolutionRule>,

    // --- v0.4.2: Sidebar retratil, widgets da Home, protecao Estudio/God e LED teclado ---
    /// Menu lateral recolhido/fechado
    #[serde(default)]
    pub sidebar_collapsed: bool,
    /// Lista ordenada de widgets exibidos na tela inicial (permite 0, 1 ou N widgets)
    #[serde(default = "default_home_widgets")]
    pub home_widgets: Vec<HomeWidgetKind>,
    /// Indica que o usuario editou os widgets manualmente (preserva 0 ou 1 widget sem restaurar padrao)
    #[serde(default)]
    pub home_widgets_customized: bool,
    /// Bloqueia Modo Estudio inseguro (quando GTX solta/com problema) e protege acoes destrutivas
    #[serde(default = "default_true")]
    pub safe_studio_guard: bool,
    /// Sincroniza brilho do LED do teclado 3D com o nivel configurado/hardware
    #[serde(default = "default_true")]
    pub kbd_led_sync_enabled: bool,
    /// Nivel do LED de retroiluminacao do teclado (0 = apagado, 1..=3 = baixo/medio/alto)
    #[serde(default = "default_kbd_led_level")]
    pub kbd_led_level: u8,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            janela: "SurfaceDTX".to_string(),
            graca_segundos: 12,
            ignorar_apos_reconexao_seg: 15,
            estabilidade_seg: 2,
            limpar_flag_ao_soltar: true,
            exigir_texto: String::new(),
            bateria_minima_tela_pct: 12,
            plano_b: vec![
                "StartMenuExperienceHost".to_string(),
                "CrossDeviceResume".to_string(),
                "msedgewebview2".to_string(),
                "TextInputHost".to_string(),
            ],
            diagnostico: true,
            gpu_modo_tudo: false,
            gpu_intervalo_min: 10,
            gpu_excecoes: Vec::new(),
            power_originais: BTreeMap::new(),
            vive_ativados: Vec::new(),
            reiniciar_pendente: false,
            reiniciar_pendente_boot_s: None,
            tema_escuro: true,
            live_desktop_capture: true,
            cool_mode_active: false,
            cool_backup_overlay: None,
            cool_backup_ac: BTreeMap::new(),
            cool_backup_dc: BTreeMap::new(),
            hotkey_alt_p_enabled: true,
            screen_off_physical_panel: false,
            game_automation_enabled: false,
            click_cursor_interval_ms: 50,
            click_pos_interval_ms: 60_000,
            click_right_button: false,
            click_silent_when_screen_off: false,
            macro_134_enabled: false,
            macro_134_interval_ms: 100,
            macro_134_last_key: default_macro_134_last_key(),
            game_save_pos_vk: default_game_save_pos_vk(),
            game_click_cursor_vk: default_click_cursor_vk(),
            game_click_pos_vk: default_click_pos_vk(),
            game_silent_vk: default_silent_vk(),
            game_macro_trigger_vk: default_macro_trigger_vk(),
            game_click_seq_vk: default_click_seq_vk(),
            click_seq_positions: Vec::new(),
            click_seq_interval_ms: default_click_seq_interval_ms(),
            api_enabled: true,
            api_port: default_api_port(),
            alt_apps_principal: true,
            virtual_display_disabled: false,
            tweak_backups: BTreeMap::new(),
            game_res_auto_enabled: true,
            game_resolutions: BTreeMap::new(),
            sidebar_collapsed: false,
            home_widgets: default_home_widgets(),
            home_widgets_customized: false,
            safe_studio_guard: true,
            kbd_led_sync_enabled: true,
            kbd_led_level: 2,
        }
    }
}

pub(crate) fn atomic_write_text(path: &std::path::Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|e| format!("não consegui criar {}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, text).map_err(|e| format!("falha ao gravar {}: {e}", tmp.display()))?;
    let replaced = match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(_) => fs::copy(&tmp, path)
            .map(|_| ())
            .map_err(|e| format!("sem permissão para salvar {}: {e}", path.display())),
    };
    let _ = fs::remove_file(&tmp);
    replaced
}

pub(crate) fn newest_existing_path(primary: PathBuf, fallback: Option<PathBuf>) -> PathBuf {
    match fallback {
        Some(fb) if fb.exists() => {
            if !primary.exists() {
                fb
            } else {
                match (file_mtime(&fb), file_mtime(&primary)) {
                    (Some(tf), Some(tp)) if tf >= tp => fb,
                    _ => primary,
                }
            }
        }
        _ => primary,
    }
}

pub(crate) fn save_with_fallback(
    primary: &std::path::Path,
    fallback: Option<PathBuf>,
    content: &str,
) -> Result<(), String> {
    match atomic_write_text(primary, content) {
        Ok(()) => {
            if let Some(fb) = fallback {
                if fb.exists() {
                    let _ = atomic_write_text(&fb, content);
                }
            }
            Ok(())
        }
        Err(primary_err) => {
            if let Some(fb) = fallback {
                atomic_write_text(&fb, content)
                    .map_err(|fb_err| format!("{primary_err}; fallback: {fb_err}"))
            } else {
                Err(primary_err)
            }
        }
    }
}

fn file_mtime(path: &std::path::Path) -> Option<std::time::SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

impl Config {
    /// Latest modification time across primary (`ProgramData`) and user fallback (`%LOCALAPPDATA%`)
    /// config files so background watchers hot-reload reliably whether the GUI is elevated or not.
    pub fn latest_mtime() -> Option<std::time::SystemTime> {
        let tp = file_mtime(&config_path());
        let tf = user_fallback_config_path().and_then(|p| file_mtime(&p));
        match (tp, tf) {
            (Some(a), Some(b)) => Some(if a >= b { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    pub fn normalize(&mut self) {
        self.kbd_led_level = self.kbd_led_level.min(3);
        self.click_seq_positions.truncate(50);
        self.click_seq_interval_ms = self.click_seq_interval_ms.clamp(15, 3_600_000);
        if !self.home_widgets_customized && self.home_widgets.is_empty() {
            self.home_widgets = default_home_widgets();
        }
    }

    pub fn load() -> Self {
        let chosen = newest_existing_path(config_path(), user_fallback_config_path());
        let mut cfg: Self = match fs::read_to_string(&chosen) {
            Ok(s) => serde_json::from_str(s.trim_start_matches('\u{feff}')).unwrap_or_default(),
            Err(_) => Self::default(),
        };
        cfg.normalize();
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let mut normalized = self.clone();
        normalized.normalize();
        let json = serde_json::to_string_pretty(&normalized).map_err(|e| e.to_string())?;
        save_with_fallback(&config_path(), user_fallback_config_path(), &json)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistentState {
    pub gtx_id: String,
    pub last_disable_ms: Option<u64>,
    pub last_enable_ms: Option<u64>,
}

impl PersistentState {
    pub fn load() -> Self {
        let chosen = newest_existing_path(state_path(), user_fallback_state_path());
        match fs::read_to_string(&chosen) {
            Ok(s) => serde_json::from_str(s.trim_start_matches('\u{feff}')).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = save_with_fallback(&state_path(), user_fallback_state_path(), &json);
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GuardianStatus {
    pub pid: u32,
    pub versao: String,
    pub atualizado_epoch_s: u64,
    pub situacao: String,
    pub gtx: String,
    pub desativada_por_nos: bool,
    pub ultimo_evento: String,
    pub ultimo_tempo_acao_ms: Option<u64>,
    pub ram_kb: u64,
    pub ram_privada_kb: u64,
    pub motor: String,
}

impl GuardianStatus {
    pub fn load() -> Option<Self> {
        let chosen = newest_existing_path(status_path(), user_fallback_status_path());
        let s = fs::read_to_string(&chosen).ok()?;
        serde_json::from_str(s.trim_start_matches('\u{feff}')).ok()
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string(self) {
            let _ = save_with_fallback(&status_path(), user_fallback_status_path(), &json);
        }
    }

    pub fn is_fresh(&self) -> bool {
        let now = unix_now_secs();
        now.saturating_sub(self.atualizado_epoch_s) <= 65 && self.pid != 0
    }
}

pub fn unix_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
