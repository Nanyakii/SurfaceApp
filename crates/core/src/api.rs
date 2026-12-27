//! Ponte/API local do SurfaceApp (v0.6.0) — para qualquer IA trabalhar sem
//! depender de tecla fisica (F6/F7/F9...) nem de tecla sintetica.
//!
//! Seguranca:
//! - Escuta SOMENTE em 127.0.0.1 (nunca na rede/LAN).
//! - Toda rota (menos GET /health) exige token: `Authorization: Bearer <token>`
//!   ou `X-Surface-Token: <token>`. Token aleatorio (BCryptGenRandom) guardado
//!   em arquivo local do usuario (`surfaceapp-api-token.txt` na pasta comum).
//! - Corpo maximo 64 KB, timeout curto, sem CORS, JSON apenas.
//! - Acoes sao as mesmas da UI: automacao, tela apagada, clique, tecla, texto.
//!   Nada de executar comando arbitrario, ler arquivo ou desligar o PC.

use crate::screen_off::{hotkey_label, ScreenAutomationHandle, HOTKEY_KEYS, MACRO_TRIGGER_KEYS};
use crate::APP_VERSION;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Mudancas de config que so a GUI pode aplicar (ela dona do Config salvo).
#[derive(Debug, Clone)]
pub enum ApiCommand {
    SetAutomationEnabled(bool),
    SetIntervals { cursor_ms: Option<u32>, pos_ms: Option<u32>, macro_ms: Option<u32> },
    SetKeys { cursor: Option<u32>, pos: Option<u32>, save: Option<u32>, silent: Option<u32>, macro_trigger: Option<u32> },
    SetMacroEnabled(bool),
    SetRightButton(bool),
}

/// Estado publicado pela GUI para a API responder /v1/status completo.
pub type ApiSharedState = Arc<Mutex<Value>>;

pub fn new_shared_state() -> ApiSharedState {
    Arc::new(Mutex::new(json!({})))
}

pub fn token_path() -> PathBuf {
    crate::config::common_dir().join("surfaceapp-api-token.txt")
}

fn random_token() -> String {
    let mut buf = [0u8; 24];
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptGenRandom(h: *mut std::ffi::c_void, buf: *mut u8, len: u32, flags: u32) -> i32;
    }
    let ok = unsafe { BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), 24, 2) } == 0;
    if !ok {
        // Fallback improvavel: tempo + pid misturados (ainda so local).
        let seed = crate::config::unix_now_secs() ^ (std::process::id() as u64) << 32;
        let mut x = seed | 1;
        for b in buf.iter_mut() {
            x ^= x << 13; x ^= x >> 7; x ^= x << 17;
            *b = (x >> 32) as u8;
        }
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// Le o token salvo ou cria um novo. Nunca imprime o token em log.
pub fn load_or_create_token() -> Result<String, String> {
    let path = token_path();
    if let Ok(s) = std::fs::read_to_string(&path) {
        let t = s.trim().to_string();
        if t.len() >= 32 {
            return Ok(t);
        }
    }
    let token = random_token();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, &token).map_err(|e| e.to_string())?;
    Ok(token)
}

pub fn regenerate_token() -> Result<String, String> {
    let token = random_token();
    let path = token_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, &token).map_err(|e| e.to_string())?;
    Ok(token)
}

pub struct ApiServer {
    stop: Arc<AtomicBool>,
    pub port: u16,
    join: Option<std::thread::JoinHandle<()>>,
}

impl ApiServer {
    pub fn start(
        port: u16,
        token: String,
        auto: Arc<ScreenAutomationHandle>,
        state: ApiSharedState,
        cmd_tx: Sender<ApiCommand>,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind(("127.0.0.1", port))
            .map_err(|e| format!("API local nao abriu em 127.0.0.1:{port}: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = Arc::clone(&stop);
        let join = std::thread::Builder::new()
            .name("surfaceapp-api".to_string())
            .spawn(move || {
                while !stop2.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let (t, a, s, c) = (token.clone(), Arc::clone(&auto), Arc::clone(&state), cmd_tx.clone());
                            std::thread::spawn(move || handle(stream, &t, &a, &s, &c));
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(60));
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(200)),
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        crate::log::append("API", &format!("Ponte local ativa em 127.0.0.1:{port} (token exigido)."));
        Ok(Self { stop, port, join: Some(join) })
    }
}

impl Drop for ApiServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn token_ok(given: &str, expected: &str) -> bool {
    // Comparacao em tempo ~constante, sem vazar posicao do erro.
    let (a, b) = (given.as_bytes(), expected.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u32;
    for i in 0..a.len().max(b.len()) {
        diff |= (*a.get(i).unwrap_or(&0) ^ *b.get(i).unwrap_or(&0)) as u32;
    }
    diff == 0
}

fn reply(stream: &mut TcpStream, code: u16, body: &Value) {
    let text = body.to_string();
    let reason = match code { 200 => "OK", 400 => "Bad Request", 401 => "Unauthorized", 404 => "Not Found", _ => "Error" };
    let resp = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
    let _ = stream.write_all(resp.as_bytes());
}

fn status_json(auto: &ScreenAutomationHandle, state: &ApiSharedState) -> Value {
    let s = auto.snapshot();
    let gui = state.lock().map(|v| v.clone()).unwrap_or_else(|_| json!({}));
    json!({
        "ok": true,
        "version": APP_VERSION,
        "screen_off": s.screen_off,
        "hook_installed": s.hook_installed,
        "automation": {
            "enabled": s.game_auto_enabled,
            "click_cursor_active": s.click_cursor_active,
            "click_pos_active": s.click_pos_active,
            "click_seq_active": s.click_seq_active,
            "click_seq_positions": s.click_seq_positions.iter().map(|(x,y)| json!({"x":x,"y":y})).collect::<Vec<_>>(),
            "click_seq_next": s.click_seq_next,
            "saved_pos": s.saved_pos.map(|(x, y)| json!({"x": x, "y": y})),
            "silent_when_screen_off": s.silent_when_screen_off,
            "macro_enabled": s.macro_134_enabled,
            "macro_active": s.macro_134_active,
            "total_clicks": s.total_clicks,
        },
        "cursor": auto.cursor_pos().map(|(x, y)| json!({"x": x, "y": y})),
        "gui": gui,
    })
}

fn get_bool(v: &Value, k: &str) -> Option<bool> { v.get(k).and_then(|x| x.as_bool()) }
fn get_u32(v: &Value, k: &str) -> Option<u32> { v.get(k).and_then(|x| x.as_u64()).map(|n| n.min(u32::MAX as u64) as u32) }
fn get_xy(v: &Value) -> Option<(i32, i32)> {
    let x = v.get("x")?.as_i64()?;
    let y = v.get("y")?.as_i64()?;
    Some((x.clamp(-10_000, 10_000) as i32, y.clamp(-10_000, 10_000) as i32))
}

/// Aceita VK numerico ou nome ("F13", "Insert", "1"...).
fn parse_key(v: &Value) -> Option<u32> {
    if let Some(n) = v.as_u64() {
        return if (1..=0xFE).contains(&n) { Some(n as u32) } else { None };
    }
    let name = v.as_str()?.trim().to_ascii_lowercase().replace(' ', "");
    for (vk, lbl) in HOTKEY_KEYS.iter().chain(MACRO_TRIGGER_KEYS.iter()) {
        if lbl.to_ascii_lowercase().replace(' ', "") == name {
            return Some(*vk);
        }
    }
    // Letras/digitos simples e teclas comuns
    let vk = match name.as_str() {
        "esc" | "escape" => 0x1B, "enter" => 0x0D, "space" | "espaco" => 0x20,
        "tab" => 0x09, "backspace" => 0x08, "shift" => 0x10, "ctrl" => 0x11,
        "alt" => 0x12, "left" => 0x25, "up" => 0x26, "right" => 0x27, "down" => 0x28,
        s if s.len() == 1 => s.chars().next().unwrap().to_ascii_uppercase() as u32,
        _ => return None,
    };
    Some(vk)
}

fn handle(mut stream: TcpStream, token: &str, auto: &Arc<ScreenAutomationHandle>, state: &ApiSharedState, cmd_tx: &Sender<ApiCommand>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    // Le cabecalho + corpo conforme Content-Length (max 64 KB)
    let mut content_len: Option<usize> = None;
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > 65_536 {
                    return reply(&mut stream, 400, &json!({"ok": false, "error": "corpo grande demais"}));
                }
                if content_len.is_none() {
                    if let Some(pos) = find(&buf, b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..pos]).to_ascii_lowercase();
                        content_len = head.lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok());
                        if content_len.is_none() { break; }
                    }
                }
                if let (Some(cl), Some(pos)) = (content_len, find(&buf, b"\r\n\r\n")) {
                    if buf.len() >= pos + 4 + cl { break; }
                }
            }
            Err(_) => return,
        }
    }
    let Some(head_end) = find(&buf, b"\r\n\r\n") else {
        return reply(&mut stream, 400, &json!({"ok": false, "error": "requisicao invalida"}));
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let body_bytes = &buf[head_end + 4..];
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("").split('?').next().unwrap_or("");

    if method == "GET" && path == "/health" {
        return reply(&mut stream, 200, &json!({"ok": true, "version": APP_VERSION}));
    }
    let given = head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        match k.trim().to_ascii_lowercase().as_str() {
            "authorization" => v.trim().strip_prefix("Bearer ").map(|s| s.trim().to_string()),
            "x-surface-token" => Some(v.trim().to_string()),
            _ => None,
        }
    }).unwrap_or_default();
    if !token_ok(&given, token) {
        return reply(&mut stream, 401, &json!({"ok": false, "error": "token invalido ou ausente"}));
    }

    let body: Value = if body_bytes.is_empty() { json!({}) } else {
        serde_json::from_slice(body_bytes).unwrap_or_else(|_| json!(null))
    };
    if body.is_null() {
        return reply(&mut stream, 400, &json!({"ok": false, "error": "JSON invalido"}));
    }

    match (method, path) {
        ("GET", "/v1/status") => reply(&mut stream, 200, &status_json(auto, state)),
        ("GET", "/v1/keys") => reply(&mut stream, 200, &json!({
            "ok": true,
            "hotkeys": HOTKEY_KEYS.iter().map(|(vk, l)| json!({"vk": vk, "label": l})).collect::<Vec<_>>(),
            "macro_triggers": MACRO_TRIGGER_KEYS.iter().map(|(vk, l)| json!({"vk": vk, "label": l})).collect::<Vec<_>>(),
        })),
        ("POST", "/v1/automation") => {
            if let Some(on) = get_bool(&body, "enabled") { let _ = cmd_tx.send(ApiCommand::SetAutomationEnabled(on)); }
            if let Some(on) = get_bool(&body, "macro_enabled") { let _ = cmd_tx.send(ApiCommand::SetMacroEnabled(on)); }
            if let Some(on) = get_bool(&body, "right_button") { let _ = cmd_tx.send(ApiCommand::SetRightButton(on)); }
            let (c, p, m) = (get_u32(&body, "click_cursor_interval_ms"), get_u32(&body, "click_pos_interval_ms"), get_u32(&body, "macro_interval_ms"));
            if c.is_some() || p.is_some() || m.is_some() {
                let _ = cmd_tx.send(ApiCommand::SetIntervals { cursor_ms: c, pos_ms: p, macro_ms: m });
            }
            if let Some(keys) = body.get("keys") {
                let _ = cmd_tx.send(ApiCommand::SetKeys {
                    cursor: keys.get("click_cursor").and_then(parse_key),
                    pos: keys.get("click_pos").and_then(parse_key),
                    save: keys.get("save_pos").and_then(parse_key),
                    silent: keys.get("silent").and_then(parse_key),
                    macro_trigger: keys.get("macro_trigger").and_then(parse_key),
                });
            }
            if let Some(sp) = body.get("saved_pos") { auto.mark_position_at(get_xy(sp)); }
            if let Some(on) = get_bool(&body, "silent_when_screen_off") { auto.set_silent(on); }
            if let Some(on) = get_bool(&body, "click_cursor_active") { auto.set_click_cursor_active(on); }
            if let Some(on) = get_bool(&body, "click_pos_active") { auto.set_click_pos_active(on); }
            if let Some(on) = get_bool(&body, "click_seq_active") { auto.set_click_seq_active(on); }
            if let Some(arr) = body.get("click_seq_positions").and_then(|v| v.as_array()) {
                auto.set_click_seq_positions(arr.iter().filter_map(get_xy).take(50).collect());
            }
            if let Some(on) = get_bool(&body, "macro_active") { auto.set_macro_active(on); }
            reply(&mut stream, 200, &status_json(auto, state))
        }
        ("POST", "/v1/action") => {
            let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("");
            let right = get_bool(&body, "right_button").unwrap_or(false);
            let result: Result<Value, String> = match action {
                "mark_position" => Ok(json!({"saved_pos": auto.mark_position_at(get_xy(&body)).map(|(x,y)| json!({"x":x,"y":y}))})),
                "toggle_click_cursor" => { auto.set_click_cursor_active(!auto.snapshot().click_cursor_active); Ok(json!({})) }
                "toggle_click_pos" => { auto.set_click_pos_active(!auto.snapshot().click_pos_active); Ok(json!({})) }
                "toggle_click_seq" => { auto.set_click_seq_active(!auto.snapshot().click_seq_active); Ok(json!({})) }
                "clear_click_seq" => { auto.set_click_seq_positions(Vec::new()); Ok(json!({})) }
                "toggle_macro" => { auto.set_macro_active(!auto.snapshot().macro_134_active); Ok(json!({})) }
                "stop_all" => { auto.stop_all_macros(); Ok(json!({})) }
                "screen_off" => { auto.enter_screen_off(); Ok(json!({})) }
                "wake_screen" => { auto.wake_screen(); Ok(json!({})) }
                "toggle_screen" => { auto.toggle_screen_off(); Ok(json!({})) }
                "click" => { auto.click_at(get_xy(&body), right); Ok(json!({})) }
                "move_cursor" => match get_xy(&body) {
                    Some((x, y)) => { auto.move_cursor(x, y); Ok(json!({"cursor": {"x": x, "y": y}})) }
                    None => Err("x/y obrigatorios".into()),
                },
                "key" => match body.get("key").and_then(parse_key) {
                    Some(vk) => { auto.press_key_vk(vk); Ok(json!({"key": hotkey_label(vk), "vk": vk})) }
                    None => Err("tecla invalida".into()),
                },
                "keys" => {
                    let arr = body.get("keys").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                    if arr.len() > 32 { Err("maximo 32 teclas".into()) } else {
                        for k in &arr {
                            if let Some(vk) = parse_key(k) { auto.press_key_vk(vk); }
                        }
                        Ok(json!({"sent": arr.len()}))
                    }
                }
                "text" => match body.get("text").and_then(|v| v.as_str()) {
                    Some(t) if t.chars().count() <= 2000 => { auto.type_text(t); Ok(json!({})) }
                    _ => Err("texto ausente ou grande demais (max 2000)".into()),
                },
                _ => Err(format!("acao desconhecida: {action}")),
            };
            match result {
                Ok(extra) => {
                    let mut out = status_json(auto, state);
                    if let (Some(o), Some(e)) = (out.as_object_mut(), extra.as_object()) {
                        for (k, v) in e { o.insert(k.clone(), v.clone()); }
                    }
                    reply(&mut stream, 200, &out)
                }
                Err(e) => reply(&mut stream, 400, &json!({"ok": false, "error": e})),
            }
        }
        _ => reply(&mut stream, 404, &json!({"ok": false, "error": "rota nao existe", "routes": [
            "GET /health", "GET /v1/status", "GET /v1/keys",
            "POST /v1/automation", "POST /v1/action"
        ]})),
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}
