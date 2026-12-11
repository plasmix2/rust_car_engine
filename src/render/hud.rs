//! HUD: crisp text from per-size glyph bitmaps (Inter via fontdue, snapped to whole pixels),
//! anti-aliased vector widgets, tachometer, speed read-out, minimap, menus, overlays.
//! Everything is emitted as one triangle list (`HudBuilder::verts`) sampled against one R8 atlas.
//! The HUD is drawn 4x multisampled into its own layer at window resolution, so it stays sharp
//! even when the 3D scene renders at a lower resolution.
use bytemuck::{Pod, Zeroable};
use fontdue::{Font, FontSettings};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;

use crate::common::VehicleState;

const REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-Bold.otf");
pub const ATLAS_W: u32 = 2048;
pub const ATLAS_H: u32 = 1024;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct HudVert {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub col: [u8; 4],
    pub bias: f32,
}

/// Initial atlas contents: empty except a solid block that plain shapes sample.
pub struct Atlas {
    pub pixels: Vec<u8>,
}

pub fn build_atlas() -> Atlas {
    let mut pixels = vec![0u8; (ATLAS_W * ATLAS_H) as usize];
    for y in 0..8 {
        for x in 0..8 {
            pixels[(y * ATLAS_W + x) as usize] = 255;
        }
    }
    Atlas { pixels }
}

/// A rectangle of new glyph pixels to copy into the atlas texture.
pub struct Upload {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Glyph {
    uv: [f32; 4],
    w: f32,
    h: f32,
    xmin: f32,
    /// baseline to top of bitmap
    top: f32,
}

type Key = (char, u16, u8);

/// Glyphs are rasterised at the exact pixel size they are drawn at and cached in the atlas.
struct TextCache {
    fonts: [Font; 2],
    glyphs: HashMap<Key, Glyph>,
    adv: RefCell<HashMap<Key, f32>>,
    cx: u32,
    cy: u32,
    rowh: u32,
    uploads: Vec<Upload>,
    full: bool,
    cap: f32,
}

impl TextCache {
    fn new() -> Self {
        let load = |b: &[u8]| Font::from_bytes(b, FontSettings::default()).expect("font");
        let fonts = [load(REGULAR), load(BOLD)];
        let cap = fonts[0].metrics('H', 100.0).height as f32 / 100.0;
        TextCache { fonts, glyphs: HashMap::new(), adv: RefCell::new(HashMap::new()), cx: 10, cy: 0, rowh: 0, uploads: Vec::new(), full: false, cap: if cap > 0.1 { cap } else { 0.72 } }
    }
    fn reset(&mut self) {
        self.glyphs.clear();
        self.cx = 10;
        self.cy = 0;
        self.rowh = 0;
        self.full = false;
    }
    fn advance(&self, c: char, sz: u16, f: u8) -> f32 {
        *self.adv.borrow_mut().entry((c, sz, f)).or_insert_with(|| self.fonts[f as usize].metrics(c, sz as f32).advance_width)
    }
    fn glyph(&mut self, c: char, sz: u16, f: u8) -> Option<Glyph> {
        if let Some(g) = self.glyphs.get(&(c, sz, f)) {
            return Some(*g);
        }
        let (m, cov) = self.fonts[f as usize].rasterize(c, sz as f32);
        if m.width == 0 || m.height == 0 {
            return None;
        }
        let (w, h) = (m.width as u32 + 2, m.height as u32 + 2); // 1px clear border
        if self.cx + w > ATLAS_W {
            self.cx = 0;
            self.cy += self.rowh + 1;
            self.rowh = 0;
        }
        if self.cy + h > ATLAS_H {
            self.full = true;
            return None;
        }
        let mut data = vec![0u8; (w * h) as usize];
        for y in 0..m.height {
            for x in 0..m.width {
                data[(y + 1) * w as usize + x + 1] = cov[y * m.width + x];
            }
        }
        let (x, y) = (self.cx, self.cy);
        self.uploads.push(Upload { x, y, w, h, data });
        let g = Glyph {
            uv: [(x + 1) as f32 / ATLAS_W as f32, (y + 1) as f32 / ATLAS_H as f32, (x + 1 + m.width as u32) as f32 / ATLAS_W as f32, (y + 1 + m.height as u32) as f32 / ATLAS_H as f32],
            w: m.width as f32,
            h: m.height as f32,
            xmin: m.xmin as f32,
            top: (m.ymin + m.height as i32) as f32,
        };
        self.cx += w + 1;
        self.rowh = self.rowh.max(h);
        self.glyphs.insert((c, sz, f), g);
        Some(g)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

type Col = [f32; 4];
const RR_SEG: usize = 5;
const RR_N: usize = 4 * (RR_SEG + 1);

pub struct HudBuilder {
    pub verts: Vec<HudVert>,
    cap: usize,
    text: TextCache,
    solid: [f32; 2],
    /// italic lean for text: horizontal shift per pixel of height
    pub slant: f32,
}

fn c8(c: Col) -> [u8; 4] {
    [(c[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8, (c[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8, (c[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8, (c[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8]
}
fn mix(a: Col, b: Col, t: f32) -> Col {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, a[3] + (b[3] - a[3]) * t]
}
fn alpha(c: Col, a: f32) -> Col {
    [c[0], c[1], c[2], c[3] * a]
}
fn pt(cx: f32, cy: f32, r: f32, a: f32) -> [f32; 2] {
    [cx + r * a.cos(), cy - r * a.sin()]
}

impl HudBuilder {
    pub fn new(_atlas: &Atlas) -> Self {
        let cap = 160_000;
        HudBuilder { verts: Vec::with_capacity(cap), cap, text: TextCache::new(), solid: [4.0 / ATLAS_W as f32, 4.0 / ATLAS_H as f32], slant: 0.0 }
    }
    pub fn clear(&mut self) {
        self.verts.clear();
        if self.text.full {
            self.text.reset();
        }
    }
    /// New glyph bitmaps to copy into the atlas texture before drawing.
    pub fn take_uploads(&mut self) -> Vec<Upload> {
        std::mem::take(&mut self.text.uploads)
    }
    fn tri_uv(&mut self, p: [[f32; 2]; 3], uv: [[f32; 2]; 3], c: [Col; 3], bias: f32) {
        if self.verts.len() + 3 > self.cap {
            return;
        }
        for i in 0..3 {
            self.verts.push(HudVert { pos: p[i], uv: uv[i], col: c8(c[i]), bias });
        }
    }
    pub fn tri(&mut self, p: [[f32; 2]; 3], c: [Col; 3]) {
        let s = self.solid;
        self.tri_uv(p, [s; 3], c, 0.0);
    }
    pub fn quad(&mut self, p: [[f32; 2]; 4], c: [Col; 4]) {
        self.tri([p[0], p[1], p[2]], [c[0], c[1], c[2]]);
        self.tri([p[0], p[2], p[3]], [c[0], c[2], c[3]]);
    }
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Col) {
        self.quad([[x, y], [x + w, y], [x + w, y + h], [x, y + h]], [c; 4]);
    }
    fn rr_pts(x: f32, y: f32, w: f32, h: f32, r: f32) -> [[f32; 2]; RR_N] {
        let r = r.min(w * 0.5).min(h * 0.5).max(0.01);
        let centers = [[x + w - r, y + r, -90.0f32], [x + w - r, y + h - r, 0.0], [x + r, y + h - r, 90.0], [x + r, y + r, 180.0]];
        let mut out = [[0.0; 2]; RR_N];
        for (k, c) in centers.iter().enumerate() {
            for s in 0..=RR_SEG {
                let a = (c[2] + 90.0 * s as f32 / RR_SEG as f32).to_radians();
                out[k * (RR_SEG + 1) + s] = [c[0] + r * a.cos(), c[1] + r * a.sin()];
            }
        }
        out
    }
    /// Vertical-gradient rounded rectangle.
    pub fn rrect_g(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, top: Col, bot: Col) {
        let p = Self::rr_pts(x, y, w, h, r);
        let ctr = [x + w * 0.5, y + h * 0.5];
        let col = |py: f32| mix(top, bot, (py - y) / h.max(1e-3));
        let cc = col(ctr[1]);
        for i in 0..RR_N {
            let (a, b) = (p[i], p[(i + 1) % RR_N]);
            self.tri([ctr, a, b], [cc, col(a[1]), col(b[1])]);
        }
    }
    pub fn rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Col) {
        self.rrect_g(x, y, w, h, r, c, c);
    }
    pub fn rrect_ring(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, t: f32, c: Col) {
        let o = Self::rr_pts(x, y, w, h, r);
        let i = Self::rr_pts(x + t, y + t, w - 2.0 * t, h - 2.0 * t, (r - t).max(0.5));
        for k in 0..RR_N {
            let n = (k + 1) % RR_N;
            self.quad([o[k], o[n], i[n], i[k]], [c; 4]);
        }
    }
    pub fn arc_fn(&mut self, cx: f32, cy: f32, r0: f32, r1: f32, a0: f32, a1: f32, f: &dyn Fn(f32) -> Col) {
        let steps = (((a1 - a0).abs() / std::f32::consts::TAU * 120.0).ceil() as usize).max(2);
        let mut prev_c = f(0.0);
        for s in 0..steps {
            let (t0, t1) = (s as f32 / steps as f32, (s + 1) as f32 / steps as f32);
            let (aa, ab) = (a0 + (a1 - a0) * t0, a0 + (a1 - a0) * t1);
            let c1 = f(t1);
            self.quad([pt(cx, cy, r0, aa), pt(cx, cy, r1, aa), pt(cx, cy, r1, ab), pt(cx, cy, r0, ab)], [prev_c, prev_c, c1, c1]);
            prev_c = c1;
        }
    }
    pub fn arc(&mut self, cx: f32, cy: f32, r0: f32, r1: f32, a0: f32, a1: f32, c: Col) {
        self.arc_fn(cx, cy, r0, r1, a0, a1, &|_| c);
    }
    pub fn ring(&mut self, cx: f32, cy: f32, r0: f32, r1: f32, c: Col) {
        self.arc(cx, cy, r0, r1, 0.0, std::f32::consts::TAU, c);
    }
    pub fn disc(&mut self, cx: f32, cy: f32, r: f32, c: Col) {
        let n = if r > 30.0 { 72 } else { 28 };
        for i in 0..n {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            let b = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
            self.tri([[cx, cy], pt(cx, cy, r, a), pt(cx, cy, r, b)], [c; 3]);
        }
    }
    pub fn disc_g(&mut self, cx: f32, cy: f32, r: f32, inner: Col, outer: Col) {
        let n = 72;
        for i in 0..n {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            let b = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
            self.tri([[cx, cy], pt(cx, cy, r, a), pt(cx, cy, r, b)], [inner, outer, outer]);
        }
    }
    /// Tapered stroke from p0 (width w0) to p1 (width w1).
    pub fn stroke(&mut self, p0: [f32; 2], p1: [f32; 2], w0: f32, w1: f32, c: Col) {
        let d = [p1[0] - p0[0], p1[1] - p0[1]];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-4);
        let n = [-d[1] / l, d[0] / l];
        self.quad(
            [[p0[0] + n[0] * w0 * 0.5, p0[1] + n[1] * w0 * 0.5], [p1[0] + n[0] * w1 * 0.5, p1[1] + n[1] * w1 * 0.5], [p1[0] - n[0] * w1 * 0.5, p1[1] - n[1] * w1 * 0.5], [p0[0] - n[0] * w0 * 0.5, p0[1] - n[1] * w0 * 0.5]],
            [c; 4],
        );
    }

    fn pick(px: f32, bold: f32) -> (u16, u8) {
        ((px.round().max(5.0)) as u16, if bold >= 0.045 { 1 } else { 0 })
    }
    fn adv_of(&self, ch: char, sz: u16, f: u8, mono: bool) -> f32 {
        self.text.advance(if mono && ch.is_ascii_digit() { '0' } else { ch }, sz, f)
    }
    pub fn text_width(&self, s: &str, px: f32, mono: bool) -> f32 {
        let (sz, f) = Self::pick(px, 0.0);
        s.chars().map(|c| self.adv_of(c, sz, f, mono)).sum()
    }
    pub fn text_width_b(&self, s: &str, px: f32, mono: bool, bold: f32) -> f32 {
        let (sz, f) = Self::pick(px, bold);
        s.chars().map(|c| self.adv_of(c, sz, f, mono)).sum()
    }
    /// Draws text with its cap-height centred on `yc`. `bold` of 0.045 or more switches to the bold face.
    pub fn text(&mut self, x: f32, yc: f32, px: f32, s: &str, col: Col, al: Align, mono: bool, bold: f32) {
        let (sz, f) = Self::pick(px, bold);
        let w: f32 = s.chars().map(|c| self.adv_of(c, sz, f, mono)).sum();
        let mut pen = match al {
            Align::Left => x,
            Align::Center => x - w * 0.5,
            Align::Right => x - w,
        };
        let base = (yc + 0.5 * self.text.cap * sz as f32).round();
        let slant = self.slant;
        for ch in s.chars() {
            let adv = self.adv_of(ch, sz, f, mono);
            if let Some(g) = self.text.glyph(ch, sz, f) {
                let natural = self.text.advance(ch, sz, f);
                let gx = if mono { pen + (adv - natural) * 0.5 } else { pen };
                let x0 = (gx + g.xmin).round();
                let y0 = base - g.top;
                let (x1, y1) = (x0 + g.w, y0 + g.h);
                let [u0, v0, u1, v1] = g.uv;
                // italic: shear around the baseline
                let (s0, s1) = ((base - y0) * slant, (base - y1) * slant);
                self.tri_uv([[x0 + s0, y0], [x1 + s0, y0], [x1 + s1, y1]], [[u0, v0], [u1, v0], [u1, v1]], [col; 3], 0.0);
                self.tri_uv([[x0 + s0, y0], [x1 + s1, y1], [x0 + s1, y1]], [[u0, v0], [u1, v1], [u0, v1]], [col; 3], 0.0);
            }
            pen += adv;
        }
    }
}

// ---------------------------------------------------------------------------------------------

const ACC: Col = [1.0, 0.82, 0.08, 1.0];
const AMBER: Col = [1.0, 0.66, 0.12, 1.0];
const RED: Col = [1.0, 0.17, 0.12, 1.0];
const GREEN: Col = [0.25, 0.95, 0.45, 1.0];
const TEXT: Col = [0.95, 0.97, 1.0, 1.0];
const DIM: Col = [0.60, 0.67, 0.78, 1.0];
const G_TRAIL: usize = 40;

pub struct HudCar {
    pub name: String,
    pub redline: f32,
    pub limiter: f32,
    pub nominal_load: f32,
}

/// Stage information drawn at the top of the screen.
#[derive(Default)]
pub struct StageHud {
    pub time: f32,
    pub best: Option<f32>,
    pub delta: Option<f32>,
    pub lap: u32,
    /// 0..1 around the lap
    pub progress: f32,
    /// next pace note: (-1 left / +1 right / 0 other, severity 1..6, words, metres ahead)
    pub note: Option<(f32, u8, String, f32)>,
    /// big centre message and how long it stays (s)
    pub banner: String,
    pub banner_t: f32,
    pub banner_col: [f32; 4],
    pub status: String,
    /// pause or settings menu, when open
    pub menu: Option<MenuHud>,
    /// title screen or main menu, when showing
    pub front: Option<Front>,
    /// update notice: (headline, detail, key hint, progress 0..1 or negative for none)
    pub update: Option<UpdateNote>,
}

/// One row of the pause menu.
pub struct MenuRow {
    pub label: String,
    /// current value, empty for plain actions
    pub value: String,
    /// left / right changes the value
    pub adjust: bool,
    pub desc: String,
}

pub struct MenuHud {
    pub title: String,
    pub rows: Vec<MenuRow>,
    pub sel: usize,
}

/// A card on the main menu. The picture is a placeholder drawn from shapes.
pub struct Tile {
    pub title: String,
    pub sub: String,
    pub color: [f32; 4],
    /// 0 stopwatch, 1 mountains, 2 cog, 3 keys, 4 exit
    pub icon: u8,
}

/// "Update available" card.
pub struct UpdateNote {
    pub headline: String,
    pub detail: String,
    /// key to press and what it does, e.g. ("U", "Update now"); empty when nothing to press
    pub key: String,
    pub action: String,
    /// spinner while downloading
    pub busy: bool,
}

/// Screens before the stage starts.
pub enum Front {
    /// logo and "press enter"
    Title,
    /// the main menu
    Home { tiles: Vec<Tile>, sel: usize },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HudMode {
    /// everything, with telemetry
    Full,
    /// speed, rev bar, map and timer only
    Minimal,
    /// nothing but messages (for screenshots)
    Off,
}
impl HudMode {
    pub fn name(self) -> &'static str {
        match self {
            HudMode::Full => "Full",
            HudMode::Minimal => "Minimal",
            HudMode::Off => "Off",
        }
    }
    pub fn next(self) -> HudMode {
        match self {
            HudMode::Full => HudMode::Minimal,
            HudMode::Minimal => HudMode::Off,
            HudMode::Off => HudMode::Full,
        }
    }
    pub fn prev(self) -> HudMode {
        self.next().next()
    }
}

fn fmt_time(t: f32) -> String {
    format!("{}:{:05.2}", (t / 60.0) as u32, t % 60.0)
}

pub struct Hud {
    pub mode: HudMode,
    /// no timer, pace notes or ghost
    pub free_roam: bool,
    /// road centreline (x, z) for the minimap
    pub track: Vec<[f32; 2]>,
    pub car_xz: [f32; 2],
    /// unit forward vector (x, z)
    pub fwd: [f32; 2],
    /// e.g. "Balanced  85%"
    pub quality: String,
    pub stage: StageHud,
    pub b: HudBuilder,
    pub car: HudCar,
    pub debug: bool,
    pub extra: String,
    pub controls_visible: bool,
    pub controls: Vec<(String, String)>,
    pub throttle: f32,
    pub brake: f32,
    pub steer: f32,
    time: f32,
    disp_rpm: f32,
    prev_gear: i32,
    gear_flash: f32,
    prev_vel: glam::Vec3,
    g_s: [f32; 2],
    g_trail: [[f32; 2]; G_TRAIL],
    g_head: usize,
    g_timer: f32,
    scratch: String,
}

impl Hud {
    pub fn new(atlas: &Atlas, car: HudCar) -> Self {
        let c = |a: &str, b: &str| (a.to_string(), b.to_string());
        Hud {
            mode: HudMode::Minimal,
            free_roam: false,
            track: Vec::new(),
            car_xz: [0.0; 2],
            fwd: [0.0, -1.0],
            quality: String::new(),
            stage: StageHud::default(),
            b: HudBuilder::new(atlas),
            car,
            debug: false,
            extra: String::new(),
            controls_visible: true,
            controls: vec![
                c("W  /  Up", "Throttle"),
                c("S  /  Down", "Brake, hold to reverse"),
                c("A D  /  Left Right", "Steer"),
                c("Space", "Handbrake"),
                c("E  /  Q", "Shift up / down"),
                c("R", "Reset car"),
                c("F1", "Show / hide this panel"),
                c("Esc", "Quit"),
            ],
            throttle: 0.0,
            brake: 0.0,
            steer: 0.0,
            time: 0.0,
            disp_rpm: 0.0,
            prev_gear: 0,
            gear_flash: 0.0,
            prev_vel: glam::Vec3::ZERO,
            g_s: [0.0; 2],
            g_trail: [[0.0; 2]; G_TRAIL],
            g_head: 0,
            g_timer: 0.0,
            scratch: String::with_capacity(128),
        }
    }

    fn panel(b: &mut HudBuilder, x: f32, y: f32, w: f32, h: f32, r: f32, u: f32) {
        b.rrect_g(x, y, w, h, r, [0.07, 0.08, 0.11, 0.74], [0.02, 0.025, 0.04, 0.74]);
        b.rrect_ring(x, y, w, h, r, 1.2 * u, [1.0, 1.0, 1.0, 0.10]);
    }

    /// Advances HUD state (inertia, G filter) and rebuilds the vertex list.
    pub fn build(&mut self, s: &VehicleState, dt: f32, w: f32, h: f32, fps: f32) {
        let dt = dt.clamp(0.0, 0.1);
        self.time += dt;
        // --- state ---
        let k = 1.0 - (-dt * 22.0).exp();
        self.disp_rpm += (s.rpm - self.disp_rpm) * k;
        if s.gear != self.prev_gear {
            self.gear_flash = 0.4;
            self.prev_gear = s.gear;
        }
        self.gear_flash = (self.gear_flash - dt).max(0.0);
        if dt > 1e-4 {
            let a = (s.vel - self.prev_vel) / dt;
            let al = s.rot.inverse() * a;
            let target = [(al.x / 9.81).clamp(-3.0, 3.0), (-al.z / 9.81).clamp(-3.0, 3.0)];
            let kg = 1.0 - (-dt / 0.10).exp();
            self.g_s[0] += (target[0] - self.g_s[0]) * kg;
            self.g_s[1] += (target[1] - self.g_s[1]) * kg;
            self.g_timer += dt;
            if self.g_timer > 1.0 / 30.0 {
                self.g_timer = 0.0;
                self.g_trail[self.g_head] = self.g_s;
                self.g_head = (self.g_head + 1) % G_TRAIL;
            }
        }
        self.prev_vel = s.vel;

        let u = (h / 1080.0).max(0.5);
        let m = 30.0 * u;
        let (disp_rpm, gear_flash, time, steer, throttle, brake, g_head, g_trail, g_s, debug, controls_visible) = (self.disp_rpm, self.gear_flash, self.time, self.steer, self.throttle, self.brake, self.g_head, self.g_trail, self.g_s, self.debug, self.controls_visible);
        let Hud { b, car, scratch, controls, stage, mode, free_roam, track, car_xz, fwd, quality, .. } = &mut *self;
        b.clear();

        // palette for this frame
        let white = TEXT;
        let off = *mode == HudMode::Off;
        let full = *mode == HudMode::Full;
        let free = *free_roam;
        let (track, car_xz, fwd, quality_label) = (&*track, *car_xz, *fwd, &*quality);
        let menu_open = stage.menu.is_some() || stage.front.is_some();

        // soft shadow under floating text so it reads on any background
        fn st(b: &mut HudBuilder, x: f32, y: f32, px: f32, s: &str, col: Col, al: Align, mono: bool, bold: f32, u: f32) {
            let o = (px * 0.045).max(1.0).round().min(3.0 * u.max(1.0));
            b.text(x + o, y + o, px, s, [0.0, 0.0, 0.0, 0.50 * col[3]], al, mono, bold);
            b.text(x, y, px, s, col, al, mono, bold);
        }
        // italic bold text, the house style
        fn it(b: &mut HudBuilder, x: f32, y: f32, px: f32, s: &str, col: Col, al: Align, mono: bool, u: f32) {
            b.slant = 0.21;
            st(b, x, y, px, s, col, al, mono, 0.08, u);
            b.slant = 0.0;
        }
        // slanted parallelogram
        fn para(b: &mut HudBuilder, x: f32, y: f32, w: f32, h: f32, skew: f32, c0: Col, c1: Col) {
            b.quad([[x + skew, y], [x + w + skew, y], [x + w, y + h], [x, y + h]], [c0, c0, c1, c1]);
        }

        if !off && !menu_open {
            // =============== Speed, gear and rev bar (bottom right) ===============
            let right = w - m;
            let kmh = s.speed_kmh.abs().round() as i32;
            scratch.clear();
            let _ = write!(scratch, "{}", kmh);
            let sy = h - m - 128.0 * u;
            it(b, right - 112.0 * u, sy, 168.0 * u, scratch, white, Align::Right, true, u);
            it(b, right, sy + 36.0 * u, 30.0 * u, "KM/H", ACC, Align::Right, false, u);
            // rev bar
            let bar_w = 520.0 * u;
            let bx = right - bar_w;
            let by = h - m - 30.0 * u;
            let segs = 34usize;
            let tmax = ((car.limiter / 1000.0).ceil().max(4.0)) * 1000.0;
            let fval = (disp_rpm / tmax).clamp(0.0, 1.0);
            let fr = (car.redline / tmax).clamp(0.0, 1.0);
            let limit = s.on_limiter || disp_rpm >= car.limiter - 120.0;
            let flash = limit && ((time * 10.0) as i32 % 2 == 0);
            let sw = bar_w / segs as f32;
            for i in 0..segs {
                let t = (i as f32 + 0.5) / segs as f32;
                let lit = t <= fval;
                let hot = t >= fr * 0.96;
                let base = if hot { RED } else if t > fr * 0.78 { AMBER } else { white };
                let c = if lit { if limit && flash { [1.0, 1.0, 1.0, 1.0] } else { base } } else { [1.0, 1.0, 1.0, if hot { 0.20 } else { 0.16 }] };
                let hh = 26.0 * u + 10.0 * u * t;
                para(b, bx + i as f32 * sw, by + 13.0 * u - hh, sw * 0.68, hh, 7.0 * u, c, c);
            }
            // gear
            let gear = match s.gear {
                -1 => "R".to_string(),
                0 => "N".to_string(),
                n => n.to_string(),
            };
            let fl = (gear_flash / 0.4).clamp(0.0, 1.0);
            let gc = if s.gear < 0 { AMBER } else { mix(white, ACC, fl) };
            it(b, bx - 44.0 * u, by - 8.0 * u, 92.0 * u, &gear, gc, Align::Center, true, u);
            // turbo boost
            if s.boost > 0.01 {
                b.rect(bx, by + 24.0 * u, bar_w * s.boost.clamp(0.0, 1.0) * 0.6, 3.0 * u, alpha(ACC, 0.9));
            }

            // =============== Minimap (bottom left) ===============
            {
                let r = 118.0 * u;
                let (mx, my) = (m + r + 6.0 * u, h - m - r - 6.0 * u);
                b.disc_g(mx, my, r, [0.04, 0.05, 0.07, 0.62], [0.02, 0.03, 0.04, 0.62]);
                let reach = 230.0;
                let k = r / reach;
                let to_map = |p: &[f32; 2]| -> [f32; 2] {
                    let (dx, dz) = (p[0] - car_xz[0], p[1] - car_xz[1]);
                    let (sx, up) = (-dx * fwd[1] + dz * fwd[0], dx * fwd[0] + dz * fwd[1]);
                    [mx + sx * k, my - up * k]
                };
                let mut prev: Option<[f32; 2]> = None;
                let r2 = (r - 4.0 * u) * (r - 4.0 * u);
                for p in track.iter() {
                    let q = to_map(p);
                    let inside = (q[0] - mx) * (q[0] - mx) + (q[1] - my) * (q[1] - my) < r2;
                    if inside {
                        if let Some(a) = prev {
                            b.stroke(a, q, 9.0 * u, 9.0 * u, [0.0, 0.0, 0.0, 0.55]);
                            b.stroke(a, q, 5.0 * u, 5.0 * u, [1.0, 1.0, 1.0, 0.85]);
                        }
                        prev = Some(q);
                    } else {
                        prev = None;
                    }
                }
                // lap progress around the rim
                b.ring(mx, my, r - 1.5 * u, r, [1.0, 1.0, 1.0, 0.20]);
                if !free {
                    let pr = stage.progress.clamp(0.0, 1.0);
                    if pr > 0.003 {
                        b.arc(mx, my, r - 4.0 * u, r + 2.0 * u, std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2 - pr * std::f32::consts::TAU, ACC);
                    }
                }
                // car marker
                b.tri([[mx, my - 13.0 * u], [mx + 9.0 * u, my + 10.0 * u], [mx - 9.0 * u, my + 10.0 * u]], [[0.0, 0.0, 0.0, 0.6]; 3]);
                b.tri([[mx, my - 10.0 * u], [mx + 7.0 * u, my + 7.0 * u], [mx - 7.0 * u, my + 7.0 * u]], [ACC; 3]);
            }

            // =============== Timer (top left) ===============
            {
                let x = m;
                let mut y = m + 6.0 * u;
                if free {
                    para(b, x, y - 12.0 * u, 6.0 * u, 74.0 * u, 0.0, ACC, ACC);
                    it(b, x + 22.0 * u, y + 6.0 * u, 50.0 * u, "FREE ROAM", white, Align::Left, false, u);
                    st(b, x + 24.0 * u, y + 46.0 * u, 20.0 * u, &car.name, DIM, Align::Left, false, 0.05, u);
                } else {
                    para(b, x, y - 12.0 * u, 6.0 * u, 100.0 * u, 0.0, ACC, ACC);
                    scratch.clear();
                    let _ = write!(scratch, "LAP {}", stage.lap);
                    st(b, x + 22.0 * u, y, 20.0 * u, scratch, ACC, Align::Left, false, 0.08, u);
                    it(b, x + 22.0 * u, y + 40.0 * u, 62.0 * u, &fmt_time(stage.time), white, Align::Left, true, u);
                    let sub = match stage.best {
                        Some(t) => format!("BEST  {}", fmt_time(t)),
                        None => "NO BEST YET".to_string(),
                    };
                    st(b, x + 24.0 * u, y + 82.0 * u, 20.0 * u, &sub, DIM, Align::Left, true, 0.05, u);
                    y += 104.0 * u;
                    let bw = 380.0 * u;
                    b.rect(x + 22.0 * u, y, bw, 4.0 * u, [1.0, 1.0, 1.0, 0.18]);
                    b.rect(x + 22.0 * u, y, (bw * stage.progress.clamp(0.0, 1.0)).max(4.0 * u), 4.0 * u, ACC);
                    if let Some(d) = stage.delta {
                        let c = if d <= 0.0 { GREEN } else { RED };
                        it(b, x + 22.0 * u + bw + 28.0 * u, m + 46.0 * u, 44.0 * u, &format!("{:+.2}", d), c, Align::Left, true, u);
                    }
                }
            }

            // =============== Pace note (top centre) ===============
            if !free {
                if let Some((side, sev, words, dist)) = &stage.note {
                    let cxs = w * 0.5;
                    let y = m + 36.0 * u;
                    let c = match sev { 1 | 2 => RED, 3 => AMBER, 4 => [0.95, 0.90, 0.30, 1.0], _ => GREEN };
                    para(b, cxs - 250.0 * u, y - 44.0 * u, 500.0 * u, 88.0 * u, 18.0 * u, [0.0, 0.0, 0.0, 0.55], [0.0, 0.0, 0.0, 0.55]);
                    para(b, cxs - 250.0 * u, y - 44.0 * u, 7.0 * u, 88.0 * u, 18.0 * u, c, c);
                    let (ax, ay) = (cxs - 170.0 * u, y + 28.0 * u);
                    if *side != 0.0 {
                        let turn = (0.35 + (6 - (*sev).min(6)) as f32 * 0.30) * side;
                        let (mut px, mut py, mut a) = (ax - side * 10.0 * u, ay, 0.0f32);
                        for k in 0..14 {
                            if k > 3 { a += turn / 10.0; }
                            let (nx, ny) = (px + a.sin() * 3.6 * u, py - a.cos() * 3.6 * u);
                            b.stroke([px, py], [nx + a.sin() * u, ny - a.cos() * u], 8.0 * u, 8.0 * u, c);
                            px = nx;
                            py = ny;
                        }
                        let (dx, dy) = (a.sin(), -a.cos());
                        let t = 13.0 * u;
                        b.tri([[px + dx * t, py + dy * t], [px - dy * t, py + dx * t], [px + dy * t, py - dx * t]], [c; 3]);
                    } else {
                        it(b, ax, y, 56.0 * u, "!", AMBER, Align::Center, false, u);
                    }
                    it(b, cxs - 110.0 * u, y - 6.0 * u, 42.0 * u, words, white, Align::Left, false, u);
                    st(b, cxs - 108.0 * u, y + 28.0 * u, 22.0 * u, &format!("{:.0} m", dist), DIM, Align::Left, true, 0.05, u);
                }
            }

            // =============== Top right: frame rate and status ===============
            {
                scratch.clear();
                let _ = write!(scratch, "{:.0} FPS", fps);
                st(b, w - m, m + 6.0 * u, 20.0 * u, scratch, [1.0, 1.0, 1.0, 0.75], Align::Right, true, 0.05, u);
                if !quality_label.is_empty() {
                    st(b, w - m, m + 32.0 * u, 16.0 * u, quality_label, [1.0, 1.0, 1.0, 0.45], Align::Right, false, 0.05, u);
                }
                if !stage.status.is_empty() {
                    it(b, w - m, m + 62.0 * u, 22.0 * u, &stage.status, ACC, Align::Right, false, u);
                }
            }

            // =============== Telemetry (Full HUD only) ===============
            if full {
                // inputs, bottom centre
                {
                    let pw = 330.0 * u;
                    let ph = 112.0 * u;
                    let px = w * 0.5 - pw * 0.5 - 40.0 * u;
                    let py = h - m - ph;
                    Self::panel(b, px, py, pw, ph, 14.0 * u, u);
                    let lx = px + 18.0 * u;
                    let tx = px + 92.0 * u;
                    let tw = pw - 92.0 * u - 62.0 * u;
                    let sy = py + 26.0 * u;
                    b.text(lx, sy, 13.0 * u, "STEER", DIM, Align::Left, false, 0.0);
                    b.rrect(tx, sy - 3.0 * u, tw, 6.0 * u, 3.0 * u, [1.0, 1.0, 1.0, 0.12]);
                    b.rect(tx + tw * 0.5 - 1.0 * u, sy - 7.0 * u, 2.0 * u, 14.0 * u, [1.0, 1.0, 1.0, 0.35]);
                    let stv = steer.clamp(-1.0, 1.0);
                    let thumb = tx + tw * (0.5 + 0.5 * stv);
                    b.rrect(tx + tw * (0.5f32).min(0.5 + 0.5 * stv), sy - 3.0 * u, (tw * 0.5 * stv).abs(), 6.0 * u, 3.0 * u, alpha(ACC, 0.85));
                    b.disc(thumb, sy, 8.0 * u, ACC);
                    b.disc(thumb, sy, 3.5 * u, [0.02, 0.05, 0.08, 1.0]);
                    scratch.clear();
                    let _ = write!(scratch, "{:+.0}\u{b0}", s.wheels[0].steer_angle.to_degrees());
                    b.text(px + pw - 16.0 * u, sy, 15.0 * u, scratch, TEXT, Align::Right, true, 0.0);
                    let bars = [("THR", throttle.clamp(0.0, 1.0), GREEN, py + 59.0 * u), ("BRK", brake.clamp(0.0, 1.0), RED, py + 90.0 * u)];
                    for (name, v, c, y) in bars {
                        b.text(lx, y, 13.0 * u, name, DIM, Align::Left, false, 0.0);
                        b.rrect(tx, y - 6.0 * u, tw, 12.0 * u, 6.0 * u, [1.0, 1.0, 1.0, 0.10]);
                        if v > 0.01 {
                            b.rrect_g(tx, y - 6.0 * u, (tw * v).max(12.0 * u), 12.0 * u, 6.0 * u, mix(c, [1.0, 1.0, 1.0, 1.0], 0.25), c);
                        }
                        scratch.clear();
                        let _ = write!(scratch, "{:.0}", v * 100.0);
                        b.text(px + pw - 16.0 * u, y, 15.0 * u, scratch, TEXT, Align::Right, true, 0.0);
                    }
                }
                // G circle and tyres, above the minimap
                {
                    let rg = 70.0 * u;
                    let gcx = m + 2.0 * 118.0 * u + 60.0 * u + 1.18 * rg;
                    let gcy = h - m - 1.18 * rg - 6.0 * u;
                    b.disc_g(gcx, gcy, 1.18 * rg, [0.06, 0.07, 0.10, 0.70], [0.02, 0.025, 0.04, 0.70]);
                    b.ring(gcx, gcy, 1.18 * rg - 1.2 * u, 1.18 * rg, [1.0, 1.0, 1.0, 0.10]);
                    for (i, f) in [1.0f32 / 3.0, 2.0 / 3.0, 1.0].iter().enumerate() {
                        b.ring(gcx, gcy, rg * f - if i == 1 { 1.1 * u } else { 0.6 * u }, rg * f, [1.0, 1.0, 1.0, if i == 1 { 0.28 } else { 0.12 }]);
                    }
                    b.rect(gcx - rg, gcy - 0.5 * u, 2.0 * rg, 1.0 * u, [1.0, 1.0, 1.0, 0.12]);
                    b.rect(gcx - 0.5 * u, gcy - rg, 1.0 * u, 2.0 * rg, [1.0, 1.0, 1.0, 0.12]);
                    for i in 0..G_TRAIL {
                        let p = g_trail[(g_head + i) % G_TRAIL];
                        let age = (i + 1) as f32 / G_TRAIL as f32;
                        b.disc(gcx + p[0] / 1.5 * rg, gcy - p[1] / 1.5 * rg, (1.5 + 3.0 * age) * u, [ACC[0], ACC[1], ACC[2], 0.05 + 0.30 * age * age]);
                    }
                    let (mut gx, mut gz) = (g_s[0] / 1.5, g_s[1] / 1.5);
                    let gl = (gx * gx + gz * gz).sqrt();
                    if gl > 1.0 {
                        gx /= gl;
                        gz /= gl;
                    }
                    let (dx, dy) = (gcx + gx * rg, gcy - gz * rg);
                    b.disc_g(dx, dy, 14.0 * u, [ACC[0], ACC[1], ACC[2], 0.5], [ACC[0], ACC[1], ACC[2], 0.0]);
                    b.disc(dx, dy, 6.0 * u, [1.0, 1.0, 1.0, 1.0]);
                    scratch.clear();
                    let _ = write!(scratch, "{:.2} G", (g_s[0] * g_s[0] + g_s[1] * g_s[1]).sqrt());
                    b.text(gcx, gcy + 0.80 * rg, 14.0 * u, scratch, TEXT, Align::Center, true, 0.0);

                    let ww = 36.0 * u;
                    let wh = 58.0 * u;
                    let gap_x = 50.0 * u;
                    let gap_y = 34.0 * u;
                    let tw_total = 2.0 * ww + gap_x;
                    let th_total = 2.0 * wh + gap_y;
                    let pnx = gcx + 1.18 * rg + 16.0 * u;
                    let pny = gcy - th_total * 0.5 - 18.0 * u;
                    Self::panel(b, pnx, pny, tw_total + 36.0 * u, th_total + 36.0 * u, 14.0 * u, u);
                    let tx0 = pnx + 18.0 * u;
                    let ty0 = pny + 18.0 * u;
                    b.rrect(tx0 + ww + gap_x * 0.5 - 15.0 * u, ty0 + 4.0 * u, 30.0 * u, th_total - 8.0 * u, 12.0 * u, [1.0, 1.0, 1.0, 0.07]);
                    let names = ["FL", "FR", "RL", "RR"];
                    for i in 0..4 {
                        let wst = &s.wheels[i];
                        let (col_i, row_i) = ((i % 2) as f32, (i / 2) as f32);
                        let x = tx0 + col_i * (ww + gap_x);
                        let y = ty0 + row_i * (wh + gap_y);
                        let sm = ((wst.slip_ratio / 0.18).powi(2) + (wst.slip_angle / 0.11).powi(2)).sqrt();
                        let t = (sm / 1.4).clamp(0.0, 1.0);
                        let sc = if t < 0.5 { mix(GREEN, AMBER, t * 2.0) } else { mix(AMBER, RED, (t - 0.5) * 2.0) };
                        b.rrect(x, y, ww, wh, 8.0 * u, [0.02, 0.025, 0.035, 0.85]);
                        let lf = (wst.load / (2.0 * car.nominal_load.max(1.0))).clamp(0.0, 1.0);
                        let fc = if wst.on_ground { sc } else { [0.5, 0.55, 0.6, 0.4] };
                        if lf > 0.01 {
                            let fh = ((wh - 6.0 * u) * lf).max(6.0 * u);
                            b.rrect_g(x + 3.0 * u, y + wh - 3.0 * u - fh, ww - 6.0 * u, fh, 5.0 * u, mix(fc, [1.0, 1.0, 1.0, fc[3]], 0.15), alpha(fc, 0.8));
                        }
                        b.rrect_ring(x, y, ww, wh, 8.0 * u, 1.6 * u, if wst.on_ground { mix([1.0, 1.0, 1.0, 0.22], sc, t * 0.9) } else { [0.6, 0.6, 0.65, 0.18] });
                        scratch.clear();
                        let _ = write!(scratch, "{:.1}", wst.load / 1000.0);
                        b.text(x + ww * 0.5, y + wh * 0.5, 15.0 * u, scratch, if wst.on_ground { TEXT } else { [0.6, 0.62, 0.68, 1.0] }, Align::Center, true, 0.05);
                        let ly = if i < 2 { y - 11.0 * u } else { y + wh + 11.0 * u };
                        b.text(x + ww * 0.5, ly, 11.0 * u, names[i], DIM, Align::Center, false, 0.0);
                    }
                }
            }

            if debug {
                let dh = 8.0 * 18.0 * u + 18.0 * u;
                let dy = m + 130.0 * u;
                Self::panel(b, m, dy, 560.0 * u, dh, 10.0 * u, u);
                let mut ly = dy + 20.0 * u;
                scratch.clear();
                let _ = write!(scratch, "RPM {:5.0}  GEAR {:2}  THR {:.2}  SPD {:6.1}  VEL {:5.1} {:5.1} {:5.1}", s.rpm, s.gear, s.throttle, s.speed_kmh, s.vel.x, s.vel.y, s.vel.z);
                b.text(m + 14.0 * u, ly, 13.0 * u, scratch, TEXT, Align::Left, true, 0.0);
                ly += 18.0 * u;
                scratch.clear();
                let _ = write!(scratch, "POS {:7.1} {:6.2} {:7.1}  LIM {}  LOAD {:.2}", s.pos.x, s.pos.y, s.pos.z, s.on_limiter as i32, s.engine_load);
                b.text(m + 14.0 * u, ly, 13.0 * u, scratch, TEXT, Align::Left, true, 0.0);
                ly += 18.0 * u;
                for i in 0..4 {
                    let wst = &s.wheels[i];
                    scratch.clear();
                    let _ = write!(scratch, "{} {:6.0}N SR{:+.2} SA{:+5.1}{} CMP{:.3} {}", ["FL", "FR", "RL", "RR"][i], wst.load, wst.slip_ratio, wst.slip_angle.to_degrees(), '\u{b0}', wst.compression, if wst.on_ground { "GND" } else { "AIR" });
                    b.text(m + 14.0 * u, ly, 13.0 * u, scratch, if wst.on_ground { TEXT } else { AMBER }, Align::Left, true, 0.0);
                    ly += 18.0 * u;
                }
            }
        }

        // =============== Centre banner (countdown, splits, finish) ===============
        stage.banner_t = (stage.banner_t - dt).max(0.0);
        if stage.banner_t > 0.0 && !menu_open {
            let a = (stage.banner_t * 2.5).min(1.0);
            let px = if stage.banner.len() <= 2 { 230.0 } else { 78.0 } * u;
            it(b, w * 0.5, h * 0.34, px, &stage.banner, alpha(stage.banner_col, a), Align::Center, false, u);
        }

        // =============== Title screen and main menu ===============
        if let Some(front) = &stage.front {
            let pulse = 0.55 + 0.45 * (time * 3.2).sin();
            match front {
                Front::Title => {
                    b.quad([[0.0, h * 0.45], [w, h * 0.45], [w, h], [0.0, h]], [[0.0, 0.0, 0.02, 0.0], [0.0, 0.0, 0.02, 0.0], [0.0, 0.0, 0.02, 0.85], [0.0, 0.0, 0.02, 0.85]]);
                    let lx = 110.0 * u;
                    let ly = h * 0.62;
                    para(b, lx, ly - 120.0 * u, 12.0 * u, 200.0 * u, 0.0, ACC, ACC);
                    it(b, lx + 44.0 * u, ly - 40.0 * u, 150.0 * u, "APEX", white, Align::Left, false, u);
                    it(b, lx + 44.0 * u, ly + 70.0 * u, 96.0 * u, "RALLY", ACC, Align::Left, false, u);
                    let ky = h - 120.0 * u;
                    let kw = b.text_width_b("ENTER", 26.0 * u, false, 0.08) + 34.0 * u;
                    let tw = b.text_width_b("PRESS        TO START", 30.0 * u, false, 0.08);
                    let x0 = w * 0.5 - (tw + kw * 0.2) * 0.5;
                    st(b, x0, ky, 30.0 * u, "PRESS", alpha(white, pulse), Align::Left, false, 0.08, u);
                    let kx = x0 + b.text_width_b("PRESS ", 30.0 * u, false, 0.08) + 6.0 * u;
                    b.rrect(kx, ky - 22.0 * u, kw, 44.0 * u, 7.0 * u, alpha([1.0, 1.0, 1.0, 0.95], pulse));
                    b.text(kx + kw * 0.5, ky, 26.0 * u, "ENTER", [0.05, 0.05, 0.07, pulse], Align::Center, false, 0.08);
                    st(b, kx + kw + 14.0 * u, ky, 30.0 * u, "TO START", alpha(white, pulse), Align::Left, false, 0.08, u);
                }
                Front::Home { tiles, sel } => {
                    // dark band behind the cards, scene visible above
                    b.quad([[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], [[0.0, 0.0, 0.02, 0.55], [0.0, 0.0, 0.02, 0.15], [0.0, 0.0, 0.02, 0.70], [0.0, 0.0, 0.02, 0.85]]);
                    let lx = 90.0 * u;
                    para(b, lx, 64.0 * u, 8.0 * u, 92.0 * u, 0.0, ACC, ACC);
                    it(b, lx + 30.0 * u, 92.0 * u, 56.0 * u, "APEX RALLY", white, Align::Left, false, u);
                    st(b, lx + 32.0 * u, 138.0 * u, 22.0 * u, &car.name, ACC, Align::Left, false, 0.08, u);
                    // tab strip
                    let tabs = ["HOME", "STAGES", "GARAGE", "SETTINGS"];
                    let mut tx = w - 90.0 * u;
                    for (i, t) in tabs.iter().enumerate().rev() {
                        let tw = b.text_width_b(t, 24.0 * u, false, 0.08);
                        tx -= tw;
                        b.slant = 0.21;
                        b.text(tx, 92.0 * u, 24.0 * u, t, if i == 0 { white } else { [1.0, 1.0, 1.0, 0.45] }, Align::Left, false, 0.08);
                        b.slant = 0.0;
                        if i == 0 {
                            b.rect(tx, 112.0 * u, tw, 4.0 * u, ACC);
                        }
                        tx -= 44.0 * u;
                    }
                    // cards: the first is big, the rest share the column beside it
                    let top = h * 0.30;
                    let ch = h * 0.50;
                    let gap = 18.0 * u;
                    let x0 = 90.0 * u;
                    let big_w = (w - 2.0 * x0) * 0.42;
                    let small_w = ((w - 2.0 * x0) - big_w - 2.0 * gap) * 0.5;
                    let small_h = (ch - gap) * 0.5;
                    let mut rects = vec![(x0, top, big_w, ch)];
                    for k in 0..tiles.len().saturating_sub(1) {
                        let (col, row) = ((k % 2) as f32, (k / 2) as f32);
                        rects.push((x0 + big_w + gap + col * (small_w + gap), top + row * (small_h + gap), small_w, small_h));
                    }
                    for (i, (tile, r)) in tiles.iter().zip(&rects).enumerate() {
                        let on = i == *sel;
                        let (mut x, mut y, mut cw, mut chh) = *r;
                        if on {
                            let g = 6.0 * u;
                            x -= g;
                            y -= g;
                            cw += 2.0 * g;
                            chh += 2.0 * g;
                            b.rect(x - 5.0 * u, y - 5.0 * u, cw + 10.0 * u, chh + 10.0 * u, ACC);
                        }
                        tile_art(b, x, y, cw, chh, tile.color, tile.icon, time, u);
                        // caption band
                        let band = 92.0 * u;
                        b.quad([[x, y + chh - band * 1.6], [x + cw, y + chh - band * 1.6], [x + cw, y + chh], [x, y + chh]], [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.82], [0.0, 0.0, 0.0, 0.82]]);
                        it(b, x + 24.0 * u, y + chh - 56.0 * u, if i == 0 { 46.0 } else { 32.0 } * u, &tile.title, white, Align::Left, false, u);
                        st(b, x + 26.0 * u, y + chh - 22.0 * u, 18.0 * u, &tile.sub, if on { ACC } else { DIM }, Align::Left, false, 0.0, u);
                    }
                    // key hints
                    let hints = [("A D", "Choose"), ("Enter", "Select"), ("Esc", "Back")];
                    let mut hx = 90.0 * u;
                    let hy = h - 60.0 * u;
                    for (k, d) in hints {
                        let kw = b.text_width_b(k, 20.0 * u, false, 0.08) + 24.0 * u;
                        b.rrect(hx, hy - 17.0 * u, kw, 34.0 * u, 6.0 * u, [1.0, 1.0, 1.0, 0.92]);
                        b.text(hx + kw * 0.5, hy, 20.0 * u, k, [0.05, 0.05, 0.07, 1.0], Align::Center, false, 0.08);
                        b.text(hx + kw + 12.0 * u, hy, 21.0 * u, d, white, Align::Left, false, 0.0);
                        hx += kw + 12.0 * u + b.text_width_b(d, 21.0 * u, false, 0.0) + 36.0 * u;
                    }
                }
            }
        }

        // =============== Pause / settings menu ===============
        if let Some(menu) = &stage.menu {
            // darken, heavier on the left where the list sits
            b.quad([[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], [[0.0, 0.0, 0.02, 0.88], [0.0, 0.0, 0.02, 0.30], [0.0, 0.0, 0.02, 0.30], [0.0, 0.0, 0.02, 0.88]]);
            let lx = 90.0 * u;
            para(b, lx, 70.0 * u, 8.0 * u, 118.0 * u, 0.0, ACC, ACC);
            it(b, lx + 30.0 * u, 100.0 * u, 76.0 * u, &menu.title, white, Align::Left, false, u);
            st(b, lx + 32.0 * u, 156.0 * u, 24.0 * u, &car.name, ACC, Align::Left, false, 0.08, u);
            let row_h = 54.0 * u;
            let rw = 640.0 * u;
            let mut y = 245.0 * u;
            for (i, row) in menu.rows.iter().enumerate() {
                let on = i == menu.sel;
                if on {
                    para(b, lx, y - row_h * 0.5 + 3.0 * u, rw, row_h - 6.0 * u, 16.0 * u, ACC, mix(ACC, [1.0, 0.6, 0.0, 1.0], 0.5));
                }
                let (tc, vc) = if on { ([0.04, 0.04, 0.05, 1.0], [0.04, 0.04, 0.05, 1.0]) } else { (white, ACC) };
                b.slant = 0.21;
                b.text(lx + 32.0 * u, y, 28.0 * u, &row.label, tc, Align::Left, false, 0.08);
                b.slant = 0.0;
                if !row.value.is_empty() {
                    let v = if row.adjust && on { format!("\u{2039}  {}  \u{203a}", row.value) } else { row.value.clone() };
                    b.text(lx + rw - 20.0 * u, y, 25.0 * u, &v, vc, Align::Right, false, 0.08);
                }
                y += row_h;
            }
            // description of the highlighted row
            if let Some(row) = menu.rows.get(menu.sel) {
                let dx = w - 560.0 * u;
                para(b, dx, 250.0 * u - row_h * 0.5, 4.0 * u, 120.0 * u, 0.0, ACC, ACC);
                st(b, dx + 26.0 * u, 250.0 * u - 12.0 * u, 30.0 * u, &row.label.to_uppercase(), white, Align::Left, false, 0.08, u);
                let mut ly = 250.0 * u + 28.0 * u;
                for line in row.desc.split('\n') {
                    st(b, dx + 26.0 * u, ly, 21.0 * u, line, [0.82, 0.86, 0.93, 1.0], Align::Left, false, 0.0, u);
                    ly += 30.0 * u;
                }
            }
            // key hints along the bottom
            let hints = [("W S", "Select"), ("A D", "Change"), ("Enter", "Confirm"), ("Esc", if menu.title == "PAUSED" { "Resume" } else { "Back" })];
            let mut hx = lx;
            let hy = h - 70.0 * u;
            for (k, d) in hints {
                let kw = b.text_width_b(k, 20.0 * u, false, 0.08) + 24.0 * u;
                b.rrect(hx, hy - 17.0 * u, kw, 34.0 * u, 6.0 * u, [1.0, 1.0, 1.0, 0.92]);
                b.text(hx + kw * 0.5, hy, 20.0 * u, k, [0.05, 0.05, 0.07, 1.0], Align::Center, false, 0.08);
                b.text(hx + kw + 12.0 * u, hy, 21.0 * u, d, white, Align::Left, false, 0.0);
                hx += kw + 12.0 * u + b.text_width_b(d, 21.0 * u, false, 0.0) + 36.0 * u;
            }
        }

        // =============== Update notice (top right, over menus and driving alike) ===============
        if let Some(n) = &stage.update {
            let cw = 520.0 * u;
            let chh = if n.key.is_empty() { 96.0 } else { 136.0 } * u;
            let (x, y) = (w - cw - 40.0 * u, 140.0 * u);
            b.rect(x, y, cw, chh, [0.03, 0.035, 0.05, 0.94]);
            b.rect(x, y, 8.0 * u, chh, ACC);
            it(b, x + 32.0 * u, y + 34.0 * u, 30.0 * u, &n.headline, white, Align::Left, false, u);
            st(b, x + 34.0 * u, y + 70.0 * u, 20.0 * u, &n.detail, [0.80, 0.85, 0.92, 1.0], Align::Left, false, 0.0, u);
            if n.busy {
                let (sx, sy) = (x + cw - 46.0 * u, y + 40.0 * u);
                b.ring(sx, sy, 14.0 * u, 18.0 * u, [1.0, 1.0, 1.0, 0.15]);
                let a0 = time * 6.0;
                b.arc(sx, sy, 14.0 * u, 18.0 * u, a0, a0 + 1.8, ACC);
            }
            if !n.key.is_empty() {
                let ky = y + chh - 30.0 * u;
                let kw = b.text_width_b(&n.key, 20.0 * u, false, 0.08) + 26.0 * u;
                b.rrect(x + 32.0 * u, ky - 17.0 * u, kw, 34.0 * u, 6.0 * u, ACC);
                b.text(x + 32.0 * u + kw * 0.5, ky, 20.0 * u, &n.key, [0.05, 0.05, 0.07, 1.0], Align::Center, false, 0.08);
                b.text(x + 44.0 * u + kw, ky, 21.0 * u, &n.action, white, Align::Left, false, 0.08);
            }
        }

        // =============== Controls overlay ===============
        if controls_visible {
            b.quad([[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], [[0.0, 0.0, 0.02, 0.86], [0.0, 0.0, 0.02, 0.55], [0.0, 0.0, 0.02, 0.55], [0.0, 0.0, 0.02, 0.86]]);
            let lx = 90.0 * u;
            para(b, lx, 70.0 * u, 8.0 * u, 118.0 * u, 0.0, ACC, ACC);
            it(b, lx + 30.0 * u, 100.0 * u, 76.0 * u, "CONTROLS", white, Align::Left, false, u);
            st(b, lx + 32.0 * u, 156.0 * u, 24.0 * u, &car.name, ACC, Align::Left, false, 0.08, u);
            let row_h = 54.0 * u;
            let mut y = 270.0 * u;
            let kx = lx;
            let dx = lx + 360.0 * u;
            for (k, d) in controls.iter() {
                let kw = b.text_width_b(k, 22.0 * u, false, 0.08) + 28.0 * u;
                b.rrect(kx, y - 19.0 * u, kw, 38.0 * u, 7.0 * u, [1.0, 1.0, 1.0, 0.92]);
                b.text(kx + kw * 0.5, y, 22.0 * u, k, [0.05, 0.05, 0.07, 1.0], Align::Center, false, 0.08);
                b.text(dx, y, 25.0 * u, d, white, Align::Left, false, 0.0);
                y += row_h;
            }
            st(b, lx, h - 70.0 * u, 22.0 * u, "Press F1 to hide", ACC, Align::Left, false, 0.08, u);
        }
    }
}

/// Placeholder picture for a menu card: a sky-to-ground gradient, speed stripes and a simple icon.
fn tile_art(b: &mut HudBuilder, x: f32, y: f32, w: f32, h: f32, c: Col, icon: u8, time: f32, u: f32) {
    let dark = [c[0] * 0.25, c[1] * 0.25, c[2] * 0.30, 1.0];
    let light = mix(c, [1.0, 1.0, 1.0, 1.0], 0.25);
    b.quad([[x, y], [x + w, y], [x + w, y + h], [x, y + h]], [light, c, dark, dark]);
    // diagonal stripes drifting slowly
    let n = 7;
    let sw = w / n as f32;
    let drift = (time * 12.0 * u) % (sw * 2.0);
    for k in -1..n + 1 {
        let sx = x + k as f32 * sw * 2.0 + drift;
        let (a, bb) = (sx.clamp(x, x + w), (sx + sw * 0.6).clamp(x, x + w));
        let (c0, c1) = ((sx - h * 0.35).clamp(x, x + w), (sx + sw * 0.6 - h * 0.35).clamp(x, x + w));
        if bb > a || c1 > c0 {
            b.quad([[a, y], [bb, y], [c1, y + h], [c0, y + h]], [[1.0, 1.0, 1.0, 0.06]; 4]);
        }
    }
    // horizon hills
    let hy = y + h * 0.62;
    let mut px = x;
    let steps = 24;
    for i in 0..steps {
        let nx = x + w * (i + 1) as f32 / steps as f32;
        let f = |v: f32| hy - (((v - x) / w * 9.0 + c[0] * 7.0).sin() * 0.5 + 0.5) * h * 0.12;
        b.quad([[px, f(px)], [nx, f(nx)], [nx, y + h], [px, y + h]], [[0.0, 0.0, 0.0, 0.35]; 4]);
        px = nx;
    }
    // icon
    let (cx, cy) = (x + w * 0.5, y + h * 0.40);
    let r = (h.min(w) * 0.20).max(18.0 * u);
    let ic = [1.0, 1.0, 1.0, 0.92];
    match icon {
        0 => {
            b.ring(cx, cy, r * 0.82, r, ic);
            b.rect(cx - r * 0.14, cy - r * 1.32, r * 0.28, r * 0.26, ic);
            let a = time * 1.5;
            b.stroke([cx, cy], [cx + a.sin() * r * 0.7, cy - a.cos() * r * 0.7], r * 0.12, r * 0.06, ACC);
            b.disc(cx, cy, r * 0.1, ic);
        }
        1 => {
            b.tri([[cx - r * 1.3, cy + r * 0.7], [cx - r * 0.3, cy - r * 0.8], [cx + r * 0.6, cy + r * 0.7]], [ic; 3]);
            b.tri([[cx - r * 0.1, cy + r * 0.7], [cx + r * 0.7, cy - r * 0.3], [cx + r * 1.4, cy + r * 0.7]], [[1.0, 1.0, 1.0, 0.65]; 3]);
            b.tri([[cx - r * 0.55, cy - r * 0.45], [cx - r * 0.3, cy - r * 0.8], [cx - r * 0.05, cy - r * 0.45]], [ACC; 3]);
        }
        2 => {
            for k in 0..8 {
                let a = k as f32 / 8.0 * std::f32::consts::TAU + time * 0.4;
                b.stroke(pt(cx, cy, r * 0.6, a), pt(cx, cy, r * 1.05, a), r * 0.32, r * 0.26, ic);
            }
            b.ring(cx, cy, r * 0.30, r * 0.78, ic);
        }
        3 => {
            for row in 0..3 {
                for col in 0..4 - (row == 2) as i32 * 2 {
                    let kw = if row == 2 { r * 1.4 } else { r * 0.52 };
                    let x0 = cx - r * 1.2 + col as f32 * (kw + r * 0.12) + row as f32 * r * 0.2;
                    b.rrect(x0, cy - r * 0.8 + row as f32 * r * 0.62, kw, r * 0.5, r * 0.08, if row == 0 && col == 1 { ACC } else { ic });
                }
            }
        }
        _ => {
            b.stroke([cx - r * 0.6, cy - r * 0.6], [cx + r * 0.6, cy + r * 0.6], r * 0.25, r * 0.25, ic);
            b.stroke([cx + r * 0.6, cy - r * 0.6], [cx - r * 0.6, cy + r * 0.6], r * 0.25, r * 0.25, ic);
        }
    }
}

/// Start-up screen: logo, what is being prepared, and a progress bar.
pub fn draw_loading(b: &mut HudBuilder, w: f32, h: f32, step: &str, frac: f32, time: f32) {
    let u = (h / 1080.0).max(0.5);
    let white = TEXT;
    // background: dark with a warm glow low down
    b.quad([[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], [[0.03, 0.03, 0.05, 1.0], [0.04, 0.04, 0.07, 1.0], [0.16, 0.08, 0.02, 1.0], [0.05, 0.04, 0.05, 1.0]]);
    // speed stripes
    for k in 0..9 {
        let x = (k as f32 * 260.0 * u + time * 90.0 * u) % (w + 400.0 * u) - 200.0 * u;
        b.quad([[x, 0.0], [x + 60.0 * u, 0.0], [x - 240.0 * u, h], [x - 300.0 * u, h]], [[1.0, 1.0, 1.0, 0.005]; 4]);
    }
    let lx = 110.0 * u;
    let ly = h * 0.42;
    b.rect(lx, ly - 110.0 * u, 12.0 * u, 190.0 * u, ACC);
    b.slant = 0.21;
    b.text(lx + 44.0 * u, ly - 32.0 * u, 140.0 * u, "APEX", white, Align::Left, false, 0.08);
    b.text(lx + 44.0 * u, ly + 68.0 * u, 88.0 * u, "RALLY", ACC, Align::Left, false, 0.08);
    // what is happening, with animated dots
    let dots = ".".repeat(1 + (time * 3.0) as usize % 3);
    let by = h - 150.0 * u;
    b.text(lx, by - 34.0 * u, 30.0 * u, &format!("{step}{dots}"), white, Align::Left, false, 0.08);
    b.slant = 0.0;
    let bw = w - 2.0 * lx;
    b.rect(lx, by, bw, 6.0 * u, [1.0, 1.0, 1.0, 0.12]);
    b.rect(lx, by, (bw * frac.clamp(0.0, 1.0)).max(6.0 * u), 6.0 * u, ACC);
    // shimmer travelling along the filled part
    let sx = lx + ((time * 0.6).fract() * bw * frac.clamp(0.0, 1.0));
    b.rect(sx, by, 40.0 * u, 6.0 * u, [1.0, 1.0, 1.0, 0.5]);
    b.text(lx + bw, by - 34.0 * u, 24.0 * u, &format!("{:.0}%", frac.clamp(0.0, 1.0) * 100.0), DIM, Align::Right, true, 0.08);
    b.text(lx, by + 44.0 * u, 20.0 * u, "TIP: Tarmac sections grip much harder than gravel. Brake later, turn in sharper.", DIM, Align::Left, false, 0.0);
}
