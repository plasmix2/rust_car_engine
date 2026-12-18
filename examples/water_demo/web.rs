//! The browser build's glue: the GPU starts asynchronously, the page's buttons send key presses,
//! and the status line goes into the page instead of the window title.
use std::cell::RefCell;
use std::sync::Arc;

use wasm_bindgen::prelude::*;
use winit::dpi::PhysicalSize;
use winit::keyboard::KeyCode;
use winit::platform::web::WindowExtWebSys;
use winit::window::Window;

use crate::car_def::CarDef;
use crate::gfx::{Gfx, Quality};
use crate::terrain::Terrain;

thread_local! {
    static GFX: RefCell<Option<Gfx>> = const { RefCell::new(None) };
    static KEYS: RefCell<Option<[bool; 5]>> = const { RefCell::new(None) };
    static HELD: RefCell<[bool; 5]> = const { RefCell::new([false; 5]) };
    static PRESSES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

#[wasm_bindgen(start)]
pub fn start() {
    std::panic::set_hook(Box::new(|info| {
        let msg = info.to_string();
        web_sys::console::error_1(&msg.clone().into());
        web_sys::console::error_1(&js_sys::Reflect::get(&js_sys::Error::new("stack"), &"stack".into()).unwrap_or_default());
        fail(&msg);
    }));
    crate::main();
}

pub fn start_gfx(window: Arc<Window>, terr: Arc<Terrain>, def: CarDef, quality: Quality, tod: usize) {
    wasm_bindgen_futures::spawn_local(async move {
        let mut g = Gfx::new_async(window.clone(), &terr, &def, quality).await;
        g.tod = tod;
        GFX.with(|s| *s.borrow_mut() = Some(g));
        if let Some(el) = document().and_then(|d| d.get_element_by_id("loading")) {
            el.remove();
        }
        window.request_redraw();
    });
}

pub fn take_gfx() -> Option<Gfx> {
    GFX.with(|s| s.borrow_mut().take())
}

/// The drive buttons held now (if they changed) and the one-shot buttons pressed since last frame.
pub fn take_input() -> (Option<[bool; 5]>, Vec<String>) {
    (KEYS.with(|k| k.borrow_mut().take()), PRESSES.with(|p| std::mem::take(&mut *p.borrow_mut())))
}

/// Drive button `i` (0 gas, 1 brake, 2 left, 3 right, 4 handbrake) held or let go.
#[wasm_bindgen]
pub fn hold(i: usize, down: bool) {
    if i < 5 {
        let keys = HELD.with(|h| {
            let mut h = h.borrow_mut();
            h[i] = down;
            *h
        });
        KEYS.with(|k| *k.borrow_mut() = Some(keys));
    }
}

/// A one-shot button: the name of the key it stands for, e.g. "KeyP".
#[wasm_bindgen]
pub fn press(code: String) {
    PRESSES.with(|p| p.borrow_mut().push(code));
}

pub fn key_code(name: &str) -> Option<KeyCode> {
    Some(match name {
        "KeyP" => KeyCode::KeyP,
        "KeyC" => KeyCode::KeyC,
        "KeyQ" => KeyCode::KeyQ,
        "KeyR" => KeyCode::KeyR,
        "KeyB" => KeyCode::KeyB,
        "KeyF" => KeyCode::KeyF,
        "KeyL" => KeyCode::KeyL,
        "Digit1" => KeyCode::Digit1,
        "Digit2" => KeyCode::Digit2,
        "Digit3" => KeyCode::Digit3,
        "Digit4" => KeyCode::Digit4,
        _ => return None,
    })
}

/// The size to render at: the canvas's pixels, but phones (3x screens) are capped so the
/// longest side stays near 1600 px. Sets the canvas's own size to match.
pub fn backbuffer(window: &Window, sz: PhysicalSize<u32>) -> PhysicalSize<u32> {
    let long = sz.width.max(sz.height).max(1) as f32;
    let k = (1600.0 / long).min(1.0);
    let out = PhysicalSize::new(((sz.width as f32 * k) as u32).max(1), ((sz.height as f32 * k) as u32).max(1));
    if let Some(c) = window.canvas() {
        c.set_width(out.width);
        c.set_height(out.height);
    }
    out
}

fn document() -> Option<web_sys::Document> {
    web_sys::window().and_then(|w| w.document())
}

pub fn hud(text: &str) {
    if let Some(el) = document().and_then(|d| d.get_element_by_id("hud")) {
        el.set_text_content(Some(text));
    }
}

fn fail(msg: &str) {
    if let Some(el) = document().and_then(|d| d.get_element_by_id("loading")) {
        el.set_text_content(Some(&format!("Something went wrong: {msg}")));
    }
}
