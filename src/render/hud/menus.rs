//! Front-end screens: title, the tabbed main menu (home, stages, garage, settings), the pause
//! menu, the update card and the controls sheet.
//!
//! Everything is rebuilt from shapes every frame. Hover and selection fade in and out through
//! eased values kept per item, and every clickable thing registers a hit box so the mouse can
//! drive the menus (the game looks the cursor up in `Hud::hits`).
use super::*;
use std::f32::consts::{PI, TAU};

pub(super) mod online;

/// Something on screen the mouse can point at.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Hit {
    /// anywhere on the title screen
    Start,
    Tab(u8),
    Tile(u8),
    Row(u8),
    /// the arrow on a menu row: (row, right?)
    Arrow(u8, bool),
    Card(u8),
    Car(u8),
    Paint(u8),
    Back,
    Confirm,
    Update,
    /// garage: open the tuning screen
    TuneOpen,
    /// tuning: a row, and the arrows on it
    Tune(u8),
    TuneArrow(u8, bool),
    /// a button on the stage map
    Map(u8),
    /// stage details: one of the stage's pictures
    Pic(u8),
    /// a button on the multiplayer screen
    Net(u8),
    /// music card: 0 previous, 1 play / pause, 2 next
    Media(u8),
    /// garage: a decal picture in the tray, and the button that imports one
    Decal(u8),
    DecalImport,
}

/// The garage's decal tray and what the mouse is doing with decals.
#[derive(Clone, Default)]
pub struct DecalHud {
    /// pictures in the library (icons 0..count, see `pics::icon_uv`)
    pub count: usize,
    pub max: usize,
    /// a picture being dragged from the tray, and where the mouse is (drawn at the mouse until
    /// it is over the car, where the decal itself shows)
    pub drag: Option<(usize, [f32; 2])>,
    /// 1: the mouse is over a decal on the car, 2: one is being moved
    pub hint: u8,
}

pub const TABS: [&str; 4] = ["HOME", "STAGES", "GARAGE", "SETTINGS"];

/// A stage on the stages tab.
pub struct StageCard {
    pub name: String,
    pub blurb: String,
    /// e.g. "2.6 KM"
    pub length: String,
    pub tod: usize,
    pub rain: bool,
    /// share of the lap that is tarmac
    pub tarmac: f32,
    /// share of the lap with mud holes
    pub mud: f32,
    pub snow: bool,
    /// runs along the sea
    pub sea: bool,
    /// the open world rather than a loop of road
    pub open: bool,
    /// one road from a start to a finish rather than a loop
    pub point: bool,
    /// best lap, if any
    pub best: Option<String>,
    /// road from above, fitted into 0..1, with how much tarmac and mud each point has
    pub outline: Vec<([f32; 2], f32, f32)>,
    /// the painted stage map, once it has been drawn (for the details view)
    pub map: Option<std::sync::Arc<crate::map::MapData>>,
}

/// A car in the garage.
pub struct CarCard {
    pub name: String,
    pub sub: String,
    /// (label, 0..1, value text)
    pub stats: Vec<(String, f32, String)>,
    /// for sale at this price; None once owned
    pub price: Option<u32>,
}

/// Paint swatch: colour shown and its name.
pub struct Paint {
    pub color: Col,
    pub name: String,
}

pub(super) struct Ui<'a> {
    pub b: &'a mut HudBuilder,
    pub hits: &'a mut Vec<([f32; 4], Hit)>,
    pub anim: &'a mut HashMap<Hit, f32>,
    /// per-widget animation clocks that can speed up and slow down smoothly
    pub clocks: &'a mut HashMap<Hit, f32>,
    /// sliding underline under the tabs: (x, width)
    pub tab_slide: &'a mut [f32; 2],
    /// prize money, drawn under the tabs
    pub money: Option<&'a str>,
    pub hover: Option<Hit>,
    /// mouse wheel notches since the last frame (up is positive), for lists that scroll
    pub wheel: f32,
    pub t: f32,
    pub dt: f32,
    pub u: f32,
    pub w: f32,
    pub h: f32,
}

pub(super) const DARK: Col = [0.04, 0.04, 0.06, 1.0];
pub(super) const ORANGE: Col = [1.0, 0.50, 0.05, 1.0];
const WHITE: Col = [1.0, 1.0, 1.0, 1.0];

impl Ui<'_> {
    fn hit(&mut self, x: f32, y: f32, w: f32, h: f32, id: Hit) {
        self.hits.push(([x, y, w, h], id));
    }
    fn hovered(&self, id: Hit) -> bool {
        self.hover == Some(id)
    }
    /// Eased 0..1 that follows `on` (rate per second).
    fn ease(&mut self, id: Hit, on: bool, rate: f32) -> f32 {
        let k = 1.0 - (-self.dt * rate).exp();
        let v = self.anim.entry(id).or_insert(0.0);
        *v += (on as u8 as f32 - *v) * k;
        *v
    }
    /// A clock that runs at `rate` seconds per second. Animations whose speed changes (an icon
    /// that livens up on hover) must use this: `time * rate` would jump by `time * Δrate`, and
    /// minutes into a session that throws the icon through hundreds of cycles in one hover.
    fn clock(&mut self, id: Hit, rate: f32) -> f32 {
        let v = self.clocks.entry(id).or_insert(self.t);
        *v += self.dt * rate;
        *v
    }

    /// Darkens the scene behind a menu: heavier on the left and at the bottom, with a slow sweep of light.
    fn backdrop(&mut self, s: f32) {
        let (w, h, t) = (self.w, self.h, self.t);
        let b = &mut *self.b;
        b.quad([[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], [[0.01, 0.012, 0.03, 0.82 * s], [0.01, 0.012, 0.03, 0.22 * s], [0.0, 0.0, 0.02, 0.55 * s], [0.0, 0.0, 0.02, 0.94 * s]]);
        // warm glow rising from the bottom left
        b.quad([[0.0, h * 0.55], [w * 0.6, h], [0.0, h], [0.0, h]], [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.55, 0.22, 0.02, 0.22 * s], [0.55, 0.22, 0.02, 0.22 * s]]);
        // a broad band of light drifting across
        let x = ((t * 0.045).fract() * 1.8 - 0.4) * w;
        let bw = w * 0.16;
        let sk = h * 0.45;
        let c0 = [1.0, 1.0, 1.0, 0.0];
        let c1 = [1.0, 1.0, 1.0, 0.014 * s];
        b.quad([[x, 0.0], [x + bw * 0.5, 0.0], [x + bw * 0.5 - sk, h], [x - sk, h]], [c0, c1, c1, c0]);
        b.quad([[x + bw * 0.5, 0.0], [x + bw, 0.0], [x + bw - sk, h], [x + bw * 0.5 - sk, h]], [c1, c0, c0, c1]);
    }

    /// Logo block on the left, tabs on the right with a sliding underline.
    fn header(&mut self, title: &str, sub: &str, tab: Option<usize>) {
        let u = self.u;
        let mut lx = 90.0 * u;
        if title == "APEX RALLY" {
            // the main menu wears the emblem where other pages have the orange bar
            logo_mark(self.b, lx + 40.0 * u, 108.0 * u, 46.0 * u, 1.0);
            lx += 70.0 * u;
        } else {
            para(self.b, lx, 64.0 * u, 8.0 * u, 92.0 * u, 0.0, ACC, ORANGE);
        }
        it(self.b, lx + 30.0 * u, 92.0 * u, 56.0 * u, title, TEXT, Align::Left, false, u);
        st(self.b, lx + 32.0 * u, 138.0 * u, 22.0 * u, sub, ACC, Align::Left, false, 0.08, u);
        let Some(active) = tab else { return };
        let px = 24.0 * u;
        let gap = 46.0 * u;
        let widths: Vec<f32> = TABS.iter().map(|t| self.b.text_width_b(t, px, false, 0.08)).collect();
        let total: f32 = widths.iter().sum::<f32>() + gap * (TABS.len() - 1) as f32;
        let mut x = self.w - 90.0 * u - 40.0 * u - total;
        let y = 92.0 * u;
        // the bank balance sits left of the tabs
        let right = x - 54.0 * u - 34.0 * u;
        if let Some(m) = self.money {
            // the bank balance, in a pill under the tabs with a coin beside it
            let px = 22.0 * u;
            let tw = self.b.text_width_b(m, px, false, 0.08);
            let (ph, pw) = (42.0 * u, tw + 74.0 * u);
            let (x, y) = (right - pw, 92.0 * u - ph * 0.5);
            self.b.rrect(x, y, pw, ph, ph * 0.5, [0.0, 0.0, 0.02, 0.55]);
            self.b.rrect_g(x + 7.0 * u, y + 7.0 * u, ph - 14.0 * u, ph - 14.0 * u, (ph - 14.0 * u) * 0.5, [1.0, 0.82, 0.25, 1.0], ORANGE);
            self.b.ring(x + ph * 0.5, y + ph * 0.5, 7.0 * u, 9.0 * u, [0.55, 0.28, 0.02, 0.9]);
            self.b.slant = 0.21;
            self.b.text(x + ph + 10.0 * u, y + ph * 0.5, px, m, TEXT, Align::Left, false, 0.08);
            self.b.slant = 0.0;
        }
        // Q / E chips either side, like shoulder buttons
        key_chip(self.b, x - 54.0 * u, y, "Q", 18.0 * u, u, 0.55);
        key_chip(self.b, self.w - 90.0 * u - 22.0 * u, y, "E", 18.0 * u, u, 0.55);
        let mut target = *self.tab_slide;
        for (i, t) in TABS.iter().enumerate() {
            let tw = widths[i];
            let id = Hit::Tab(i as u8);
            let hv = self.ease(id, self.hovered(id), 14.0);
            if hv > 0.01 {
                self.b.rrect_g(x - 14.0 * u, y - 22.0 * u, tw + 28.0 * u, 44.0 * u, 6.0 * u, [1.0, 1.0, 1.0, 0.10 * hv], [1.0, 1.0, 1.0, 0.03 * hv]);
            }
            let c = if i == active { TEXT } else { mix([1.0, 1.0, 1.0, 0.45], TEXT, hv) };
            self.b.slant = 0.21;
            self.b.text(x, y, px, t, c, Align::Left, false, 0.08);
            self.b.slant = 0.0;
            self.hit(x - 14.0 * u, y - 24.0 * u, tw + 28.0 * u, 48.0 * u, id);
            if i == active {
                target = [x, tw];
            }
            x += tw + gap;
        }
        // underline slides to the active tab
        let k = 1.0 - (-self.dt * 14.0).exp();
        let s = &mut *self.tab_slide;
        if s[1] == 0.0 {
            *s = target;
        }
        s[0] += (target[0] - s[0]) * k;
        s[1] += (target[1] - s[1]) * k;
        let (sx, sw) = (s[0], s[1]);
        self.b.quad([[sx, 112.0 * u], [sx + sw, 112.0 * u], [sx + sw, 116.0 * u], [sx, 116.0 * u]], [ACC, ORANGE, ORANGE, ACC]);
        self.b.quad([[sx, 116.0 * u], [sx + sw, 116.0 * u], [sx + sw, 128.0 * u], [sx, 128.0 * u]], [alpha(ACC, 0.25), alpha(ORANGE, 0.25), alpha(ORANGE, 0.0), alpha(ACC, 0.0)]);
    }

    /// Key hints along the bottom; ones with a hit can be clicked.
    fn hints(&mut self, y: f32, list: &[(&str, &str, Option<Hit>)]) {
        let u = self.u;
        let (w, h) = (self.w, self.h);
        self.b.quad([[0.0, y - 46.0 * u], [w, y - 46.0 * u], [w, h], [0.0, h]], [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.02, 0.55], [0.0, 0.0, 0.02, 0.55]]);
        let mut hx = 90.0 * u;
        for &(k, d, id) in list {
            let kw = self.b.text_width_b(k, 20.0 * u, false, 0.08) + 24.0 * u;
            let dw = self.b.text_width_b(d, 21.0 * u, false, 0.0);
            let hv = id.map_or(0.0, |id| {
                let on = self.hovered(id);
                self.ease(id, on, 16.0)
            });
            if let Some(id) = id {
                self.hit(hx - 8.0 * u, y - 24.0 * u, kw + dw + 28.0 * u, 48.0 * u, id);
            }
            if hv > 0.01 {
                self.b.rrect(hx - 8.0 * u, y - 24.0 * u, kw + dw + 28.0 * u, 48.0 * u, 8.0 * u, [1.0, 1.0, 1.0, 0.10 * hv]);
            }
            self.b.rrect_g(hx, y - 17.0 * u, kw, 34.0 * u, 6.0 * u, mix([1.0, 1.0, 1.0, 0.95], ACC, hv), mix([0.80, 0.82, 0.86, 0.95], ORANGE, hv));
            self.b.text(hx + kw * 0.5, y, 20.0 * u, k, DARK, Align::Center, false, 0.08);
            self.b.text(hx + kw + 12.0 * u, y, 21.0 * u, d, TEXT, Align::Left, false, 0.0);
            hx += kw + 12.0 * u + dw + 36.0 * u;
        }
    }

    /// Lifts and outlines a card by `on` (0..1), returns its grown rectangle.
    fn card_frame(&mut self, x: f32, y: f32, cw: f32, ch: f32, on: f32) -> (f32, f32, f32, f32) {
        let u = self.u;
        let g = 7.0 * u * on;
        let (x, y, cw, ch) = (x - g, y - g, cw + 2.0 * g, ch + 2.0 * g);
        // soft shadow
        self.b.rrect(x + 6.0 * u, y + 10.0 * u, cw, ch, 6.0 * u, [0.0, 0.0, 0.0, 0.25 + 0.2 * on]);
        if on > 0.01 {
            // glowing gradient border, its colours slowly swapping round
            let p = 0.5 + 0.5 * (self.t * 2.4).sin();
            let (c0, c1) = (mix(ACC, ORANGE, p), mix(ORANGE, ACC, p));
            let o = 5.0 * u;
            self.b.quad([[x - o, y - o], [x + cw + o, y - o], [x + cw + o, y + ch + o], [x - o, y + ch + o]], [alpha(c0, on), alpha(c1, on), alpha(c0, on), alpha(c1, on)]);
        }
        (x, y, cw, ch)
    }

    /// A light streak passing over a card while it is highlighted.
    fn sheen(&mut self, x: f32, y: f32, cw: f32, ch: f32, on: f32) {
        if on < 0.05 {
            return;
        }
        let pos = x + ((self.t * 0.55).fract() * 1.9 - 0.45) * cw;
        let bw = cw * 0.22;
        let sk = ch * 0.35;
        let cl = |v: f32| v.clamp(x, x + cw);
        let c0 = [1.0, 1.0, 1.0, 0.0];
        let c1 = [1.0, 1.0, 1.0, 0.10 * on];
        let (a, m, e) = (pos, pos + bw * 0.5, pos + bw);
        self.b.quad([[cl(a), y], [cl(m), y], [cl(m - sk), y + ch], [cl(a - sk), y + ch]], [c0, c1, c1, c0]);
        self.b.quad([[cl(m), y], [cl(e), y], [cl(e - sk), y + ch], [cl(m - sk), y + ch]], [c1, c0, c0, c1]);
    }
}

/// A white key cap with dark text, centred vertically on `y`. `a` dims it.
fn key_chip(b: &mut HudBuilder, x: f32, y: f32, k: &str, px: f32, u: f32, a: f32) -> f32 {
    let kw = b.text_width_b(k, px, false, 0.08) + 22.0 * u;
    b.rrect_g(x, y - 16.0 * u, kw, 32.0 * u, 6.0 * u, [1.0, 1.0, 1.0, 0.95 * a], [0.80, 0.82, 0.86, 0.95 * a]);
    b.text(x + kw * 0.5, y, px, k, alpha(DARK, a.max(0.6)), Align::Center, false, 0.08);
    kw
}

// =====================================================================================
// Title
// =====================================================================================

pub(super) fn title(ui: &mut Ui) {
    let (w, h, u, t) = (ui.w, ui.h, ui.u, ui.t);
    ui.hit(0.0, 0.0, w, h, Hit::Start);
    let b = &mut *ui.b;
    b.quad([[0.0, h * 0.40], [w, h * 0.40], [w, h], [0.0, h]], [[0.0, 0.0, 0.02, 0.0], [0.0, 0.0, 0.02, 0.0], [0.02, 0.01, 0.03, 0.90], [0.02, 0.01, 0.03, 0.90]]);
    b.quad([[0.0, 0.0], [w * 0.55, 0.0], [w * 0.35, h], [0.0, h]], [[0.0, 0.0, 0.02, 0.55], [0.0, 0.0, 0.02, 0.0], [0.0, 0.0, 0.02, 0.0], [0.0, 0.0, 0.02, 0.6]]);
    // speed streaks racing past low down
    for k in 0..14 {
        let seed = k as f32 * 7.31;
        let sp = 0.6 + (seed.sin() * 0.5 + 0.5) * 1.4;
        let len = (180.0 + 260.0 * (seed * 1.7).cos().abs()) * u;
        let yy = h * (0.70 + 0.27 * ((seed * 3.1).sin() * 0.5 + 0.5));
        let x = w + len - ((t * sp * 0.35 + seed).fract() * (w + 2.0 * len));
        let c = if k % 4 == 0 { alpha(ACC, 0.45) } else { [1.0, 1.0, 1.0, 0.16] };
        b.quad([[x, yy - 1.5 * u], [x + len, yy - 0.5 * u], [x + len, yy + 0.5 * u], [x, yy + 1.5 * u]], [c, alpha(c, 0.0), alpha(c, 0.0), c]);
    }
    // cinematic bars
    let bar = h * 0.055;
    b.rect(0.0, 0.0, w, bar, [0.0, 0.0, 0.0, 1.0]);
    b.rect(0.0, h - bar, w, bar, [0.0, 0.0, 0.0, 1.0]);
    let lx = 110.0 * u;
    let ly = h * 0.62;
    // logo slides in on first show
    let intro = ui.anim.entry(Hit::Start).or_insert(0.0);
    *intro = (*intro + ui.dt * 1.6).min(1.0);
    let e = 1.0 - (1.0 - *intro).powi(3);
    let off = (1.0 - e) * -80.0 * u;
    // the emblem pops in (a little overshoot), the words slide in behind it
    let ib = (*intro * 1.25).min(1.0);
    let pop = 1.0 + 2.70158 * (ib - 1.0).powi(3) + 1.70158 * (ib - 1.0).powi(2);
    let mark_s = 118.0 * u;
    logo_mark(b, lx + mark_s * 0.87, ly - 20.0 * u, mark_s * pop.max(0.0), ib);
    let tx = lx + mark_s * 1.74 + 36.0 * u;
    it(b, tx + off, ly - 40.0 * u, 150.0 * u, "APEX", alpha(TEXT, e), Align::Left, false, u);
    it(b, tx + off * 1.4, ly + 70.0 * u, 96.0 * u, "RALLY", alpha(ACC, e), Align::Left, false, u);
    // shine sliding over the logo every few seconds
    let sp = (t * 0.33).fract();
    if sp < 0.35 {
        let sx = lx + (sp / 0.35) * 980.0 * u - 120.0 * u;
        let c0 = [1.0, 1.0, 1.0, 0.0];
        let c1 = [1.0, 1.0, 1.0, 0.16];
        b.quad([[sx, ly - 130.0 * u], [sx + 40.0 * u, ly - 130.0 * u], [sx - 40.0 * u, ly + 110.0 * u], [sx - 80.0 * u, ly + 110.0 * u]], [c0, c1, c1, c0]);
        b.quad([[sx + 40.0 * u, ly - 130.0 * u], [sx + 80.0 * u, ly - 130.0 * u], [sx, ly + 110.0 * u], [sx - 40.0 * u, ly + 110.0 * u]], [c1, c0, c0, c1]);
    }
    let pulse = 0.55 + 0.45 * (t * 3.2).sin();
    let ky = h - 150.0 * u;
    let kw = b.text_width_b("ENTER", 26.0 * u, false, 0.08) + 34.0 * u;
    let tw = b.text_width_b("PRESS        TO START", 30.0 * u, false, 0.08);
    let x0 = w * 0.5 - (tw + kw * 0.2) * 0.5;
    st(b, x0, ky, 30.0 * u, "PRESS", alpha(TEXT, pulse), Align::Left, false, 0.08, u);
    let kx = x0 + b.text_width_b("PRESS ", 30.0 * u, false, 0.08) + 6.0 * u;
    b.rrect_g(kx, ky - 22.0 * u, kw, 44.0 * u, 7.0 * u, alpha(ACC, pulse), alpha(ORANGE, pulse));
    b.text(kx + kw * 0.5, ky, 26.0 * u, "ENTER", [0.05, 0.05, 0.07, pulse.max(0.7)], Align::Center, false, 0.08);
    st(b, kx + kw + 14.0 * u, ky, 30.0 * u, "TO START", alpha(TEXT, pulse), Align::Left, false, 0.08, u);
    st(b, w * 0.5, ky + 46.0 * u, 18.0 * u, "or click anywhere", alpha(DIM, 0.8), Align::Center, false, 0.0, u);
}

// =====================================================================================
// Home: big card plus a grid of small ones
// =====================================================================================

pub(super) fn home(ui: &mut Ui, tiles: &[Tile], sel: usize, sub: &str) {
    let (w, h, u) = (ui.w, ui.h, ui.u);
    ui.backdrop(1.0);
    ui.header("APEX RALLY", sub, Some(0));
    let top = h * 0.25;
    let ch = h * 0.56;
    let gap = 18.0 * u;
    let x0 = 90.0 * u;
    let big_w = (w - 2.0 * x0) * 0.36;
    let cols = 3usize;
    let small_w = ((w - 2.0 * x0) - big_w - cols as f32 * gap) / cols as f32;
    let small_h = (ch - gap) * 0.5;
    let mut rects = vec![(x0, top, big_w, ch)];
    for k in 0..tiles.len().saturating_sub(1) {
        let (col, row) = ((k % cols) as f32, (k / cols) as f32);
        rects.push((x0 + big_w + gap + col * (small_w + gap), top + row * (small_h + gap), small_w, small_h));
    }
    // draw the highlighted card last so its glow sits on top
    let mut order: Vec<usize> = (0..tiles.len().min(rects.len())).collect();
    order.sort_by_key(|&i| (i == sel) as u8);
    for i in order {
        let tile = &tiles[i];
        let id = Hit::Tile(i as u8);
        let (rx, ry, rw, rh) = rects[i];
        ui.hit(rx, ry, rw, rh, id);
        let on = ui.ease(id, i == sel, 12.0);
        let phase = ui.clock(id, 1.0 + 2.5 * on);
        let stripes = ui.clock(Hit::Tile(100 + i as u8), 12.0 + 50.0 * on);
        let (x, y, cw, chh) = ui.card_frame(rx, ry, rw, rh, on);
        tile_art(ui.b, x, y, cw, chh, tile.color, tile.icon, ui.t, [phase, stripes], u, on);
        ui.sheen(x, y, cw, chh, on);
        // caption band
        let band = 92.0 * u;
        ui.b.quad([[x, y + chh - band * 1.6], [x + cw, y + chh - band * 1.6], [x + cw, y + chh], [x, y + chh]], [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.85], [0.0, 0.0, 0.0, 0.85]]);
        it(ui.b, x + 24.0 * u, y + chh - 56.0 * u, if i == 0 { 46.0 } else { 30.0 } * u, &tile.title, TEXT, Align::Left, false, u);
        st(ui.b, x + 26.0 * u, y + chh - 22.0 * u, 17.0 * u, &tile.sub, mix(DIM, ACC, on), Align::Left, false, 0.0, u);
        // a little arrow slides in on the highlighted card
        if on > 0.02 {
            let ax = x + cw - 40.0 * u - (1.0 - on) * 20.0 * u;
            let ay = y + chh - 42.0 * u;
            let c = alpha(ACC, on);
            ui.b.tri([[ax, ay - 12.0 * u], [ax + 16.0 * u, ay], [ax, ay + 12.0 * u]], [c, c, c]);
        }
    }
    ui.hints(h - 60.0 * u, &[("A D", "Choose", None), ("Q E", "Tabs", None), ("Enter", "Select", Some(Hit::Confirm)), ("Esc", "Back", Some(Hit::Back))]);
}

/// Placeholder picture for a menu card: a shifting gradient, speed stripes, hills and an animated icon.
/// `on` (0..1) is how highlighted the card is; icons move faster and further when it is.
/// `clocks` are the card's own icon and stripe clocks, which run faster while it is highlighted.
fn tile_art(b: &mut HudBuilder, x: f32, y: f32, w: f32, h: f32, c: Col, icon: u8, time: f32, clocks: [f32; 2], u: f32, on: f32) {
    let dark = [c[0] * 0.22, c[1] * 0.22, c[2] * 0.30, 1.0];
    let light = mix(c, WHITE, 0.30 + 0.10 * on);
    let mid = mix(c, dark, 0.35);
    // four-corner gradient whose bright corner drifts
    let p = 0.5 + 0.5 * (time * 0.7).sin();
    b.quad([[x, y], [x + w, y], [x + w, y + h], [x, y + h]], [mix(light, c, p), mix(c, light, p), dark, mid]);
    // diagonal stripes drifting, faster when highlighted
    let n = 7;
    let sw = w / n as f32;
    let drift = (clocks[1] * u) % (sw * 2.0);
    for k in -1..n + 1 {
        let sx = x + k as f32 * sw * 2.0 + drift;
        let (a, bb) = (sx.clamp(x, x + w), (sx + sw * 0.6).clamp(x, x + w));
        let (c0, c1) = ((sx - h * 0.35).clamp(x, x + w), (sx + sw * 0.6 - h * 0.35).clamp(x, x + w));
        if bb > a || c1 > c0 {
            b.quad([[a, y], [bb, y], [c1, y + h], [c0, y + h]], [[1.0, 1.0, 1.0, 0.07], [1.0, 1.0, 1.0, 0.07], [1.0, 1.0, 1.0, 0.0], [1.0, 1.0, 1.0, 0.0]]);
        }
    }
    // horizon hills
    let hy = y + h * 0.64;
    let steps = 24;
    let mut px = x;
    for i in 0..steps {
        let nx = x + w * (i + 1) as f32 / steps as f32;
        let f = |v: f32| hy - (((v - x) / w * 9.0 + c[0] * 7.0).sin() * 0.5 + 0.5) * h * 0.12;
        b.quad([[px, f(px)], [nx, f(nx)], [nx, y + h], [px, y + h]], [[0.0, 0.0, 0.0, 0.32], [0.0, 0.0, 0.0, 0.32], [0.0, 0.0, 0.0, 0.5], [0.0, 0.0, 0.0, 0.5]]);
        px = nx;
    }
    let (cx, cy) = (x + w * 0.5, y + h * 0.40);
    let r = (h.min(w) * 0.20).max(18.0 * u) * (1.0 + 0.08 * on);
    icon_draw(b, icon, cx, cy, r, clocks[0], on);
}

/// The animated icons, driven by `t` (the card's clock, already sped up when highlighted).
/// 0 stopwatch, 1 free roam, 2 settings, 3 controls, 4 quit, 5 garage, 6 stages, 7 multiplayer.
fn icon_draw(b: &mut HudBuilder, icon: u8, cx: f32, cy: f32, r: f32, t: f32, on: f32) {
    let ic = [1.0, 1.0, 1.0, 0.94];
    let ic2 = [1.0, 1.0, 1.0, 0.6];
    // a soft glow behind the icon when highlighted
    if on > 0.01 {
        b.disc_g(cx, cy, r * 1.9, [1.0, 1.0, 1.0, 0.16 * on], [1.0, 1.0, 1.0, 0.0]);
    }
    match icon {
        // stopwatch: hand sweeps, a progress arc fills, the button clicks down each lap
        0 => {
            let lap = (t * 0.25).fract();
            b.ring(cx, cy, r * 0.82, r, ic);
            let press = if lap < 0.08 { r * 0.08 } else { 0.0 };
            b.rect(cx - r * 0.14, cy - r * 1.32 + press, r * 0.28, r * 0.26, ic);
            b.stroke([cx - r * 0.06, cy - r * 1.06], [cx + r * 0.06, cy - r * 1.06], r * 0.2, r * 0.2, ic);
            b.arc(cx, cy, r * 0.55, r * 0.72, PI * 0.5, PI * 0.5 - TAU * lap, alpha(ACC, 0.85));
            let a = lap * TAU;
            b.stroke([cx, cy], [cx + a.sin() * r * 0.72, cy - a.cos() * r * 0.72], r * 0.12, r * 0.05, ACC);
            b.disc(cx, cy, r * 0.11, ic);
        }
        // free roam: hills, a sun that bobs, clouds drifting, a road winding off
        1 => {
            let sy = cy - r * 0.55 + (t * 1.2).sin() * r * 0.08;
            b.disc_g(cx + r * 0.7, sy, r * 0.32, [1.0, 0.92, 0.55, 1.0], [1.0, 0.75, 0.2, 0.9]);
            b.tri([[cx - r * 1.3, cy + r * 0.7], [cx - r * 0.3, cy - r * 0.8], [cx + r * 0.6, cy + r * 0.7]], [ic; 3]);
            b.tri([[cx - r * 0.1, cy + r * 0.7], [cx + r * 0.7, cy - r * 0.3], [cx + r * 1.4, cy + r * 0.7]], [ic2; 3]);
            b.tri([[cx - r * 0.55, cy - r * 0.45], [cx - r * 0.3, cy - r * 0.8], [cx - r * 0.05, cy - r * 0.45]], [ACC; 3]);
            for k in 0..2 {
                let cxk = cx - r * 1.4 + ((t * 0.12 + k as f32 * 0.5).fract()) * r * 2.8;
                let cyk = cy - r * (1.0 - k as f32 * 0.25);
                b.disc(cxk, cyk, r * 0.16, [1.0, 1.0, 1.0, 0.75]);
                b.disc(cxk + r * 0.18, cyk + r * 0.03, r * 0.13, [1.0, 1.0, 1.0, 0.75]);
                b.disc(cxk - r * 0.17, cyk + r * 0.05, r * 0.11, [1.0, 1.0, 1.0, 0.75]);
            }
        }
        // settings: two cogs turning against each other
        2 => {
            let a = t * 0.5;
            cog(b, cx - r * 0.25, cy + r * 0.05, r * 0.85, 8, a, ic);
            cog(b, cx + r * 0.85, cy - r * 0.6, r * 0.45, 6, -a * 1.75 + 0.3, alpha(ACC, 0.95));
        }
        // controls: keys pressing down one after another
        3 => {
            let k_on = ((t * 3.0) as i32).rem_euclid(6);
            let mut k = 0;
            for row in 0..3 {
                for col in 0..4 - (row == 2) as i32 * 2 {
                    let kw = if row == 2 { r * 1.4 } else { r * 0.52 };
                    let x0 = cx - r * 1.2 + col as f32 * (kw + r * 0.12) + row as f32 * r * 0.2;
                    let down = k == k_on;
                    let y0 = cy - r * 0.8 + row as f32 * r * 0.62 + if down { r * 0.06 } else { 0.0 };
                    b.rrect(x0, y0 + r * 0.06, kw, r * 0.5, r * 0.08, [0.0, 0.0, 0.0, 0.3]);
                    b.rrect(x0, y0, kw, r * 0.5 - if down { r * 0.04 } else { 0.0 }, r * 0.08, if down { ACC } else { ic });
                    k += 1;
                }
            }
        }
        // quit: a door with an arrow sliding out of it
        4 => {
            b.rrect_ring(cx - r * 0.9, cy - r * 0.9, r * 1.0, r * 1.8, r * 0.06, r * 0.14, ic);
            b.quad([[cx - r * 0.76, cy - r * 0.76], [cx - r * 0.2, cy - r * 0.6], [cx - r * 0.2, cy + r * 0.95], [cx - r * 0.76, cy + r * 0.76]], [ic2; 4]);
            let s = ((t * 1.4).sin() * 0.5 + 0.5) * r * 0.5;
            let ax = cx + r * 0.05 + s;
            b.stroke([ax - r * 0.6, cy], [ax + r * 0.35, cy], r * 0.2, r * 0.2, ACC);
            b.tri([[ax + r * 0.25, cy - r * 0.38], [ax + r * 0.75, cy], [ax + r * 0.25, cy + r * 0.38]], [ACC; 3]);
        }
        // garage: a car bouncing on its springs, wheels spinning, speed lines behind
        5 => {
            let bounce = (t * 5.0).sin() * r * 0.03 * (0.4 + on);
            let by = cy + r * 0.05 + bounce;
            for k in 0..3 {
                let ly = by - r * 0.3 + k as f32 * r * 0.22;
                let off = ((t * 1.5 + k as f32 * 0.37).fract()) * r * 0.8;
                b.stroke([cx - r * 1.9 + off, ly], [cx - r * 1.35 + off, ly], r * 0.05, r * 0.05, [1.0, 1.0, 1.0, 0.5 * (0.3 + on)]);
            }
            b.rrect(cx - r * 1.25, by - r * 0.3, r * 2.5, r * 0.5, r * 0.18, ic);
            b.quad([[cx - r * 0.65, by - r * 0.3], [cx - r * 0.3, by - r * 0.72], [cx + r * 0.45, by - r * 0.72], [cx + r * 0.85, by - r * 0.3]], [ic; 4]);
            b.quad([[cx - r * 0.5, by - r * 0.34], [cx - r * 0.24, by - r * 0.64], [cx + r * 0.05, by - r * 0.64], [cx + r * 0.05, by - r * 0.34]], [[0.2, 0.3, 0.45, 0.9]; 4]);
            b.quad([[cx + r * 0.14, by - r * 0.34], [cx + r * 0.14, by - r * 0.64], [cx + r * 0.42, by - r * 0.64], [cx + r * 0.7, by - r * 0.34]], [[0.2, 0.3, 0.45, 0.9]; 4]);
            b.rect(cx + r * 1.05, by - r * 0.2, r * 0.18, r * 0.1, ACC);
            for wx in [cx - r * 0.72, cx + r * 0.72] {
                let wy = by + r * 0.22 - bounce;
                b.disc(wx, wy, r * 0.3, [0.1, 0.1, 0.12, 1.0]);
                b.disc(wx, wy, r * 0.17, [0.8, 0.82, 0.86, 1.0]);
                let a = -t * 9.0;
                for s in 0..3 {
                    let aa = a + s as f32 * TAU / 3.0;
                    b.stroke([wx, wy], pt(wx, wy, r * 0.16, aa), r * 0.05, r * 0.03, [0.3, 0.3, 0.33, 1.0]);
                }
            }
        }
        // stages: a chequered flag waving on its pole
        6 => {
            let (cols, rows) = (6, 4);
            let fw = r * 1.9;
            let fh = r * 1.2;
            let x0 = cx - r * 0.85;
            let y0 = cy - r * 0.95;
            let wave = |i: f32| (t * 4.0 - i * 1.1).sin() * r * 0.12 * (i / cols as f32);
            b.stroke([x0, y0 - r * 0.15], [x0, cy + r * 1.1], r * 0.1, r * 0.1, ic);
            for i in 0..cols {
                for j in 0..rows {
                    let (fi, fj) = (i as f32, j as f32);
                    let xa = x0 + fi * fw / cols as f32;
                    let xb = x0 + (fi + 1.0) * fw / cols as f32;
                    let ya = y0 + fj * fh / rows as f32;
                    let yb = y0 + (fj + 1.0) * fh / rows as f32;
                    let (wa, wb) = (wave(fi), wave(fi + 1.0));
                    let shade = 0.85 + 0.15 * (t * 4.0 - fi * 1.1).cos();
                    let c = if (i + j) % 2 == 0 { [shade, shade, shade, 0.96] } else { [0.08, 0.08, 0.1, 0.96] };
                    b.quad([[xa, ya + wa], [xb, ya + wb], [xb, yb + wb], [xa, yb + wa]], [c; 4]);
                }
            }
        }
        // multiplayer: two drivers side by side, signal rings pulsing out between them
        7 => {
            for k in 0..3 {
                let f = (t * 0.6 + k as f32 / 3.0).fract();
                b.ring(cx, cy - r * 0.55, r * (0.2 + f * 1.1), r * (0.28 + f * 1.1), alpha(ACC, 0.7 * (1.0 - f)));
            }
            for (dx, c) in [(-0.55f32, ic), (0.55, ic2)] {
                let x = cx + dx * r;
                let bob = (t * 2.0 + dx * 3.0).sin() * r * 0.04;
                b.disc(x, cy - r * 0.05 + bob, r * 0.3, c);
                b.arc(x, cy + r * 0.95, 0.0, r * 0.62, 0.0, PI, c);
            }
        }
        _ => {
            b.stroke([cx - r * 0.6, cy - r * 0.6], [cx + r * 0.6, cy + r * 0.6], r * 0.25, r * 0.25, ic);
            b.stroke([cx + r * 0.6, cy - r * 0.6], [cx - r * 0.6, cy + r * 0.6], r * 0.25, r * 0.25, ic);
        }
    }
}

fn cog(b: &mut HudBuilder, cx: f32, cy: f32, r: f32, teeth: usize, a: f32, c: Col) {
    for k in 0..teeth {
        let ang = k as f32 / teeth as f32 * TAU + a;
        b.stroke(pt(cx, cy, r * 0.6, ang), pt(cx, cy, r * 1.05, ang), r * 0.34, r * 0.26, c);
    }
    b.ring(cx, cy, r * 0.30, r * 0.78, c);
}

// =====================================================================================
// Stages
// =====================================================================================

fn sky_cols(tod: usize) -> (Col, Col) {
    match tod {
        0 => ([0.40, 0.62, 0.92, 1.0], [0.98, 0.78, 0.58, 1.0]),
        1 => ([0.22, 0.50, 0.92, 1.0], [0.70, 0.84, 0.98, 1.0]),
        2 => ([0.30, 0.18, 0.45, 1.0], [1.0, 0.52, 0.22, 1.0]),
        _ => ([0.02, 0.03, 0.08, 1.0], [0.08, 0.10, 0.22, 1.0]),
    }
}

const GRAVEL_COL: [f32; 4] = [0.96, 0.84, 0.62, 1.0];
const TARMAC_COL: [f32; 4] = [0.55, 0.60, 0.70, 1.0];
const MUD_COL: [f32; 4] = [0.50, 0.33, 0.18, 1.0];
const SNOW_COL: [f32; 4] = [0.95, 0.98, 1.0, 1.0];

/// Stage `row`'s picture `k`, cropped to fill the box, pushed in by `zoom` (0 = whole picture).
fn cover_pic(b: &mut HudBuilder, x: f32, y: f32, w: f32, h: f32, row: usize, k: usize, zoom: f32, c: Col) {
    let (uv0, uv1) = crate::render::pics::uv(row, k);
    let pa = crate::render::pics::PIC_W as f32 / crate::render::pics::PIC_H as f32;
    let ba = w / h.max(1.0);
    // share of the picture across and down that shows
    let (fx, fy) = if ba > pa { (1.0, pa / ba) } else { (ba / pa, 1.0) };
    let (fx, fy) = (fx * (1.0 - zoom), fy * (1.0 - zoom));
    let (cu, cv) = ((uv0[0] + uv1[0]) * 0.5, (uv0[1] + uv1[1]) * 0.5);
    let (hu, hv) = ((uv1[0] - uv0[0]) * 0.5 * fx, (uv1[1] - uv0[1]) * 0.5 * fy);
    b.pic([[x, y], [x + w, y], [x + w, y + h], [x, y + h]], [cu - hu, cv - hv], [cu + hu, cv + hv], c);
}

pub(super) fn stages(ui: &mut Ui, cards: &[StageCard], sel: usize, current: usize, detail: Option<usize>) {
    if let Some(pic) = detail {
        return stage_detail(ui, cards, sel, current, pic);
    }
    let (w, h, u, t) = (ui.w, ui.h, ui.u, ui.t);
    // the details view slides in afresh each time it opens
    ui.anim.insert(Hit::Pic(200), 0.0);
    ui.backdrop(1.0);
    ui.header("STAGES", "Pick where to drive", Some(1));
    let n = cards.len().max(1);
    let x0 = 90.0 * u;
    let gap = 20.0 * u;
    // more than six stages go in two rows
    let rows = if n > 6 { 2 } else { 1 };
    let cols = n.div_ceil(rows);
    let cw = (w - 2.0 * x0 - gap * (cols - 1) as f32) / cols as f32;
    let top = 200.0 * u;
    let ch = if rows == 1 { (h * 0.42).min(cw * 1.45) } else { ((h - top - 330.0 * u - gap) * 0.5).min(cw * 1.1) };
    let grid_h = ch * rows as f32 + gap * (rows - 1) as f32;
    let mut order: Vec<usize> = (0..cards.len()).collect();
    order.sort_by_key(|&i| (i == sel) as u8);
    for i in order {
        let c = &cards[i];
        let id = Hit::Card(i as u8);
        let rx = x0 + (i % cols) as f32 * (cw + gap);
        let ry = top + (i / cols) as f32 * (ch + gap);
        ui.hit(rx, ry, cw, ch, id);
        let on = ui.ease(id, i == sel, 12.0);
        let (x, y, cwn, chn) = ui.card_frame(rx, ry, cw, ch, on);
        let b = &mut *ui.b;
        // the stage's first picture, filling the card and drifting closer while it is picked
        cover_pic(b, x, y, cwn, chn, i, 0, 0.04 * on, [1.0, 1.0, 1.0, 1.0]);
        // rain streaks and falling snow over the picture
        if c.rain {
            for k in 0..40 {
                let fx = (k as f32 * 0.6180339).fract();
                let fall = ((t * 1.4 + k as f32 * 0.137).fract()) * 1.2 - 0.1;
                let rx = x + cwn * fx;
                let ry = y + chn * fall;
                if ry > y && ry + 14.0 * u < y + chn && rx - 4.0 * u > x {
                    b.stroke([rx, ry], [rx - 4.0 * u, ry + 14.0 * u], 1.4 * u, 1.4 * u, [0.8, 0.88, 1.0, 0.45]);
                }
            }
        }
        if c.snow {
            for k in 0..30 {
                let fx = (k as f32 * 0.6180339 + 0.31).fract();
                let fall = ((t * 0.18 + k as f32 * 0.237).fract()) * 1.1 - 0.05;
                let sx = x + cwn * fx + (t * 1.3 + k as f32).sin() * 6.0 * u;
                let sy = y + chn * fall;
                if sy > y && sy < y + chn && sx > x && sx < x + cwn {
                    b.disc(sx, sy, 2.0 * u, [1.0, 1.0, 1.0, 0.75]);
                }
            }
        }
        // the road from above, in a dark box in the corner, tarmac in grey, gravel in sand
        let bs = (cwn * 0.36).min(chn * 0.42);
        let (bx, by) = (x + cwn - bs - 10.0 * u, y + 10.0 * u);
        b.rrect(bx, by, bs, bs, 8.0 * u, if c.sea { [0.03, 0.12, 0.22, 0.78] } else { [0.02, 0.03, 0.05, 0.72] });
        let m = bs * 0.12;
        let sc = bs - 2.0 * m;
        let (ox, oy) = (bx + m, by + m);
        let p = |q: [f32; 2]| [ox + q[0] * sc, oy + q[1] * sc];
        let k = c.outline.len();
        let lw = (3.2 * u).max(bs * 0.022);
        // (a point-to-point road does not join its finish back to its start)
        for j in 0..k - c.point as usize {
            let (a, ta, ma) = c.outline[j];
            let bb = c.outline[(j + 1) % k].0;
            let base = if c.snow { SNOW_COL } else { GRAVEL_COL };
            let col = mix(mix(base, TARMAC_COL, ta), MUD_COL, ma);
            b.stroke(p(a), p(bb), lw, lw, col);
        }
        if k > 0 {
            // start line, then a dot running the lap
            let s0 = p(c.outline[0].0);
            b.rect(s0[0] - 4.0 * u, s0[1] - 4.0 * u, 8.0 * u, 8.0 * u, WHITE);
            if c.point {
                // and a chequered finish at the far end
                let f0 = p(c.outline[k - 1].0);
                b.rect(f0[0] - 4.0 * u, f0[1] - 4.0 * u, 8.0 * u, 8.0 * u, WHITE);
                b.rect(f0[0] - 4.0 * u, f0[1] - 4.0 * u, 4.0 * u, 4.0 * u, DARK);
                b.rect(f0[0], f0[1], 4.0 * u, 4.0 * u, DARK);
            }
            if on > 0.05 {
                let f = (t * 0.09).fract() * (k - c.point as usize) as f32;
                let j = f as usize % k;
                let q = c.outline[j].0;
                let r = c.outline[(j + 1) % k].0;
                let fr = f.fract();
                let d = p([q[0] + (r[0] - q[0]) * fr, q[1] + (r[1] - q[1]) * fr]);
                b.disc_g(d[0], d[1], 10.0 * u, alpha(ACC, 0.6 * on), alpha(ACC, 0.0));
                b.disc(d[0], d[1], 4.0 * u, alpha(ACC, on));
            }
        }
        ui.sheen(x, y, cwn, chn, on * 0.7);
        let b = &mut *ui.b;
        // caption
        b.quad([[x, y + chn - 120.0 * u], [x + cwn, y + chn - 120.0 * u], [x + cwn, y + chn], [x, y + chn]], [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.88], [0.0, 0.0, 0.0, 0.88]]);
        let tpx = if cwn < 260.0 * u { 22.0 } else { 26.0 } * u;
        it(b, x + 18.0 * u, y + chn - 50.0 * u, tpx, &c.name, TEXT, Align::Left, false, u);
        let info = format!("{}  \u{00b7}  {}{}", c.length, crate::stages::TOD_NAMES[c.tod.min(3)].to_uppercase(), if c.rain { "  \u{00b7}  RAIN" } else if c.snow { "  \u{00b7}  SNOW" } else { "" });
        st(b, x + 20.0 * u, y + chn - 20.0 * u, 15.0 * u, &info, mix(DIM, ACC, on), Align::Left, false, 0.08, u);
        if i == current {
            let bw = b.text_width_b("CURRENT", 15.0 * u, false, 0.08) + 20.0 * u;
            para(b, x + 14.0 * u, y + 14.0 * u, bw, 28.0 * u, 6.0 * u, ACC, ORANGE);
            b.text(x + 14.0 * u + bw * 0.5 + 3.0 * u, y + 28.0 * u, 15.0 * u, "CURRENT", DARK, Align::Center, false, 0.08);
        }
    }
    // details of the highlighted stage
    if let Some(c) = cards.get(sel) {
        let b = &mut *ui.b;
        let dy = top + grid_h + 44.0 * u;
        para(b, x0, dy, 6.0 * u, 120.0 * u, 0.0, ACC, ORANGE);
        it(b, x0 + 26.0 * u, dy + 24.0 * u, 40.0 * u, &c.name, TEXT, Align::Left, false, u);
        let mut ly = dy + 66.0 * u;
        for line in c.blurb.split('\n') {
            st(b, x0 + 28.0 * u, ly, 21.0 * u, line, [0.84, 0.88, 0.94, 1.0], Align::Left, false, 0.0, u);
            ly += 30.0 * u;
        }
        // facts in columns
        let facts = [
            ("LENGTH", c.length.clone()),
            ("SURFACE", match (c.snow, c.tarmac > 0.001, c.mud > 0.001) {
                (true, _, _) => "Snow".into(),
                (_, true, true) => format!("{:.0}% tarmac, mud", c.tarmac * 100.0),
                (_, true, false) => format!("{:.0}% tarmac", c.tarmac * 100.0),
                (_, false, true) => "Gravel, mud".into(),
                _ => "All gravel".into(),
            }),
            ("WEATHER", if c.rain { "Rain".into() } else if c.snow { "Freezing".into() } else { "Dry".into() }),
            ("BEST LAP", c.best.clone().unwrap_or_else(|| "None yet".into())),
        ];
        let mut fx = w * 0.40;
        for (k, v) in facts {
            st(b, fx, dy + 20.0 * u, 16.0 * u, k, DIM, Align::Left, false, 0.08, u);
            it(b, fx, dy + 54.0 * u, 28.0 * u, &v, TEXT, Align::Left, false, u);
            fx += w * 0.15;
        }
        // legend
        let lx = x0 + 28.0 * u;
        let ly = ly + 14.0 * u;
        let mut keys: Vec<([f32; 4], &str)> = vec![if c.snow { (SNOW_COL, "Snow") } else { (GRAVEL_COL, "Gravel") }];
        if c.tarmac > 0.001 {
            keys.push((TARMAC_COL, "Tarmac"));
        }
        if c.mud > 0.001 {
            keys.push((MUD_COL, "Mud"));
        }
        for (k, (col, name)) in keys.into_iter().enumerate() {
            let kx = lx + k as f32 * 120.0 * u;
            b.rect(kx, ly - 3.0 * u, 26.0 * u, 6.0 * u, col);
            st(b, kx + 34.0 * u, ly, 16.0 * u, name, DIM, Align::Left, false, 0.0, u);
        }
    }
    ui.hints(h - 60.0 * u, &[("A D", "Choose", None), ("Q E", "Tabs", None), ("Enter", "Details", Some(Hit::Confirm)), ("Esc", "Back", Some(Hit::Back))]);
}

// =====================================================================================
// Garage
// =====================================================================================

fn surface_text(c: &StageCard) -> String {
    if c.open {
        return "Tarmac and gravel".into();
    }
    match (c.snow, c.tarmac > 0.001, c.mud > 0.001) {
        (true, _, _) => "Snow".into(),
        (_, true, true) => format!("{:.0}% tarmac, mud", c.tarmac * 100.0),
        (_, true, false) => format!("{:.0}% tarmac", c.tarmac * 100.0),
        (_, false, true) => "Gravel, mud".into(),
        _ => "All gravel".into(),
    }
}

/// The stage map painted into a box: land, sea, rivers and the road coloured by surface.
fn painted_map(b: &mut HudBuilder, md: &crate::map::MapData, x: f32, y: f32, w: f32, h: f32, u: f32, t: f32) {
    let he = md.half;
    // fit the road with a margin of land round it
    let pad = 70.0;
    let (lo, hi) = ([md.lo[0] - pad, md.lo[1] - pad], [md.hi[0] + pad, md.hi[1] + pad]);
    let z = (w / (hi[0] - lo[0])).min(h / (hi[1] - lo[1]));
    let c = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
    let sp = |p: [f32; 2]| [x + w * 0.5 + (p[0] - c[0]) * z, y + h * 0.5 + (p[1] - c[1]) * z];
    b.rect(x, y, w, h, if md.sea { [0.09, 0.24, 0.43, 1.0] } else { [0.05, 0.07, 0.06, 1.0] });
    let gn = crate::map::GRID + 1;
    let mut stride = 1usize;
    while md.cell * stride as f32 * z < 5.0 * u && stride < 8 {
        stride *= 2;
    }
    let to_i = |v: f32| (((v + he) / md.cell).floor().max(0.0) as usize).min(crate::map::GRID);
    let (i0, i1) = (to_i(c[0] - w * 0.5 / z) / stride * stride, to_i(c[0] + w * 0.5 / z));
    let (j0, j1) = (to_i(c[1] - h * 0.5 / z) / stride * stride, to_i(c[1] + h * 0.5 / z));
    let clip = |q: [f32; 2]| [q[0].clamp(x, x + w), q[1].clamp(y, y + h)];
    let mut j = j0;
    while j < j1 {
        let jn = (j + stride).min(crate::map::GRID);
        let mut i = i0;
        while i < i1 {
            let inn = (i + stride).min(crate::map::GRID);
            let p = |a: usize, bb: usize| clip(sp([-he + a as f32 * md.cell, -he + bb as f32 * md.cell]));
            let col = |a: usize, bb: usize| md.colors[bb.min(gn - 1) * gn + a.min(gn - 1)];
            b.quad([p(i, j), p(inn, j), p(inn, jn), p(i, jn)], [col(i, j), col(inn, j), col(inn, jn), col(i, jn)]);
            i += stride;
        }
        j += stride;
    }
    let inside = |q: [f32; 2]| q[0] >= x && q[1] >= y && q[0] <= x + w && q[1] <= y + h;
    for run in &md.water {
        for pair in run.windows(2) {
            let q = [sp(pair[0][0]), sp(pair[1][0]), sp(pair[1][1]), sp(pair[0][1])];
            if q.iter().all(|p| inside(*p)) {
                b.quad(q, [[0.30, 0.62, 0.86, 1.0]; 4]);
            }
        }
    }
    for (pts, half, ms) in &md.extra {
        let lw = (1.8 * u).max(2.0 * half * z);
        let col = if *ms == crate::map::MS_TARMAC { TARMAC_COL } else { GRAVEL_COL };
        for pair in pts.windows(2) {
            b.stroke(sp(pair[0]), sp(pair[1]), lw + 2.0 * u, lw + 2.0 * u, [0.0, 0.0, 0.0, 0.45]);
        }
        for pair in pts.windows(2) {
            b.stroke(sp(pair[0]), sp(pair[1]), lw, lw, col);
        }
    }
    let n = md.road.len();
    let lw = (2.6 * u).max(9.0 * z * md.road_half / crate::world::ROAD_HALF_WIDTH);
    // (a point-to-point road does not join its end back to its start)
    let segs = if md.closed { n } else { n.saturating_sub(1) };
    for k in 0..segs {
        let (a, bb) = (sp(md.road[k]), sp(md.road[(k + 1) % n]));
        b.stroke(a, bb, lw + 3.0 * u, lw + 3.0 * u, [0.0, 0.0, 0.0, 0.55]);
    }
    for k in 0..segs {
        let (a, bb) = (sp(md.road[k]), sp(md.road[(k + 1) % n]));
        let col = match md.surf.get(k).copied().unwrap_or(0) {
            crate::map::MS_TARMAC => TARMAC_COL,
            crate::map::MS_MUD => MUD_COL,
            crate::map::MS_SNOW => SNOW_COL,
            _ => GRAVEL_COL,
        };
        b.stroke(a, bb, lw, lw, col);
    }
    for deck in &md.bridges {
        for pair in deck.windows(2) {
            b.stroke(sp(pair[0]), sp(pair[1]), lw * 1.6, lw * 1.6, [0.85, 0.85, 0.88, 1.0]);
        }
    }
    if n > 0 {
        // start gate, and a dot running the lap
        let s0 = sp(md.road[md.start % n]);
        b.rect(s0[0] - 6.0 * u, s0[1] - 6.0 * u, 12.0 * u, 12.0 * u, WHITE);
        b.rect(s0[0] - 6.0 * u, s0[1] - 6.0 * u, 6.0 * u, 6.0 * u, DARK);
        b.rect(s0[0], s0[1], 6.0 * u, 6.0 * u, DARK);
        if !md.closed {
            let f0 = sp(md.road[md.finish.min(n - 1)]);
            b.rect(f0[0] - 6.0 * u, f0[1] - 6.0 * u, 12.0 * u, 12.0 * u, WHITE);
            b.rect(f0[0] - 6.0 * u, f0[1] - 6.0 * u, 6.0 * u, 6.0 * u, DARK);
            b.rect(f0[0], f0[1], 6.0 * u, 6.0 * u, DARK);
        }
        let f = (t * 0.04).fract() * if md.closed { n } else { md.finish.saturating_sub(md.start) } as f32;
        let k = (md.start + f as usize) % n;
        let (q, r) = (md.road[k], md.road[(k + 1) % n]);
        let d = sp([q[0] + (r[0] - q[0]) * f.fract(), q[1] + (r[1] - q[1]) * f.fract()]);
        b.disc_g(d[0], d[1], 16.0 * u, alpha(ACC, 0.6), alpha(ACC, 0.0));
        b.disc(d[0], d[1], 5.5 * u, ACC);
    }
}

/// One stage up close: a big picture with thumbnails to flick through, the description, its facts,
/// the painted map and a button to drive it.
fn stage_detail(ui: &mut Ui, cards: &[StageCard], sel: usize, current: usize, pic: usize) {
    let (w, h, u, t) = (ui.w, ui.h, ui.u, ui.t);
    let Some(c) = cards.get(sel) else { return };
    let open = ui.ease(Hit::Pic(200), true, 9.0);
    ui.backdrop(1.0);
    ui.b.rect(0.0, 0.0, w, h, [0.0, 0.0, 0.02, 0.45 * open]);
    ui.header("STAGES", "Pick where to drive", Some(1));
    let x0 = 90.0 * u;
    let top = 180.0 * u;
    let bottom = h - 110.0 * u;
    let gap = 28.0 * u;
    let slide = (1.0 - open) * 60.0 * u;
    // ---- left: the big picture and its thumbnails
    let lw = ((w - 2.0 * x0) * 0.60).min((bottom - top) * 1.42);
    let thumb_h = lw / 3.0 * 9.0 / 16.0 * 0.72;
    let hero_h = (lw * 9.0 / 16.0).min(bottom - top - thumb_h - 16.0 * u);
    let (hx, hy) = (x0 - slide, top);
    let b = &mut *ui.b;
    b.rrect(hx + 8.0 * u, hy + 12.0 * u, lw, hero_h, 8.0 * u, [0.0, 0.0, 0.0, 0.4]);
    // the picture drifts slowly, like a camera panning
    let since = *ui.anim.get(&Hit::Pic(100 + pic as u8)).unwrap_or(&0.0);
    let drift = 0.03 + 0.05 * since;
    cover_pic(&mut *ui.b, hx, hy, lw, hero_h, sel, pic, drift, [1.0, 1.0, 1.0, open]);
    ui.ease(Hit::Pic(100 + pic as u8), true, 0.15);
    for k in 0..3u8 {
        if k as usize != pic {
            ui.anim.insert(Hit::Pic(100 + k), 0.0);
        }
    }
    let b = &mut *ui.b;
    // name over the bottom of the picture
    b.quad([[hx, hy + hero_h * 0.62], [hx + lw, hy + hero_h * 0.62], [hx + lw, hy + hero_h], [hx, hy + hero_h]], [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.75], [0.0, 0.0, 0.0, 0.75]]);
    it(b, hx + 28.0 * u, hy + hero_h - 58.0 * u, 54.0 * u, &c.name, TEXT, Align::Left, false, u);
    let info = format!("{}  \u{00b7}  {}{}", c.length, crate::stages::TOD_NAMES[c.tod.min(3)].to_uppercase(), if c.rain { "  \u{00b7}  RAIN" } else if c.snow { "  \u{00b7}  SNOW" } else { "" });
    st(b, hx + 30.0 * u, hy + hero_h - 24.0 * u, 19.0 * u, &info, ACC, Align::Left, false, 0.08, u);
    if sel == current {
        let bw = b.text_width_b("CURRENT", 15.0 * u, false, 0.08) + 20.0 * u;
        para(b, hx + 18.0 * u, hy + 18.0 * u, bw, 28.0 * u, 6.0 * u, ACC, ORANGE);
        b.text(hx + 18.0 * u + bw * 0.5 + 3.0 * u, hy + 32.0 * u, 15.0 * u, "CURRENT", DARK, Align::Center, false, 0.08);
    }
    // picture dots
    for k in 0..3 {
        let dx = hx + lw - 30.0 * u - (2 - k) as f32 * 22.0 * u;
        b.disc(dx, hy + 26.0 * u, 6.0 * u, if k == pic { ACC } else { [1.0, 1.0, 1.0, 0.5] });
    }
    let ty = hy + hero_h + 16.0 * u;
    let tw = (lw - 2.0 * 16.0 * u) / 3.0;
    for k in 0..3usize {
        let id = Hit::Pic(k as u8);
        let tx = hx + k as f32 * (tw + 16.0 * u);
        ui.hit(tx, ty, tw, thumb_h, id);
        let hv = ui.ease(id, ui.hovered(id) || k == pic, 14.0);
        let (fx, fy, fw, fh) = ui.card_frame(tx, ty, tw, thumb_h, if k == pic { 1.0 } else { hv * 0.5 });
        cover_pic(&mut *ui.b, fx, fy, fw, fh, sel, k, 0.0, mix([0.55, 0.55, 0.6, 1.0], [1.0, 1.0, 1.0, 1.0], hv));
    }
    // ---- right: description, facts, map, play
    let rx = hx + lw + gap + slide * 2.0;
    let rw = w - x0 - rx;
    let b = &mut *ui.b;
    let mut y = top + 6.0 * u;
    para(b, rx, y, 6.0 * u, 70.0 * u, 0.0, ACC, ORANGE);
    for line in c.blurb.split('\n') {
        st(b, rx + 24.0 * u, y + 24.0 * u, 22.0 * u, line, [0.88, 0.91, 0.96, open], Align::Left, false, 0.0, u);
        y += 32.0 * u;
    }
    y = y.max(top + 80.0 * u) + 18.0 * u;
    let facts = [
        ("LENGTH", c.length.clone()),
        ("SURFACE", surface_text(c)),
        ("WEATHER", if c.rain { "Rain".into() } else if c.snow { "Freezing".into() } else if c.sea { "Sea breeze".into() } else { "Dry".into() }),
        ("BEST LAP", c.best.clone().unwrap_or_else(|| "None yet".into())),
    ];
    let fw = rw / 2.0;
    for (k, (label, v)) in facts.iter().enumerate() {
        let (fx, fy) = (rx + (k % 2) as f32 * fw, y + (k / 2) as f32 * 64.0 * u);
        st(b, fx, fy + 14.0 * u, 15.0 * u, label, DIM, Align::Left, false, 0.08, u);
        it(b, fx, fy + 44.0 * u, 25.0 * u, v, TEXT, Align::Left, false, u);
    }
    y += 2.0 * 64.0 * u + 14.0 * u;
    // the map fills what is left above the button
    let bh = 74.0 * u;
    let mh = (bottom - y - bh - 22.0 * u).max(80.0 * u);
    let mw = rw;
    b.rrect(rx + 6.0 * u, y + 8.0 * u, mw, mh, 8.0 * u, [0.0, 0.0, 0.0, 0.35]);
    match &c.map {
        Some(md) => painted_map(b, md, rx, y, mw, mh, u, t),
        None => {
            b.rect(rx, y, mw, mh, [0.04, 0.05, 0.07, 0.9]);
            let sc = mw.min(mh) * 0.8;
            let (ox, oy) = (rx + (mw - sc) * 0.5, y + (mh - sc) * 0.5);
            let k = c.outline.len();
            for j in 0..k - c.point as usize {
                let (a, bb) = (c.outline[j].0, c.outline[(j + 1) % k].0);
                b.stroke([ox + a[0] * sc, oy + a[1] * sc], [ox + bb[0] * sc, oy + bb[1] * sc], 4.0 * u, 4.0 * u, [1.0, 1.0, 1.0, 0.35]);
            }
            let dots = ".".repeat(1 + (t * 3.0) as usize % 3);
            st(b, rx + mw * 0.5, y + mh * 0.5, 18.0 * u, &format!("DRAWING THE MAP{dots}"), DIM, Align::Center, false, 0.08, u);
        }
    }
    b.rrect_ring(rx, y, mw, mh, 6.0 * u, 2.0 * u, [1.0, 1.0, 1.0, 0.18]);
    // play
    let by = bottom - bh;
    let id = Hit::Confirm;
    ui.hit(rx, by, rw, bh, id);
    let hv = ui.ease(id, ui.hovered(id), 14.0);
    let pulse = 0.5 + 0.5 * (t * 3.0).sin();
    let b = &mut *ui.b;
    let g = 4.0 * u * hv;
    b.rrect(rx + 6.0 * u, by + 10.0 * u, rw, bh, 8.0 * u, [0.0, 0.0, 0.0, 0.35]);
    para(b, rx - g, by - g, rw + 2.0 * g - 14.0 * u, bh + 2.0 * g, 14.0 * u, mix(ACC, [1.0, 0.85, 0.4, 1.0], 0.25 * pulse + 0.4 * hv), ORANGE);
    // play triangle and label
    let cy = by + bh * 0.5;
    let px = rx + 36.0 * u;
    b.tri([[px, cy - 15.0 * u], [px + 24.0 * u, cy], [px, cy + 15.0 * u]], [DARK; 3]);
    it(b, px + 44.0 * u, cy + 13.0 * u, 36.0 * u, "DRIVE THIS STAGE", DARK, Align::Left, false, u);
    ui.hints(h - 60.0 * u, &[("A D", "Pictures", None), ("W S", "Other stages", None), ("Enter", "Drive", Some(Hit::Confirm)), ("Esc", "Back", Some(Hit::Back))]);
}

pub(super) fn garage(ui: &mut Ui, cars: &[CarCard], money: u32, sel: usize, paints: &[Paint], paint: usize, row: u8, dh: &DecalHud) {
    let (h, u, t) = (ui.h, ui.u, ui.t);
    // keep the right of the screen clear for the car itself
    let w = ui.w;
    ui.b.quad([[0.0, 0.0], [w * 0.40, 0.0], [w * 0.40, h], [0.0, h]], [[0.0, 0.0, 0.03, 0.90], [0.0, 0.0, 0.03, 0.80], [0.0, 0.0, 0.03, 0.85], [0.0, 0.0, 0.03, 0.94]]);
    ui.b.quad([[w * 0.40, 0.0], [w * 0.62, 0.0], [w * 0.62, h], [w * 0.40, h]], [[0.0, 0.0, 0.03, 0.80], [0.0, 0.0, 0.03, 0.0], [0.0, 0.0, 0.03, 0.0], [0.0, 0.0, 0.03, 0.85]]);
    ui.header("GARAGE", "Choose your car and paint", Some(2));
    let x0 = 90.0 * u;
    let pw = (600.0 * u).min(w * 0.40 - x0 - 20.0 * u);

    // Lay out from the bottom up so nothing runs into the key hints, then give the car list
    // whatever height is left and let it scroll.
    let bottom = h - 128.0 * u;
    let (bw, bh) = (300.0 * u, 54.0 * u);
    let setup_y = bottom - bh;
    let r0 = 22.0 * u;
    let is = 52.0 * u;
    let dec_y = setup_y - 58.0 * u - is;
    let paint_y = dec_y - 60.0 * u - r0;
    let stat_rows = cars.get(sel).map_or(0, |c| c.stats.len().div_ceil(2));
    let stats_y = paint_y - r0 - 52.0 * u - stat_rows as f32 * 50.0 * u;
    let list_top = 230.0 * u;
    let list_bot = stats_y - 72.0 * u;
    // ---- the cars, as pictures three to a row
    section(ui.b, x0, 200.0 * u, "CAR", row == 0, u);
    let n = cars.len();
    let gap = 12.0 * u;
    let cw = (pw - 2.0 * gap) / 3.0;
    let ph = cw * crate::render::pics::THUMB_H as f32 / crate::render::pics::THUMB_W as f32;
    let rh = ph + gap;
    let rows = n.div_ceil(3);
    let view = (list_bot - list_top).max(rh);
    let max_scroll = (rows as f32 * rh - gap - view).max(0.0);
    // scroll target and position live in the anim map (in pixels at u = 1)
    let (k_pos, k_tgt, k_sel) = (Hit::Car(250), Hit::Car(251), Hit::Car(252));
    let mut tgt = *ui.anim.get(&k_tgt).unwrap_or(&0.0) * u;
    tgt -= ui.wheel * rh * 0.5;
    // the keyboard or a pad moved the selection: bring it into view
    let last_sel = ui.anim.insert(k_sel, sel as f32);
    if last_sel != Some(sel as f32) {
        let sy = (sel / 3) as f32 * rh;
        if sy < tgt {
            tgt = sy;
        } else if sy + ph > tgt + view {
            tgt = sy + ph - view;
        }
    }
    let tgt = tgt.clamp(0.0, max_scroll);
    ui.anim.insert(k_tgt, tgt / u);
    let k = 1.0 - (-ui.dt * 16.0).exp();
    let pos = {
        let p = ui.anim.entry(k_pos).or_insert(tgt / u);
        *p += (tgt / u - *p) * k;
        *p * u
    };
    for (i, c) in cars.iter().enumerate() {
        let x = x0 + (i % 3) as f32 * (cw + gap);
        let y = list_top + (i / 3) as f32 * rh - pos;
        // cards fade out as they slide past the top or bottom of the list
        let a = ((y - list_top) / (ph * 0.35) + 1.0).min((list_bot - (y + ph)) / (ph * 0.35) + 1.0).clamp(0.0, 1.0);
        let id = Hit::Car(i as u8);
        if a > 0.6 {
            ui.hit(x, y, cw, ph, id);
        }
        let hv = ui.ease(id, ui.hovered(id) && i != sel, 14.0);
        let on = ui.ease(Hit::Car(100 + i as u8), i == sel, 12.0);
        if a <= 0.0 {
            continue;
        }
        let b = &mut *ui.b;
        // a glowing frame round the picked car, growing in
        if on > 0.01 {
            let e = 3.0 * u * on;
            b.rrect_g(x - e, y - e, cw + 2.0 * e, ph + 2.0 * e, 7.0 * u, alpha(ACC, on * a), alpha(ORANGE, on * a));
        }
        b.rrect(x, y, cw, ph, 5.0 * u, [0.0, 0.0, 0.0, 0.6 * a]);
        // the car itself, lit up a touch on hover; a little zoom on the picked one
        let z = 0.04 * (1.0 - on.max(hv));
        let (uv0, uv1) = crate::render::pics::thumb_uv(i);
        let (du, dv) = ((uv1[0] - uv0[0]) * z * 0.5, (uv1[1] - uv0[1]) * z * 0.5);
        let lit = 0.72 + 0.28 * on.max(hv);
        b.pic([[x, y], [x + cw, y], [x + cw, y + ph], [x, y + ph]], [uv0[0] + du, uv0[1] + dv], [uv1[0] - du, uv1[1] - dv], [lit, lit, lit, a]);
        // name along the bottom, on a dark band (orange on the picked car)
        let band = 24.0 * u;
        let by = y + ph - band;
        b.quad([[x, by - band * 0.6], [x + cw, by - band * 0.6], [x + cw, y + ph], [x, y + ph]], [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.75 * a], [0.0, 0.0, 0.0, 0.75 * a]]);
        if on > 0.01 {
            b.rect(x, y + ph - 4.0 * u, cw * on, 4.0 * u, alpha(ACC, on * a));
        }
        let name = c.name.to_uppercase();
        let short = name.strip_prefix("APEX ").unwrap_or(&name).to_string();
        b.slant = 0.21;
        b.text(x + 10.0 * u, y + ph - 14.0 * u, 15.0 * u, &short, alpha(mix(TEXT, WHITE, on), a), Align::Left, false, 0.08);
        b.slant = 0.0;
        if let Some(p) = c.price {
            // for sale: a price tag in the corner
            let tag = super::fmt_money(p);
            let tw = b.text_width_b(&tag, 15.0 * u, false, 0.08) + 16.0 * u;
            b.rrect(x + cw - tw - 8.0 * u, y + 8.0 * u, tw, 24.0 * u, 5.0 * u, alpha(DARK, 0.85 * a));
            b.text(x + cw - 8.0 * u - tw * 0.5, y + 20.0 * u, 15.0 * u, &tag, alpha([1.0, 0.82, 0.25, 1.0], a), Align::Center, false, 0.08);
        }
    }
    // scroll bar, only when the list does not fit
    if max_scroll > 0.5 {
        let b = &mut *ui.b;
        let tx = x0 + pw + 12.0 * u;
        b.rrect(tx, list_top, 4.0 * u, view, 2.0 * u, [1.0, 1.0, 1.0, 0.10]);
        let th = (view * view / (rows as f32 * rh)).max(30.0 * u);
        let ty = list_top + (view - th) * (pos / max_scroll).clamp(0.0, 1.0);
        b.rrect_g(tx, ty, 4.0 * u, th, 2.0 * u, ACC, ORANGE);
    }
    // the picked car's name, and what it is
    if let Some(c) = cars.get(sel) {
        let b = &mut *ui.b;
        let ny = stats_y - 50.0 * u;
        b.slant = 0.21;
        b.text(x0, ny, 26.0 * u, &c.name.to_uppercase(), TEXT, Align::Left, false, 0.08);
        b.slant = 0.0;
        let nw = b.text_width_b(&c.name.to_uppercase(), 26.0 * u, false, 0.08);
        b.text(x0 + nw + 16.0 * u, ny + 2.0 * u, 15.0 * u, &c.sub, DIM, Align::Left, false, 0.0);
    }

    // ---- stats of the chosen car, two to a row, bars growing in when it changes
    if let Some(c) = cars.get(sel) {
        let grow = *ui.anim.get(&Hit::Car(100 + sel as u8)).unwrap_or(&1.0);
        let b = &mut *ui.b;
        let cw = (pw - 30.0 * u) * 0.5;
        b.rect(x0, stats_y - 22.0 * u, pw, 1.0 * u, [1.0, 1.0, 1.0, 0.12]);
        for (k, (label, v, txt)) in c.stats.iter().enumerate() {
            let sx = x0 + (k % 2) as f32 * (cw + 30.0 * u);
            let yy = stats_y + (k / 2) as f32 * 50.0 * u;
            st(b, sx, yy, 15.0 * u, label, DIM, Align::Left, false, 0.08, u);
            st(b, sx + cw, yy, 15.0 * u, txt, TEXT, Align::Right, false, 0.08, u);
            let by = yy + 15.0 * u;
            b.rrect(sx, by, cw, 7.0 * u, 3.5 * u, [1.0, 1.0, 1.0, 0.10]);
            let f = (v.clamp(0.0, 1.0) * grow).max(0.0);
            if f > 0.005 {
                b.rrect_g(sx, by, (cw * f).max(7.0 * u), 7.0 * u, 3.5 * u, ACC, ORANGE);
            }
        }
    }

    // ---- paint swatches, the name of the chosen one beside the heading
    section(ui.b, x0, paint_y - r0 - 30.0 * u, "PAINT", row == 1, u);
    if let Some(p) = paints.get(paint) {
        let lw = ui.b.text_width_b("PAINT", 18.0 * u, false, 0.08);
        st(ui.b, x0 + 30.0 * u + lw, paint_y - r0 - 30.0 * u, 18.0 * u, &p.name, TEXT, Align::Left, false, 0.08, u);
    }
    let step = (66.0 * u).min((pw - 2.0 * r0) / (paints.len().max(2) - 1) as f32);
    for (i, p) in paints.iter().enumerate() {
        let id = Hit::Paint(i as u8);
        let cx = x0 + r0 + i as f32 * step;
        ui.hit(cx - r0 - 6.0 * u, paint_y - r0 - 6.0 * u, 2.0 * r0 + 12.0 * u, 2.0 * r0 + 12.0 * u, id);
        let hv = ui.ease(id, ui.hovered(id), 16.0);
        let on = ui.ease(Hit::Paint(100 + i as u8), i == paint, 12.0);
        let b = &mut *ui.b;
        let r = r0 * (1.0 + 0.12 * hv + 0.08 * on);
        if on > 0.01 {
            let pulse = 0.5 + 0.5 * (t * 4.0).sin();
            b.ring(cx, paint_y, r + 5.0 * u, r + 9.0 * u + 2.0 * u * pulse * (row == 1) as u8 as f32, alpha(ACC, on));
        }
        sphere(b, cx, paint_y, r, p.color, t * 0.6 + i as f32);
    }

    // ---- the way into the setup screen
    let y = setup_y;
    let for_sale = cars.get(sel).and_then(|c| c.price);
    section(ui.b, x0, y - 26.0 * u, if for_sale.is_some() { "SHOP" } else { "SETUP" }, row == 2, u);
    ui.hit(x0, y, bw, bh, Hit::TuneOpen);
    let hv = ui.ease(Hit::TuneOpen, ui.hovered(Hit::TuneOpen), 14.0);
    let on = ui.ease(Hit::Tune(200), row == 2, 12.0).max(hv);
    let b = &mut *ui.b;
    b.rrect_g(x0, y, bw, bh, 6.0 * u, [1.0, 1.0, 1.0, 0.07 + 0.06 * hv], [1.0, 1.0, 1.0, 0.03 + 0.04 * hv]);
    if on > 0.01 {
        let ww = bw * (0.3 + 0.7 * on);
        b.rrect_g(x0, y, ww, bh, 6.0 * u, alpha(ACC, on), alpha(ORANGE, on));
    }
    let (ix, iy) = (x0 + 34.0 * u, y + bh * 0.5);
    let ic = mix(TEXT, DARK, on);
    if let Some(p) = for_sale {
        // a coin, and the price or how much more is needed
        b.ring(ix, iy, 7.0 * u, 11.0 * u, ic);
        let label = if money >= p { format!("BUY  {}", super::fmt_money(p)) } else { format!("NEED {} MORE", super::fmt_money(p - money)) };
        b.slant = 0.21;
        b.text(x0 + 60.0 * u, iy, 24.0 * u, &label, if money >= p { ic } else { alpha(ic, 0.6) }, Align::Left, false, 0.08);
        b.slant = 0.0;
    } else {
        // a little spanner: handle and open jaw
        b.stroke([ix - 10.0 * u, iy + 10.0 * u], [ix + 4.0 * u, iy - 4.0 * u], 5.0 * u, 5.0 * u, ic);
        b.ring(ix + 6.0 * u, iy - 6.0 * u, 4.0 * u, 8.0 * u, ic);
        b.slant = 0.21;
        b.text(x0 + 60.0 * u, iy, 24.0 * u, "TUNE CAR", ic, Align::Left, false, 0.08);
        b.slant = 0.0;
    }
    // ---- decals: imported pictures, dragged from here onto the car
    section(ui.b, x0, dec_y - 26.0 * u, "DECALS", false, u);
    {
        let lw = ui.b.text_width_b("DECALS", 18.0 * u, false, 0.08);
        let tip = if dh.count == 0 { "Import a picture, then drag it onto the car" } else { "Drag one onto the car" };
        st(ui.b, x0 + 30.0 * u + lw, dec_y - 26.0 * u, 15.0 * u, tip, DIM, Align::Left, false, 0.0, u);
    }
    let step = is + 10.0 * u;
    let import_w = 120.0 * u;
    let fits = (((pw - import_w) / step).floor() as usize).max(1);
    for i in 0..dh.count.min(fits) {
        let id = Hit::Decal(i as u8);
        let x = x0 + i as f32 * step;
        ui.hit(x, dec_y, is, is, id);
        let hv = ui.ease(id, ui.hovered(id) || dh.drag.is_some_and(|(k, _)| k == i), 16.0);
        let b = &mut *ui.b;
        let e = 2.0 * u + 2.0 * u * hv;
        b.rrect(x - e, dec_y - e, is + 2.0 * e, is + 2.0 * e, 6.0 * u, mix([1.0, 1.0, 1.0, 0.12], ACC, hv));
        let (uv0, uv1) = crate::render::pics::icon_uv(i);
        b.pic([[x, dec_y], [x + is, dec_y], [x + is, dec_y + is], [x, dec_y + is]], uv0, uv1, WHITE);
    }
    if dh.count < dh.max {
        let x = x0 + dh.count.min(fits) as f32 * step;
        ui.hit(x, dec_y, import_w, is, Hit::DecalImport);
        let hv = ui.ease(Hit::DecalImport, ui.hovered(Hit::DecalImport), 14.0);
        let b = &mut *ui.b;
        b.rrect_g(x, dec_y, import_w, is, 6.0 * u, [1.0, 1.0, 1.0, 0.07 + 0.06 * hv], [1.0, 1.0, 1.0, 0.03 + 0.04 * hv]);
        if hv > 0.01 {
            b.rrect_g(x, dec_y, import_w * (0.3 + 0.7 * hv), is, 6.0 * u, alpha(ACC, hv), alpha(ORANGE, hv));
        }
        let c = mix(TEXT, DARK, hv);
        let (cx, cy) = (x + 24.0 * u, dec_y + is * 0.5);
        b.rect(cx - 9.0 * u, cy - 2.0 * u, 18.0 * u, 4.0 * u, c);
        b.rect(cx - 2.0 * u, cy - 9.0 * u, 4.0 * u, 18.0 * u, c);
        b.slant = 0.21;
        b.text(x + 44.0 * u, cy, 19.0 * u, "IMPORT", c, Align::Left, false, 0.08);
        b.slant = 0.0;
    }
    // a picture on its way from the tray to the car
    if let Some((i, m)) = dh.drag {
        let b = &mut *ui.b;
        let sz = 72.0 * u;
        let (uv0, uv1) = crate::render::pics::icon_uv(i);
        let (x, y) = (m[0] - sz * 0.5, m[1] - sz * 0.5);
        b.rrect(x - 3.0 * u, y - 3.0 * u, sz + 6.0 * u, sz + 6.0 * u, 6.0 * u, alpha(ACC, 0.8));
        b.pic([[x, y], [x + sz, y], [x + sz, y + sz], [x, y + sz]], uv0, uv1, [1.0, 1.0, 1.0, 0.85]);
    }
    if dh.hint > 0 {
        let drag = if dh.hint == 2 { ("Drop", "Off the car to remove") } else { ("Drag", "Move") };
        ui.hints(h - 60.0 * u, &[drag, ("Wheel", "Size"), ("Shift Wheel", "Turn"), ("Right click", "Remove")].map(|(k, v)| (k, v, None)));
        return;
    }
    let mut hints = vec![("W S", "Car / paint / setup", None), ("A D", "Change", None)];
    if for_sale.is_some() {
        hints.push(("Enter", "Buy", Some(Hit::TuneOpen)));
    }
    if max_scroll > 0.5 {
        hints.push(("Wheel", "Scroll cars", None));
    }
    hints.extend([("Q E", "Tabs", None), ("Esc", "Back", Some(Hit::Back))]);
    ui.hints(h - 60.0 * u, &hints);
}

/// A paint swatch as a glossy ball: lit from the upper left, darker towards the rim, with a
/// sharp highlight, a faint bounce light underneath and a soft shadow on the floor.
fn sphere(b: &mut HudBuilder, cx: f32, cy: f32, r: f32, c: Col, t: f32) {
    // shadow, squashed and spread
    for k in 0..4 {
        let s = 1.0 + k as f32 * 0.12;
        let n = 36;
        let (sx, sy) = (cx + r * 0.18, cy + r * 1.02);
        for i in 0..n {
            let a0 = i as f32 / n as f32 * TAU;
            let a1 = (i + 1) as f32 / n as f32 * TAU;
            let e = |a: f32| [sx + a.cos() * r * 0.95 * s, sy + a.sin() * r * 0.22 * s];
            b.tri([[sx, sy], e(a0), e(a1)], [[0.0, 0.0, 0.0, 0.10], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0]]);
        }
    }
    let lin = |c: Col, k: f32| [c[0] * k, c[1] * k, c[2] * k, 1.0];
    // body: discs shrinking towards the lit spot, each a little brighter
    let (lx, ly) = (cx - r * 0.38, cy - r * 0.42);
    let rim = lin(c, 0.28);
    b.disc(cx, cy, r, rim);
    let n = 14;
    for k in 1..=n {
        let f = k as f32 / n as f32;
        let rr = r * (1.0 - f * 0.92);
        let (x, y) = (cx + (lx - cx) * f, cy + (ly - cy) * f);
        // diffuse falls off like a cosine towards the edge
        let lit = 0.28 + 0.95 * (f * std::f32::consts::FRAC_PI_2).sin();
        let col = mix(lin(c, lit), WHITE, (f - 0.75).max(0.0) * 0.6);
        b.disc(x, y, rr, col);
    }
    // bounce light along the bottom edge
    b.arc_fn(cx, cy, r * 0.86, r, 0.35, PI - 0.35, &|f| {
        let s = (f * PI).sin();
        alpha(mix(c, WHITE, 0.4), 0.30 * s)
    });
    // sharp highlight that drifts a touch, like the ball is turning under a lamp
    let wob = t.sin() * 0.04;
    b.disc_g(cx - r * (0.42 + wob), cy - r * 0.48, r * 0.26, [1.0, 1.0, 1.0, 0.85], [1.0, 1.0, 1.0, 0.0]);
    b.disc(cx - r * (0.44 + wob), cy - r * 0.50, r * 0.07, [1.0, 1.0, 1.0, 0.95]);
}

// =====================================================================================
// Tuning
// =====================================================================================

pub(super) fn tuning(ui: &mut Ui, tn: &TuneHud) {
    let (h, u, t, w) = (ui.h, ui.u, ui.t, ui.w);
    ui.b.quad([[0.0, 0.0], [w * 0.40, 0.0], [w * 0.40, h], [0.0, h]], [[0.0, 0.0, 0.03, 0.90], [0.0, 0.0, 0.03, 0.80], [0.0, 0.0, 0.03, 0.85], [0.0, 0.0, 0.03, 0.94]]);
    ui.b.quad([[w * 0.40, 0.0], [w * 0.62, 0.0], [w * 0.62, h], [w * 0.40, h]], [[0.0, 0.0, 0.03, 0.80], [0.0, 0.0, 0.03, 0.0], [0.0, 0.0, 0.03, 0.0], [0.0, 0.0, 0.03, 0.85]]);
    ui.header("TUNING", &tn.car, None);
    let x0 = 90.0 * u;
    let pw = 640.0 * u;
    let top = 196.0 * u;
    let rh = 58.0 * u;
    let steps = tn.steps.max(1);
    let notches = 2 * steps as usize + 1;
    // slider area inside each row
    let (sx0, sx1) = (x0 + 290.0 * u, x0 + pw - 58.0 * u);
    let mut sel_y = top;
    for (i, row) in tn.rows.iter().enumerate() {
        let y = top + i as f32 * rh;
        let id = Hit::Tune(i as u8);
        ui.hit(x0, y, pw, rh - 8.0 * u, id);
        let (la, ra) = (Hit::TuneArrow(i as u8, false), Hit::TuneArrow(i as u8, true));
        ui.hit(sx0 - 44.0 * u, y, 40.0 * u, rh - 8.0 * u, la);
        ui.hit(sx1 + 4.0 * u, y, 44.0 * u, rh - 8.0 * u, ra);
        let hv = ui.ease(id, ui.hovered(id), 14.0);
        let hl = ui.ease(la, ui.hovered(la), 18.0);
        let hr = ui.ease(ra, ui.hovered(ra), 18.0);
        let on = ui.ease(Hit::Tune(100 + i as u8), i == tn.sel, 12.0);
        // the knob glides between notches
        let shown = {
            let k = 1.0 - (-ui.dt * 18.0).exp();
            let v = ui.anim.entry(Hit::TuneArrow(100 + i as u8, false)).or_insert(row.value as f32);
            *v += (row.value as f32 - *v) * k;
            *v
        };
        if i == tn.sel {
            sel_y = y + (rh - 8.0 * u) * 0.5;
        }
        let b = &mut *ui.b;
        let rh2 = rh - 8.0 * u;
        b.rrect_g(x0, y, pw, rh2, 6.0 * u, [1.0, 1.0, 1.0, 0.06 + 0.05 * hv], [1.0, 1.0, 1.0, 0.025 + 0.04 * hv]);
        if on > 0.01 {
            // a lit stripe on the left and a faint wash across
            b.rect(x0, y, 5.0 * u, rh2, alpha(ACC, on));
            b.quad([[x0, y], [x0 + pw, y], [x0 + pw, y + rh2], [x0, y + rh2]], [alpha(ACC, 0.22 * on), alpha(ORANGE, 0.0), alpha(ORANGE, 0.0), alpha(ACC, 0.22 * on)]);
        }
        let cy = y + rh2 * 0.5;
        st(b, x0 + 22.0 * u, cy - 7.0 * u, 18.0 * u, &row.name, mix(DIM, TEXT, on.max(hv)), Align::Left, false, 0.08, u);
        let vt = if row.value == 0 { "STOCK".to_string() } else { format!("{:+}", row.value) };
        st(b, x0 + 22.0 * u, cy + 13.0 * u, 14.0 * u, &vt, if row.value == 0 { DIM } else { ACC }, Align::Left, true, 0.0, u);
        // track with notches, the centre one taller
        let ty = cy - 4.0 * u;
        b.rrect(sx0, ty - 3.0 * u, sx1 - sx0, 6.0 * u, 3.0 * u, [1.0, 1.0, 1.0, 0.12]);
        let xat = |v: f32| sx0 + (sx1 - sx0) * (v + steps as f32) / (2.0 * steps as f32);
        // fill from the centre to the value
        let (a, bx) = (xat(0.0), xat(shown));
        if (bx - a).abs() > 0.5 {
            let (l, r) = (a.min(bx), a.max(bx));
            b.rrect_g(l, ty - 3.0 * u, r - l, 6.0 * u, 3.0 * u, ACC, ORANGE);
        }
        for q in 0..notches {
            let nx = xat(q as f32 - steps as f32);
            let tall = if q == steps as usize { 9.0 } else { 4.0 } * u;
            b.rect(nx - 1.0 * u, ty + 6.0 * u, 2.0 * u, tall, [1.0, 1.0, 1.0, 0.22 + 0.2 * on]);
        }
        let kr = (8.0 + 2.0 * on) * u;
        b.disc(bx, ty + 2.0 * u, kr, [0.0, 0.0, 0.0, 0.35]);
        b.disc_g(bx, ty, kr, WHITE, mix([0.75, 0.78, 0.84, 1.0], ACC, on));
        // ends: what each way does
        st(b, sx0, cy + 19.0 * u, 12.0 * u, &row.low.to_uppercase(), alpha(DIM, 0.6 + 0.4 * on), Align::Left, false, 0.08, u);
        st(b, sx1, cy + 19.0 * u, 12.0 * u, &row.high.to_uppercase(), alpha(DIM, 0.6 + 0.4 * on), Align::Right, false, 0.08, u);
        // arrows
        for (ax, dir, hh) in [(sx0 - 24.0 * u, -1.0f32, hl), (sx1 + 26.0 * u, 1.0, hr)] {
            let sz = (7.0 + 2.0 * hh) * u;
            let c = mix(alpha(TEXT, 0.35 + 0.5 * on), ACC, hh);
            b.tri([[ax - sz * 0.6 * dir, ty - sz], [ax + sz * 0.8 * dir, ty], [ax - sz * 0.6 * dir, ty + sz]], [c; 3]);
        }
    }
    // help for the chosen setting
    let y = top + tn.rows.len() as f32 * rh + 14.0 * u;
    if let Some(row) = tn.rows.get(tn.sel) {
        let b = &mut *ui.b;
        b.rrect(x0, y, pw, 92.0 * u, 6.0 * u, [0.0, 0.0, 0.0, 0.35]);
        b.rect(x0, y, 4.0 * u, 92.0 * u, ACC);
        for (k, line) in row.help.lines().enumerate() {
            st(b, x0 + 22.0 * u, y + 28.0 * u + k as f32 * 30.0 * u, 19.0 * u, line, TEXT, Align::Left, false, 0.0, u);
        }
    }

    // leader line from the chosen row out to that part of the car
    if let Some(p) = tn.anchor {
        // the line's start slides between rows and its end follows the turning car
        let k = 1.0 - (-ui.dt * 14.0).exp();
        let mut glide = |id: Hit, target: f32| {
            let v = ui.anim.entry(id).or_insert(target);
            *v += (target - *v) * k;
            *v
        };
        let ry = glide(Hit::Tune(250), sel_y);
        let px = glide(Hit::Tune(251), p[0]);
        let py = glide(Hit::Tune(252), p[1]);
        // redraw the line from nothing whenever the choice changes
        let grow = ui.ease(Hit::Tune(150 + tn.sel as u8), true, 9.0);
        for i in 0..tn.rows.len() {
            if i != tn.sel {
                ui.anim.insert(Hit::Tune(150 + i as u8), 0.0);
            }
        }
        let b = &mut *ui.b;
        let start = [x0 + pw + 6.0 * u, ry];
        let elbow = [x0 + pw + 60.0 * u, ry];
        let end = [px, py];
        let l1 = elbow[0] - start[0];
        let l2 = ((end[0] - elbow[0]).powi(2) + (end[1] - elbow[1]).powi(2)).sqrt();
        let total = (l1 + l2).max(1.0);
        let d = grow * total;
        let lc = alpha(ACC, 0.9);
        let shadow = [0.0, 0.0, 0.0, 0.45];
        let seg = |b: &mut HudBuilder, a: [f32; 2], z: [f32; 2], f: f32| {
            let m = [a[0] + (z[0] - a[0]) * f, a[1] + (z[1] - a[1]) * f];
            b.stroke([a[0] + 1.5 * u, a[1] + 1.5 * u], [m[0] + 1.5 * u, m[1] + 1.5 * u], 3.5 * u, 3.5 * u, shadow);
            b.stroke(a, m, 2.5 * u, 2.5 * u, lc);
        };
        b.disc(start[0], start[1], 4.0 * u, ACC);
        seg(b, start, elbow, (d / l1.max(1.0)).min(1.0));
        if d > l1 {
            seg(b, elbow, end, ((d - l1) / l2.max(1.0)).min(1.0));
        }
        if grow > 0.97 {
            // a pulsing target on the part
            let pulse = (t * 2.2).fract();
            b.ring(px, py, (8.0 + 22.0 * pulse) * u, (10.0 + 22.0 * pulse) * u, alpha(ACC, 0.8 * (1.0 - pulse)));
            b.ring(px, py, 9.0 * u, 12.0 * u, ACC);
            b.disc(px, py, 4.5 * u, WHITE);
            // the setting's name beside it
            if let Some(row) = tn.rows.get(tn.sel) {
                let tw = b.text_width_b(&row.name, 18.0 * u, false, 0.08);
                let right = px > elbow[0] + 40.0 * u && px + 40.0 * u + tw < w;
                let tx = if right { px + 22.0 * u } else { px - 22.0 * u };
                let bx = if right { tx - 8.0 * u } else { tx - tw - 8.0 * u };
                b.rrect(bx, py - 30.0 * u, tw + 16.0 * u, 30.0 * u, 4.0 * u, [0.0, 0.0, 0.03, 0.75]);
                st(b, tx, py - 15.0 * u, 18.0 * u, &row.name, TEXT, if right { Align::Left } else { Align::Right }, false, 0.08, u);
            }
        }
    }
    ui.hints(h - 60.0 * u, &[("W S", "Setting", None), ("A D", "Adjust", None), ("R", "Stock", None), ("Esc", "Done", Some(Hit::Back))]);
}

fn section(b: &mut HudBuilder, x: f32, y: f32, label: &str, focus: bool, u: f32) {
    let c = if focus { ACC } else { DIM };
    b.rect(x, y - 9.0 * u, 4.0 * u, 18.0 * u, c);
    st(b, x + 14.0 * u, y, 18.0 * u, label, c, Align::Left, false, 0.08, u);
}

// =====================================================================================
// Pause / settings list
// =====================================================================================

pub(super) fn menu_list(ui: &mut Ui, menu: &MenuHud, car: &str, tab: Option<usize>) {
    let (w, h, u) = (ui.w, ui.h, ui.u);
    ui.backdrop(1.0);
    let lx = 90.0 * u;
    let top;
    if tab.is_some() {
        ui.header("SETTINGS", "Graphics, HUD, sound", tab);
        top = 220.0 * u;
    } else {
        let b = &mut *ui.b;
        para(b, lx, 70.0 * u, 8.0 * u, 118.0 * u, 0.0, ACC, ORANGE);
        it(b, lx + 30.0 * u, 100.0 * u, 76.0 * u, &menu.title, TEXT, Align::Left, false, u);
        st(b, lx + 32.0 * u, 156.0 * u, 24.0 * u, car, ACC, Align::Left, false, 0.08, u);
        top = 245.0 * u;
    }
    let row_h = ((h - top - 130.0 * u) / menu.rows.len().max(1) as f32).min(54.0 * u);
    let rw = 660.0 * u;
    let mut y = top;
    for (i, row) in menu.rows.iter().enumerate() {
        let id = Hit::Row(i as u8);
        ui.hit(lx, y - row_h * 0.5, rw, row_h, id);
        let on = ui.ease(id, i == menu.sel, 16.0);
        let hv = ui.ease(Hit::Row(100 + i as u8), ui.hovered(id) && i != menu.sel, 16.0);
        let b = &mut *ui.b;
        if hv > 0.01 {
            para(b, lx, y - row_h * 0.5 + 3.0 * u, rw, row_h - 6.0 * u, 16.0 * u, [1.0, 1.0, 1.0, 0.10 * hv], [1.0, 1.0, 1.0, 0.04 * hv]);
        }
        if on > 0.01 {
            // the highlight wipes in from the left
            let ww = rw * (0.25 + 0.75 * on);
            b.quad([[lx + 16.0 * u, y - row_h * 0.5 + 3.0 * u], [lx + ww + 16.0 * u, y - row_h * 0.5 + 3.0 * u], [lx + ww, y + row_h * 0.5 - 3.0 * u], [lx, y + row_h * 0.5 - 3.0 * u]], [alpha(ACC, on), alpha(ORANGE, on), alpha(ORANGE, on), alpha(ACC, on)]);
        }
        let tc = mix(TEXT, DARK, on);
        let vc = mix(ACC, DARK, on);
        let px = (28.0 * u).min(row_h * 0.52);
        b.slant = 0.21;
        b.text(lx + 32.0 * u + 6.0 * u * on, y, px, &row.label, tc, Align::Left, false, 0.08);
        b.slant = 0.0;
        if !row.value.is_empty() {
            let vx = lx + rw - 24.0 * u;
            if row.adjust {
                // arrows either side of the value, clickable
                let vw = b.text_width_b(&row.value, px * 0.9, false, 0.08);
                let rx0 = vx - 26.0 * u;
                let lx0 = vx - 30.0 * u - vw - 40.0 * u;
                b.text(vx - 30.0 * u, y, px * 0.9, &row.value, vc, Align::Right, false, 0.08);
                let ar = (on.max(hv)).max(0.35);
                let al = Hit::Arrow(i as u8, false);
                let ar_id = Hit::Arrow(i as u8, true);
                let hl = ui.ease(al, ui.hovered(al), 18.0);
                let hr = ui.ease(ar_id, ui.hovered(ar_id), 18.0);
                let b = &mut *ui.b;
                for (ax, dir, hh) in [(lx0, -1.0f32, hl), (rx0, 1.0, hr)] {
                    let c = alpha(mix(vc, if on > 0.5 { WHITE } else { ACC }, hh), ar);
                    let s = 7.0 * u * (1.0 + 0.3 * hh);
                    let cx = ax + 12.0 * u;
                    b.tri([[cx - s * 0.6 * dir, y - s], [cx + s * 0.8 * dir, y], [cx - s * 0.6 * dir, y + s]], [c; 3]);
                }
                ui.hit(lx0 - 4.0 * u, y - row_h * 0.5, 32.0 * u, row_h, al);
                ui.hit(rx0 - 4.0 * u, y - row_h * 0.5, 32.0 * u, row_h, ar_id);
            } else {
                b.text(vx, y, px * 0.9, &row.value, vc, Align::Right, false, 0.08);
            }
        }
        y += row_h;
    }
    // description of the highlighted row
    if let Some(p) = menu.rows.get(menu.sel).and_then(|r| r.panel.as_ref()) {
        update_panel(ui, p, w - 560.0 * u, top + 5.0 * u, row_h);
    } else if let Some(row) = menu.rows.get(menu.sel) {
        let b = &mut *ui.b;
        let dx = w - 560.0 * u;
        let dy = top + 5.0 * u;
        b.rrect_g(dx - 10.0 * u, dy - 40.0 * u, 470.0 * u, 230.0 * u, 8.0 * u, [0.06, 0.07, 0.10, 0.70], [0.02, 0.02, 0.04, 0.70]);
        para(b, dx, dy - row_h * 0.5, 4.0 * u, 120.0 * u, 0.0, ACC, ORANGE);
        st(b, dx + 26.0 * u, dy - 12.0 * u, 30.0 * u, &row.label.to_uppercase(), TEXT, Align::Left, false, 0.08, u);
        let mut ly = dy + 28.0 * u;
        for line in row.desc.split('\n') {
            st(b, dx + 26.0 * u, ly, 21.0 * u, line, [0.82, 0.86, 0.93, 1.0], Align::Left, false, 0.0, u);
            ly += 30.0 * u;
        }
    }
    let back = if menu.title == "PAUSED" { "Resume" } else { "Back" };
    ui.hints(h - 60.0 * u, &[("W S", "Select", None), ("A D", "Change", None), ("Enter", "Confirm", Some(Hit::Confirm)), ("Esc", back, Some(Hit::Back))]);
}

/// Words broken into lines no wider than `max` at `px`.
fn wrap_text(b: &mut HudBuilder, s: &str, px: f32, max: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let next = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if !cur.is_empty() && b.text_width_b(&next, px, false, 0.0) > max {
            lines.push(std::mem::replace(&mut cur, word.to_string()));
        } else {
            cur = next;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Settings > Updates, drawn where the other rows show their description.
fn update_panel(ui: &mut Ui, p: &UpdatePanel, dx: f32, dy: f32, row_h: f32) {
    let (u, t) = (ui.u, ui.t);
    let bw = 470.0 * u;
    let (x0, y0) = (dx - 10.0 * u, dy - 40.0 * u);
    let inner = bw - 62.0 * u;
    // lay the notes out first: the box grows to fit them
    let mut lines: Vec<String> = Vec::new();
    for n in &p.notes {
        let wrapped = wrap_text(ui.b, n, 20.0 * u, inner - 22.0 * u);
        for (k, l) in wrapped.into_iter().enumerate() {
            lines.push(if k == 0 { format!("\u{2022} {l}") } else { format!("   {l}") });
        }
    }
    const MAX_LINES: usize = 9;
    if lines.len() > MAX_LINES {
        lines.truncate(MAX_LINES - 1);
        lines.push("   ...".into());
    }
    let notes_y = dy + 214.0 * u;
    let notes_h = if p.notes_title.is_empty() { 0.0 } else { 40.0 * u + lines.len() as f32 * 28.0 * u };
    let btn_y = if notes_h > 0.0 { notes_y + notes_h + 30.0 * u } else { dy + 196.0 * u };
    let bh = btn_y + 46.0 * u - y0;
    let b = &mut *ui.b;
    b.rrect_g(x0, y0, bw, bh, 8.0 * u, [0.06, 0.07, 0.10, 0.78], [0.02, 0.02, 0.04, 0.78]);
    para(b, dx, dy - row_h * 0.5, 4.0 * u, 120.0 * u, 0.0, ACC, ORANGE);
    st(b, dx + 26.0 * u, dy - 12.0 * u, 30.0 * u, "UPDATES", TEXT, Align::Left, false, 0.08, u);
    st(b, dx + 26.0 * u, dy + 30.0 * u, 17.0 * u, "YOU HAVE", DIM, Align::Left, false, 0.08, u);
    it(b, dx + 26.0 * u, dy + 70.0 * u, 44.0 * u, &p.version, TEXT, Align::Left, false, u);
    // status, with a spinner while something is happening
    let tone = match p.tone {
        1 => [0.45, 0.92, 0.52, 1.0],
        2 => ACC,
        3 => [1.0, 0.42, 0.36, 1.0],
        _ => [0.82, 0.86, 0.93, 1.0],
    };
    let (sx, sy) = (dx + 36.0 * u, dy + 122.0 * u);
    if p.busy {
        b.ring(sx, sy, 7.0 * u, 10.0 * u, [1.0, 1.0, 1.0, 0.15]);
        let a0 = t * 6.0;
        b.arc_fn(sx, sy, 7.0 * u, 10.0 * u, a0, a0 + 2.2, &|f| alpha(tone, f));
    } else {
        b.disc(sx, sy, 10.0 * u, alpha(tone, 0.25));
        b.disc(sx, sy, 6.0 * u, tone);
    }
    st(b, dx + 58.0 * u, sy, 23.0 * u, &p.status, tone, Align::Left, false, 0.08, u);
    if !p.when.is_empty() {
        st(b, dx + 58.0 * u, sy + 32.0 * u, 18.0 * u, &p.when, DIM, Align::Left, false, 0.0, u);
    }
    if !p.notes_title.is_empty() {
        b.rect(dx + 26.0 * u, notes_y - 34.0 * u, inner, 1.0 * u.max(1.0), [1.0, 1.0, 1.0, 0.10]);
        st(b, dx + 26.0 * u, notes_y, 18.0 * u, &p.notes_title, ACC, Align::Left, false, 0.08, u);
        let mut ly = notes_y + 36.0 * u;
        for l in &lines {
            st(b, dx + 26.0 * u, ly, 20.0 * u, l, [0.82, 0.86, 0.93, 1.0], Align::Left, false, 0.0, u);
            ly += 28.0 * u;
        }
    }
    // the button: check now, download, or restart into the new build
    if !p.action.is_empty() {
        let id = Hit::Update;
        let kw = b.text_width_b("Enter", 20.0 * u, false, 0.08) + 26.0 * u;
        let aw = b.text_width_b(&p.action, 21.0 * u, false, 0.08);
        let (bx, bw2) = (dx + 20.0 * u, kw + aw + 30.0 * u);
        ui.hit(bx, btn_y - 22.0 * u, bw2, 44.0 * u, id);
        let hv = ui.ease(id, ui.hovered(id), 16.0);
        let b = &mut *ui.b;
        if hv > 0.01 {
            b.rrect(bx, btn_y - 22.0 * u, bw2, 44.0 * u, 8.0 * u, [1.0, 1.0, 1.0, 0.12 * hv]);
        }
        b.rrect_g(bx + 6.0 * u, btn_y - 17.0 * u, kw, 34.0 * u, 6.0 * u, ACC, ORANGE);
        b.text(bx + 6.0 * u + kw * 0.5, btn_y, 20.0 * u, "Enter", DARK, Align::Center, false, 0.08);
        b.text(bx + 18.0 * u + kw, btn_y, 21.0 * u, &p.action, TEXT, Align::Left, false, 0.08);
    }
}

// =====================================================================================
// Update card and controls sheet
// =====================================================================================

pub(super) fn update_card(ui: &mut Ui, n: &UpdateNote) {
    let (w, u, t) = (ui.w, ui.u, ui.t);
    let cw = 520.0 * u;
    let chh = if n.key.is_empty() { 96.0 } else { 136.0 } * u;
    let (x, y) = (w - cw - 40.0 * u, 150.0 * u);
    // slides in from the right
    let intro = ui.ease(Hit::Card(250), true, 6.0);
    let x = x + (1.0 - intro) * 80.0 * u;
    let b = &mut *ui.b;
    b.rrect_g(x, y, cw, chh, 6.0 * u, [0.06, 0.07, 0.10, 0.95 * intro], [0.02, 0.02, 0.04, 0.95 * intro]);
    b.quad([[x, y], [x + 8.0 * u, y], [x + 8.0 * u, y + chh], [x, y + chh]], [ACC, ACC, ORANGE, ORANGE]);
    it(b, x + 32.0 * u, y + 34.0 * u, 30.0 * u, &n.headline, TEXT, Align::Left, false, u);
    st(b, x + 34.0 * u, y + 70.0 * u, 20.0 * u, &n.detail, [0.80, 0.85, 0.92, 1.0], Align::Left, false, 0.0, u);
    if n.busy {
        let (sx, sy) = (x + cw - 46.0 * u, y + 40.0 * u);
        b.ring(sx, sy, 14.0 * u, 18.0 * u, [1.0, 1.0, 1.0, 0.15]);
        let a0 = t * 6.0;
        b.arc_fn(sx, sy, 14.0 * u, 18.0 * u, a0, a0 + 2.2, &|f| alpha(ACC, f));
    }
    if !n.key.is_empty() {
        let ky = y + chh - 30.0 * u;
        let kw = b.text_width_b(&n.key, 20.0 * u, false, 0.08) + 26.0 * u;
        let aw = b.text_width_b(&n.action, 21.0 * u, false, 0.08);
        let bx = x + 26.0 * u;
        let id = Hit::Update;
        ui.hit(bx, ky - 22.0 * u, kw + aw + 30.0 * u, 44.0 * u, id);
        let hv = ui.ease(id, ui.hovered(id), 16.0);
        let b = &mut *ui.b;
        if hv > 0.01 {
            b.rrect(bx, ky - 22.0 * u, kw + aw + 30.0 * u, 44.0 * u, 8.0 * u, [1.0, 1.0, 1.0, 0.12 * hv]);
        }
        b.rrect_g(bx + 6.0 * u, ky - 17.0 * u, kw, 34.0 * u, 6.0 * u, ACC, ORANGE);
        b.text(bx + 6.0 * u + kw * 0.5, ky, 20.0 * u, &n.key, DARK, Align::Center, false, 0.08);
        b.text(bx + 18.0 * u + kw, ky, 21.0 * u, &n.action, TEXT, Align::Left, false, 0.08);
    }
}

pub(super) fn controls(ui: &mut Ui, list: &[(String, String)], car: &str) {
    let (w, h, u) = (ui.w, ui.h, ui.u);
    ui.hits.clear();
    ui.hit(0.0, 0.0, w, h, Hit::Back);
    ui.backdrop(1.1);
    let b = &mut *ui.b;
    let lx = 90.0 * u;
    para(b, lx, 70.0 * u, 8.0 * u, 118.0 * u, 0.0, ACC, ORANGE);
    it(b, lx + 30.0 * u, 100.0 * u, 76.0 * u, "CONTROLS", TEXT, Align::Left, false, u);
    st(b, lx + 32.0 * u, 156.0 * u, 24.0 * u, car, ACC, Align::Left, false, 0.08, u);
    let row_h = ((h - 400.0 * u) / list.len().max(1) as f32).min(54.0 * u);
    let mut y = 250.0 * u;
    let dx = lx + 360.0 * u;
    for (k, d) in list.iter() {
        let kw = b.text_width_b(k, 22.0 * u, false, 0.08) + 28.0 * u;
        b.rrect_g(lx, y - 19.0 * u, kw, 38.0 * u, 7.0 * u, [1.0, 1.0, 1.0, 0.95], [0.80, 0.82, 0.86, 0.95]);
        b.text(lx + kw * 0.5, y, 22.0 * u, k, DARK, Align::Center, false, 0.08);
        b.text(dx, y, 25.0 * u, d, TEXT, Align::Left, false, 0.0);
        y += row_h;
    }
    st(b, lx, h - 70.0 * u, 22.0 * u, "Press F1, Esc or click to close", ACC, Align::Left, false, 0.08, u);
}

// =====================================================================================
// Now playing (Spotify or any music app)
// =====================================================================================

/// What the music card shows.
pub struct MusicHud {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub spotify: bool,
    /// seconds in, and the track length (0 if unknown)
    pub pos: f32,
    pub len: f32,
    /// how far the card is shown, 0..1 (a toast while driving fades in and out)
    pub show: f32,
    /// the menu version, with play / pause / skip buttons; otherwise a small toast
    pub full: bool,
}

const SPOTIFY_GREEN: Col = [0.12, 0.84, 0.38, 1.0];

/// Cuts `s` down with an ellipsis until it fits in `max` pixels.
fn fit(b: &HudBuilder, s: &str, px: f32, bold: f32, max: f32) -> String {
    if b.text_width_b(s, px, false, bold) <= max {
        return s.to_string();
    }
    let mut cs: Vec<char> = s.chars().collect();
    while !cs.is_empty() {
        cs.pop();
        let t = format!("{}…", cs.iter().collect::<String>().trim_end());
        if b.text_width_b(&t, px, false, bold) <= max {
            return t;
        }
    }
    String::new()
}

pub(super) fn music(ui: &mut Ui, m: &MusicHud) {
    let (w, h, u) = (ui.w, ui.h, ui.u);
    let a = m.show.clamp(0.0, 1.0);
    if a < 0.01 {
        return;
    }
    let e = 1.0 - (1.0 - a).powi(3);
    // menus: a strip on the key-hint line, bottom right; driving: a toast top right
    let (cw, chh) = if m.full { (540.0 * u, 70.0 * u) } else { (380.0 * u, 70.0 * u) };
    let (x, y) = if m.full { (w - 90.0 * u - cw, h - 60.0 * u - chh * 0.5) } else { (w - 28.0 * u - cw, 74.0 * u) };
    let x = x + (1.0 - e) * 60.0 * u;
    // equaliser bars bounce while it plays and settle when paused
    let lively = ui.ease(Hit::Media(100), m.playing, 5.0);
    let ph = ui.clock(Hit::Media(101), 1.0);
    let b = &mut *ui.b;
    b.rrect(x + 6.0 * u, y + 10.0 * u, cw, chh, 8.0 * u, [0.0, 0.0, 0.0, 0.25 * e]);
    b.rrect_g(x, y, cw, chh, 8.0 * u, [0.07, 0.08, 0.11, 0.92 * e], [0.02, 0.025, 0.04, 0.92 * e]);
    b.rrect_ring(x, y, cw, chh, 8.0 * u, 1.2 * u, [1.0, 1.0, 1.0, 0.10 * e]);
    let accent = if m.spotify { SPOTIFY_GREEN } else { ACC };
    // progress along the bottom edge
    if m.len > 0.0 {
        let f = (m.pos / m.len).clamp(0.0, 1.0);
        let (px, py, pw) = (x + 10.0 * u, y + chh - 5.0 * u, cw - 20.0 * u);
        b.rect(px, py, pw, 2.0 * u, [1.0, 1.0, 1.0, 0.12 * e]);
        b.rect(px, py, pw * f, 2.0 * u, alpha(accent, e));
    }
    // badge: a disc with three bars
    let r = 21.0 * u;
    let (bx, by) = (x + 16.0 * u + r, y + chh * 0.5 - 2.0 * u);
    b.disc(bx, by, r, alpha(accent, e));
    for k in 0..3 {
        let fk = k as f32;
        let bounce = 0.5 + 0.5 * (ph * (7.0 + fk * 2.3) + fk * 1.9).sin();
        let bh = r * (0.35 + 0.65 * (0.4 + 0.6 * bounce * lively) * (1.0 - 0.25 * (fk - 1.0).abs()));
        let bw = r * 0.22;
        let bxk = bx + (fk - 1.0) * r * 0.38 - bw * 0.5;
        b.rrect(bxk, by + r * 0.42 - bh, bw, bh, bw * 0.4, alpha(DARK, e));
    }
    let br = 18.0 * u;
    let buttons_w = if m.full { 3.0 * br * 2.0 + 2.0 * 6.0 * u + 16.0 * u } else { 0.0 };
    let tx = bx + r + 14.0 * u;
    let tmax = x + cw - 16.0 * u - buttons_w - tx;
    let label = if !m.playing { "PAUSED" } else if m.spotify { "SPOTIFY" } else { "NOW PLAYING" };
    let ty = by - 16.0 * u;
    st(b, tx, ty, 12.0 * u, label, alpha(accent, e), Align::Left, false, 0.08, u);
    if m.len > 0.0 {
        let mmss = |t: f32| format!("{}:{:02}", t.max(0.0) as u32 / 60, t.max(0.0) as u32 % 60);
        let tl = format!("{} / {}", mmss(m.pos), mmss(m.len));
        b.text(tx + tmax, ty, 12.0 * u, &tl, alpha(DIM, e), Align::Right, true, 0.0);
    }
    let title = fit(b, &m.title, 20.0 * u, 0.08, tmax);
    b.text(tx, ty + 19.0 * u, 20.0 * u, &title, alpha(TEXT, e), Align::Left, false, 0.08);
    let artist = fit(b, &m.artist, 15.0 * u, 0.0, tmax);
    b.text(tx, ty + 38.0 * u, 15.0 * u, &artist, alpha(DIM, e), Align::Left, false, 0.0);
    if !m.full {
        return;
    }
    // previous, play / pause, next
    for k in 0..3u8 {
        let id = Hit::Media(k);
        let cx = x + cw - 16.0 * u - br - (2 - k) as f32 * (br * 2.0 + 6.0 * u);
        let cy = by;
        ui.hit(cx - br, cy - br, br * 2.0, br * 2.0, id);
        let hv = ui.ease(id, ui.hovered(id), 16.0);
        let b = &mut *ui.b;
        let main = k == 1;
        let rr = br * (1.0 + 0.08 * hv);
        if main {
            b.disc(cx, cy, rr, alpha(mix(TEXT, accent, hv), e));
        } else if hv > 0.01 {
            b.disc(cx, cy, rr, [1.0, 1.0, 1.0, 0.12 * hv * e]);
        }
        let ic = if main { alpha(DARK, e) } else { alpha(mix(TEXT, accent, hv), e) };
        let s = br * 0.42;
        match k {
            1 if m.playing => {
                b.rect(cx - s * 0.75, cy - s, s * 0.5, s * 2.0, ic);
                b.rect(cx + s * 0.25, cy - s, s * 0.5, s * 2.0, ic);
            }
            1 => b.tri([[cx - s * 0.6, cy - s], [cx + s, cy], [cx - s * 0.6, cy + s]], [ic; 3]),
            _ => {
                let d = if k == 2 { 1.0 } else { -1.0 };
                b.tri([[cx - s * 0.8 * d, cy - s * 0.85], [cx + s * 0.45 * d, cy], [cx - s * 0.8 * d, cy + s * 0.85]], [ic; 3]);
                b.rect(cx + s * 0.45 * d - s * 0.15 * (1.0 - d), cy - s * 0.85, s * 0.3, s * 1.7, ic);
            }
        }
    }
}
