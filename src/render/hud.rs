//! HUD: SDF font atlas (Inter via fontdue, 5x7 bitmap fallback), anti-aliased vector widgets,
//! tachometer dial, speed/gear read-out, pedals, steering, G-circle, tyre widgets, overlays.
//! Everything is emitted as one triangle list (`HudBuilder::verts`) sampled against one R8 SDF atlas.
use bytemuck::{Pod, Zeroable};
use std::fmt::Write as _;

use crate::common::VehicleState;

const FONT_BYTES: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
pub const ATLAS_W: u32 = 1024;
pub const ATLAS_H: u32 = 512;
const BASE_PX: f32 = 48.0;
const SPREAD: i32 = 6;
const NGLYPH: usize = 96; // ASCII 32..=126 -> 0..94, degree sign -> 95

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct HudVert {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub col: [u8; 4],
    pub bias: f32,
}

#[derive(Clone, Copy, Default)]
pub struct GlyphInfo {
    uv: [f32; 4],
    size: [f32; 2],
    off: [f32; 2],
    adv: f32,
}

pub struct Atlas {
    pub pixels: Vec<u8>,
    glyphs: Vec<GlyphInfo>,
    solid_uv: [f32; 2],
    cap: f32,
    digit_adv: f32,
}

fn gidx(c: char) -> usize {
    let u = c as u32;
    if (32..=126).contains(&u) {
        (u - 32) as usize
    } else if c == '\u{b0}' {
        95
    } else {
        ('?' as u32 - 32) as usize
    }
}
fn gchar(i: usize) -> char {
    if i == 95 { '\u{b0}' } else { char::from_u32(32 + i as u32).unwrap() }
}

struct Raw {
    w: usize,
    h: usize,
    xmin: f32,
    top: f32,
    adv: f32,
    cov: Vec<u8>,
}

fn raw_font() -> Option<Vec<Raw>> {
    let font = fontdue::Font::from_bytes(FONT_BYTES, fontdue::FontSettings::default()).ok()?;
    Some(
        (0..NGLYPH)
            .map(|i| {
                let (m, b) = font.rasterize(gchar(i), BASE_PX);
                Raw { w: m.width, h: m.height, xmin: m.xmin as f32, top: (m.ymin + m.height as i32) as f32, adv: m.advance_width, cov: b }
            })
            .collect(),
    )
}

/// 5x7 rows, bit4 = leftmost column.
fn bitmap_glyph(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 30, 1, 1, 17, 14],
        '6' => [6, 8, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 2, 12],
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 2, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 17, 25, 21, 19, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        ':' => [0, 12, 12, 0, 12, 12, 0],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '+' => [0, 4, 4, 31, 4, 4, 0],
        '/' => [1, 2, 2, 4, 8, 8, 16],
        '%' => [25, 26, 2, 4, 8, 11, 19],
        '(' => [2, 4, 8, 8, 8, 4, 2],
        ')' => [8, 4, 2, 2, 2, 4, 8],
        '\u{b0}' => [6, 9, 9, 6, 0, 0, 0],
        _ => [0; 7],
    }
}

fn raw_bitmap() -> Vec<Raw> {
    const S: usize = 6;
    (0..NGLYPH)
        .map(|i| {
            let rows = bitmap_glyph(gchar(i));
            let (w, h) = (5 * S, 7 * S);
            let mut cov = vec![0u8; w * h];
            for (ry, bits) in rows.iter().enumerate() {
                for rx in 0..5 {
                    if bits & (0x10 >> rx) != 0 {
                        for yy in 0..S {
                            for xx in 0..S {
                                cov[(ry * S + yy) * w + rx * S + xx] = 255;
                            }
                        }
                    }
                }
            }
            if rows.iter().all(|r| *r == 0) {
                return Raw { w: 0, h: 0, xmin: 0.0, top: 0.0, adv: 36.0, cov: vec![] };
            }
            Raw { w, h, xmin: 3.0, top: h as f32, adv: 36.0, cov }
        })
        .collect()
}

pub fn build_atlas() -> Atlas {
    let raws = if std::env::var_os("APEX_FONT_FALLBACK").is_some() { raw_bitmap() } else { raw_font().unwrap_or_else(raw_bitmap) };
    let (aw, ah) = (ATLAS_W as usize, ATLAS_H as usize);
    let mut px = vec![0u8; aw * ah];
    for y in 0..8 {
        for x in 0..8 {
            px[y * aw + x] = 255;
        }
    }
    let pad = SPREAD as usize;
    let (mut cx, mut cy, mut rowh) = (10usize, 0usize, 0usize);
    let mut glyphs = vec![GlyphInfo::default(); NGLYPH];
    for (i, r) in raws.iter().enumerate() {
        glyphs[i].adv = r.adv;
        if r.w == 0 || r.h == 0 {
            continue;
        }
        let (cw, ch) = (r.w + 2 * pad, r.h + 2 * pad);
        if cx + cw > aw {
            cx = 0;
            cy += rowh + 1;
            rowh = 0;
        }
        if cy + ch > ah {
            break;
        }
        let inside = |x: i32, y: i32| -> bool {
            let (bx, by) = (x - pad as i32, y - pad as i32);
            bx >= 0 && by >= 0 && (bx as usize) < r.w && (by as usize) < r.h && r.cov[by as usize * r.w + bx as usize] > 127
        };
        for y in 0..ch as i32 {
            for x in 0..cw as i32 {
                let ins = inside(x, y);
                let mut best = SPREAD as f32 + 1.0;
                for dy in -SPREAD..=SPREAD {
                    for dx in -SPREAD..=SPREAD {
                        if inside(x + dx, y + dy) != ins {
                            best = best.min(((dx * dx + dy * dy) as f32).sqrt());
                        }
                    }
                }
                let sd = if ins { best - 0.5 } else { -(best - 0.5) };
                let v = (0.5 + sd / (2.0 * SPREAD as f32)).clamp(0.0, 1.0);
                px[(cy + y as usize) * aw + cx + x as usize] = (v * 255.0).round() as u8;
            }
        }
        glyphs[i].uv = [cx as f32 / aw as f32, cy as f32 / ah as f32, (cx + cw) as f32 / aw as f32, (cy + ch) as f32 / ah as f32];
        glyphs[i].size = [cw as f32, ch as f32];
        glyphs[i].off = [r.xmin - pad as f32, -r.top - pad as f32];
        cx += cw + 1;
        rowh = rowh.max(ch);
    }
    let cap = raws[gidx('H')].h as f32 / BASE_PX;
    let digit_adv = raws[gidx('0')].adv;
    Atlas { pixels: px, glyphs, solid_uv: [4.0 / aw as f32, 4.0 / ah as f32], cap: if cap > 0.1 { cap } else { 0.72 }, digit_adv }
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
    glyphs: Vec<GlyphInfo>,
    solid: [f32; 2],
    cap_h: f32,
    digit_adv: f32,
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
    pub fn new(atlas: &Atlas) -> Self {
        let cap = 160_000;
        HudBuilder { verts: Vec::with_capacity(cap), cap, glyphs: atlas.glyphs.clone(), solid: atlas.solid_uv, cap_h: atlas.cap, digit_adv: atlas.digit_adv }
    }
    pub fn clear(&mut self) {
        self.verts.clear();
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

    fn adv_of(&self, ch: char, px: f32, mono: bool) -> f32 {
        let k = px / BASE_PX;
        if mono { self.digit_adv * k } else { self.glyphs[gidx(ch)].adv * k }
    }
    pub fn text_width(&self, s: &str, px: f32, mono: bool) -> f32 {
        s.chars().map(|c| self.adv_of(c, px, mono)).sum()
    }
    /// Draws text with its cap-height centred on `yc`. `bold` thickens glyphs (0..~0.1).
    pub fn text(&mut self, x: f32, yc: f32, px: f32, s: &str, col: Col, al: Align, mono: bool, bold: f32) {
        let w = self.text_width(s, px, mono);
        let mut pen = match al {
            Align::Left => x,
            Align::Center => x - w * 0.5,
            Align::Right => x - w,
        };
        let base = yc + 0.5 * self.cap_h * px;
        let k = px / BASE_PX;
        for ch in s.chars() {
            let g = self.glyphs[gidx(ch)];
            let adv = self.adv_of(ch, px, mono);
            if g.size[0] > 0.0 {
                let gx = if mono { pen + (adv - g.adv * k) * 0.5 } else { pen };
                let x0 = gx + g.off[0] * k;
                let y0 = base + g.off[1] * k;
                let (x1, y1) = (x0 + g.size[0] * k, y0 + g.size[1] * k);
                let [u0, v0, u1, v1] = g.uv;
                self.tri_uv([[x0, y0], [x1, y0], [x1, y1]], [[u0, v0], [u1, v0], [u1, v1]], [col; 3], bold);
                self.tri_uv([[x0, y0], [x1, y1], [x0, y1]], [[u0, v0], [u1, v1], [u0, v1]], [col; 3], bold);
            }
            pen += adv;
        }
    }
}

// ---------------------------------------------------------------------------------------------

const ACC: Col = [0.20, 0.78, 1.0, 1.0];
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
    /// pause menu: (label, value) rows and which is selected
    pub menu: Option<(Vec<(String, String)>, usize)>,
}

fn fmt_time(t: f32) -> String {
    format!("{}:{:05.2}", (t / 60.0) as u32, t % 60.0)
}

pub struct Hud {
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
        let Hud { b, car, scratch, extra, controls, stage, .. } = &mut *self;
        b.clear();

        // =============== Stage timer, progress, pace note, banner (top / centre) ===============
        {
            let cxs = w * 0.5;
            let pw = 300.0 * u;
            Self::panel(b, cxs - pw * 0.5, m, pw, 74.0 * u, 14.0 * u, u);
            b.text(cxs, m + 28.0 * u, 36.0 * u, &fmt_time(stage.time), TEXT, Align::Center, true, 0.05);
            let sub = match stage.best {
                Some(t) => format!("LAP {}    BEST {}", stage.lap, fmt_time(t)),
                None => format!("LAP {}    NO BEST YET", stage.lap),
            };
            b.text(cxs, m + 54.0 * u, 13.0 * u, &sub, DIM, Align::Center, false, 0.03);
            // progress bar along the bottom edge of the panel
            b.rrect(cxs - pw * 0.44, m + 66.0 * u, pw * 0.88, 3.0 * u, 1.5 * u, [1.0, 1.0, 1.0, 0.12]);
            b.rrect(cxs - pw * 0.44, m + 66.0 * u, (pw * 0.88 * stage.progress.clamp(0.0, 1.0)).max(3.0 * u), 3.0 * u, 1.5 * u, ACC);
            if let Some(d) = stage.delta {
                let c = if d <= 0.0 { GREEN } else { RED };
                Self::panel(b, cxs + pw * 0.5 + 10.0 * u, m + 16.0 * u, 110.0 * u, 42.0 * u, 10.0 * u, u);
                b.text(cxs + pw * 0.5 + 65.0 * u, m + 37.0 * u, 22.0 * u, &format!("{:+.2}", d), c, Align::Center, true, 0.05);
            }
            if let Some((side, sev, words, dist)) = &stage.note {
                let y = m + 96.0 * u;
                let nw = 250.0 * u;
                let c = match sev { 1 | 2 => RED, 3 => AMBER, 4 => [0.95, 0.90, 0.30, 1.0], _ => GREEN };
                Self::panel(b, cxs - nw * 0.5, y, nw, 92.0 * u, 14.0 * u, u);
                let (ax, ay) = (cxs - nw * 0.5 + 52.0 * u, y + 72.0 * u);
                if *side != 0.0 {
                    // arrow bends more the tighter the corner
                    let turn = (0.35 + (6 - (*sev).min(6)) as f32 * 0.30) * side;
                    let (mut px, mut py, mut a) = (ax - side * 10.0 * u, ay, 0.0f32);
                    for k in 0..14 {
                        if k > 3 { a += turn / 10.0; }
                        let (nx, ny) = (px + a.sin() * 4.2 * u, py - a.cos() * 4.2 * u);
                        b.stroke([px, py], [nx + a.sin() * u, ny - a.cos() * u], 8.0 * u, 8.0 * u, c);
                        px = nx;
                        py = ny;
                    }
                    let (dx, dy) = (a.sin(), -a.cos());
                    let t = 13.0 * u;
                    b.tri([[px + dx * t, py + dy * t], [px - dy * t, py + dx * t], [px + dy * t, py - dx * t]], [c; 3]);
                } else {
                    b.text(ax, y + 46.0 * u, 52.0 * u, "!", AMBER, Align::Center, false, 0.06);
                }
                b.text(cxs - 10.0 * u, y + 38.0 * u, 26.0 * u, words, TEXT, Align::Left, false, 0.05);
                b.text(cxs - 10.0 * u, y + 68.0 * u, 16.0 * u, &format!("{:.0} m", dist), DIM, Align::Left, true, 0.03);
            }
            stage.banner_t = (stage.banner_t - dt).max(0.0);
            if stage.banner_t > 0.0 {
                let a = (stage.banner_t * 2.5).min(1.0);
                let px = if stage.banner.len() <= 2 { 190.0 } else { 64.0 } * u;
                b.text(cxs + 3.0 * u, h * 0.34 + 3.0 * u, px, &stage.banner, [0.0, 0.0, 0.0, 0.55 * a], Align::Center, false, 0.08);
                b.text(cxs, h * 0.34, px, &stage.banner, alpha(stage.banner_col, a), Align::Center, false, 0.06);
            }
            if !stage.status.is_empty() {
                let tw = b.text_width(&stage.status, 14.0 * u, false) + 28.0 * u;
                Self::panel(b, w - m - 90.0 * u - tw, m, tw, 30.0 * u, 9.0 * u, u);
                b.text(w - m - 90.0 * u - tw * 0.5, m + 15.0 * u, 14.0 * u, &stage.status, TEXT, Align::Center, false, 0.03);
            }
        }

        // =============== Tachometer dial (bottom right) ===============
        let rr = 158.0 * u;
        let cx = w - m - 1.22 * rr;
        let cy = h - m - 1.22 * rr;
        let tmax = ((car.limiter / 1000.0).ceil().max(4.0)) * 1000.0;
        let fr = (car.redline / tmax).clamp(0.0, 1.0);
        let fval = (disp_rpm / tmax).clamp(0.0, 1.0);
        let ang = |t: f32| (225.0 - 270.0 * t).to_radians();
        b.disc_g(cx, cy, 1.22 * rr, [0.06, 0.07, 0.10, 0.82], [0.02, 0.025, 0.04, 0.82]);
        b.ring(cx, cy, 1.22 * rr - 1.2 * u, 1.22 * rr, [1.0, 1.0, 1.0, 0.10]);
        // track + redline zone
        b.arc(cx, cy, 0.80 * rr, 0.88 * rr, ang(0.0), ang(1.0), [1.0, 1.0, 1.0, 0.07]);
        b.arc(cx, cy, 0.80 * rr, 0.88 * rr, ang(fr), ang(1.0), [1.0, 0.1, 0.1, 0.30]);
        // fill with gradient
        if fval > 0.002 {
            let f = move |t: f32| -> Col {
                let tt = t * fval;
                let base = mix([0.10, 0.45, 1.0, 1.0], ACC, (tt / (fr * 0.7).max(0.01)).min(1.0));
                if tt < fr * 0.78 {
                    base
                } else if tt < fr {
                    mix(base, AMBER, (tt - fr * 0.78) / (fr * 0.22).max(1e-3))
                } else {
                    RED
                }
            };
            b.arc_fn(cx, cy, 0.80 * rr, 0.88 * rr, ang(0.0), ang(fval), &f);
        }
        // turbo pressure, a thin inner arc
        if s.boost > 0.01 {
            b.arc(cx, cy, 0.73 * rr, 0.765 * rr, ang(0.0), ang(s.boost.clamp(0.0, 1.0) * 0.5), mix(GREEN, AMBER, s.boost));
        }
        // ticks + labels
        let nt = (tmax / 500.0) as i32;
        for kt in 0..=nt {
            let t = kt as f32 * 500.0 / tmax;
            let major = kt % 2 == 0;
            let a = ang(t);
            let hot = t * tmax >= car.redline - 1.0;
            let c = if hot { [1.0, 0.25, 0.2, 0.95] } else if major { [1.0, 1.0, 1.0, 0.85] } else { [1.0, 1.0, 1.0, 0.40] };
            let (r0, r1) = (0.91 * rr, if major { 1.0 * rr } else { 0.96 * rr });
            b.stroke(pt(cx, cy, r0, a), pt(cx, cy, r1, a), if major { 2.8 * u } else { 1.5 * u }, if major { 2.8 * u } else { 1.5 * u }, c);
            if major {
                scratch.clear();
                let _ = write!(scratch, "{}", kt / 2);
                let p = pt(cx, cy, 1.115 * rr, a);
                b.text(p[0], p[1], 19.0 * u, scratch, if hot { [1.0, 0.35, 0.3, 1.0] } else { DIM }, Align::Center, true, 0.03);
            }
        }
        // needle
        {
            let a = ang(fval);
            let shadow = [0.0, 0.0, 0.0, 0.35];
            let o = 2.0 * u;
            let (p0, p1) = (pt(cx, cy, 0.42 * rr, a), pt(cx, cy, 0.96 * rr, a));
            b.stroke([p0[0] + o, p0[1] + o], [p1[0] + o, p1[1] + o], 6.0 * u, 2.0 * u, shadow);
            b.stroke(p0, p1, 5.5 * u, 1.8 * u, [1.0, 0.32, 0.12, 1.0]);
            let t0 = pt(cx, cy, 0.42 * rr, a);
            b.disc(t0[0], t0[1], 2.8 * u, [1.0, 0.32, 0.12, 1.0]);
        }
        // speed readout
        scratch.clear();
        let _ = write!(scratch, "{}", s.speed_kmh.abs().round() as i32);
        b.text(cx, cy - 0.03 * rr, 66.0 * u, scratch, TEXT, Align::Center, true, 0.04);
        b.text(cx, cy + 0.28 * rr, 16.0 * u, "KM/H", DIM, Align::Center, false, 0.02);
        b.text(cx, cy + 0.45 * rr, 11.0 * u, "RPM x1000", [0.5, 0.56, 0.66, 1.0], Align::Center, false, 0.0);
        // gear box
        {
            let gw = 52.0 * u;
            let gh = 62.0 * u;
            let gx = cx - gw * 0.5;
            let gy = cy + 0.72 * rr - gh * 0.1;
            let fl = (gear_flash / 0.4).clamp(0.0, 1.0);
            b.rrect_g(gx, gy, gw, gh, 10.0 * u, mix([0.08, 0.09, 0.13, 0.9], ACC, fl * 0.55), mix([0.03, 0.035, 0.05, 0.9], ACC, fl * 0.25));
            b.rrect_ring(gx, gy, gw, gh, 10.0 * u, 1.6 * u, mix([1.0, 1.0, 1.0, 0.18], ACC, 0.4 + fl * 0.6));
            let g = match s.gear {
                -1 => "R".to_string(),
                0 => "N".to_string(),
                n => n.to_string(),
            };
            let gc = if s.gear < 0 { AMBER } else if s.gear == 0 { GREEN } else { TEXT };
            b.text(cx, gy + gh * 0.5, 44.0 * u, &g, gc, Align::Center, true, 0.05);
        }
        // shift lights
        {
            let n = 9;
            let lo = car.redline * 0.80;
            let limit = s.on_limiter || disp_rpm >= car.limiter - 120.0;
            let flash = limit && ((time * 9.0) as i32 % 2 == 0);
            let sp = 22.0 * u;
            let ly = cy - 1.22 * rr - 20.0 * u;
            for i in 0..n {
                let lx = cx + (i as f32 - (n as f32 - 1.0) * 0.5) * sp;
                let thr = lo + (car.redline - lo) * i as f32 / (n as f32 - 1.0);
                let lit = disp_rpm >= thr;
                let base = if i < 3 { GREEN } else if i < 6 { AMBER } else { RED };
                let c = if limit { if flash { [0.45, 0.65, 1.0, 1.0] } else { [0.1, 0.12, 0.2, 0.7] } } else if lit { base } else { [1.0, 1.0, 1.0, 0.09] };
                if (lit && !limit) || (limit && flash) {
                    b.disc_g(lx, ly, 13.0 * u, alpha(c, 0.45), alpha(c, 0.0));
                }
                b.disc(lx, ly, 6.5 * u, c);
            }
        }

        // =============== Inputs panel (bottom centre) ===============
        {
            let pw = 330.0 * u;
            let ph = 112.0 * u;
            let px = w * 0.5 - pw * 0.5;
            let py = h - m - ph;
            Self::panel(b, px, py, pw, ph, 14.0 * u, u);
            let lx = px + 18.0 * u;
            let tx = px + 92.0 * u;
            let tw = pw - 92.0 * u - 62.0 * u;
            // steering
            let sy = py + 26.0 * u;
            b.text(lx, sy, 12.0 * u, "STEER", DIM, Align::Left, false, 0.02);
            b.rrect(tx, sy - 3.0 * u, tw, 6.0 * u, 3.0 * u, [1.0, 1.0, 1.0, 0.12]);
            b.rect(tx + tw * 0.5 - 1.0 * u, sy - 7.0 * u, 2.0 * u, 14.0 * u, [1.0, 1.0, 1.0, 0.35]);
            let st = steer.clamp(-1.0, 1.0);
            let thumb = tx + tw * (0.5 + 0.5 * st);
            b.rrect(tx + tw * (0.5f32).min(0.5 + 0.5 * st), sy - 3.0 * u, (tw * 0.5 * st).abs(), 6.0 * u, 3.0 * u, alpha(ACC, 0.85));
            b.disc(thumb, sy, 8.0 * u, ACC);
            b.disc(thumb, sy, 3.5 * u, [0.02, 0.05, 0.08, 1.0]);
            let deg = s.wheels[0].steer_angle.to_degrees();
            scratch.clear();
            let _ = write!(scratch, "{:+.0}\u{b0}", deg);
            b.text(px + pw - 16.0 * u, sy, 14.0 * u, scratch, TEXT, Align::Right, true, 0.03);
            // pedals
            let bars = [("THR", throttle.clamp(0.0, 1.0), GREEN, py + 59.0 * u), ("BRK", brake.clamp(0.0, 1.0), RED, py + 90.0 * u)];
            for (name, v, c, y) in bars {
                b.text(lx, y, 12.0 * u, name, DIM, Align::Left, false, 0.02);
                b.rrect(tx, y - 6.0 * u, tw, 12.0 * u, 6.0 * u, [1.0, 1.0, 1.0, 0.10]);
                if v > 0.01 {
                    let fw = (tw * v).max(12.0 * u);
                    b.rrect_g(tx, y - 6.0 * u, fw, 12.0 * u, 6.0 * u, mix(c, [1.0, 1.0, 1.0, 1.0], 0.25), c);
                }
                scratch.clear();
                let _ = write!(scratch, "{:.0}", v * 100.0);
                b.text(px + pw - 16.0 * u, y, 14.0 * u, scratch, TEXT, Align::Right, true, 0.03);
            }
        }

        // =============== G circle + tyre widgets (bottom left) ===============
        {
            let rg = 76.0 * u;
            let gcx = m + 1.18 * rg;
            let gcy = h - m - 1.18 * rg;
            b.disc_g(gcx, gcy, 1.18 * rg, [0.06, 0.07, 0.10, 0.82], [0.02, 0.025, 0.04, 0.82]);
            b.ring(gcx, gcy, 1.18 * rg - 1.2 * u, 1.18 * rg, [1.0, 1.0, 1.0, 0.10]);
            for (i, f) in [1.0f32 / 3.0, 2.0 / 3.0, 1.0].iter().enumerate() {
                b.ring(gcx, gcy, rg * f - if i == 1 { 1.1 * u } else { 0.6 * u }, rg * f, [1.0, 1.0, 1.0, if i == 1 { 0.28 } else { 0.12 }]);
            }
            b.rect(gcx - rg, gcy - 0.5 * u, 2.0 * rg, 1.0 * u, [1.0, 1.0, 1.0, 0.12]);
            b.rect(gcx - 0.5 * u, gcy - rg, 1.0 * u, 2.0 * rg, [1.0, 1.0, 1.0, 0.12]);
            b.text(gcx + rg * 2.0 / 3.0, gcy + 9.0 * u, 9.0 * u, "1G", [0.6, 0.67, 0.78, 0.7], Align::Center, false, 0.0);
            // trail
            for i in 0..G_TRAIL {
                let idx = (g_head + i) % G_TRAIL;
                let p = g_trail[idx];
                let age = (i + 1) as f32 / G_TRAIL as f32;
                let (px, py) = (gcx + p[0] / 1.5 * rg, gcy - p[1] / 1.5 * rg);
                b.disc(px, py, (1.5 + 3.0 * age) * u, [ACC[0], ACC[1], ACC[2], 0.05 + 0.30 * age * age]);
            }
            let mut gx = g_s[0] / 1.5;
            let mut gz = g_s[1] / 1.5;
            let gl = (gx * gx + gz * gz).sqrt();
            if gl > 1.0 {
                gx /= gl;
                gz /= gl;
            }
            let (dx, dy) = (gcx + gx * rg, gcy - gz * rg);
            b.disc_g(dx, dy, 15.0 * u, [ACC[0], ACC[1], ACC[2], 0.5], [ACC[0], ACC[1], ACC[2], 0.0]);
            b.disc(dx, dy, 6.5 * u, [1.0, 1.0, 1.0, 1.0]);
            b.disc(dx, dy, 4.2 * u, ACC);
            scratch.clear();
            let _ = write!(scratch, "{:.2} G", (g_s[0] * g_s[0] + g_s[1] * g_s[1]).sqrt());
            b.text(gcx, gcy + 0.80 * rg, 13.0 * u, scratch, TEXT, Align::Center, true, 0.03);

            // tyre widgets
            let ww = 40.0 * u;
            let wh = 64.0 * u;
            let gap_x = 54.0 * u;
            let gap_y = 38.0 * u;
            let tw_total = 2.0 * ww + gap_x;
            let th_total = 2.0 * wh + gap_y;
            let pnx = m + 2.36 * rg + 14.0 * u;
            let pny = gcy - th_total * 0.5 - 18.0 * u;
            Self::panel(b, pnx, pny, tw_total + 36.0 * u, th_total + 36.0 * u, 14.0 * u, u);
            let tx0 = pnx + 18.0 * u;
            let ty0 = pny + 18.0 * u;
            // car silhouette
            b.rrect(tx0 + ww + gap_x * 0.5 - 17.0 * u, ty0 + 4.0 * u, 34.0 * u, th_total - 8.0 * u, 12.0 * u, [1.0, 1.0, 1.0, 0.07]);
            b.rrect(tx0 + ww + gap_x * 0.5 - 10.0 * u, ty0 + 24.0 * u, 20.0 * u, 20.0 * u, 6.0 * u, [1.0, 1.0, 1.0, 0.05]);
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
                b.text(x + ww * 0.5, y + wh * 0.5, 14.0 * u, scratch, if wst.on_ground { TEXT } else { [0.6, 0.62, 0.68, 1.0] }, Align::Center, true, 0.05);
                let ly = if i < 2 { y - 11.0 * u } else { y + wh + 11.0 * u };
                b.text(x + ww * 0.5, ly, 10.0 * u, names[i], DIM, Align::Center, false, 0.02);
            }
            // (caption removed)
        }

        // =============== Top-left title / FPS ===============
        {
            let mut y = m + 6.0 * u;
            let name = if extra.is_empty() { &car.name } else { &extra };
            let tw = b.text_width(name, 22.0 * u, false);
            Self::panel(b, m - 14.0 * u, m - 8.0 * u, tw + 28.0 * u, if controls_visible { 44.0 * u } else { 62.0 * u }, 12.0 * u, u);
            b.text(m, y, 22.0 * u, name, TEXT, Align::Left, false, 0.04);
            y += 26.0 * u;
            if !controls_visible {
                b.text(m, y, 12.0 * u, "F1  CONTROLS", [0.9, 0.93, 1.0, 0.9], Align::Left, false, 0.03);
            }
            // fps (top right)
            scratch.clear();
            let _ = write!(scratch, "{:.0}", fps);
            let fw = 78.0 * u;
            Self::panel(b, w - m - fw, m, fw, 30.0 * u, 9.0 * u, u);
            b.text(w - m - 38.0 * u, m + 15.0 * u, 14.0 * u, scratch, TEXT, Align::Right, true, 0.04);
            b.text(w - m - 34.0 * u, m + 15.0 * u, 10.0 * u, "FPS", DIM, Align::Left, false, 0.02);

            if debug {
                let lines = 8.0;
                let dh = lines * 17.0 * u + 18.0 * u;
                let dy = m + 60.0 * u;
                Self::panel(b, m, dy, 470.0 * u, dh, 10.0 * u, u);
                let mut ly = dy + 18.0 * u;
                scratch.clear();
                let _ = write!(scratch, "RPM {:5.0}  GEAR {:2}  THR {:.2}  SPD {:6.1}  VEL {:5.1} {:5.1} {:5.1}", s.rpm, s.gear, s.throttle, s.speed_kmh, s.vel.x, s.vel.y, s.vel.z);
                b.text(m + 14.0 * u, ly, 12.0 * u, scratch, TEXT, Align::Left, true, 0.0);
                ly += 17.0 * u;
                scratch.clear();
                let _ = write!(scratch, "POS {:7.1} {:6.2} {:7.1}  LIM {}  LOAD {:.2}", s.pos.x, s.pos.y, s.pos.z, s.on_limiter as i32, s.engine_load);
                b.text(m + 14.0 * u, ly, 12.0 * u, scratch, TEXT, Align::Left, true, 0.0);
                ly += 17.0 * u;
                for i in 0..4 {
                    let wst = &s.wheels[i];
                    scratch.clear();
                    let _ = write!(scratch, "{} {:6.0}N SR{:+.2} SA{:+5.1}{} CMP{:.3} {}", ["FL", "FR", "RL", "RR"][i], wst.load, wst.slip_ratio, wst.slip_angle.to_degrees(), '\u{b0}', wst.compression, if wst.on_ground { "GND" } else { "AIR" });
                    b.text(m + 14.0 * u, ly, 12.0 * u, scratch, if wst.on_ground { TEXT } else { AMBER }, Align::Left, true, 0.0);
                    ly += 17.0 * u;
                }
            }
        }

        // =============== Pause menu ===============
        if let Some((rows, sel)) = &stage.menu {
            b.rect(0.0, 0.0, w, h, [0.0, 0.0, 0.02, 0.62]);
            let (pw, row_h) = (560.0 * u, 54.0 * u);
            let ph = 150.0 * u + rows.len() as f32 * row_h + 60.0 * u;
            let (px, py) = (w * 0.5 - pw * 0.5, h * 0.5 - ph * 0.5);
            b.rrect_g(px, py, pw, ph, 20.0 * u, [0.08, 0.09, 0.13, 0.96], [0.03, 0.035, 0.05, 0.96]);
            b.rrect_ring(px, py, pw, ph, 20.0 * u, 1.5 * u, [1.0, 1.0, 1.0, 0.14]);
            b.rrect(px + 40.0 * u, py + 40.0 * u, 5.0 * u, 62.0 * u, 2.5 * u, ACC);
            b.text(px + 60.0 * u, py + 56.0 * u, 38.0 * u, "PAUSED", TEXT, Align::Left, false, 0.05);
            b.text(px + 60.0 * u, py + 92.0 * u, 16.0 * u, &car.name, ACC, Align::Left, false, 0.03);
            let mut y = py + 130.0 * u + row_h * 0.5;
            for (i, (label, val)) in rows.iter().enumerate() {
                let on = i == *sel;
                if on {
                    b.rrect_g(px + 30.0 * u, y - 23.0 * u, pw - 60.0 * u, 46.0 * u, 10.0 * u, alpha(ACC, 0.30), alpha(ACC, 0.16));
                    b.rrect_ring(px + 30.0 * u, y - 23.0 * u, pw - 60.0 * u, 46.0 * u, 10.0 * u, 1.5 * u, alpha(ACC, 0.8));
                }
                b.text(px + 56.0 * u, y, 23.0 * u, label, if on { TEXT } else { DIM }, Align::Left, false, if on { 0.05 } else { 0.02 });
                b.text(px + pw - 56.0 * u, y, 19.0 * u, val, if on { ACC } else { DIM }, Align::Right, false, 0.03);
                y += row_h;
            }
            b.text(px + pw * 0.5, py + ph - 32.0 * u, 14.0 * u, "Up / Down to choose     Enter to select     Esc to resume", [0.5, 0.56, 0.66, 1.0], Align::Center, false, 0.02);
        }

        // =============== Controls overlay ===============
        if controls_visible {
            b.rect(0.0, 0.0, w, h, [0.0, 0.0, 0.02, 0.50]);
            let rows = controls.len() as f32;
            let pw = 640.0 * u;
            let row_h = 35.0 * u;
            let ph = 150.0 * u + rows * row_h + 60.0 * u;
            let px = w * 0.5 - pw * 0.5;
            let py = h * 0.5 - ph * 0.5;
            b.rrect_g(px, py, pw, ph, 20.0 * u, [0.08, 0.09, 0.13, 0.94], [0.03, 0.035, 0.05, 0.94]);
            b.rrect_ring(px, py, pw, ph, 20.0 * u, 1.5 * u, [1.0, 1.0, 1.0, 0.14]);
            b.rrect(px + 40.0 * u, py + 40.0 * u, 5.0 * u, 62.0 * u, 2.5 * u, ACC);
            b.text(px + 60.0 * u, py + 54.0 * u, 34.0 * u, "CONTROLS", TEXT, Align::Left, false, 0.05);
            b.text(px + 60.0 * u, py + 90.0 * u, 16.0 * u, &car.name, ACC, Align::Left, false, 0.03);
            let mut y = py + 150.0 * u + row_h * 0.5;
            let kx = px + 44.0 * u;
            let dx = px + 330.0 * u;
            for (k, d) in controls.iter() {
                let kw = b.text_width(k, 18.0 * u, false) + 28.0 * u;
                b.rrect_g(kx, y - 15.0 * u, kw, 30.0 * u, 7.0 * u, [0.20, 0.22, 0.28, 1.0], [0.12, 0.13, 0.18, 1.0]);
                b.rrect_ring(kx, y - 15.0 * u, kw, 30.0 * u, 7.0 * u, 1.2 * u, [1.0, 1.0, 1.0, 0.18]);
                b.text(kx + kw * 0.5, y, 18.0 * u, k, TEXT, Align::Center, false, 0.04);
                b.text(dx, y, 20.0 * u, d, DIM, Align::Left, false, 0.02);
                y += row_h;
            }
            b.text(px + pw * 0.5, py + ph - 34.0 * u, 14.0 * u, "Press F1 to hide", [0.5, 0.56, 0.66, 1.0], Align::Center, false, 0.02);
        }
    }
}
