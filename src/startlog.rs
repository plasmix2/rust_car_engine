//! A note of how far startup got, and any crash, for builds with no console.
//! Written to `apex_log.txt` next to the game.

use std::io::Write;
use std::path::PathBuf;

fn path() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("apex_log.txt"))
}

pub fn line(text: &str) {
    eprintln!("[apex] {text}");
    if cfg!(test) {
        return;
    }
    if let Some(f) = path().and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok()).as_mut() {
        let _ = writeln!(f, "{text}");
    }
}

/// Start a fresh log, and report panics in it and (on Windows) in a message box.
pub fn init() {
    if let Some(p) = path() {
        let _ = std::fs::remove_file(p);
    }
    line(&format!("start, {} {}", std::env::consts::OS, std::env::consts::ARCH));
    std::panic::set_hook(Box::new(|info| {
        line(&format!("CRASH: {info}\n{}", std::backtrace::Backtrace::force_capture()));
        show(&format!("Apex Rally crashed:\n\n{info}\n\nDetails are in apex_log.txt next to the game."));
    }));
}

#[cfg(windows)]
pub fn show(text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = "Apex Rally\0".encode_utf16().collect();
    unsafe {
        MessageBoxW(None, windows_core::PCWSTR(wide.as_ptr()), windows_core::PCWSTR(title.as_ptr()), MB_OK | MB_ICONERROR);
    }
}

#[cfg(not(windows))]
pub fn show(_text: &str) {}
