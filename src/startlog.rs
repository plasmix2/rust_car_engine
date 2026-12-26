//! A note of how far startup got, and any crash, for builds with no console.
//! Written to `apex_log.txt` next to the game.

use std::io::Write;
use std::path::PathBuf;

use crate::render::hud::GAME_NAME;

fn path() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("apex_log.txt"))
}

pub fn line(text: &str) {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let t = START.get_or_init(std::time::Instant::now).elapsed().as_secs_f32();
    let text = format!("{t:7.2}s  {text}");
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
        show(&format!("{GAME_NAME} crashed:\n\n{info}\n\nDetails are in apex_log.txt next to the game."));
    }));
}

#[cfg(windows)]
pub fn show(text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = GAME_NAME.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(None, windows_core::PCWSTR(wide.as_ptr()), windows_core::PCWSTR(title.as_ptr()), MB_OK | MB_ICONERROR);
    }
}

#[cfg(not(windows))]
pub fn show(_text: &str) {}

/// A plain "Loading" window, up while the world and the graphics are built (before the game's
/// own window can draw anything).
pub struct Splash(#[cfg(windows)] Option<windows::Win32::Foundation::HWND>);

#[cfg(windows)]
pub fn splash() -> Splash {
    use windows::Win32::Graphics::Gdi::UpdateWindow;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows_core::w;
    // SS_CENTER | SS_CENTERIMAGE
    const CENTRED: u32 = 0x1 | 0x200;
    let (width, height) = (420, 140);
    let loading: Vec<u16> = format!("Loading {GAME_NAME}...\0").encode_utf16().collect();
    unsafe {
        let x = (GetSystemMetrics(SM_CXSCREEN) - width) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - height) / 2;
        let h = CreateWindowExW(WS_EX_APPWINDOW, w!("STATIC"), windows_core::PCWSTR(loading.as_ptr()), WS_POPUP | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(CENTRED), x, y, width, height, None, None, None, None).ok();
        if let Some(h) = h {
            let _ = UpdateWindow(h);
            // let Windows paint it before this thread gets busy
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        Splash(h)
    }
}

#[cfg(not(windows))]
pub fn splash() -> Splash {
    Splash()
}

impl Splash {
    pub fn close(&mut self) {
        #[cfg(windows)]
        if let Some(h) = self.0.take() {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(h);
            }
        }
    }
}
