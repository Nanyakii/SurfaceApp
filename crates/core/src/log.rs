use crate::config::{common_dir, log_path, user_fallback_dir, user_fallback_log_path};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

pub fn local_timestamp() -> String {
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

fn rotate_if_large(path: &Path) {
    let Ok(meta) = fs::metadata(path) else { return };
    if meta.len() <= 512 * 1024 {
        return;
    }
    let Ok(content) = fs::read_to_string(path) else { return };
    let mut keep_from = content.len().saturating_sub(128 * 1024);
    while keep_from < content.len() && !content.is_char_boundary(keep_from) {
        keep_from += 1;
    }
    let aligned = content[keep_from..]
        .find('\n')
        .map(|i| keep_from + i + 1)
        .unwrap_or(keep_from);
    let _ = fs::write(path, &content[aligned..]);
}

fn try_append_file(path: &Path, line: &str) -> bool {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    rotate_if_large(path);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        return writeln!(f, "{line}").is_ok();
    }
    false
}

pub fn append(tag: &str, msg: &str) {
    let _ = fs::create_dir_all(common_dir());
    let line = format!("{} [{}] {}", local_timestamp(), tag, msg);
    if !try_append_file(&log_path(), &line) {
        if let Some(fb_dir) = user_fallback_dir() {
            let _ = fs::create_dir_all(fb_dir);
        }
        if let Some(fb_log) = user_fallback_log_path() {
            let _ = try_append_file(&fb_log, &line);
        }
    }
}

pub fn read_tail(max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    if let Ok(content) = fs::read_to_string(log_path()) {
        lines.extend(content.lines().map(|l| l.to_string()));
    }
    if let Some(fb) = user_fallback_log_path() {
        if let Ok(content) = fs::read_to_string(fb) {
            lines.extend(content.lines().map(|l| l.to_string()));
            // Timestamps are ISO YYYY-MM-DD HH:MM:SS so lexical sort keeps chronological order
            lines.sort();
        }
    }
    if lines.len() <= max_lines {
        lines
    } else {
        lines[lines.len() - max_lines..].to_vec()
    }
}
