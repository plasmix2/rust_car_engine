//! HUD: crisp text from per-size glyph bitmaps (Fredoka and Lilita One via fontdue, snapped to whole pixels),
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

#[path = "hud/menus.rs"]
mod menus;
pub use menus::{CarCard, DecalHud, Hit, MusicHud, Paint, StageCard};
#[path = "hud/icons.rs"]
mod icons;
#[path = "hud/map.rs"]
mod mapui;
pub use mapui::MapFrame;

const REGULAR: &[u8] = include_bytes!("../../assets/fonts/Fredoka-Medium.ttf");
const BOLD: &[u8] = include_bytes!("../../assets/fonts/LilitaOne-Regular.ttf");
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
        let cap = 400_000;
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
    /// A stage picture (see `pics`), from texture coordinates `uv0` to `uv1`, tinted by `c`.
    pub fn pic(&mut self, p: [[f32; 2]; 4], uv0: [f32; 2], uv1: [f32; 2], c: Col) {
        let uv = [uv0, [uv1[0], uv0[1]], uv1, [uv0[0], uv1[1]]];
        self.tri_uv([p[0], p[1], p[2]], [uv[0], uv[1], uv[2]], [c; 3], -1.0);
        self.tri_uv([p[0], p[2], p[3]], [uv[0], uv[2], uv[3]], [c; 3], -1.0);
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
        let heavy = bold >= 0.045;
        ((if heavy { px * 1.04 } else { px }).round().max(5.0) as u16, heavy as u8)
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
        let slant = self.slant * 0.0;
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

const ACC: Col = [1.0, 0.84, 0.16, 1.0];
const AMBER: Col = [1.0, 0.66, 0.12, 1.0];
const RED: Col = [1.0, 0.17, 0.12, 1.0];
const GREEN: Col = [0.30, 0.88, 0.48, 1.0];
const TEXT: Col = [1.0, 0.97, 0.90, 1.0];
const DIM: Col = [0.74, 0.72, 0.86, 1.0];
/// dark plum ink for outlines and hard shadows
const INK: Col = [0.13, 0.08, 0.20, 1.0];
const CREAM: Col = [1.0, 0.95, 0.84, 1.0];
const CORAL: Col = [1.0, 0.40, 0.36, 1.0];
const SKY: Col = [0.22, 0.70, 1.0, 1.0];
const WHITE_TIP: Col = [1.0, 1.0, 1.0, 0.95];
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
    /// 0 on a point-to-point stage
    pub lap: u32,
    /// 0..1 around the lap (or start to finish)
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
    /// tab strip along the top (main menu screens), with this tab lit
    pub tab: Option<usize>,
    /// prize money, shown under the tabs
    pub money: Option<String>,
    /// command console, when open: the line being typed and recent lines
    pub console: Option<(String, Vec<String>)>,
    /// update notice: (headline, detail, key hint, progress 0..1 or negative for none)
    pub update: Option<UpdateNote>,
}

/// One row of the pause menu.
/// The Doomsday cutscene's overlay.
#[derive(Clone, Default)]
pub struct CineHud {
    /// letterbox bars 0..1
    pub bars: f32,
    /// seconds to the flash, and how much the countdown shows
    pub countdown: f32,
    pub countdown_a: f32,
    /// title card, its line underneath, opacity and size (1 = settled)
    pub title: String,
    pub sub: String,
    pub title_a: f32,
    pub title_scale: f32,
    /// small caption in the lower bar (time since the flash), and how much of it shows
    pub caption: String,
    pub caption_a: f32,
    /// show "ENTER  SKIP"
    pub skip: bool,
    /// the blinking line in the top bar, and how much of it shows
    pub alert: String,
    pub alert_a: f32,
    /// colour of the glow behind the title
    pub accent: [f32; 3],
}

pub struct MenuRow {
    pub label: String,
    /// current value, empty for plain actions
    pub value: String,
    /// left / right changes the value
    pub adjust: bool,
    pub desc: String,
    /// shown in place of the description while this row is highlighted
    pub panel: Option<UpdatePanel>,
}

/// Settings > Updates: the build you have, the last check, and what is new.
pub struct UpdatePanel {
    /// e.g. "BUILD 21"
    pub version: String,
    /// e.g. "Up to date", "Build 22 is out"
    pub status: String,
    /// 0 plain, 1 good, 2 news, 3 trouble
    pub tone: u8,
    /// e.g. "Checked 2 min ago"
    pub when: String,
    /// heading over the notes, e.g. "NEW IN BUILD 22"
    pub notes_title: String,
    pub notes: Vec<String>,
    /// what the button does; empty while busy
    pub action: String,
    /// checking or downloading
    pub busy: bool,
}

pub struct MenuHud {
    pub title: String,
    /// line under the title; the car's name when empty
    pub sub: String,
    pub rows: Vec<MenuRow>,
    pub sel: usize,
}

/// A card on the main menu. The picture is a placeholder drawn from shapes.
pub struct Tile {
    pub title: String,
    pub sub: String,
    pub color: [f32; 4],
    /// 0 stopwatch, 1 mountains, 2 cog, 3 keys, 4 exit, 5 car, 6 flag, 7 players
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

/// One setting on the tuning screen.
pub struct TuneRow {
    pub name: String,
    pub low: String,
    pub high: String,
    pub help: String,
    /// -steps..=steps
    pub value: i8,
}

/// The setup screen in the garage.
pub struct TuneHud {
    pub car: String,
    pub rows: Vec<TuneRow>,
    pub steps: i8,
    pub sel: usize,
    /// where the chosen part of the car is on screen
    pub anchor: Option<[f32; 2]>,
}

/// Someone in a multiplayer room.
pub struct LobbyPlayer {
    pub name: String,
    pub car: String,
    /// their paint (sRGB)
    pub color: Col,
    /// best lap, if they have set one
    pub best: Option<String>,
    pub you: bool,
}

/// The multiplayer screen.
pub struct OnlineHud {
    /// line under the title
    pub sub: String,
    /// why the last try failed, if it did
    pub error: String,
    pub name: String,
    /// the name is being typed
    pub name_edit: bool,
    /// a server address is set up
    pub server: bool,
    pub stage: String,
    /// 0 create or join, 1 connecting, 2 in a room
    pub phase: u8,
    /// the code being typed, or the room's code
    pub code: String,
    pub players: Vec<LobbyPlayer>,
    pub mode: String,
    /// the highlighted button (its `Hit::Net` id)
    pub focus: u8,
    /// seconds since the room code was copied
    pub copied: f32,
}

/// Screens before the stage starts.
pub enum Front {
    /// create or join a room, and the room's lobby
    Online(OnlineHud),
    /// logo and "press enter"
    Title,
    /// the main menu; `sub` is the line under the logo
    Home { tiles: Vec<Tile>, sel: usize, sub: String },
    Stages { cards: Vec<StageCard>, sel: usize, current: usize, detail: Option<usize> },
    /// `row`: 0 car list, 1 paint, 2 the tune button; `tune` while the setup screen is open
    Garage { cars: Vec<CarCard>, money: u32, sel: usize, paints: Vec<Paint>, paint: usize, row: u8, tune: Option<TuneHud>, decals: menus::DecalHud },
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

/// Text with a soft shadow so it reads on any background.
fn st(b: &mut HudBuilder, x: f32, y: f32, px: f32, s: &str, col: Col, al: Align, mono: bool, bold: f32, u: f32) {
    let o = (px * 0.045).max(1.0).round().min(3.0 * u.max(1.0));
    b.text(x + o, y + o, px, s, [0.0, 0.0, 0.0, 0.50 * col[3]], al, mono, bold);
    b.text(x, y, px, s, col, al, mono, bold);
}
/// Headings, the house style: chunky letters with a dark sticker outline and a hard drop shadow.
fn it(b: &mut HudBuilder, x: f32, y: f32, px: f32, s: &str, col: Col, al: Align, mono: bool, _u: f32) {
    let o = (px * 0.06).clamp(1.5, 9.0);
    let ink = alpha(INK, col[3]);
    b.text(x, y + o * 2.0, px, s, alpha(INK, 0.55 * col[3]), al, mono, 0.08);
    for k in 0..8 {
        let (sn, cs) = (k as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
        b.text(x + cs * o, y + sn * o, px, s, ink, al, mono, 0.08);
    }
    b.text(x, y, px, s, col, al, mono, 0.08);
}
/// A chunky rounded card: hard shadow, thick rim, then the face.
fn sticker(b: &mut HudBuilder, x: f32, y: f32, w: f32, h: f32, r: f32, face: Col, rim: Col, u: f32) {
    let a = face[3];
    let t = 5.0 * u;
    b.rrect(x - t, y - t + 8.0 * u, w + 2.0 * t, h + 2.0 * t, r + t, alpha(INK, 0.55 * a));
    b.rrect(x - t, y - t, w + 2.0 * t, h + 2.0 * t, r + t, alpha(rim, a));
    b.rrect(x, y, w, h, r, face);
    // a shine across the top half
    b.rrect(x + r * 0.5, y + 4.0 * u, w - r, h * 0.22, h * 0.11, [1.0, 1.0, 1.0, 0.14 * a]);
}
/// Slanted parallelogram, top colour c0 and bottom c1.
fn para(b: &mut HudBuilder, x: f32, y: f32, w: f32, h: f32, skew: f32, c0: Col, c1: Col) {
    b.quad([[x + skew, y], [x + w + skew, y], [x + w, y + h], [x, y + h]], [c0, c0, c1, c1]);
}

/// The Apex Rally emblem: a hexagon badge with a snow-capped peak shaped like an A and an orange
/// racing line sweeping across it. Centred on (cx, cy); `s` is the half height in pixels, `a` the
/// opacity. The same shapes make the app icon (packaging/icon/make_icon.py); keep them in step.
pub fn logo_mark(b: &mut HudBuilder, cx: f32, cy: f32, s: f32, a: f32) {
    const HEX: [[f32; 2]; 6] = [[0.0, -1.0], [0.87, -0.5], [0.87, 0.5], [0.0, 1.0], [-0.87, 0.5], [-0.87, -0.5]];
    const BORDER: f32 = 0.10;
    const PEAK: [[f32; 2]; 3] = [[-0.60, 0.56], [0.0, -0.66], [0.60, 0.56]];
    const NOTCH: [[f32; 2]; 3] = [[-0.25, 0.56], [0.0, 0.05], [0.25, 0.56]];
    const CAP_Y: f32 = -0.24;
    const SWOOSH: [[f32; 2]; 3] = [[-0.74, 0.40], [-0.05, -0.08], [0.74, 0.0]];
    const SWOOSH_W: [f32; 2] = [0.19, 0.0];
    let p = |v: [f32; 2]| [cx + v[0] * s, cy + v[1] * s];
    let lerp = |c0: Col, c1: Col, y: f32| alpha(mix(c0, c1, y * 0.5 + 0.5), a);
    let (rim0, rim1) = ([1.0, 0.76, 0.10, 1.0], [1.0, 0.42, 0.05, 1.0]);
    let (face0, face1) = ([0.137, 0.165, 0.24, 1.0], [0.035, 0.043, 0.07, 1.0]);
    let inner = HEX.map(|v| [v[0] * (1.0 - BORDER), v[1] * (1.0 - BORDER)]);
    for i in 0..6 {
        let (o0, o1, i0, i1) = (HEX[i], HEX[(i + 1) % 6], inner[i], inner[(i + 1) % 6]);
        b.quad([p(o0), p(o1), p(i1), p(i0)], [lerp(rim0, rim1, o0[1]), lerp(rim0, rim1, o1[1]), lerp(rim0, rim1, i1[1]), lerp(rim0, rim1, i0[1])]);
        b.tri([p([0.0, 0.0]), p(i0), p(i1)], [lerp(face0, face1, 0.0), lerp(face0, face1, i0[1]), lerp(face0, face1, i1[1])]);
    }
    let (pk0, pk1) = ([1.0, 1.0, 1.0, 1.0], [0.79, 0.82, 0.88, 1.0]);
    b.tri(PEAK.map(p), [alpha(pk1, a), alpha(pk0, a), alpha(pk1, a)]);
    b.tri(NOTCH.map(p), [alpha([0.05, 0.063, 0.1, 1.0], a); 3]);
    let f = (CAP_Y - PEAK[1][1]) / (PEAK[0][1] - PEAK[1][1]);
    b.tri([p([PEAK[0][0] * f, CAP_Y]), p(PEAK[1]), p([PEAK[2][0] * f, CAP_Y])], [alpha([1.0, 0.70, 0.10, 1.0], a); 3]);
    // the racing line: a tapering band along a curve, over a dark edge that lifts it off the peak
    let bez = |t: f32| {
        let m = 1.0 - t;
        let [a0, a1, a2] = SWOOSH;
        [m * m * a0[0] + 2.0 * m * t * a1[0] + t * t * a2[0], m * m * a0[1] + 2.0 * m * t * a1[1] + t * t * a2[1]]
    };
    const N: usize = 24;
    for (extra, dark) in [(0.045f32, true), (0.0, false)] {
        let edge = |t: f32| {
            let (q0, q1) = (bez((t - 0.01).max(0.0)), bez((t + 0.01).min(1.0)));
            let (dx, dy) = (q1[0] - q0[0], q1[1] - q0[1]);
            let l = (dx * dx + dy * dy).sqrt();
            let c = bez(t);
            let w = (SWOOSH_W[0] + (SWOOSH_W[1] - SWOOSH_W[0]) * t) * 0.5 + extra * (1.0 - 0.7 * t);
            (p([c[0] - dy / l * w, c[1] + dx / l * w]), p([c[0] + dy / l * w, c[1] - dx / l * w]))
        };
        let col = |t: f32| if dark { alpha([0.035, 0.043, 0.07, 1.0], a) } else { alpha(mix([1.0, 0.42, 0.05, 1.0], [1.0, 0.76, 0.10, 1.0], t), a) };
        let mut prev = edge(0.0);
        for k in 1..=N {
            let t = k as f32 / N as f32;
            let e = edge(t);
            let t0 = (k - 1) as f32 / N as f32;
            b.quad([prev.0, e.0, e.1, prev.1], [col(t0), col(t), col(t), col(t0)]);
            prev = e;
        }
    }
}

/// Money as "$12,500".
pub fn fmt_money(m: u32) -> String {
    let d = m.to_string();
    let mut out = String::from("$");
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn fmt_time(t: f32) -> String {
    format!("{}:{:05.2}", (t / 60.0) as u32, t % 60.0)
}

pub struct Hud {
    pub mode: HudMode,
    /// no timer, pace notes or ghost
    pub free_roam: bool,
    /// what to do next, shown at the top of the screen (empty: nothing)
    pub objective: String,
    /// walking about: the driving read-outs are put away
    pub on_foot: bool,
    /// out in the void: metres left to the core (no minimap, timer or pace notes)
    pub void: Option<f32>,
    /// road centreline (x, z) for the minimap
    pub track: Vec<[f32; 2]>,
    /// the painted stage map, which the minimap shows the land from
    pub mini: Option<std::sync::Arc<crate::map::MapData>>,
    pub car_xz: [f32; 2],
    /// the stage map, while it is open
    pub map: Option<MapFrame>,
    /// road from the car to the waypoint (x, z), for the minimap
    pub route: Vec<[f32; 2]>,
    /// waypoint (x, z) and how far along the road it is (m)
    pub waypoint: Option<([f32; 2], f32)>,
    /// unit forward vector (x, z)
    pub fwd: [f32; 2],
    /// e.g. "Balanced  85%"
    pub quality: String,
    pub stage: StageHud,
    pub b: HudBuilder,
    pub car: HudCar,
    pub debug: bool,
    /// the F3 performance readout
    pub perf: Vec<String>,
    pub extra: String,
    pub controls_visible: bool,
    pub controls: Vec<(String, String)>,
    pub throttle: f32,
    pub brake: f32,
    pub steer: f32,
    /// clickable areas from the last frame, topmost last
    pub hits: Vec<([f32; 4], Hit)>,
    /// what the mouse is over
    pub hover: Option<Hit>,
    /// now playing card (Spotify or another music app), if there is one to show
    pub music: Option<menus::MusicHud>,
    /// mouse wheel notches waiting for a list to scroll by (up is positive); used up each frame
    pub wheel: f32,
    /// other players' names over their cars: (screen position, name, opacity)
    pub tags: Vec<([f32; 2], String, f32)>,
    /// a cutscene is playing: only its letterbox and captions are drawn
    pub cine: Option<CineHud>,
    anim: HashMap<Hit, f32>,
    clocks: HashMap<Hit, f32>,
    tab_slide: [f32; 2],
    /// which menu screen is up and for how long, so a new one can fade in
    front_key: u8,
    front_t: f32,
    menu_t: f32,
    prompt: String,
    prompt_t: f32,
    banner_seen: String,
    banner_left: f32,
    banner_age: f32,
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
            void: None,
            free_roam: false,
            objective: String::new(),
            on_foot: false,
            track: Vec::new(),
            mini: None,
            car_xz: [0.0; 2],
            map: None,
            route: Vec::new(),
            waypoint: None,
            fwd: [0.0, -1.0],
            quality: String::new(),
            stage: StageHud::default(),
            b: HudBuilder::new(atlas),
            car,
            debug: false,
            perf: Vec::new(),
            extra: String::new(),
            controls_visible: true,
            controls: vec![
                c("W  /  Up", "Throttle"),
                c("S  /  Down", "Brake, hold to reverse"),
                c("A D  /  Left Right", "Steer"),
                c("Space", "Handbrake"),
                c("In the air", "W S pitch, A D turn, Space+A D roll"),
                c("E  /  Q", "Shift up / down"),
                c("R", "Reset car"),
                c("F1", "Show / hide this panel"),
                c("Esc", "Quit"),
            ],
            throttle: 0.0,
            brake: 0.0,
            steer: 0.0,
            hits: Vec::new(),
            hover: None,
            wheel: 0.0,
            music: None,
            tags: Vec::new(),
            cine: None,
            anim: HashMap::new(),
            clocks: HashMap::new(),
            tab_slide: [0.0; 2],
            front_key: 0,
            front_t: 1.0,
            menu_t: 0.0,
            prompt: String::new(),
            prompt_t: 0.0,
            banner_seen: String::new(),
            banner_left: 0.0,
            banner_age: 10.0,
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

    /// The cutscene: black bars top and bottom, the arming countdown, captions, the title card.
    fn cine(b: &mut HudBuilder, c: &CineHud, w: f32, h: f32, time: f32) {
        let u = (h / 1080.0).max(0.5);
        let bar = h * 0.115 * c.bars;
        let red = [1.0, 0.16, 0.10, 1.0];
        if c.title_a > 0.0 {
            let a = c.title_a;
            let px = 150.0 * u * c.title_scale;
            // spaced-out capitals, a hot glow behind them, a thin rule and the line underneath
            let spaced: String = c.title.chars().flat_map(|ch| [ch, ' ']).collect::<String>().trim_end().to_string();
            let y = h * 0.46;
            let [ar, ag, ab] = c.accent;
            b.disc_g(w * 0.5, y, 480.0 * u * c.title_scale, [ar, ag, ab, 0.10 * a], [ar, ag, ab, 0.0]);
            b.text(w * 0.5 + 4.0 * u, y + 4.0 * u, px, &spaced, [0.0, 0.0, 0.0, 0.55 * a], Align::Center, false, 0.18);
            b.text(w * 0.5, y, px, &spaced, [1.0, 0.96, 0.90, a], Align::Center, false, 0.18);
            let lw = 560.0 * u;
            b.rect(w * 0.5 - lw * 0.5, y + px * 0.55, lw, 2.0 * u, [ar, ag, ab, 0.9 * a]);
            st(b, w * 0.5, y + px * 0.55 + 42.0 * u, 30.0 * u, &c.sub, [0.92, 0.93, 0.95, 0.9 * a], Align::Center, false, 0.08, u);
        }
        if c.countdown_a > 0.0 {
            let secs = c.countdown.max(0.0);
            let txt = format!("00:{:02}.{:02}", secs as u32, ((secs.fract()) * 100.0) as u32);
            st(b, w * 0.5, h - bar - 90.0 * u, 64.0 * u, &txt, [1.0, 1.0, 1.0, c.countdown_a], Align::Center, true, 0.06, u);
        }
        // the bars go over the picture, their captions over the bars
        if bar > 0.5 {
            b.rect(0.0, 0.0, w, bar, [0.0, 0.0, 0.0, 1.0]);
            b.rect(0.0, h - bar, w, bar, [0.0, 0.0, 0.0, 1.0]);
        }
        if c.alert_a > 0.0 && !c.alert.is_empty() {
            let blink = if (time * 6.0).fract() < 0.5 { 1.0 } else { 0.35 };
            st(b, w * 0.5, bar * 0.5, 26.0 * u, &c.alert, [red[0], red[1], red[2], c.alert_a * blink], Align::Center, false, 0.12, u);
        }
        if c.caption_a > 0.0 && !c.caption.is_empty() {
            b.text(64.0 * u, h - bar * 0.5, 18.0 * u, &c.caption, [0.85, 0.87, 0.9, 0.8 * c.caption_a], Align::Left, true, 0.0);
        }
        if c.skip {
            b.text(w - 64.0 * u, h - bar * 0.5, 16.0 * u, "ENTER  SKIP", [0.75, 0.77, 0.8, 0.55 * c.bars], Align::Right, false, 0.0);
        }
    }

    fn panel(b: &mut HudBuilder, x: f32, y: f32, w: f32, h: f32, r: f32, u: f32) {
        b.rrect(x, y + 6.0 * u, w, h, r * 1.5, alpha(INK, 0.5));
        b.rrect(x, y, w, h, r * 1.5, [0.14, 0.09, 0.22, 0.86]);
        b.rrect_ring(x, y, w, h, r * 1.5, 3.0 * u, alpha(CREAM, 0.85));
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
        let Hud { prompt, prompt_t, banner_seen, banner_left, banner_age, front_key, front_t, menu_t, b, car, scratch, controls, stage, mode, free_roam, track, car_xz, fwd, quality, hits, hover, wheel, music, anim, clocks, tab_slide, tags, map, route, waypoint, mini, cine, void, objective, on_foot, perf: readout, .. } = &mut *self;
        let on_foot = *on_foot;
        let void = *void;
        b.clear();
        hits.clear();

        // palette for this frame
        let white = TEXT;
        let off = *mode == HudMode::Off;
        let full = *mode == HudMode::Full;
        let free = *free_roam;
        let (track, car_xz, fwd, quality_label) = (&*track, *car_xz, *fwd, &*quality);
        let map_open = map.is_some();
        let menu_open = stage.menu.is_some() || stage.front.is_some() || map_open;

        if let Some(c) = cine.as_ref() {
            Self::cine(b, c, w, h, time);
            return;
        }


        if !off && !menu_open && !objective.is_empty() {
            // a new instruction pops in
            if *prompt != *objective.split("   ").next().unwrap_or("") {
                *prompt = objective.split("   ").next().unwrap_or("").to_string();
                *prompt_t = 0.0;
            }
            *prompt_t = (*prompt_t + dt).min(10.0);
            let clock = objective.split("   ").nth(1);
            let p = (*prompt_t / 0.45).min(1.0) - 1.0;
            let pop = 1.0 + 2.7 * p * p * p + 1.7 * p * p;
            let px = 30.0 * u * pop.max(0.3);
            let tw = b.text_width_b(prompt, px, false, 0.08);
            let cw = clock.map_or(0.0, |c| b.text_width_b(c, px, true, 0.08) + 40.0 * u);
            let (cwid, ch) = (tw + cw + 130.0 * u * pop, 66.0 * u * pop);
            let (x, y) = (w * 0.5 - cwid * 0.5, 30.0 * u + (1.0 - pop) * -40.0 * u);
            sticker(b, x, y, cwid, ch, ch * 0.5, CREAM, SKY, u);
            // the parcel badge hops on the left end
            let hop = ((time * 4.0).sin().abs()) * 7.0 * u;
            let (bx, by) = (x + 8.0 * u, y + ch * 0.5 - hop);
            b.disc(bx, by + 3.0 * u, 42.0 * u * pop, alpha(INK, 0.5));
            b.disc(bx, by, 42.0 * u * pop, CORAL);
            icons::draw(b, 8, bx, by, 50.0 * u * pop, CREAM, ACC, 1.0, time, 1.0);
            b.text(x + 66.0 * u * pop, y + ch * 0.5, px, prompt, INK, Align::Left, false, 0.08);
            if let Some(c) = clock {
                let late = c == "LATE";
                let beat = if late { 1.0 + 0.08 * (time * 10.0).sin() } else { 1.0 };
                let (kw, kh) = (cw * beat, (ch - 16.0 * u) * beat);
                let kx = x + cwid - kw - 10.0 * u;
                b.rrect(kx, y + ch * 0.5 - kh * 0.5, kw, kh, kh * 0.5, if late { CORAL } else { INK });
                b.text(kx + kw * 0.5, y + ch * 0.5, px, c, CREAM, Align::Center, true, 0.08);
            }
        }
        if !off && !menu_open {
            // soft scrims behind the corners so the read-outs hold up on bright sky and snow
            b.quad([[0.0, h * 0.72], [w, h * 0.72], [w, h], [0.0, h]], [[0.0, 0.0, 0.02, 0.0], [0.0, 0.0, 0.02, 0.0], [0.0, 0.0, 0.02, 0.45], [0.0, 0.0, 0.02, 0.45]]);
            b.quad([[0.0, 0.0], [w, 0.0], [w, h * 0.18], [0.0, h * 0.18]], [[0.0, 0.0, 0.02, 0.35], [0.0, 0.0, 0.02, 0.35], [0.0, 0.0, 0.02, 0.0], [0.0, 0.0, 0.02, 0.0]]);
            // speed rush: the screen edges darken and thin streaks fly past once you are really moving
            {
                let rush = ((s.speed_kmh.abs() - 90.0) / 130.0).clamp(0.0, 1.0);
                if rush > 0.01 {
                    let ed = 0.30 * rush;
                    let side = w * 0.16;
                    b.quad([[0.0, 0.0], [side, 0.0], [side, h], [0.0, h]], [[0.0, 0.0, 0.02, ed], [0.0, 0.0, 0.02, 0.0], [0.0, 0.0, 0.02, 0.0], [0.0, 0.0, 0.02, ed]]);
                    b.quad([[w - side, 0.0], [w, 0.0], [w, h], [w - side, h]], [[0.0, 0.0, 0.02, 0.0], [0.0, 0.0, 0.02, ed], [0.0, 0.0, 0.02, ed], [0.0, 0.0, 0.02, 0.0]]);
                    for k in 0..10 {
                        let seed = k as f32 * 5.17;
                        let left = k % 2 == 0;
                        let ph = (time * (1.4 + (seed.sin() * 0.5 + 0.5)) + seed).fract();
                        let yy = h * (0.25 + 0.5 * ((seed * 2.3).sin() * 0.5 + 0.5));
                        let len = (60.0 + 140.0 * ph) * u;
                        let x = if left { w * 0.03 + ph * w * 0.10 } else { w * 0.97 - ph * w * 0.10 };
                        let sgn = if left { -1.0 } else { 1.0 };
                        let c = [1.0, 1.0, 1.0, 0.16 * rush * (1.0 - ph)];
                        b.quad([[x, yy - 1.0 * u], [x + sgn * len, yy - 0.3 * u], [x + sgn * len, yy + 0.3 * u], [x, yy + 1.0 * u]], [c, alpha(c, 0.0), alpha(c, 0.0), c]);
                    }
                }
            }
            if !on_foot {
            // =============== Speed, gear and rev bar (bottom right) ===============
            // a round dial: revs sweep the rim, speed in the middle, gear under it
            let r = 168.0 * u;
            let (cx, cy) = (w - m - r - 4.0 * u, h - m - r * 0.80);
            let (a0, sweep) = (1.25 * std::f32::consts::PI, -1.5 * std::f32::consts::PI);
            let at = |t: f32| a0 + sweep * t;
            let tmax = ((car.limiter / 1000.0).ceil().max(4.0)) * 1000.0;
            let fval = (disp_rpm / tmax).clamp(0.0, 1.0);
            let fr = (car.redline / tmax).clamp(0.0, 1.0);
            let limit = s.on_limiter || disp_rpm >= car.limiter - 120.0;
            let flash = limit && ((time * 10.0) as i32 % 2 == 0);
            b.disc_g(cx, cy, r * 1.14, [0.01, 0.012, 0.03, 0.80], [0.01, 0.012, 0.03, 0.0]);
            // the empty track, its red zone, and the lit part on top
            let ri = r - 16.0 * u;
            b.arc(cx, cy, ri, r, at(0.0), at(1.0), [1.0, 1.0, 1.0, 0.12]);
            b.arc(cx, cy, ri, r, at(fr), at(1.0), [1.0, 0.17, 0.12, 0.38]);
            if fval > 0.003 {
                let lit = move |k: f32| -> Col {
                    let t = k * fval;
                    if limit && flash { [1.0, 1.0, 1.0, 1.0] } else if t >= fr * 0.96 { RED } else { mix(ACC, AMBER, (t / fr.max(0.1)).clamp(0.0, 1.0)) }
                };
                b.arc_fn(cx, cy, ri, r, at(0.0), at(fval), &lit);
                // a soft glow outside the lit part and a bright needle at its tip
                b.arc_fn(cx, cy, r, r + 10.0 * u, at(0.0), at(fval), &move |k| alpha(lit(k), 0.16));
                b.arc(cx, cy, ri - 10.0 * u, r + 8.0 * u, at(fval) + 0.014, at(fval) - 0.014, WHITE_TIP);
            }
            // ticks and thousands
            let thousands = (tmax / 1000.0) as usize;
            for i in 0..=thousands * 2 {
                let t = i as f32 / (thousands * 2) as f32;
                let major = i % 2 == 0;
                let (sn, cs) = at(t).sin_cos();
                let inner = ri - if major { 14.0 } else { 7.0 } * u;
                let c = if t >= fr * 0.96 { RED } else { [1.0, 1.0, 1.0, if major { 0.75 } else { 0.35 }] };
                b.stroke([cx + cs * (ri - 3.0 * u), cy - sn * (ri - 3.0 * u)], [cx + cs * inner, cy - sn * inner], 2.0 * u, 2.0 * u, c);
                if major {
                    scratch.clear();
                    let _ = write!(scratch, "{}", i / 2);
                    let rr = ri - 30.0 * u;
                    b.text(cx + cs * rr, cy - sn * rr, 17.0 * u, scratch, c, Align::Center, true, 0.08);
                }
            }
            let kmh = s.speed_kmh.abs().round() as i32;
            scratch.clear();
            let _ = write!(scratch, "{}", kmh);
            it(b, cx, cy - 16.0 * u, 92.0 * u, scratch, white, Align::Center, true, u);
            it(b, cx, cy + 36.0 * u, 20.0 * u, "KM/H", ACC, Align::Center, false, u);
            // gear, with a little kick on every change
            let gear = match s.gear {
                -1 => "R".to_string(),
                0 => "N".to_string(),
                n => n.to_string(),
            };
            let fl = (gear_flash / 0.4).clamp(0.0, 1.0);
            let gc = if s.gear < 0 { AMBER } else { mix(white, ACC, fl) };
            let gy = cy + r * 0.62;
            let gs = 1.0 + 0.3 * fl;
            para(b, cx - 34.0 * u * gs, gy - 28.0 * u * gs, 58.0 * u * gs, 56.0 * u * gs, 10.0 * u * gs, [1.0, 1.0, 1.0, 0.10 + 0.25 * fl], [1.0, 1.0, 1.0, 0.04]);
            it(b, cx, gy, 56.0 * u * gs, &gear, gc, Align::Center, true, u);
            // turbo boost, a thin inner arc
            if s.boost > 0.01 {
                b.arc(cx, cy, ri - 52.0 * u, ri - 48.0 * u, at(0.0), at(s.boost.clamp(0.0, 1.0) * 0.6), alpha(ACC, 0.9));
            }
            }

            // =============== Minimap (bottom left) ===============
            if void.is_none() {
                let r = 124.0 * u;
                let (mx, my) = (m + r + 6.0 * u, h - m - r - 6.0 * u);
                b.disc_g(mx, my, r, [0.04, 0.05, 0.07, 0.75], [0.02, 0.03, 0.04, 0.75]);
                // sees further ahead the faster you go; the car sits below the middle
                let reach = 200.0 + (s.speed_kmh.abs() * 1.1).min(140.0);
                let k = r / reach;
                let lift = r * 0.22;
                let to_map = |p: &[f32; 2]| -> [f32; 2] {
                    let (dx, dz) = (p[0] - car_xz[0], p[1] - car_xz[1]);
                    let (sx, up) = (-dx * fwd[1] + dz * fwd[0], dx * fwd[0] + dz * fwd[1]);
                    [mx + sx * k, my + lift - up * k]
                };
                // the land, painted as on the stage map and turned to the car's heading
                if let Some(md) = mini.as_deref() {
                    let he = md.half;
                    let gn = crate::map::GRID + 1;
                    let stride = if md.cell * k < 3.5 * u { 2isize } else { 1 };
                    let cs = md.cell * stride as f32;
                    let ix = |v: f32| ((v + he) / md.cell).floor() as isize;
                    let span = reach * 1.45 + cs;
                    let snap = |v: isize| v.div_euclid(stride) * stride;
                    let (i0, i1) = (snap(ix(car_xz[0] - span)), ix(car_xz[0] + span));
                    let (j0, j1) = (snap(ix(car_xz[1] - span)), ix(car_xz[1] + span));
                    let deep = [0.08, 0.22, 0.40, 1.0];
                    let edge = r - 1.0 * u;
                    let fade = |q: [f32; 2]| {
                        let d = ((q[0] - mx).powi(2) + (q[1] - my).powi(2)).sqrt();
                        (1.0 - ((d - (edge - 12.0 * u)) / (12.0 * u)).clamp(0.0, 1.0)) * 0.95
                    };
                    let mut j = j0;
                    while j <= j1 {
                        let mut i = i0;
                        while i <= i1 {
                            let c = [[i, j], [i + stride, j], [i + stride, j + stride], [i, j + stride]];
                            let pts = c.map(|[a, bb]| to_map(&[-he + a as f32 * md.cell, -he + bb as f32 * md.cell]));
                            let cx = (pts[0][0] + pts[2][0]) * 0.5 - mx;
                            let cy = (pts[0][1] + pts[2][1]) * 0.5 - my;
                            if cx * cx + cy * cy < (r + cs * k).powi(2) {
                                let inside = c.iter().all(|&[a, bb]| a >= 0 && bb >= 0 && (a as usize) < gn && (bb as usize) < gn);
                                if inside || md.sea {
                                    let col = |n: usize| -> Col {
                                        let [a, bb] = c[n];
                                        let base = if a >= 0 && bb >= 0 && (a as usize) < gn && (bb as usize) < gn { md.colors[bb as usize * gn + a as usize] } else { deep };
                                        [base[0] * 0.8, base[1] * 0.8, base[2] * 0.8, fade(pts[n])]
                                    };
                                    b.quad(pts, [col(0), col(1), col(2), col(3)]);
                                }
                            }
                            i += stride;
                        }
                        j += stride;
                    }
                    // rivers
                    for run in &md.water {
                        for pair in run.windows(2) {
                            let q = [to_map(&pair[0][0]), to_map(&pair[1][0]), to_map(&pair[1][1]), to_map(&pair[0][1])];
                            let near = q.iter().all(|p| (p[0] - mx).powi(2) + (p[1] - my).powi(2) < edge * edge);
                            if near {
                                b.quad(q, [[0.30, 0.62, 0.86, 0.9]; 4]);
                            }
                        }
                    }
                }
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
                // the way to the waypoint, and the waypoint (on the rim when it is further away)
                let mut prev: Option<[f32; 2]> = None;
                for p in route.iter() {
                    let q = to_map(p);
                    let inside = (q[0] - mx) * (q[0] - mx) + (q[1] - my) * (q[1] - my) < r2;
                    if inside {
                        if let Some(a) = prev {
                            b.stroke(a, q, 5.0 * u, 5.0 * u, [0.25, 0.70, 1.0, 0.95]);
                        }
                        prev = Some(q);
                    } else {
                        prev = None;
                    }
                }
                if let Some((wp, dist)) = *waypoint {
                    let q = to_map(&wp);
                    let (dx, dy) = (q[0] - mx, q[1] - my);
                    let l = (dx * dx + dy * dy).sqrt();
                    let lim = r - 12.0 * u;
                    let q = if l > lim { [mx + dx / l * lim, my + dy / l * lim] } else { q };
                    b.disc(q[0], q[1], 9.0 * u, [0.03, 0.10, 0.18, 1.0]);
                    b.disc(q[0], q[1], 7.0 * u, [0.25, 0.70, 1.0, 1.0]);
                    b.disc(q[0], q[1], 2.5 * u, [1.0, 1.0, 1.0, 1.0]);
                    scratch.clear();
                    if dist >= 1000.0 {
                        let _ = write!(scratch, "WAYPOINT  {:.1} KM", dist / 1000.0);
                    } else {
                        let _ = write!(scratch, "WAYPOINT  {:.0} M", dist);
                    }
                    st(b, mx, my - r - 18.0 * u, 16.0 * u, scratch, [0.25, 0.70, 1.0, 1.0], Align::Center, true, 0.08, u);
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
                let cy = my + lift;
                b.tri([[mx, cy - 13.0 * u], [mx + 9.0 * u, cy + 10.0 * u], [mx - 9.0 * u, cy + 10.0 * u]], [[0.0, 0.0, 0.0, 0.6]; 3]);
                b.tri([[mx, cy - 10.0 * u], [mx + 7.0 * u, cy + 7.0 * u], [mx - 7.0 * u, cy + 7.0 * u]], [ACC; 3]);
                // north
                let (nx, ny) = (-fwd[0], fwd[1]);
                let np = [mx + nx * (r - 14.0 * u), my + ny * (r - 14.0 * u)];
                b.disc(np[0], np[1], 10.0 * u, [0.02, 0.03, 0.04, 0.85]);
                st(b, np[0], np[1] + 5.5 * u, 13.0 * u, "N", [1.0, 0.45, 0.35, 1.0], Align::Center, false, 0.0, u);
            }

            // =============== Timer (top left) ===============
            {
                let x = m;
                let mut y = m + 6.0 * u;
                if let Some(left) = void {
                    let cyan = [0.45, 0.85, 1.0, 1.0];
                    para(b, x, y - 12.0 * u, 6.0 * u, 100.0 * u, 0.0, cyan, cyan);
                    st(b, x + 22.0 * u, y, 20.0 * u, "DRIVE INTO THE CORE", cyan, Align::Left, false, 0.08, u);
                    scratch.clear();
                    let _ = write!(scratch, "{:.0} M", left.max(0.0));
                    it(b, x + 22.0 * u, y + 40.0 * u, 62.0 * u, scratch, white, Align::Left, true, u);
                    st(b, x + 24.0 * u, y + 82.0 * u, 20.0 * u, "DON'T FALL OFF", DIM, Align::Left, true, 0.05, u);
                } else if free {
                    para(b, x, y - 12.0 * u, 6.0 * u, 74.0 * u, 0.0, ACC, ACC);
                    it(b, x + 22.0 * u, y + 6.0 * u, 50.0 * u, "FREE ROAM", white, Align::Left, false, u);
                    st(b, x + 24.0 * u, y + 46.0 * u, 20.0 * u, &car.name, DIM, Align::Left, false, 0.05, u);
                } else {
                    para(b, x, y - 12.0 * u, 6.0 * u, 100.0 * u, 0.0, ACC, ACC);
                    scratch.clear();
                    // (lap 0: a point-to-point stage, run once)
                    if stage.lap == 0 {
                        scratch.push_str("STAGE");
                    } else {
                        let _ = write!(scratch, "LAP {}", stage.lap);
                    }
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
            if !free && void.is_none() {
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

            // =============== F3: where the frame time goes (any HUD style) ===============
            if debug && !readout.is_empty() {
                let lh = 22.0 * u;
                let pw = 620.0 * u;
                let px = w - m - pw;
                let py = m + 96.0 * u;
                Self::panel(b, px, py, pw, lh * readout.len() as f32 + 18.0 * u, 10.0 * u, u);
                for (i, line) in readout.iter().enumerate() {
                    b.text(px + 14.0 * u, py + 20.0 * u + lh * i as f32, 15.0 * u, line, TEXT, Align::Left, true, 0.0);
                }
            }

            // =============== Telemetry (Full HUD only) ===============
            if full && !on_foot {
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

        // =============== Other players' names ===============
        if !menu_open {
            for (p, name, a) in tags.iter() {
                let px = 20.0 * u;
                let tw = b.text_width_b(name, px, false, 0.08) + 22.0 * u;
                b.rrect(p[0] - tw * 0.5, p[1] - 15.0 * u, tw, 30.0 * u, 6.0 * u, [0.02, 0.02, 0.04, 0.55 * a]);
                b.text(p[0], p[1], px, name, [1.0, 1.0, 1.0, *a], Align::Center, false, 0.08);
            }
        }

        // =============== Centre banner (countdown, splits, finish) ===============
        stage.banner_t = (stage.banner_t - dt).max(0.0);
        if stage.banner != *banner_seen || stage.banner_t > *banner_left + 0.2 {
            banner_seen.clone_from(&stage.banner);
            *banner_age = 0.0;
        }
        *banner_left = stage.banner_t;
        *banner_age = (*banner_age + dt).min(10.0);
        if stage.banner_t > 0.0 && !menu_open {
            let a = (stage.banner_t * 2.5).min(1.0);
            let p = (*banner_age / 0.5).min(1.0) - 1.0;
            let pop = (1.0 + 3.6 * p * p * p + 2.6 * p * p).max(0.05);
            let wob = (*banner_age * 14.0).sin() * (-*banner_age * 5.0).exp() * 14.0 * u;
            if stage.banner.len() <= 2 {
                it(b, w * 0.5, h * 0.34 + wob, 230.0 * u * pop, &stage.banner, alpha(stage.banner_col, a), Align::Center, false, u);
            } else {
                let mut px = 62.0 * u;
                let full = b.text_width_b(&stage.banner, px, false, 0.08);
                px *= ((w - 200.0 * u) / full).min(1.0) * pop;
                let tw = b.text_width_b(&stage.banner, px, false, 0.08);
                let (cw, ch) = (tw + 90.0 * u * pop, px * 1.9);
                let (x, y) = (w * 0.5 - cw * 0.5, h * 0.30 - ch * 0.5 + wob);
                sticker(b, x, y, cw, ch, 26.0 * u * pop, alpha([0.20, 0.12, 0.32, 0.96], a), alpha(stage.banner_col, 1.0), u);
                it(b, w * 0.5, y + ch * 0.5, px, &stage.banner, alpha(CREAM, a), Align::Center, false, u);
                // confetti thrown out from the ends
                let t = *banner_age;
                for k in 0..26 {
                    let seed = k as f32 * 2.39;
                    let (sn, cs) = seed.sin_cos();
                    let reach = (cw * 0.55 + 90.0 * u * (seed * 1.7).sin().abs()) * (1.0 - (-t * 5.0).exp());
                    let (qx, qy) = (w * 0.5 + cs * reach, y + ch * 0.5 + sn * reach * 0.45 + 90.0 * u * t * t);
                    let col = [ACC, CORAL, SKY, GREEN][k % 4];
                    let (ds, dc) = (t * 9.0 + seed).sin_cos();
                    let s = 10.0 * u;
                    let c = alpha(col, a * (1.6 - t).clamp(0.0, 1.0));
                    b.quad([[qx + dc * s, qy + ds * s], [qx - ds * s * 0.5, qy + dc * s * 0.5], [qx - dc * s, qy - ds * s], [qx + ds * s * 0.5, qy - dc * s * 0.5]], [c; 4]);
                }
            }
        }

        // =============== Stage map ===============
        if let Some(f) = map.as_ref() {
            mapui::draw(b, hits, *hover, f, w, h, time);
        }

        // =============== Title, main menu tabs, pause menu, update card, controls ===============
        {
            let mut ui = menus::Ui { b: &mut *b, hits: &mut *hits, anim: &mut *anim, clocks: &mut *clocks, tab_slide: &mut *tab_slide, money: stage.money.as_deref(), hover: *hover, wheel: std::mem::take(wheel), t: time, age: 10.0, dt, u, w, h };
            let key = match &stage.front {
                None => 0u8,
                Some(Front::Title) => 1,
                Some(Front::Online(_)) => 2,
                Some(Front::Home { .. }) => 3,
                Some(Front::Stages { .. }) => 4,
                Some(Front::Garage { .. }) => 5,
            };
            if key != *front_key {
                *front_key = key;
                *front_t = 0.0;
            }
            *front_t = (*front_t + dt).min(10.0);
            ui.age = *front_t;
            *menu_t = if stage.menu.is_some() { (*menu_t + dt).min(10.0) } else { 0.0 };
            match &stage.front {
                Some(Front::Title) => menus::title(&mut ui),
                Some(Front::Online(o)) => menus::online::draw(&mut ui, o),
                Some(Front::Home { tiles, sel, sub }) => menus::home(&mut ui, tiles, *sel, sub),
                Some(Front::Stages { cards, sel, current, detail }) => menus::stages(&mut ui, cards, *sel, *current, *detail),
                Some(Front::Garage { cars, money, sel, paints, paint, row, tune, decals }) => match tune {
                    Some(tn) => menus::tuning(&mut ui, tn),
                    None => menus::garage(&mut ui, cars, *money, *sel, paints, *paint, *row, decals),
                },
                None => {}
            }
            // a new screen eases in from a dip to black, and the page rises a few pixels
            if key != 0 && *front_t < 0.55 {
                menus::wipe(&mut ui, *front_t / 0.55);
            }
            if let Some(menu) = &stage.menu {
                ui.age = *menu_t;
                menus::menu_list(&mut ui, menu, if menu.sub.is_empty() { &car.name } else { &menu.sub }, stage.tab);
            }
            if let Some(n) = &stage.update {
                menus::update_card(&mut ui, n);
            }
            if let Some(m) = music.as_ref().filter(|_| !controls_visible) {
                menus::music(&mut ui, m);
            }
            if controls_visible {
                menus::controls(&mut ui, controls, &car.name);
            }
        }

        // =============== Command console ===============
        if let Some((line, log)) = &stage.console {
            let px = 22.0 * u;
            let lh = 30.0 * u;
            let rows = log.len() as f32 + 1.0;
            let ch = (24.0 * u + rows * lh + 16.0 * u).max(170.0 * u);
            b.quad([[0.0, 0.0], [w, 0.0], [w, ch], [0.0, ch]], [[0.01, 0.012, 0.03, 0.97]; 4]);
            b.quad([[0.0, ch], [w, ch], [w, ch + 3.0 * u], [0.0, ch + 3.0 * u]], [ACC, [1.0, 0.50, 0.05, 1.0], [1.0, 0.50, 0.05, 1.0], ACC]);
            let x = 40.0 * u;
            let mut y = 24.0 * u + lh * 0.5;
            for l in log {
                let c = if l.starts_with('>') { [1.0, 1.0, 1.0, 0.55] } else { TEXT };
                b.text(x, y, px, l, c, Align::Left, true, 0.0);
                y += lh;
            }
            let blink = if (time * 2.0).fract() < 0.5 { "_" } else { " " };
            b.text(x, y, px, &format!("> {line}{blink}"), [1.0, 0.82, 0.25, 1.0], Align::Left, true, 0.0);
            b.text(w - x, y, 16.0 * u, "` or Esc to close  ·  type help", [1.0, 1.0, 1.0, 0.4], Align::Right, false, 0.0);
        }
    }
}

/// Start-up screen: the open road at dusk, the logo, what is being prepared and a progress bar.
pub fn draw_loading(b: &mut HudBuilder, w: f32, h: f32, step: &str, frac: f32, time: f32) {
    let u = (h / 1080.0).max(0.5);
    let white = TEXT;
    let hz = h * 0.60;
    let cx = w * 0.66;
    // sky, a low sun and two ranges of hills
    let (top, low) = ([0.015, 0.02, 0.06, 1.0], [0.55, 0.20, 0.07, 1.0]);
    b.quad([[0.0, 0.0], [w, 0.0], [w, hz], [0.0, hz]], [top, top, low, low]);
    b.disc_g(cx, hz, 340.0 * u, [1.0, 0.62, 0.18, 0.55], [1.0, 0.45, 0.10, 0.0]);
    b.disc_g(cx, hz - 30.0 * u, 92.0 * u, [1.0, 0.86, 0.50, 1.0], [1.0, 0.55, 0.15, 1.0]);
    for (amp, col, seed) in [(150.0f32, [0.10, 0.05, 0.10, 1.0], 1.7f32), (78.0, [0.045, 0.028, 0.055, 1.0], 4.2)] {
        let n = 48;
        let ridge = |i: i32| {
            let x = i as f32 / n as f32;
            let v = (x * 9.0 + seed).sin() * 0.5 + (x * 23.0 + seed * 2.0).sin() * 0.25 + (x * 4.0 + seed).cos() * 0.25;
            hz - amp * u * (0.45 + 0.55 * v).max(0.05)
        };
        for i in 0..n {
            let (x0, x1) = (w * i as f32 / n as f32, w * (i + 1) as f32 / n as f32);
            b.quad([[x0, ridge(i)], [x1, ridge(i + 1)], [x1, hz], [x0, hz]], [col; 4]);
        }
    }
    // the ground and the road running to the sun
    let (g0, g1) = ([0.05, 0.03, 0.045, 1.0], [0.012, 0.012, 0.02, 1.0]);
    b.quad([[0.0, hz], [w, hz], [w, h], [0.0, h]], [g0, g0, g1, g1]);
    let half = w * 0.34;
    let (r0, r1) = ([0.20, 0.11, 0.09, 1.0], [0.045, 0.045, 0.06, 1.0]);
    b.quad([[cx - 4.0 * u, hz], [cx + 4.0 * u, hz], [cx + half, h], [cx - half, h]], [r0, r0, r1, r1]);
    // a point t of the way (0 horizon .. 1 bottom), `off` half-widths from the middle
    let at = |t: f32, off: f32| [cx + off * (4.0 * u + (half - 4.0 * u) * t), hz + (h - hz) * t];
    for k in 0..9 {
        let p = (k as f32 + (time * 2.2).fract()) / 9.0;
        let (t0, t1) = (p * p, (p + 0.055).min(1.0).powi(2));
        b.quad([at(t0, -0.015), at(t0, 0.015), at(t1, 0.015), at(t1, -0.015)], [[1.0, 0.85, 0.45, 0.85 * p.min(1.0)]; 4]);
    }
    for side in [-0.94f32, 0.94] {
        b.quad([at(0.0, side), at(0.0, side), at(1.0, side + 0.012), at(1.0, side - 0.012)], [[1.0, 1.0, 1.0, 0.35]; 4]);
    }

    let lx = 110.0 * u;
    let ly = h * 0.22;
    logo_mark(b, lx + 70.0 * u, ly - 8.0 * u, 80.0 * u, 1.0);
    b.slant = 0.21;
    b.text(lx + 176.0 * u, ly - 26.0 * u, 112.0 * u, "APEX", white, Align::Left, false, 0.08);
    b.text(lx + 176.0 * u, ly + 54.0 * u, 72.0 * u, "RALLY", ACC, Align::Left, false, 0.08);
    // what is happening, with animated dots
    let dots = ".".repeat(1 + (time * 3.0) as usize % 3);
    let by = h - 128.0 * u;
    let frac = frac.clamp(0.0, 1.0);
    b.quad([[0.0, by - 90.0 * u], [w, by - 90.0 * u], [w, h], [0.0, h]], [[0.0, 0.0, 0.01, 0.0], [0.0, 0.0, 0.01, 0.0], [0.0, 0.0, 0.01, 0.92], [0.0, 0.0, 0.01, 0.92]]);
    b.text(lx, by - 30.0 * u, 30.0 * u, &format!("{step}{dots}"), white, Align::Left, false, 0.08);
    b.slant = 0.0;
    b.text(w - lx, by - 30.0 * u, 30.0 * u, &format!("{:.0}%", frac * 100.0), ACC, Align::Right, true, 0.08);
    // the bar is a row of slanted segments, like the rev counter
    let segs = 60;
    let sw = (w - 2.0 * lx) / segs as f32;
    for i in 0..segs {
        let lit = (i as f32 + 0.5) / segs as f32 <= frac;
        let c = if lit { ACC } else { [1.0, 1.0, 1.0, 0.14] };
        para(b, lx + i as f32 * sw, by, sw * 0.7, 12.0 * u, 5.0 * u, c, c);
    }
    const TIPS: [&str; 3] = [
        "Tarmac grips much harder than gravel. Brake later and turn in sharper.",
        "Press M while driving to open the map and set a waypoint.",
        "Lift off before a crest so the car lands flat.",
    ];
    b.text(lx, by + 58.0 * u, 20.0 * u, TIPS[(time / 4.0) as usize % TIPS.len()], DIM, Align::Left, false, 0.0);
}
