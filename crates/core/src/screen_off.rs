//! 100% Native Rust Win32 "Desligar Pixels (Tela Apagada)" & Game Automation Engine!
//! Directly inspired by Surface Book 3's Central_Automacao_Surface.bat — rewritten natively
//! with zero PowerShell, zero console window, zero focus stealing, and automatic safety cleanup.
//!
//! Architecture (2 dedicated threads to guarantee zero WH_KEYBOARD_LL timeout/deadlock):
//! 1. `surfaceapp-kb-hook`: Pure zero-sleep Win32 `GetMessageW` pump hosting `WH_KEYBOARD_LL`.
//!    Returns in < 1 us on every keypress — never blocks Windows input or hits LowLevelHooksTimeout.
//! 2. `surfaceapp-screen-auto`: Owns the click-through pure-black overlay window, handles
//!    panel power-off (`SC_MONITORPOWER = 2`), native `\\.\LCD` IOCTL brightness save/restore
//!    with post-wake verification, `SetThreadExecutionState`, and optional game auto-clicker/macro.

use crate::to_wide;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HWND, INVALID_HANDLE_VALUE, LPARAM, LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE,
    KEYBDINPUT, KEYEVENTF_KEYUP, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetCursorPos, GetMessageW, GetSystemMetrics, MsgWaitForMultipleObjectsEx, PeekMessageW,
    PostMessageW, PostThreadMessageW, RegisterClassExW, SendNotifyMessageW, SetCursorPos,
    SetLayeredWindowAttributes, SetWindowPos, SetWindowsHookExW, ShowWindow, TranslateMessage,
    UnhookWindowsHookEx, WindowFromPoint, HHOOK, HWND_BROADCAST, HWND_TOPMOST, KBDLLHOOKSTRUCT,
    LWA_ALPHA, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, SC_MONITORPOWER,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_SYSKEYUP, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

#[link(name = "user32")]
extern "system" {
    fn ScreenToClient(hwnd: HWND, pt: *mut POINT) -> i32;
}

#[link(name = "winmm")]
extern "system" {}

const WM_APP_WAKE: u32 = WM_APP + 1;
const LLKHF_INJECTED: u32 = 0x10;
const MK_LBUTTON: usize = 0x0001;
const MK_RBUTTON: usize = 0x0002;

// Kernel LCD brightness IOCTLs (fast native < 1 ms, no WMI/PowerShell)
const IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS: u32 = 0x0023_0498;
const IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS: u32 = 0x0023_049C;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DisplayBrightness {
    policy: u8,
    ac_brightness: u8,
    dc_brightness: u8,
}

#[derive(Debug, Clone)]
pub struct AutomationSettings {
    pub hotkey_alt_p_enabled: bool,
    pub physical_panel_off: bool,
    pub game_auto_enabled: bool,
    pub click_cursor_interval_ms: u32,
    pub click_pos_interval_ms: u32,
    pub click_right_button: bool,
    pub silent_when_screen_off: bool,
    pub macro_134_enabled: bool,
    pub macro_134_interval_ms: u32,
    /// Ultima tecla da sequencia antes de voltar ao 1 (3..=10, onde 10 = tecla 0)
    pub macro_134_last_key: u8,
    /// VK da tecla de marcar posicao (trocavel; padrao F13)
    pub game_save_pos_vk: u32,
    pub game_click_cursor_vk: u32,
    pub game_click_pos_vk: u32,
    pub game_silent_vk: u32,
    pub game_macro_trigger_vk: u32,
    pub game_click_seq_vk: u32,
    pub click_seq_positions: Vec<(i32, i32)>,
    pub click_seq_interval_ms: u32,
}

/// Opcoes da tecla de marcar posicao: (VK, rotulo). F13 e o padrao porque nao
/// conflita com app de print (F8) nem existe no teclado fisico; qualquer IA envia
/// via SendInput e o hook aceita tecla injetada so nos atalhos de jogo.
pub const SAVE_POS_KEYS: &[(u32, &str)] = &[
    (0x77, "F8"),
    (0x79, "F10"),
    (0x7A, "F11"),
    (0x7B, "F12"),
    (0x7C, "F13"),
    (0x7D, "F14"),
    (0x7E, "F15"),
    (0x2D, "Insert"),
    (0x13, "Pause"),
];
pub const DEFAULT_SAVE_POS_VK: u32 = 0x7C; // F13

/// Todas as teclas oferecidas pros atalhos da automacao (v0.6.0).
/// F13-F24 nao existem no teclado fisico do Surface: servem como tecla
/// "so da IA" via SendInput, sem conflitar com jogo/app nenhum.
/// F1-F12 continuam disponiveis pra uso fisico.
pub const HOTKEY_KEYS: &[(u32, &str)] = &[
    (0x70, "F1"), (0x71, "F2"), (0x72, "F3"), (0x73, "F4"),
    (0x74, "F5"), (0x75, "F6"), (0x76, "F7"), (0x77, "F8"),
    (0x78, "F9"), (0x79, "F10"), (0x7A, "F11"), (0x7B, "F12"),
    (0x7C, "F13"), (0x7D, "F14"), (0x7E, "F15"), (0x7F, "F16"),
    (0x80, "F17"), (0x81, "F18"), (0x82, "F19"), (0x83, "F20"),
    (0x84, "F21"), (0x85, "F22"), (0x86, "F23"), (0x87, "F24"),
    (0x41, "A"), (0x42, "B"), (0x43, "C"), (0x44, "D"), (0x45, "E"), (0x46, "F"),
    (0x47, "G"), (0x48, "H"), (0x49, "I"), (0x4A, "J"), (0x4B, "K"), (0x4C, "L"),
    (0x4D, "M"), (0x4E, "N"), (0x4F, "O"), (0x50, "P"), (0x51, "Q"), (0x52, "R"),
    (0x53, "S"), (0x54, "T"), (0x55, "U"), (0x56, "V"), (0x57, "W"), (0x58, "X"),
    (0x59, "Y"), (0x5A, "Z"),
    (0x30, "0"), (0x31, "1"), (0x32, "2"), (0x33, "3"), (0x34, "4"),
    (0x35, "5"), (0x36, "6"), (0x37, "7"), (0x38, "8"), (0x39, "9"),
    (0x60, "Num 0"), (0x61, "Num 1"), (0x62, "Num 2"), (0x63, "Num 3"),
    (0x64, "Num 4"), (0x65, "Num 5"), (0x66, "Num 6"), (0x67, "Num 7"),
    (0x68, "Num 8"), (0x69, "Num 9"), (0x6A, "Num *"), (0x6B, "Num +"),
    (0x6D, "Num -"), (0x6E, "Num ."), (0x6F, "Num /"),
    (0x25, "Seta Esquerda"), (0x26, "Seta Cima"), (0x27, "Seta Direita"), (0x28, "Seta Baixo"),
    (0x20, "Espaço"), (0x0D, "Enter"), (0x09, "Tab"), (0x08, "Backspace"),
    (0x1B, "Esc"), (0x14, "Caps Lock"),
    (0x2D, "Insert"), (0x2E, "Delete"), (0x24, "Home"), (0x23, "End"),
    (0x21, "Page Up"), (0x22, "Page Down"), (0x13, "Pause"),
    (0x91, "Scroll Lock"), (0x2C, "Print Screen"),
    (0x11, "Ctrl"), (0xA2, "Ctrl Esquerdo"), (0xA3, "Ctrl Direito"),
    (0x10, "Shift"), (0xA0, "Shift Esquerdo"), (0xA1, "Shift Direito"),
    (0x12, "Alt"), (0xA4, "Alt Esquerdo"), (0xA5, "Alt Direito"),
    (0x5B, "Win Esquerdo"), (0x5C, "Win Direito"), (0x5D, "Menu"),
    (0xBA, ";"), (0xBB, "="), (0xBC, ","), (0xBD, "-"), (0xBE, "."),
    (0xBF, "/"), (0xC0, "`"), (0xDB, "["), (0xDC, "\\"), (0xDD, "]"), (0xDE, "'"),
];

/// Gatilho do macro: qualquer tecla tambem. O hook so aceita gatilho
/// INJETADO fora da sequencia do macro, pra ele nao se auto-disparar.
pub const MACRO_TRIGGER_KEYS: &[(u32, &str)] = HOTKEY_KEYS;

pub fn hotkey_label(vk: u32) -> &'static str {
    HOTKEY_KEYS.iter().chain(MACRO_TRIGGER_KEYS.iter())
        .find(|(k, _)| *k == vk).map(|(_, l)| *l).unwrap_or("Tecla")
}

pub fn sanitize_hotkey_vk(vk: u32, default_vk: u32) -> u32 {
    if HOTKEY_KEYS.iter().any(|(k, _)| *k == vk) { vk } else { default_vk }
}

pub fn sanitize_macro_trigger_vk(vk: u32) -> u32 {
    if MACRO_TRIGGER_KEYS.iter().any(|(k, _)| *k == vk) { vk } else { 0x31 }
}

pub fn sanitize_save_pos_vk(vk: u32) -> u32 {
    sanitize_hotkey_vk(vk, DEFAULT_SAVE_POS_VK)
}

pub fn save_pos_key_label(vk: u32) -> &'static str {
    hotkey_label(vk)
}

impl Default for AutomationSettings {
    fn default() -> Self {
        Self {
            hotkey_alt_p_enabled: true,
            physical_panel_off: false,
            game_auto_enabled: false,
            click_cursor_interval_ms: 50,
            click_pos_interval_ms: 60_000,
            click_right_button: false,
            silent_when_screen_off: false,
            macro_134_enabled: false,
            macro_134_interval_ms: 100,
            macro_134_last_key: 4,
            game_save_pos_vk: DEFAULT_SAVE_POS_VK,
            game_click_cursor_vk: 0x75,
            game_click_pos_vk: 0x76,
            game_silent_vk: 0x78,
            game_macro_trigger_vk: 0x31,
            game_click_seq_vk: 0x7D,
            click_seq_positions: Vec::new(),
            click_seq_interval_ms: 250,
        }
    }
}

/// Sequencia de VKs do macro da tecla 1: 3, 4, ..., ultima, e volta ao 1.
/// `last_key` e limitado a 3..=10 (10 representa a tecla 0).
/// Ex.: 3 -> [3, 1]; 4 -> [3, 4, 1]; 10 -> [3, 4, 5, 6, 7, 8, 9, 0, 1].
pub fn macro_134_sequence(last_key: u8) -> Vec<u16> {
    let last = last_key.clamp(3, 10);
    let mut seq: Vec<u16> = (3..=last).map(|d| if d == 10 { 0x30 } else { 0x30 + d as u16 }).collect();
    seq.push(0x31); // volta ao 1
    seq
}

#[derive(Debug, Clone, Default)]
pub struct AutomationSnapshot {
    pub screen_off: bool,
    pub hook_installed: bool,
    pub hotkey_alt_p_enabled: bool,
    pub physical_panel_off: bool,
    pub game_auto_enabled: bool,
    pub click_cursor_active: bool,
    pub click_pos_active: bool,
    pub click_seq_active: bool,
    pub click_seq_positions: Vec<(i32, i32)>,
    pub click_seq_next: usize,
    pub saved_pos: Option<(i32, i32)>,
    pub silent_when_screen_off: bool,
    pub macro_134_enabled: bool,
    pub macro_134_active: bool,
    pub total_clicks: u64,
    pub kbd_cleaning_locked: bool,
}

struct SharedState {
    stop_flag: AtomicBool,
    hook_installed: AtomicBool,
    screen_off: AtomicBool,
    kbd_cleaning_lock: AtomicBool,

    // Settings (atomics for zero-lock access inside hook callback & worker loop)
    hotkey_alt_p_enabled: AtomicBool,
    physical_panel_off: AtomicBool,
    game_auto_enabled: AtomicBool,
    click_cursor_interval_ms: AtomicU32,
    click_pos_interval_ms: AtomicU32,
    click_right_button: AtomicBool,
    silent_when_screen_off: AtomicBool,
    macro_134_enabled: AtomicBool,
    macro_134_interval_ms: AtomicU32,
    macro_134_last_key: AtomicU8,
    game_save_pos_vk: AtomicU32,
    game_click_cursor_vk: AtomicU32,
    game_click_pos_vk: AtomicU32,
    game_silent_vk: AtomicU32,
    game_macro_trigger_vk: AtomicU32,
    game_click_seq_vk: AtomicU32,
    click_seq_interval_ms: AtomicU32,
    click_seq_positions: Mutex<Vec<(i32, i32)>>,

    // Runtime action requests & states
    req_toggle_screen: AtomicBool,
    req_enter_screen_off: AtomicBool,
    req_wake_screen: AtomicBool,
    req_toggle_cursor_click: AtomicBool,
    req_toggle_pos_click: AtomicBool,
    req_save_pos: AtomicBool,
    req_toggle_silent: AtomicBool,
    req_toggle_seq: AtomicBool,

    click_cursor_active: AtomicBool,
    click_pos_active: AtomicBool,
    click_seq_active: AtomicBool,
    click_seq_next: std::sync::atomic::AtomicUsize,
    pos_saved: AtomicBool,
    pos_x: AtomicI32,
    pos_y: AtomicI32,
    macro_134_active: AtomicBool,
    macro_134_reset: AtomicBool,
    total_clicks: AtomicU64,

    hook_tid: AtomicU32,
    worker_tid: AtomicU32,
    used_physical_panel: AtomicBool,
}

impl SharedState {
    fn wake_worker(&self) {
        let tid = self.worker_tid.load(Ordering::Acquire);
        if tid != 0 {
            unsafe {
                PostThreadMessageW(tid, WM_APP_WAKE, 0, 0);
            }
        }
    }
}

// Global hook context (WH_KEYBOARD_LL callback has no user-data pointer on Win32)
static HOOK_SHARED_PTR: std::sync::atomic::AtomicPtr<SharedState> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
static HOOK_HANDLE: std::sync::atomic::AtomicPtr<c_void> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

static P_HELD: AtomicBool = AtomicBool::new(false);
static ESC_HELD: AtomicBool = AtomicBool::new(false);
static LAST_ESC_MS: AtomicI64 = AtomicI64::new(-10_000);
static ENTERED_SCREEN_OFF_MS: AtomicI64 = AtomicI64::new(0);
static ENTRY_MOUSE_X: AtomicI32 = AtomicI32::new(0);
static ENTRY_MOUSE_Y: AtomicI32 = AtomicI32::new(0);
static KEY1_HELD: AtomicBool = AtomicBool::new(false);
static F6_HELD: AtomicBool = AtomicBool::new(false);
static F7_HELD: AtomicBool = AtomicBool::new(false);
static SAVE_POS_HELD: AtomicBool = AtomicBool::new(false);
static F9_HELD: AtomicBool = AtomicBool::new(false);
static SEQ_HELD: AtomicBool = AtomicBool::new(false);

fn reset_hook_key_states() {
    P_HELD.store(false, Ordering::Relaxed);
    ESC_HELD.store(false, Ordering::Relaxed);
    LAST_ESC_MS.store(-10_000, Ordering::Relaxed);
    KEY1_HELD.store(false, Ordering::Relaxed);
    F6_HELD.store(false, Ordering::Relaxed);
    F7_HELD.store(false, Ordering::Relaxed);
    SAVE_POS_HELD.store(false, Ordering::Relaxed);
    F9_HELD.store(false, Ordering::Relaxed);
    SEQ_HELD.store(false, Ordering::Relaxed);
}

fn is_modifier_or_altp_vk(vk: u32) -> bool {
    matches!(
        vk,
        0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C | 0x50
    )
}

fn monotonic_ms() -> i64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let t0 = START.get_or_init(Instant::now);
    t0.elapsed().as_millis() as i64
}

unsafe extern "system" fn kb_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let hook = HOOK_HANDLE.load(Ordering::Relaxed) as HHOOK;
    if code >= 0 && lparam != 0 {
        let ptr = HOOK_SHARED_PTR.load(Ordering::Acquire);
        if !ptr.is_null() {
            let st = &*ptr;
            if st.kbd_cleaning_lock.load(Ordering::Acquire) {
                return 1;
            }
            let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
            let injected = (kb.flags & LLKHF_INJECTED) != 0;
            let msg = wparam as u32;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

            if !injected {
                let alt_down = ((GetAsyncKeyState(0x12) as u16) & 0x8000) != 0
                    || ((GetAsyncKeyState(0xA4) as u16) & 0x8000) != 0
                    || ((GetAsyncKeyState(0xA5) as u16) & 0x8000) != 0;

                // Alt + P -> Toggle Pixels Off / Tela Apagada
                if kb.vkCode == 0x50 {
                    if is_down && alt_down && !P_HELD.swap(true, Ordering::Relaxed) {
                        if st.hotkey_alt_p_enabled.load(Ordering::Relaxed)
                            || st.screen_off.load(Ordering::Relaxed)
                        {
                            st.req_toggle_screen.store(true, Ordering::Release);
                            st.wake_worker();
                        }
                    } else if is_up {
                        P_HELD.store(false, Ordering::Relaxed);
                    }
                }

                // Wake handling while screen is off:
                // - Normal mode (game_auto_enabled=false): Esc 1x or any non-modifier key (after 650ms debounce) wakes immediately.
                // - Game auto mode (game_auto_enabled=true): keep Esc 2x within 600ms so accidental taps/macros stay protected.
                if kb.vkCode == 0x1B {
                    if is_down && !ESC_HELD.swap(true, Ordering::Relaxed) {
                        if st.screen_off.load(Ordering::Relaxed) {
                            if !st.game_auto_enabled.load(Ordering::Relaxed) {
                                st.req_wake_screen.store(true, Ordering::Release);
                                st.wake_worker();
                            } else {
                                let now_ms = monotonic_ms();
                                let prev = LAST_ESC_MS.swap(now_ms, Ordering::Relaxed);
                                if now_ms - prev <= 600 {
                                    st.req_wake_screen.store(true, Ordering::Release);
                                    st.wake_worker();
                                }
                            }
                        }
                    } else if is_up {
                        ESC_HELD.store(false, Ordering::Relaxed);
                    }
                } else if is_down
                    && st.screen_off.load(Ordering::Relaxed)
                    && !st.game_auto_enabled.load(Ordering::Relaxed)
                    && !is_modifier_or_altp_vk(kb.vkCode)
                    && monotonic_ms() - ENTERED_SCREEN_OFF_MS.load(Ordering::Acquire) >= 650
                {
                    st.req_wake_screen.store(true, Ordering::Release);
                    st.wake_worker();
                }

                if kb.vkCode == st.game_macro_trigger_vk.load(Ordering::Relaxed) && st.game_auto_enabled.load(Ordering::Relaxed) && st.macro_134_enabled.load(Ordering::Relaxed) {
                        if is_down && !KEY1_HELD.swap(true, Ordering::Relaxed) {
                            if !st.screen_off.load(Ordering::Relaxed) {
                                let next = !st.macro_134_active.load(Ordering::Relaxed);
                                st.macro_134_active.store(next, Ordering::Relaxed);
                                if next {
                                    st.macro_134_reset.store(true, Ordering::Release);
                                }
                                st.wake_worker();
                            }
                        } else if is_up {
                            KEY1_HELD.store(false, Ordering::Relaxed);
                        }
                    }
                }

                // Game Automation hotkeys (ONLY active when enabled by user).
                // Aceita tecla INJETADA (SendInput) de proposito: e assim que o
                // A IA ativa a automacao remotamente. Antes o bloco inteiro
                // ficava dentro de `if !injected` e o F8 sintetico era ignorado
                // (e ainda abria o app de print). Macro da tecla 1, Alt+P e Esc
                // continuam so fisicos acima, entao o macro nao se auto-dispara.
                if st.game_auto_enabled.load(Ordering::Relaxed) {
                    // Gatilho do macro fora da tecla 1 (F13+): aceita injetado,
                    // a sequencia aperta digitos, entao nao se auto-dispara.
                    let trig = st.game_macro_trigger_vk.load(Ordering::Relaxed);
                    let trig_in_seq = macro_134_sequence(st.macro_134_last_key.load(Ordering::Relaxed)).iter().any(|v| *v as u32 == trig);
                    if injected && !trig_in_seq && kb.vkCode == trig
                        && st.macro_134_enabled.load(Ordering::Relaxed)
                        && !st.screen_off.load(Ordering::Relaxed)
                    {
                        if is_down && !KEY1_HELD.swap(true, Ordering::Relaxed) {
                            let next = !st.macro_134_active.load(Ordering::Relaxed);
                            st.macro_134_active.store(next, Ordering::Relaxed);
                            if next { st.macro_134_reset.store(true, Ordering::Release); }
                            st.wake_worker();
                        } else if is_up {
                            KEY1_HELD.store(false, Ordering::Relaxed);
                        }
                    }
                    if kb.vkCode == st.game_click_cursor_vk.load(Ordering::Relaxed) {
                        if is_down && !F6_HELD.swap(true, Ordering::Relaxed) {
                            st.req_toggle_cursor_click.store(true, Ordering::Release);
                            st.wake_worker();
                        } else if is_up {
                            F6_HELD.store(false, Ordering::Relaxed);
                        }
                    }
                    if kb.vkCode == st.game_click_pos_vk.load(Ordering::Relaxed) {
                        if is_down && !F7_HELD.swap(true, Ordering::Relaxed) {
                            st.req_toggle_pos_click.store(true, Ordering::Release);
                            st.wake_worker();
                        } else if is_up {
                            F7_HELD.store(false, Ordering::Relaxed);
                        }
                    }
                    // Marcar posicao: tecla trocavel (padrao F13, sem conflito)
                    if kb.vkCode == st.game_save_pos_vk.load(Ordering::Relaxed) {
                        if is_down && !SAVE_POS_HELD.swap(true, Ordering::Relaxed) {
                            st.req_save_pos.store(true, Ordering::Release);
                            st.wake_worker();
                        } else if is_up {
                            SAVE_POS_HELD.store(false, Ordering::Relaxed);
                        }
                    }
                    if kb.vkCode == st.game_silent_vk.load(Ordering::Relaxed) {
                        if is_down && !F9_HELD.swap(true, Ordering::Relaxed) {
                            st.req_toggle_silent.store(true, Ordering::Release);
                            st.wake_worker();
                        } else if is_up {
                            F9_HELD.store(false, Ordering::Relaxed);
                        }
                    }
                    if kb.vkCode == st.game_click_seq_vk.load(Ordering::Relaxed) {
                        if is_down && !SEQ_HELD.swap(true, Ordering::Relaxed) {
                            st.req_toggle_seq.store(true, Ordering::Release);
                            st.wake_worker();
                        } else if is_up {
                            SEQ_HELD.store(false, Ordering::Relaxed);
                        }
                    }
                }
        }
    }
    CallNextHookEx(hook, code, wparam, lparam)
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub struct ScreenAutomationHandle {
    shared: Arc<SharedState>,
    hook_join: Option<JoinHandle<()>>,
    worker_join: Option<JoinHandle<()>>,
}

impl ScreenAutomationHandle {
    pub fn start(initial: AutomationSettings) -> Self {
        let shared = Arc::new(SharedState {
            stop_flag: AtomicBool::new(false),
            hook_installed: AtomicBool::new(false),
            screen_off: AtomicBool::new(false),
            kbd_cleaning_lock: AtomicBool::new(false),
            hotkey_alt_p_enabled: AtomicBool::new(initial.hotkey_alt_p_enabled),
            physical_panel_off: AtomicBool::new(initial.physical_panel_off),
            game_auto_enabled: AtomicBool::new(initial.game_auto_enabled),
            click_cursor_interval_ms: AtomicU32::new(initial.click_cursor_interval_ms.clamp(15, 600_000)),
            click_pos_interval_ms: AtomicU32::new(initial.click_pos_interval_ms.clamp(15, 3_600_000)),
            click_right_button: AtomicBool::new(initial.click_right_button),
            silent_when_screen_off: AtomicBool::new(initial.silent_when_screen_off),
            macro_134_enabled: AtomicBool::new(initial.macro_134_enabled),
            macro_134_interval_ms: AtomicU32::new(initial.macro_134_interval_ms.clamp(25, 10_000)),
            macro_134_last_key: AtomicU8::new(initial.macro_134_last_key.clamp(3, 10)),
            game_save_pos_vk: AtomicU32::new(sanitize_hotkey_vk(initial.game_save_pos_vk, DEFAULT_SAVE_POS_VK)),
            game_click_cursor_vk: AtomicU32::new(sanitize_hotkey_vk(initial.game_click_cursor_vk, 0x75)),
            game_click_pos_vk: AtomicU32::new(sanitize_hotkey_vk(initial.game_click_pos_vk, 0x76)),
            game_silent_vk: AtomicU32::new(sanitize_hotkey_vk(initial.game_silent_vk, 0x78)),
            game_macro_trigger_vk: AtomicU32::new(sanitize_macro_trigger_vk(initial.game_macro_trigger_vk)),
            game_click_seq_vk: AtomicU32::new(sanitize_hotkey_vk(initial.game_click_seq_vk, 0x7D)),
            click_seq_interval_ms: AtomicU32::new(initial.click_seq_interval_ms.clamp(15, 3_600_000)),
            click_seq_positions: Mutex::new(initial.click_seq_positions.iter().take(50).copied().collect()),
            req_toggle_screen: AtomicBool::new(false),
            req_enter_screen_off: AtomicBool::new(false),
            req_wake_screen: AtomicBool::new(false),
            req_toggle_cursor_click: AtomicBool::new(false),
            req_toggle_pos_click: AtomicBool::new(false),
            req_save_pos: AtomicBool::new(false),
            req_toggle_silent: AtomicBool::new(false),
            req_toggle_seq: AtomicBool::new(false),
            click_cursor_active: AtomicBool::new(false),
            click_pos_active: AtomicBool::new(false),
            click_seq_active: AtomicBool::new(false),
            click_seq_next: std::sync::atomic::AtomicUsize::new(0),
            pos_saved: AtomicBool::new(false),
            pos_x: AtomicI32::new(0),
            pos_y: AtomicI32::new(0),
            macro_134_active: AtomicBool::new(false),
            macro_134_reset: AtomicBool::new(false),
            total_clicks: AtomicU64::new(0),
            hook_tid: AtomicU32::new(0),
            worker_tid: AtomicU32::new(0),
            used_physical_panel: AtomicBool::new(false),
        });

        let st_hook = Arc::clone(&shared);
        let hook_join = thread::Builder::new()
            .name("surfaceapp-kb-hook".to_string())
            .spawn(move || hook_thread_loop(st_hook))
            .ok();

        let st_worker = Arc::clone(&shared);
        let worker_join = thread::Builder::new()
            .name("surfaceapp-screen-auto".to_string())
            .spawn(move || worker_loop(st_worker))
            .ok();

        Self {
            shared,
            hook_join,
            worker_join,
        }
    }

    pub fn update_settings(&self, s: &AutomationSettings) {
        self.shared
            .hotkey_alt_p_enabled
            .store(s.hotkey_alt_p_enabled, Ordering::Relaxed);
        self.shared
            .physical_panel_off
            .store(s.physical_panel_off, Ordering::Relaxed);
        self.shared
            .game_auto_enabled
            .store(s.game_auto_enabled, Ordering::Relaxed);
        if !s.game_auto_enabled {
            self.shared.click_cursor_active.store(false, Ordering::Relaxed);
            self.shared.click_pos_active.store(false, Ordering::Relaxed);
            self.shared.click_seq_active.store(false, Ordering::Relaxed);
            self.shared.macro_134_active.store(false, Ordering::Relaxed);
        }
        self.shared
            .click_cursor_interval_ms
            .store(s.click_cursor_interval_ms.clamp(15, 600_000), Ordering::Relaxed);
        self.shared
            .click_pos_interval_ms
            .store(s.click_pos_interval_ms.clamp(15, 3_600_000), Ordering::Relaxed);
        self.shared
            .click_right_button
            .store(s.click_right_button, Ordering::Relaxed);
        self.shared
            .silent_when_screen_off
            .store(s.silent_when_screen_off, Ordering::Relaxed);
        self.shared
            .macro_134_enabled
            .store(s.macro_134_enabled, Ordering::Relaxed);
        if !s.macro_134_enabled {
            self.shared.macro_134_active.store(false, Ordering::Relaxed);
        }
        self.shared
            .macro_134_interval_ms
            .store(s.macro_134_interval_ms.clamp(25, 10_000), Ordering::Relaxed);
        self.shared.game_save_pos_vk.store(sanitize_hotkey_vk(s.game_save_pos_vk, DEFAULT_SAVE_POS_VK), Ordering::Relaxed);
        self.shared.game_click_cursor_vk.store(sanitize_hotkey_vk(s.game_click_cursor_vk, 0x75), Ordering::Relaxed);
        self.shared.game_click_pos_vk.store(sanitize_hotkey_vk(s.game_click_pos_vk, 0x76), Ordering::Relaxed);
        self.shared.game_silent_vk.store(sanitize_hotkey_vk(s.game_silent_vk, 0x78), Ordering::Relaxed);
        self.shared.game_macro_trigger_vk.store(sanitize_macro_trigger_vk(s.game_macro_trigger_vk), Ordering::Relaxed);
        self.shared.game_click_seq_vk.store(sanitize_hotkey_vk(s.game_click_seq_vk, 0x7D), Ordering::Relaxed);
        self.shared.click_seq_interval_ms.store(s.click_seq_interval_ms.clamp(15, 3_600_000), Ordering::Relaxed);
        if let Ok(mut v) = self.shared.click_seq_positions.lock() {
            *v = s.click_seq_positions.iter().take(50).copied().collect();
        }
        let last_key = s.macro_134_last_key.clamp(3, 10);
        if self.shared.macro_134_last_key.swap(last_key, Ordering::Relaxed) != last_key {
            // Sequencia mudou: recomeca do 3 na proxima execucao
            self.shared.macro_134_reset.store(true, Ordering::Release);
        }
    }

    pub fn enter_screen_off(&self) {
        self.shared.req_enter_screen_off.store(true, Ordering::Release);
        self.shared.wake_worker();
    }

    pub fn wake_screen(&self) {
        self.shared.req_wake_screen.store(true, Ordering::Release);
        self.shared.wake_worker();
    }

    pub fn toggle_screen_off(&self) {
        self.shared.req_toggle_screen.store(true, Ordering::Release);
        self.shared.wake_worker();
    }

    pub fn stop_all_macros(&self) {
        self.shared.click_cursor_active.store(false, Ordering::Relaxed);
        self.shared.click_pos_active.store(false, Ordering::Relaxed);
        self.shared.click_seq_active.store(false, Ordering::Relaxed);
        self.shared.macro_134_active.store(false, Ordering::Relaxed);
    }

    pub fn set_kbd_cleaning_lock(&self, locked: bool) {
        self.shared
            .kbd_cleaning_lock
            .store(locked, Ordering::Release);
        reset_hook_key_states();
    }

    pub fn is_kbd_cleaning_locked(&self) -> bool {
        self.shared.kbd_cleaning_lock.load(Ordering::Acquire)
    }

    // --- Controle direto (API local v0.6.0): sem tecla fisica nem sintetica ---
    pub fn set_click_seq_active(&self, on: bool) {
        self.shared.click_seq_active.store(on, Ordering::Relaxed);
        if on {
            self.shared.click_cursor_active.store(false, Ordering::Relaxed);
            self.shared.click_pos_active.store(false, Ordering::Relaxed);
            self.shared.click_seq_next.store(0, Ordering::Relaxed);
        }
        self.shared.wake_worker();
    }
    pub fn set_click_seq_positions(&self, positions: Vec<(i32, i32)>) {
        if let Ok(mut v) = self.shared.click_seq_positions.lock() {
            *v = positions.into_iter().take(50).collect();
        }
        self.shared.click_seq_next.store(0, Ordering::Relaxed);
        self.shared.wake_worker();
    }
    pub fn set_click_cursor_active(&self, on: bool) {
        self.shared.click_cursor_active.store(on, Ordering::Relaxed);
        if on { self.shared.click_pos_active.store(false, Ordering::Relaxed); self.shared.click_seq_active.store(false, Ordering::Relaxed); }
        self.shared.wake_worker();
    }
    pub fn set_click_pos_active(&self, on: bool) {
        if on && !self.shared.pos_saved.load(Ordering::Relaxed) {
            self.mark_position_at(None);
        }
        self.shared.click_pos_active.store(on, Ordering::Relaxed);
        if on { self.shared.click_cursor_active.store(false, Ordering::Relaxed); self.shared.click_seq_active.store(false, Ordering::Relaxed); }
        self.shared.wake_worker();
    }
    pub fn set_macro_active(&self, on: bool) {
        self.shared.macro_134_active.store(on, Ordering::Relaxed);
        if on { self.shared.macro_134_reset.store(true, Ordering::Release); }
        self.shared.wake_worker();
    }
    pub fn set_silent(&self, on: bool) {
        self.shared.silent_when_screen_off.store(on, Ordering::Relaxed);
        self.shared.wake_worker();
    }
    /// Marca posicao salva; None = onde o cursor esta agora.
    pub fn mark_position_at(&self, pos: Option<(i32, i32)>) -> Option<(i32, i32)> {
        let (x, y) = match pos {
            Some(p) => p,
            None => {
                let mut pt = POINT { x: 0, y: 0 };
                if unsafe { GetCursorPos(&mut pt) } == 0 { return None; }
                (pt.x, pt.y)
            }
        };
        self.shared.pos_x.store(x, Ordering::Relaxed);
        self.shared.pos_y.store(y, Ordering::Relaxed);
        self.shared.pos_saved.store(true, Ordering::Relaxed);
        if let Ok(mut v) = self.shared.click_seq_positions.lock() {
            if v.len() < 50 { v.push((x, y)); }
        }
        Some((x, y))
    }
    pub fn cursor_pos(&self) -> Option<(i32, i32)> {
        let mut pt = POINT { x: 0, y: 0 };
        if unsafe { GetCursorPos(&mut pt) } != 0 { Some((pt.x, pt.y)) } else { None }
    }
    pub fn move_cursor(&self, x: i32, y: i32) {
        unsafe { SetCursorPos(x, y); }
    }
    pub fn click_at(&self, pos: Option<(i32, i32)>, right_btn: bool) {
        match pos {
            Some((x, y)) => hardware_click(true, x, y, right_btn),
            None => hardware_click(false, 0, 0, right_btn),
        }
        self.shared.total_clicks.fetch_add(1, Ordering::Relaxed);
    }
    pub fn press_key_vk(&self, vk: u32) {
        if (1..=0xFE).contains(&vk) { press_key(vk as u16); }
    }
    pub fn type_text(&self, text: &str) {
        type_text_unicode(text);
    }

    pub fn snapshot(&self) -> AutomationSnapshot {
        let pos = if self.shared.pos_saved.load(Ordering::Relaxed) {
            Some((
                self.shared.pos_x.load(Ordering::Relaxed),
                self.shared.pos_y.load(Ordering::Relaxed),
            ))
        } else {
            None
        };
        AutomationSnapshot {
            screen_off: self.shared.screen_off.load(Ordering::Relaxed),
            hook_installed: self.shared.hook_installed.load(Ordering::Relaxed),
            hotkey_alt_p_enabled: self.shared.hotkey_alt_p_enabled.load(Ordering::Relaxed),
            physical_panel_off: self.shared.physical_panel_off.load(Ordering::Relaxed),
            game_auto_enabled: self.shared.game_auto_enabled.load(Ordering::Relaxed),
            click_cursor_active: self.shared.click_cursor_active.load(Ordering::Relaxed),
            click_pos_active: self.shared.click_pos_active.load(Ordering::Relaxed),
            click_seq_active: self.shared.click_seq_active.load(Ordering::Relaxed),
            click_seq_positions: self.shared.click_seq_positions.lock().map(|v| v.clone()).unwrap_or_default(),
            click_seq_next: self.shared.click_seq_next.load(Ordering::Relaxed),
            saved_pos: pos,
            silent_when_screen_off: self.shared.silent_when_screen_off.load(Ordering::Relaxed),
            macro_134_enabled: self.shared.macro_134_enabled.load(Ordering::Relaxed),
            macro_134_active: self.shared.macro_134_active.load(Ordering::Relaxed),
            total_clicks: self.shared.total_clicks.load(Ordering::Relaxed),
            kbd_cleaning_locked: self.shared.kbd_cleaning_lock.load(Ordering::Acquire),
        }
    }
}

/// Synthesize a soft ~140ms PCM WAV chime in memory and play asynchronously via `PlaySoundW` (`winmm`).
pub fn play_soft_lock_chime(locked: bool) {
    static LOCK_WAV: OnceLock<Vec<u8>> = OnceLock::new();
    static UNLOCK_WAV: OnceLock<Vec<u8>> = OnceLock::new();

    let wav = if locked {
        LOCK_WAV.get_or_init(|| build_soft_chime_wav(true))
    } else {
        UNLOCK_WAV.get_or_init(|| build_soft_chime_wav(false))
    };

    unsafe {
        let _ = PlaySoundW(
            wav.as_ptr() as *const u16,
            std::ptr::null_mut(),
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

fn build_soft_chime_wav(locked: bool) -> Vec<u8> {
    let sample_rate: u32 = 22_050;
    let total_samples: usize = ((sample_rate as usize) * 140) / 1000; // ~140ms
    let data_bytes = total_samples * 2;
    let mut buf = Vec::with_capacity(44 + data_bytes);

    // RIFF/WAVE header (PCM 16-bit mono)
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&((36 + data_bytes) as u32).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&(data_bytes as u32).to_le_bytes());

    let split = (total_samples * 45) / 100;
    let (f1, f2) = if locked {
        (784.0_f32, 587.33_f32) // Soft closing G5 -> D5
    } else {
        (587.33_f32, 880.0_f32) // Soft opening D5 -> A5
    };

    for i in 0..total_samples {
        let t = i as f32 / sample_rate as f32;
        let freq = if i < split { f1 } else { f2 };
        let local_i = if i < split { i } else { i - split };
        let local_len = if i < split { split } else { total_samples - split };
        let u = local_i as f32 / local_len.max(1) as f32;
        let attack = (u * 8.0).min(1.0);
        let decay = (1.0 - u).powf(1.65);
        let env = attack * decay;
        let wave = (2.0 * std::f32::consts::PI * freq * t).sin()
            + 0.22 * (2.0 * std::f32::consts::PI * (freq * 2.0) * t).sin();
        let sample = (wave * env * 0.20 * i16::MAX as f32)
            .clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        buf.extend_from_slice(&sample.to_le_bytes());
    }

    buf
}

impl Drop for ScreenAutomationHandle {
    fn drop(&mut self) {
        self.shared.kbd_cleaning_lock.store(false, Ordering::Release);
        self.shared.stop_flag.store(true, Ordering::Release);

        // 1. Stop dedicated hook thread first (retry briefly in case thread hasn't created its queue yet)
        for _ in 0..10 {
            let htid = self.shared.hook_tid.load(Ordering::Acquire);
            if htid != 0 {
                if unsafe { PostThreadMessageW(htid, WM_QUIT, 0, 0) } != 0 {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        if let Some(hj) = self.hook_join.take() {
            let _ = hj.join();
        }

        // 2. Stop worker thread (guaranteed to exit_screen_off + restore brightness before returning)
        let wtid = self.shared.worker_tid.load(Ordering::Acquire);
        if wtid != 0 {
            unsafe {
                PostThreadMessageW(wtid, WM_QUIT, 0, 0);
            }
        }
        if let Some(wj) = self.worker_join.take() {
            let _ = wj.join();
        }
    }
}

/// Dedicated ZERO-SLEEP thread strictly for `WH_KEYBOARD_LL` message dispatch.
/// Guarantees Windows never times out or silently removes the global keyboard hook!
fn hook_thread_loop(st: Arc<SharedState>) {
    unsafe {
        // Force creation of thread message queue before publishing TID
        let mut msg: MSG = std::mem::zeroed();
        PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, 0);
    }
    let tid = unsafe { GetCurrentThreadId() };
    st.hook_tid.store(tid, Ordering::Release);

    if st.stop_flag.load(Ordering::Acquire) {
        return;
    }

    reset_hook_key_states();
    HOOK_SHARED_PTR.store(Arc::as_ptr(&st) as *mut SharedState, Ordering::Release);
    let hmod = unsafe { GetModuleHandleW(std::ptr::null()) };
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook_proc), hmod, 0) };
    if !hook.is_null() {
        HOOK_HANDLE.store(hook as *mut c_void, Ordering::Release);
        st.hook_installed.store(true, Ordering::Relaxed);
    }

    // Pure blocking GetMessageW loop — zero sleeps, zero I/O, instant < 1 us callback dispatch!
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while !st.stop_flag.load(Ordering::Acquire)
            && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0
        {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    let h = HOOK_HANDLE.swap(std::ptr::null_mut(), Ordering::AcqRel) as HHOOK;
    HOOK_SHARED_PTR.store(std::ptr::null_mut(), Ordering::Release);
    if !h.is_null() {
        unsafe {
            UnhookWindowsHookEx(h);
        }
    }
    st.hook_installed.store(false, Ordering::Relaxed);
    reset_hook_key_states();
}

fn pump_overlay_messages(st: &SharedState) {
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            if msg.message == WM_QUIT {
                st.stop_flag.store(true, Ordering::Release);
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn worker_loop(st: Arc<SharedState>) {
    // 1. Create hidden pure-black click-through topmost overlay window (also creates message queue)
    let overlay_hwnd = unsafe { create_black_overlay_window() };
    let tid = unsafe { GetCurrentThreadId() };
    st.worker_tid.store(tid, Ordering::Release);

    let mut saved_brightness: Option<DisplayBrightness> = None;
    let mut t_cursor = Instant::now();
    let mut t_pos = Instant::now();
    let mut t_seq = Instant::now();
    let mut t_macro = Instant::now();
    let mut idx_134: usize = 0;

    while !st.stop_flag.load(Ordering::Acquire) {
        let active_timers = st.click_cursor_active.load(Ordering::Relaxed)
            || st.click_pos_active.load(Ordering::Relaxed)
            || st.click_seq_active.load(Ordering::Relaxed)
            || st.macro_134_active.load(Ordering::Relaxed);
        let wait_ms = if active_timers { 5 } else { 40 };

        pump_overlay_messages(&st);
        if !st.stop_flag.load(Ordering::Acquire) {
            unsafe {
                MsgWaitForMultipleObjectsEx(
                    0,
                    std::ptr::null(),
                    wait_ms,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                );
            }
            pump_overlay_messages(&st);
        }
        if st.stop_flag.load(Ordering::Acquire) {
            break;
        }

        // --- Screen Off / Wake Transitions ---
        if st.req_wake_screen.swap(false, Ordering::AcqRel) {
            if st.screen_off.load(Ordering::Relaxed) {
                exit_screen_off(&st, overlay_hwnd, &mut saved_brightness);
            }
        }
        if st.req_toggle_screen.swap(false, Ordering::AcqRel) {
            if st.screen_off.load(Ordering::Relaxed) {
                exit_screen_off(&st, overlay_hwnd, &mut saved_brightness);
            } else {
                enter_screen_off(&st, overlay_hwnd, &mut saved_brightness);
            }
        }
        if st.req_enter_screen_off.swap(false, Ordering::AcqRel) {
            if !st.screen_off.load(Ordering::Relaxed) {
                enter_screen_off(&st, overlay_hwnd, &mut saved_brightness);
            }
        }

        // Keep system & display awake while screen is off (never lock or suspend; games/downloads keep running!)
        if st.screen_off.load(Ordering::Relaxed) {
            unsafe {
                SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
            }
            if !st.game_auto_enabled.load(Ordering::Relaxed)
                && monotonic_ms() - ENTERED_SCREEN_OFF_MS.load(Ordering::Acquire) >= 650
            {
                let mouse_clicked = unsafe {
                    (((GetAsyncKeyState(0x01) as u16) & 0x8000) != 0)
                        || (((GetAsyncKeyState(0x02) as u16) & 0x8000) != 0)
                };
                let mut pt = POINT { x: 0, y: 0 };
                let mouse_moved = unsafe { GetCursorPos(&mut pt) } != 0
                    && (pt.x - ENTRY_MOUSE_X.load(Ordering::Relaxed)).abs()
                        + (pt.y - ENTRY_MOUSE_Y.load(Ordering::Relaxed)).abs()
                        >= 45;
                if mouse_clicked || mouse_moved {
                    exit_screen_off(&st, overlay_hwnd, &mut saved_brightness);
                }
            }
        }

        // --- Game Automation hotkey actions ---
        if st.req_toggle_cursor_click.swap(false, Ordering::AcqRel) {
            let next = !st.click_cursor_active.load(Ordering::Relaxed);
            st.click_cursor_active.store(next, Ordering::Relaxed);
            if next {
                st.click_pos_active.store(false, Ordering::Relaxed);
                st.click_seq_active.store(false, Ordering::Relaxed);
            }
            t_cursor = Instant::now();
        }
        if st.req_save_pos.swap(false, Ordering::AcqRel) {
            let mut pt = POINT { x: 0, y: 0 };
            if unsafe { GetCursorPos(&mut pt) } != 0 {
                st.pos_x.store(pt.x, Ordering::Relaxed);
                st.pos_y.store(pt.y, Ordering::Relaxed);
                st.pos_saved.store(true, Ordering::Relaxed);
                // Cada marcacao entra no fim da sequencia, na ordem.
                if let Ok(mut v) = st.click_seq_positions.lock() {
                    if v.len() < 50 { v.push((pt.x, pt.y)); }
                }
            }
        }
        if st.req_toggle_seq.swap(false, Ordering::AcqRel) {
            let next = !st.click_seq_active.load(Ordering::Relaxed);
            st.click_seq_active.store(next, Ordering::Relaxed);
            if next {
                st.click_cursor_active.store(false, Ordering::Relaxed);
                st.click_pos_active.store(false, Ordering::Relaxed);
                st.click_seq_next.store(0, Ordering::Relaxed);
            }
            t_seq = Instant::now();
        }
        if st.req_toggle_pos_click.swap(false, Ordering::AcqRel) {
            if !st.pos_saved.load(Ordering::Relaxed) {
                let mut pt = POINT { x: 0, y: 0 };
                if unsafe { GetCursorPos(&mut pt) } != 0 {
                    st.pos_x.store(pt.x, Ordering::Relaxed);
                    st.pos_y.store(pt.y, Ordering::Relaxed);
                    st.pos_saved.store(true, Ordering::Relaxed);
                }
            }
            let next = !st.click_pos_active.load(Ordering::Relaxed);
            st.click_pos_active.store(next, Ordering::Relaxed);
            if next {
                st.click_cursor_active.store(false, Ordering::Relaxed);
                st.click_seq_active.store(false, Ordering::Relaxed);
            }
            t_pos = Instant::now();
        }
        if st.req_toggle_silent.swap(false, Ordering::AcqRel) {
            let cur = st.silent_when_screen_off.load(Ordering::Relaxed);
            st.silent_when_screen_off.store(!cur, Ordering::Relaxed);
        }
        if st.macro_134_reset.swap(false, Ordering::AcqRel) {
            idx_134 = 0;
            t_macro = Instant::now();
        }

        // --- Active Auto-Clicker & Macro Execution ---
        let screen_off = st.screen_off.load(Ordering::Relaxed);
        let right_btn = st.click_right_button.load(Ordering::Relaxed);
        let silent_mode = st.silent_when_screen_off.load(Ordering::Relaxed);
        let phys_panel = st.physical_panel_off.load(Ordering::Relaxed);

        if st.click_cursor_active.load(Ordering::Relaxed) {
            let interval_ms = st.click_cursor_interval_ms.load(Ordering::Relaxed) as u64;
            if t_cursor.elapsed() >= Duration::from_millis(interval_ms) {
                if screen_off && silent_mode {
                    let mut pt = POINT { x: 0, y: 0 };
                    if unsafe { GetCursorPos(&mut pt) } != 0 {
                        silent_window_click(pt.x, pt.y, right_btn);
                    }
                } else {
                    hardware_click(false, 0, 0, right_btn);
                    if screen_off && phys_panel && interval_ms >= 800 && !overlay_hwnd.is_null() {
                        thread::sleep(Duration::from_millis(45));
                        send_display_off(overlay_hwnd);
                    }
                }
                st.total_clicks.fetch_add(1, Ordering::Relaxed);
                t_cursor = Instant::now();
            }
        }

        if st.click_pos_active.load(Ordering::Relaxed) && st.pos_saved.load(Ordering::Relaxed) {
            let interval_ms = st.click_pos_interval_ms.load(Ordering::Relaxed) as u64;
            if t_pos.elapsed() >= Duration::from_millis(interval_ms) {
                let tx = st.pos_x.load(Ordering::Relaxed);
                let ty = st.pos_y.load(Ordering::Relaxed);
                if screen_off && silent_mode {
                    silent_window_click(tx, ty, right_btn);
                } else {
                    hardware_click(true, tx, ty, right_btn);
                    if screen_off && phys_panel && interval_ms >= 800 && !overlay_hwnd.is_null() {
                        thread::sleep(Duration::from_millis(45));
                        send_display_off(overlay_hwnd);
                    }
                }
                st.total_clicks.fetch_add(1, Ordering::Relaxed);
                t_pos = Instant::now();
            }
        }

        if st.click_seq_active.load(Ordering::Relaxed) {
            let interval_ms = st.click_seq_interval_ms.load(Ordering::Relaxed) as u64;
            if t_seq.elapsed() >= Duration::from_millis(interval_ms) {
                let positions = st.click_seq_positions.lock().map(|v| v.clone()).unwrap_or_default();
                if !positions.is_empty() {
                    let idx = st.click_seq_next.load(Ordering::Relaxed) % positions.len();
                    let (tx, ty) = positions[idx];
                    if screen_off && silent_mode {
                        silent_window_click(tx, ty, right_btn);
                    } else {
                        hardware_click(true, tx, ty, right_btn);
                        if screen_off && phys_panel && interval_ms >= 800 && !overlay_hwnd.is_null() {
                            thread::sleep(Duration::from_millis(45));
                            send_display_off(overlay_hwnd);
                        }
                    }
                    st.total_clicks.fetch_add(1, Ordering::Relaxed);
                    st.click_seq_next.store((idx + 1) % positions.len(), Ordering::Relaxed);
                }
                t_seq = Instant::now();
            }
        }

        if !screen_off && st.macro_134_active.load(Ordering::Relaxed) {
            let interval_ms = st.macro_134_interval_ms.load(Ordering::Relaxed) as u64;
            if t_macro.elapsed() >= Duration::from_millis(interval_ms) {
                let seq_134 = macro_134_sequence(st.macro_134_last_key.load(Ordering::Relaxed));
                press_key(seq_134[idx_134 % seq_134.len()]);
                idx_134 = (idx_134 + 1) % seq_134.len();
                t_macro = Instant::now();
            }
        }
    }

    // --- GUARANTEED CLEANUP ON EXIT (never leave screen black or brightness at 0!) ---
    if st.screen_off.load(Ordering::Relaxed) {
        exit_screen_off(&st, overlay_hwnd, &mut saved_brightness);
    }
    unsafe {
        SetThreadExecutionState(ES_CONTINUOUS);
    }

    if !overlay_hwnd.is_null() {
        unsafe {
            ShowWindow(overlay_hwnd, SW_HIDE);
            DestroyWindow(overlay_hwnd);
        }
    }
}

fn enter_screen_off(
    st: &SharedState,
    overlay_hwnd: HWND,
    saved_brightness: &mut Option<DisplayBrightness>,
) {
    ENTERED_SCREEN_OFF_MS.store(monotonic_ms(), Ordering::Release);
    st.screen_off.store(true, Ordering::Relaxed);
    st.macro_134_active.store(false, Ordering::Relaxed);

    // Wait up to 450 ms for Alt, P, or Left Mouse Button to be released so the release
    // event doesn't immediately wake the physical monitor.
    // Safe because WH_KEYBOARD_LL runs on its own dedicated zero-sleep thread!
    let mut waited = 0;
    while waited < 450 && !st.stop_flag.load(Ordering::Acquire) {
        let held = unsafe {
            (((GetAsyncKeyState(0x12) as u16) & 0x8000) != 0)
                || (((GetAsyncKeyState(0x50) as u16) & 0x8000) != 0)
                || (((GetAsyncKeyState(0x01) as u16) & 0x8000) != 0)
        };
        if !held {
            break;
        }
        pump_overlay_messages(st);
        thread::sleep(Duration::from_millis(20));
        waited += 20;
    }
    if st.stop_flag.load(Ordering::Acquire) || st.req_wake_screen.load(Ordering::Acquire) {
        return;
    }
    thread::sleep(Duration::from_millis(140));
    pump_overlay_messages(st);

    // Save & lower LCD brightness via native \\.\LCD IOCTL — ONLY zero brightness if we saved it!
    if saved_brightness.is_none() {
        *saved_brightness = query_lcd_brightness();
    }
    if saved_brightness.is_some() {
        let _ = set_lcd_brightness(0);
    }

    // Cover full virtual screen with pure-black click-through topmost overlay
    if !overlay_hwnd.is_null() {
        unsafe {
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
            SetWindowPos(
                overlay_hwnd,
                HWND_TOPMOST,
                vx,
                vy,
                vw,
                vh,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            ShowWindow(overlay_hwnd, SW_SHOWNOACTIVATE);
        }
        pump_overlay_messages(st);
    }

    // Keep system and display awake while pixels are off (prevents Windows auto-lock & sleep)
    unsafe {
        SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
    }

    ENTERED_SCREEN_OFF_MS.store(monotonic_ms(), Ordering::Release);
    let mut pt = POINT { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut pt) } != 0 {
        ENTRY_MOUSE_X.store(pt.x, Ordering::Relaxed);
        ENTRY_MOUSE_Y.store(pt.y, Ordering::Relaxed);
    }

    // Physically power off display backlight ONLY if explicitly enabled (can trigger Windows lock screen)
    let use_phys = st.physical_panel_off.load(Ordering::Relaxed);
    st.used_physical_panel.store(use_phys, Ordering::Release);
    if use_phys && !overlay_hwnd.is_null() {
        send_display_off(overlay_hwnd);
    }

    crate::log::append(
        "TELA",
        "Desligar Pixels ativado (sem bloquear nem suspender). Aperte Alt+P, Esc ou qualquer tecla para acender.",
    );
}

fn exit_screen_off(
    st: &SharedState,
    overlay_hwnd: HWND,
    saved_brightness: &mut Option<DisplayBrightness>,
) {
    st.screen_off.store(false, Ordering::Relaxed);
    if !overlay_hwnd.is_null() {
        unsafe {
            ShowWindow(overlay_hwnd, SW_HIDE);
        }
        pump_overlay_messages(st);
    }

    // Wake display panel ONLY if SC_MONITORPOWER=2 was actually sent (avoids triggering lock screen)
    if st.used_physical_panel.swap(false, Ordering::AcqRel) {
        wake_display();
    }

    if let Some(orig) = saved_brightness.take() {
        // Always restore BOTH AC and DC policies (Surface Book 3 query can return policy=2 while on AC)
        let restore_both = DisplayBrightness {
            policy: 3,
            ac_brightness: orig.ac_brightness.clamp(5, 100),
            dc_brightness: orig.dc_brightness.clamp(5, 100),
        };
        let _ = restore_lcd_brightness(restore_both);
        // Verify after brief panel-wake settle; retry once if driver was still ramping from 0
        thread::sleep(Duration::from_millis(120));
        if let Some(cur) = query_lcd_brightness() {
            if cur.ac_brightness != restore_both.ac_brightness
                || cur.dc_brightness != restore_both.dc_brightness
            {
                let _ = restore_lcd_brightness(restore_both);
            }
        }
    }

    unsafe {
        SetThreadExecutionState(ES_CONTINUOUS);
    }
    crate::log::append("TELA", "Tela acesa e brilho restaurado.");
}

unsafe fn create_black_overlay_window() -> HWND {
    let class_name = to_wide("SurfaceAppBlackOverlayV4");
    let hinst = GetModuleHandleW(std::ptr::null());
    let black_brush = GetStockObject(BLACK_BRUSH) as HBRUSH;

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(overlay_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: std::ptr::null_mut(),
        hCursor: std::ptr::null_mut(),
        hbrBackground: black_brush,
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: std::ptr::null_mut(),
    };
    let _ = RegisterClassExW(&wc);

    let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
    let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
    let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
    let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);

    let ex_style = WS_EX_TOPMOST
        | WS_EX_NOACTIVATE
        | WS_EX_LAYERED
        | WS_EX_TRANSPARENT
        | WS_EX_TOOLWINDOW;

    let hwnd = CreateWindowExW(
        ex_style,
        class_name.as_ptr(),
        std::ptr::null(),
        WS_POPUP,
        vx,
        vy,
        vw,
        vh,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        hinst,
        std::ptr::null(),
    );

    if !hwnd.is_null() {
        SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
        ShowWindow(hwnd, SW_HIDE);
    } else {
        let _ = GetLastError();
    }
    hwnd
}

fn send_display_off(hwnd: HWND) {
    unsafe {
        SendNotifyMessageW(hwnd, WM_SYSCOMMAND, SC_MONITORPOWER as usize, 2);
    }
}

fn wake_display() {
    unsafe {
        SendNotifyMessageW(HWND_BROADCAST, WM_SYSCOMMAND, SC_MONITORPOWER as usize, -1);
        let sz = std::mem::size_of::<INPUT>() as i32;
        let m1 = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 2,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        SendInput(1, &m1, sz);
        thread::sleep(Duration::from_millis(30));
        let m2 = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: -2,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        SendInput(1, &m2, sz);
    }
}

fn hardware_click(move_first: bool, x: i32, y: i32, right_btn: bool) {
    unsafe {
        if move_first {
            SetCursorPos(x, y);
            thread::sleep(Duration::from_millis(5));
        }
        let inputs = [
            INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: 0,
                        dwFlags: if right_btn {
                            MOUSEEVENTF_RIGHTDOWN
                        } else {
                            MOUSEEVENTF_LEFTDOWN
                        },
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: 0,
                        dwFlags: if right_btn {
                            MOUSEEVENTF_RIGHTUP
                        } else {
                            MOUSEEVENTF_LEFTUP
                        },
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

fn silent_window_click(screen_x: i32, screen_y: i32, right_btn: bool) {
    unsafe {
        let mut pt = POINT {
            x: screen_x,
            y: screen_y,
        };
        let hwnd = WindowFromPoint(pt);
        if hwnd.is_null() {
            return;
        }
        ScreenToClient(hwnd, &mut pt);
        let lp = (((pt.y as u16) as isize) << 16) | ((pt.x as u16) as isize);
        PostMessageW(hwnd, WM_MOUSEMOVE, 0, lp);
        if right_btn {
            PostMessageW(hwnd, WM_RBUTTONDOWN, MK_RBUTTON, lp);
            thread::sleep(Duration::from_millis(10));
            PostMessageW(hwnd, WM_RBUTTONUP, 0, lp);
        } else {
            PostMessageW(hwnd, WM_LBUTTONDOWN, MK_LBUTTON, lp);
            thread::sleep(Duration::from_millis(10));
            PostMessageW(hwnd, WM_LBUTTONUP, 0, lp);
        }
    }
}

fn type_text_unicode(text: &str) {
    const KEYEVENTF_UNICODE: u32 = 0x0004;
    let sz = std::mem::size_of::<INPUT>() as i32;
    for unit in text.encode_utf16().take(2000) {
        for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
            let inp = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki: KEYBDINPUT {
                    wVk: 0, wScan: unit, dwFlags: flags, time: 0, dwExtraInfo: 0,
                } },
            };
            unsafe { SendInput(1, &inp, sz); }
        }
    }
}

fn press_key(vk: u16) {
    unsafe {
        let scan = MapVirtualKeyW(vk as u32, 0) as u16;
        let sz = std::mem::size_of::<INPUT>() as i32;
        let down = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: 0,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let up = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        SendInput(1, &down, sz);
        thread::sleep(Duration::from_millis(15));
        SendInput(1, &up, sz);
    }
}

/// Read current panel brightness via native `\\.\LCD` IOCTL (also usable in tests).
pub fn read_lcd_brightness_percent() -> Option<u8> {
    query_lcd_brightness().map(|b| b.ac_brightness)
}

fn query_lcd_brightness() -> Option<DisplayBrightness> {
    let path = to_wide(r"\\.\LCD");
    unsafe {
        let h = CreateFileW(
            path.as_ptr(),
            FILE_GENERIC_READ | FILE_GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        );
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            return None;
        }
        let mut db = DisplayBrightness {
            policy: 3,
            ac_brightness: 50,
            dc_brightness: 50,
        };
        let mut ret: u32 = 0;
        let ok = DeviceIoControl(
            h,
            IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
            std::ptr::null(),
            0,
            &mut db as *mut _ as *mut c_void,
            std::mem::size_of::<DisplayBrightness>() as u32,
            &mut ret,
            std::ptr::null_mut(),
        );
        CloseHandle(h);
        if ok != 0 { Some(db) } else { None }
    }
}

fn set_lcd_brightness(pct: u8) -> bool {
    let db = DisplayBrightness {
        policy: 3, // DISPLAYPOLICY_BOTH (AC + DC)
        ac_brightness: pct.min(100),
        dc_brightness: pct.min(100),
    };
    restore_lcd_brightness(db)
}

fn restore_lcd_brightness(db: DisplayBrightness) -> bool {
    let path = to_wide(r"\\.\LCD");
    unsafe {
        let h = CreateFileW(
            path.as_ptr(),
            FILE_GENERIC_READ | FILE_GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        );
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            return false;
        }
        let mut ret: u32 = 0;
        let ok = DeviceIoControl(
            h,
            IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS,
            &db as *const _ as *const c_void,
            std::mem::size_of::<DisplayBrightness>() as u32,
            std::ptr::null_mut(),
            0,
            &mut ret,
            std::ptr::null_mut(),
        );
        CloseHandle(h);
        ok != 0
    }
}
