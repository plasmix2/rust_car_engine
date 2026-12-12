//! The full-screen stage map (M): painted terrain, rivers, the road coloured by surface, bridges,
//! jumps, corners, trees when zoomed in, your trail, the ghost and other players, the waypoint and
//! the route to it, plus a legend, scale bar, compass and clickable buttons.
use super::*;
use crate::map::{self, MapData};
use glam::Vec2;
use std::sync::Arc;

/// What the map needs this frame.
pub struct MapFrame {
    pub data: Arc<MapData>,
    pub center: [f32; 2],
    pub zoom: f32,
    pub anim: f32,
    pub follow: bool,
    pub hover: Option<usize>,
    pub mouse: Option<[f32; 2]>,
    pub waypoint: Option<usize>,
    /// route to the waypoint: (steps, direction)
    pub route: Option<(usize, i32)>,
    pub car: [f32; 2],
    pub fwd: [f32; 2],
    pub car_idx: usize,
    pub ghost: Option<[f32; 2]>,
    pub others: Vec<[f32; 2]>,
    pub trail: Vec<[f32; 2]>,
    pub free: bool,
    pub lap: u32,
    pub time: f32,
    pub best: Option<f32>,
    pub progress: f32,
}

const ROUTE: Col = [0.25, 0.70, 1.0, 1.0];
const PANEL_TOP: Col = [0.07, 0.08, 0.11, 0.86];
const PANEL_BOT: Col = [0.02, 0.025, 0.04, 0.86];

pub fn surf_col(s: u8) -> Col {
    match s {
        map::MS_TARMAC => [0.27, 0.28, 0.31, 1.0],
        map::MS_MUD => [0.47, 0.31, 0.15, 1.0],
        map::MS_SNOW => [0.93, 0.96, 1.0, 1.0],
        _ => [0.90, 0.77, 0.52, 1.0],
    }
}
fn surf_name(s: u8) -> &'static str {
    match s {
        map::MS_TARMAC => "TARMAC",
        map::MS_MUD => "MUD",
        map::MS_SNOW => "SNOW",
        _ => "GRAVEL",
    }
}
fn sev_col(sev: u8) -> Col {
    match sev {
        1 | 2 => RED,
        3 => AMBER,
        4 => [0.95, 0.90, 0.30, 1.0],
        _ => GREEN,
    }
}

/// Cheap filled polygon disc (for many small things like trees).
fn blob(b: &mut HudBuilder, cx: f32, cy: f32, r: f32, sides: usize, c: Col) {
    let step = std::f32::consts::TAU / sides as f32;
    for i in 0..sides {
        let (a0, a1) = (i as f32 * step, (i + 1) as f32 * step);
        b.tri([[cx, cy], [cx + r * a0.cos(), cy + r * a0.sin()], [cx + r * a1.cos(), cy + r * a1.sin()]], [c; 3]);
    }
}

/// A stroke stretched a little past both ends so a chain of them joins without gaps.
fn seg(b: &mut HudBuilder, a: Vec2, c: Vec2, wd: f32, col: Col) {
    let d = c - a;
    let l = d.length();
    if l < 1e-3 {
        return;
    }
    let e = d / l * (wd * 0.5).min(l);
    b.stroke((a - e * 0.5).into(), (c + e * 0.5).into(), wd, wd, col);
}

/// A small round button with a symbol, registered as a hit box.
fn button(b: &mut HudBuilder, hits: &mut Vec<([f32; 4], Hit)>, hover: Option<Hit>, x: f32, y: f32, s: f32, id: u8, label: &str, u: f32) {
    let hit = Hit::Map(id);
    let on = hover == Some(hit);
    b.rrect_g(x, y, s, s, 10.0 * u, if on { [0.20, 0.22, 0.28, 0.95] } else { PANEL_TOP }, PANEL_BOT);
    b.rrect_ring(x, y, s, s, 10.0 * u, 1.2 * u, if on { alpha(ACC, 0.9) } else { [1.0, 1.0, 1.0, 0.14] });
    b.text(x + s * 0.5, y + s * 0.5, s * 0.46, label, if on { ACC } else { TEXT }, Align::Center, false, 0.08);
    hits.push(([x, y, s, s], hit));
}

/// A key cap and what it does, for the hint bar. Returns the width used.
fn hint(b: &mut HudBuilder, x: f32, y: f32, key: &str, what: &str, u: f32) -> f32 {
    let px = 15.0 * u;
    let kw = b.text_width_b(key, px, false, 0.08) + 16.0 * u;
    b.rrect(x, y - 13.0 * u, kw, 26.0 * u, 6.0 * u, [1.0, 1.0, 1.0, 0.14]);
    b.text(x + kw * 0.5, y, px, key, TEXT, Align::Center, false, 0.08);
    let ww = b.text_width(what, px, false);
    b.text(x + kw + 8.0 * u, y, px, what, DIM, Align::Left, false, 0.0);
    kw + 8.0 * u + ww + 22.0 * u
}

pub fn draw(b: &mut HudBuilder, hits: &mut Vec<([f32; 4], Hit)>, hover: Option<Hit>, f: &MapFrame, w: f32, h: f32, t: f32) {
    let u = (h / 1080.0).max(0.5);
    let d = &*f.data;
    let z = f.zoom.max(1e-4);
    let fade = f.anim.clamp(0.0, 1.0);
    let ctr = Vec2::from(f.center);
    let half = Vec2::new(w, h) * 0.5;
    let sp = |p: [f32; 2]| -> Vec2 { half + (Vec2::from(p) - ctr) * z };
    let view_lo = ctr - half / z;
    let view_hi = ctr + half / z;
    let visible = |p: Vec2, pad: f32| p.x > -pad && p.y > -pad && p.x < w + pad && p.y < h + pad;
    let fa = |c: Col| alpha(c, fade);

    // ---------------- ground ----------------
    b.rect(0.0, 0.0, w, h, fa(if d.sea { [0.09, 0.24, 0.43, 1.0] } else { [0.035, 0.045, 0.06, 1.0] }));
    {
        let gn = map::GRID + 1;
        // coarser cells when zoomed out, so a cell is never much under 7 px
        let mut stride = 1usize;
        while d.cell * stride as f32 * z < 7.0 && stride < 16 {
            stride *= 2;
        }
        let ix = |x: f32| ((x + crate::world::HALF_EXTENT) / d.cell).floor() as isize;
        let (i0, i1) = ((ix(view_lo.x) - 1).max(0) as usize, (ix(view_hi.x) + 2).clamp(0, map::GRID as isize) as usize);
        let (j0, j1) = ((ix(view_lo.y) - 1).max(0) as usize, (ix(view_hi.y) + 2).clamp(0, map::GRID as isize) as usize);
        let (i0, j0) = (i0 / stride * stride, j0 / stride * stride);
        let p = |i: usize, j: usize| -> [f32; 2] {
            let s = half + (Vec2::new(-crate::world::HALF_EXTENT + i as f32 * d.cell, -crate::world::HALF_EXTENT + j as f32 * d.cell) - ctr) * z;
            [s.x, s.y]
        };
        let col = |i: usize, j: usize| fa(d.colors[j.min(gn - 1) * gn + i.min(gn - 1)]);
        let mut j = j0;
        while j < j1 {
            let jn = (j + stride).min(map::GRID);
            let mut i = i0;
            while i < i1 {
                let inn = (i + stride).min(map::GRID);
                b.quad([p(i, j), p(inn, j), p(inn, jn), p(i, jn)], [col(i, j), col(inn, j), col(inn, jn), col(i, jn)]);
                i += stride;
            }
            j += stride;
        }
        // grid every 100 m (250 m when far out)
        let step = if z < 0.9 * u { 250.0 } else { 100.0 };
        let gc = fa([1.0, 1.0, 1.0, 0.07]);
        let mut x = (view_lo.x / step).ceil() * step;
        while x < view_hi.x {
            let s = sp([x, 0.0]).x;
            b.rect(s - 0.5 * u, 0.0, 1.0 * u, h, gc);
            x += step;
        }
        let mut y = (view_lo.y / step).ceil() * step;
        while y < view_hi.y {
            let s = sp([0.0, y]).y;
            b.rect(0.0, s - 0.5 * u, w, 1.0 * u, gc);
            y += step;
        }
    }

    // ---------------- water ----------------
    for run in &d.water {
        for pair in run.windows(2) {
            let (a, c) = (pair[0], pair[1]);
            let q = [sp(a[0]), sp(a[1]), sp(c[1]), sp(c[0])];
            if !q.iter().any(|p| visible(*p, 40.0)) {
                continue;
            }
            let deep = fa([0.16, 0.38, 0.58, 1.0]);
            let shallow = fa([0.30, 0.58, 0.78, 1.0]);
            b.quad(q.map(|v| v.into()), [shallow, shallow, shallow, shallow]);
            let (m0, m1) = ((q[0] + q[1]) * 0.5, (q[3] + q[2]) * 0.5);
            seg(b, m0, m1, ((q[0] - q[1]).length() * 0.45).max(1.0), deep);
        }
    }

    // ---------------- trees, when close enough to see them ----------------
    if z > 3.2 * u {
        let a = ((z / u - 3.2) / 1.5).clamp(0.0, 1.0) * fade;
        // close up: a shadow, the crown and a lit side; further out just the crown
        let rich = z > 6.0 * u;
        let (crown, lit) = if d.snow { ([0.22, 0.34, 0.32, 1.0], [0.80, 0.86, 0.90, 1.0]) } else { ([0.12, 0.30, 0.15, 1.0], [0.25, 0.46, 0.22, 1.0]) };
        let mut drawn = 0;
        for tr in &d.trees {
            let s = sp([tr[0], tr[1]]);
            let r = tr[2] * z;
            if !visible(s, r) {
                continue;
            }
            if rich {
                blob(b, s.x + 0.25 * r, s.y + 0.30 * r, r, 7, [0.0, 0.05, 0.02, 0.35 * a]);
                blob(b, s.x, s.y, r, 7, alpha(crown, a));
                blob(b, s.x - 0.25 * r, s.y - 0.25 * r, r * 0.5, 6, alpha(lit, a));
            } else {
                blob(b, s.x, s.y, r, 6, alpha(mix(crown, lit, 0.25), a));
            }
            drawn += 1;
            if drawn > 4000 {
                break;
            }
        }
    }

    // ---------------- your trail ----------------
    for pair in f.trail.windows(2) {
        if Vec2::from(pair[0]).distance(Vec2::from(pair[1])) > 30.0 {
            continue;
        }
        let (a, c) = (sp(pair[0]), sp(pair[1]));
        if visible(a, 10.0) || visible(c, 10.0) {
            seg(b, a, c, 3.0 * u, fa([1.0, 1.0, 1.0, 0.28]));
        }
    }

    // ---------------- the road ----------------
    let n = d.road.len();
    let road_w = (2.0 * crate::world::ROAD_HALF_WIDTH * z).max(4.5 * u);
    let on_screen: Vec<bool> = (0..n).map(|i| visible(sp(d.road[i]), road_w + 20.0)).collect();
    let pass = |b: &mut HudBuilder, width: f32, col: &dyn Fn(usize) -> Col| {
        for i in 0..n {
            let k = (i + 1) % n;
            if on_screen[i] || on_screen[k] {
                seg(b, sp(d.road[i]), sp(d.road[k]), width, col(i));
            }
        }
    };
    pass(b, road_w + 4.0 * u, &|_| fa([0.05, 0.05, 0.06, 0.85]));
    pass(b, road_w, &|i| fa(surf_col(d.surf[i])));
    // bridges: a deck edge on each side
    for deck in &d.bridges {
        for pair in deck.windows(2) {
            let (a, c) = (sp(pair[0]), sp(pair[1]));
            if !visible(a, 40.0) && !visible(c, 40.0) {
                continue;
            }
            let nrm = (c - a).normalize_or_zero().perp() * (road_w * 0.5 + 2.5 * u);
            let rail = fa([0.36, 0.22, 0.12, 1.0]);
            seg(b, a + nrm, c + nrm, 3.0 * u, rail);
            seg(b, a - nrm, c - nrm, 3.0 * u, rail);
        }
    }
    // hovered stretch
    if let Some(hv) = f.hover {
        for k in 0..10usize {
            let i = (hv + n - 5 + k) % n;
            seg(b, sp(d.road[i]), sp(d.road[(i + 1) % n]), road_w + 6.0 * u, fa([1.0, 1.0, 1.0, 0.35]));
        }
    }

    // ---------------- route to the waypoint ----------------
    if let (Some((steps, dir)), true) = (f.route, n > 1) {
        let mut i = f.car_idx;
        let rw = (road_w * 0.55).max(4.0 * u);
        for _ in 0..steps {
            let k = (i as i32 + dir).rem_euclid(n as i32) as usize;
            if on_screen[i] || on_screen[k] {
                seg(b, sp(d.road[i]), sp(d.road[k]), rw, fa(alpha(ROUTE, 0.85)));
            }
            i = k;
        }
        // chevrons running along it
        let spacing = ((60.0 * u / z) / d.step_len()).max(3.0) as usize;
        let phase = ((t * 1.6).fract() * spacing as f32) as usize;
        let mut s = phase;
        while s < steps {
            let i = (f.car_idx as i32 + dir * s as i32).rem_euclid(n as i32) as usize;
            let k = (i as i32 + dir).rem_euclid(n as i32) as usize;
            let (a, c) = (sp(d.road[i]), sp(d.road[k]));
            if visible(a, 10.0) {
                let fw = (c - a).normalize_or_zero();
                let sd = fw.perp();
                let r = rw * 0.42;
                b.tri([(a + fw * r).into(), (a - fw * r + sd * r).into(), (a - fw * r * 0.3).into()], [fa([1.0, 1.0, 1.0, 0.9]); 3]);
                b.tri([(a + fw * r).into(), (a - fw * r * 0.3).into(), (a - fw * r - sd * r).into()], [fa([1.0, 1.0, 1.0, 0.9]); 3]);
            }
            s += spacing;
        }
    }

    // ---------------- start / finish ----------------
    if n > 3 {
        let i = d.start % n;
        let (a, c) = (sp(d.road[i]), sp(d.road[(i + 1) % n]));
        let fw = (c - a).normalize_or_zero();
        let sd = fw.perp();
        let cw = (road_w + 4.0 * u) / 6.0;
        for row in 0..2 {
            for col in 0..6 {
                let o = a + sd * (col as f32 - 3.0) * cw + fw * (row as f32 - 1.0) * cw;
                let c0 = if (row + col) % 2 == 0 { [0.02, 0.02, 0.02, 1.0] } else { [1.0, 1.0, 1.0, 1.0] };
                b.quad([o.into(), (o + sd * cw).into(), (o + sd * cw + fw * cw).into(), (o + fw * cw).into()], [fa(c0); 4]);
            }
        }
        if visible(a, 0.0) {
            let lx = a + sd * (road_w * 0.5 + 18.0 * u);
            st(b, lx.x, lx.y, 15.0 * u, "START / FINISH", fa(TEXT), Align::Center, false, 0.08, u);
        }
    }

    // ---------------- jumps and corners ----------------
    for &j in &d.jumps {
        let s = sp(d.road[j % n.max(1)]);
        if !visible(s, 20.0) {
            continue;
        }
        let r = 10.0 * u;
        b.disc(s.x, s.y, r + 2.0 * u, fa([0.0, 0.0, 0.0, 0.6]));
        b.disc(s.x, s.y, r, fa(AMBER));
        b.tri([[s.x, s.y - r * 0.6], [s.x + r * 0.6, s.y + r * 0.45], [s.x - r * 0.6, s.y + r * 0.45]], [fa([0.08, 0.06, 0.02, 1.0]); 3]);
    }
    if z > 0.9 * u {
        let more = z > 2.0 * u;
        for &(at, side, sev) in &d.notes {
            if sev > 3 && !more {
                continue;
            }
            let i = at % n.max(1);
            let (a, c) = (sp(d.road[i]), sp(d.road[(i + 2) % n]));
            if !visible(a, 30.0) {
                continue;
            }
            // badge on the outside of the bend
            let out = (c - a).normalize_or_zero().perp() * -side * (road_w * 0.5 + 14.0 * u);
            let p = a + out;
            let r = 10.0 * u;
            b.disc(p.x, p.y, r + 1.5 * u, fa([0.0, 0.0, 0.0, 0.65]));
            b.disc(p.x, p.y, r, fa(sev_col(sev)));
            b.text(p.x, p.y, 13.0 * u, &sev.to_string(), fa([0.05, 0.05, 0.05, 1.0]), Align::Center, true, 0.08);
        }
    }

    // ---------------- ghost, other players, waypoint, car ----------------
    if let Some(g) = f.ghost {
        let s = sp(g);
        b.disc(s.x, s.y, 9.0 * u, fa([1.0, 1.0, 1.0, 0.25]));
        b.ring(s.x, s.y, 7.0 * u, 9.0 * u, fa([1.0, 1.0, 1.0, 0.7]));
        st(b, s.x, s.y - 20.0 * u, 13.0 * u, "GHOST", fa([1.0, 1.0, 1.0, 0.7]), Align::Center, false, 0.08, u);
    }
    for o in &f.others {
        let s = sp(*o);
        b.disc(s.x, s.y, 9.0 * u, fa([0.0, 0.0, 0.0, 0.6]));
        b.disc(s.x, s.y, 7.0 * u, fa([0.30, 0.65, 1.0, 1.0]));
    }
    if let Some(wp) = f.waypoint {
        let s = sp(d.road[wp % n.max(1)]);
        let pulse = (t * 2.0).fract();
        b.ring(s.x, s.y, 8.0 * u + pulse * 26.0 * u, 10.0 * u + pulse * 26.0 * u, fa(alpha(ROUTE, 1.0 - pulse)));
        // pin
        let top = s - Vec2::new(0.0, 34.0 * u);
        b.tri([[s.x, s.y], [top.x - 10.0 * u, top.y + 6.0 * u], [top.x + 10.0 * u, top.y + 6.0 * u]], [fa([0.03, 0.10, 0.18, 1.0]); 3]);
        b.disc(top.x, top.y, 14.0 * u, fa([0.03, 0.10, 0.18, 1.0]));
        b.disc(top.x, top.y, 11.5 * u, fa(ROUTE));
        b.disc(top.x, top.y, 4.5 * u, fa([1.0, 1.0, 1.0, 1.0]));
    }
    {
        let s = sp(f.car);
        let fw = Vec2::from(f.fwd).normalize_or(Vec2::NEG_Y);
        let sd = fw.perp();
        let pulse = (t * 1.2).fract();
        b.disc_g(s.x, s.y, 34.0 * u, fa(alpha(ACC, 0.25)), fa(alpha(ACC, 0.0)));
        b.ring(s.x, s.y, 12.0 * u + pulse * 30.0 * u, 14.0 * u + pulse * 30.0 * u, fa(alpha(ACC, 0.8 * (1.0 - pulse))));
        let r = 15.0 * u;
        let tip = s + fw * r;
        let (l, rr, back) = (s - fw * r * 0.75 + sd * r * 0.75, s - fw * r * 0.75 - sd * r * 0.75, s - fw * r * 0.3);
        let o = 3.0 * u;
        b.tri([(tip + fw * o).into(), (l + (sd - fw) * o).into(), (back - fw * o).into()], [fa([0.0, 0.0, 0.0, 0.8]); 3]);
        b.tri([(tip + fw * o).into(), (back - fw * o).into(), (rr - (sd + fw) * o).into()], [fa([0.0, 0.0, 0.0, 0.8]); 3]);
        b.tri([tip.into(), l.into(), back.into()], [fa(ACC); 3]);
        b.tri([tip.into(), back.into(), rr.into()], [fa(mix(ACC, [1.0, 0.6, 0.0, 1.0], 0.5)); 3]);
    }

    // ---------------- panels ----------------
    let m = 30.0 * u;
    // title and stage info, top left
    {
        let (x, y, pw) = (m, m, 400.0 * u);
        let ph = if f.free { 150.0 * u } else { 204.0 * u };
        b.rrect_g(x, y, pw, ph, 16.0 * u, fa(PANEL_TOP), fa(PANEL_BOT));
        b.rrect_ring(x, y, pw, ph, 16.0 * u, 1.2 * u, fa([1.0, 1.0, 1.0, 0.10]));
        para(b, x + 20.0 * u, y + 20.0 * u, 6.0 * u, 52.0 * u, 0.0, fa(ACC), fa(ACC));
        it(b, x + 40.0 * u, y + 34.0 * u, 34.0 * u, "STAGE MAP", fa(TEXT), Align::Left, false, u);
        st(b, x + 40.0 * u, y + 64.0 * u, 18.0 * u, &d.name.to_uppercase(), fa(ACC), Align::Left, false, 0.08, u);
        let mut ly = y + 100.0 * u;
        let line = |b: &mut HudBuilder, ly: f32, k: &str, v: &str| {
            b.text(x + 40.0 * u, ly, 15.0 * u, k, fa(DIM), Align::Left, false, 0.0);
            b.text(x + pw - 24.0 * u, ly, 16.0 * u, v, fa(TEXT), Align::Right, true, 0.08);
        };
        line(b, ly, "LENGTH", &format!("{:.2} KM", d.length / 1000.0));
        ly += 26.0 * u;
        line(b, ly, "YOU ARE AT", &format!("KM {:.2}", d.km_at(f.car_idx) / 1000.0));
        if !f.free {
            ly += 26.0 * u;
            line(b, ly, &format!("LAP {}", f.lap), &format!("{}   {:.0}%", fmt_time(f.time), f.progress.clamp(0.0, 1.0) * 100.0));
            ly += 26.0 * u;
            line(b, ly, "BEST", &f.best.map(fmt_time).unwrap_or_else(|| "--:--.--".into()));
        }
    }
    // waypoint card under it
    if let (Some(wp), Some((steps, _))) = (f.waypoint, f.route) {
        let (x, y, pw, ph) = (m, m + (if f.free { 150.0 } else { 204.0 } + 14.0) * u, 400.0 * u, 92.0 * u);
        b.rrect_g(x, y, pw, ph, 16.0 * u, fa(PANEL_TOP), fa(PANEL_BOT));
        b.rrect_ring(x, y, pw, ph, 16.0 * u, 1.4 * u, fa(alpha(ROUTE, 0.6)));
        b.disc(x + 34.0 * u, y + 30.0 * u, 9.0 * u, fa(ROUTE));
        b.disc(x + 34.0 * u, y + 30.0 * u, 3.5 * u, fa([1.0, 1.0, 1.0, 1.0]));
        st(b, x + 54.0 * u, y + 30.0 * u, 17.0 * u, "WAYPOINT", fa(ROUTE), Align::Left, false, 0.08, u);
        let dist = steps as f32 * d.step_len();
        let dist_s = if dist >= 1000.0 { format!("{:.2} KM", dist / 1000.0) } else { format!("{:.0} M", dist) };
        b.text(x + pw - 24.0 * u, y + 30.0 * u, 17.0 * u, &dist_s, fa(TEXT), Align::Right, true, 0.08);
        let sub = format!("KM {:.2}  \u{00b7}  {}  \u{00b7}  {:.0} M HIGH", d.km_at(wp) / 1000.0, surf_name(d.surf[wp % n.max(1)]), d.elev[wp % n.max(1)]);
        b.text(x + 34.0 * u, y + 64.0 * u, 14.0 * u, &sub, fa(DIM), Align::Left, false, 0.0);
    }

    // legend, bottom left
    {
        let rows: [(&str, Col, u8); 8] = [
            ("Gravel", surf_col(map::MS_GRAVEL), 0),
            ("Tarmac", surf_col(map::MS_TARMAC), 0),
            ("Mud", surf_col(map::MS_MUD), 0),
            ("Snow", surf_col(map::MS_SNOW), 0),
            ("Water", [0.30, 0.58, 0.78, 1.0], 0),
            ("Jump", AMBER, 1),
            ("Corner (1 tightest)", RED, 1),
            ("Route to waypoint", ROUTE, 0),
        ];
        let (pw, rh) = (250.0 * u, 26.0 * u);
        let ph = rows.len() as f32 * rh + 52.0 * u;
        let (x, y) = (m, h - m - ph - 56.0 * u);
        b.rrect_g(x, y, pw, ph, 16.0 * u, fa(PANEL_TOP), fa(PANEL_BOT));
        b.rrect_ring(x, y, pw, ph, 16.0 * u, 1.2 * u, fa([1.0, 1.0, 1.0, 0.10]));
        st(b, x + 20.0 * u, y + 24.0 * u, 14.0 * u, "LEGEND", fa(DIM), Align::Left, false, 0.08, u);
        for (k, (name, c, kind)) in rows.iter().enumerate() {
            let ry = y + 52.0 * u + k as f32 * rh;
            if *kind == 1 {
                b.disc(x + 32.0 * u, ry, 8.0 * u, fa(*c));
            } else {
                b.rrect(x + 20.0 * u, ry - 5.0 * u, 26.0 * u, 10.0 * u, 4.0 * u, fa(*c));
            }
            b.text(x + 58.0 * u, ry, 15.0 * u, name, fa(TEXT), Align::Left, false, 0.0);
        }
    }

    // compass and buttons, top right
    {
        let s = 48.0 * u;
        let x = w - m - s;
        let mut y = m;
        let (cx, cy, r) = (x + s * 0.5, y + s * 0.5, s * 0.5);
        b.disc_g(cx, cy, r, fa(PANEL_TOP), fa(PANEL_BOT));
        b.ring(cx, cy, r - 1.2 * u, r, fa([1.0, 1.0, 1.0, 0.14]));
        b.tri([[cx, cy - r * 0.72], [cx + r * 0.22, cy], [cx - r * 0.22, cy]], [fa(RED); 3]);
        b.tri([[cx, cy + r * 0.72], [cx - r * 0.22, cy], [cx + r * 0.22, cy]], [fa([0.85, 0.87, 0.9, 1.0]); 3]);
        b.text(cx, cy - r - 12.0 * u, 14.0 * u, "N", fa(TEXT), Align::Center, false, 0.08);
        y += s + 34.0 * u;
        let btns: [(u8, &str); 5] = [(map::BTN_ZOOM_IN, "+"), (map::BTN_ZOOM_OUT, "\u{2212}"), (map::BTN_CENTRE, "\u{25ce}"), (map::BTN_FIT, "\u{2922}"), (map::BTN_CLOSE, "\u{00d7}")];
        for (id, label) in btns {
            // the font may lack a symbol: fall back to a letter
            let lbl = match label {
                "\u{25ce}" => "C",
                "\u{2922}" => "F",
                l => l,
            };
            button(b, hits, hover, x, y, s, id, lbl, u);
            y += s + 10.0 * u;
        }
    }

    // scale bar, bottom right
    {
        let target = 160.0 * u / z;
        let nice = [10.0, 20.0, 50.0, 100.0, 200.0, 250.0, 500.0, 1000.0];
        let len = nice.iter().copied().rev().find(|v| *v <= target).unwrap_or(10.0);
        let px = len * z;
        let (x1, y) = (w - m, h - m - 82.0 * u);
        let x0 = x1 - px;
        b.rect(x0 - 2.0 * u, y - 2.0 * u, px + 4.0 * u, 8.0 * u, fa([0.0, 0.0, 0.0, 0.6]));
        b.rect(x0, y, px * 0.5, 4.0 * u, fa(TEXT));
        b.rect(x0 + px * 0.5, y, px * 0.5, 4.0 * u, fa([0.4, 0.42, 0.46, 1.0]));
        let label = if len >= 1000.0 { format!("{:.0} KM", len / 1000.0) } else { format!("{len:.0} M") };
        st(b, x1, y - 16.0 * u, 15.0 * u, &label, fa(TEXT), Align::Right, true, 0.08, u);
        if !f.follow {
            st(b, x1, y - 40.0 * u, 13.0 * u, "C to follow the car", fa(DIM), Align::Right, false, 0.0, u);
        }
    }

    // hint bar, bottom
    {
        let (by, bh) = (h - m - 22.0 * u, 44.0 * u);
        b.rrect_g(m, by - bh * 0.5, w - 2.0 * m, bh, 12.0 * u, fa(PANEL_TOP), fa(PANEL_BOT));
        let mut x = m + 18.0 * u;
        let hints: &[(&str, &str)] = &[
            ("DRAG", "Pan"),
            ("WHEEL", "Zoom"),
            ("CLICK ROAD", "Waypoint"),
            ("RIGHT CLICK", "Clear"),
            ("C", "Follow car"),
            ("F", "Whole stage"),
        ];
        for (k, v) in hints {
            x += hint(b, x, by, k, v, u);
        }
        if f.free && f.waypoint.is_some() {
            x += hint(b, x, by, "ENTER", "Drive there now", u);
        }
        let _ = x;
        let cw = hint_width(b, "M", "Close", u);
        hint(b, w - m - 18.0 * u - cw, by, "M", "Close", u);
    }

    // tooltip at the pointer
    if let (Some(hv), Some(ms)) = (f.hover, f.mouse) {
        let i = hv % n.max(1);
        let corner = d.notes.iter().find(|(at, _, _)| (*at as i32 - i as i32).abs() < 6).map(|(_, side, sev)| format!("  \u{00b7}  {} {}", if *side < 0.0 { "LEFT" } else { "RIGHT" }, sev));
        let line1 = format!("KM {:.2}", d.km_at(i) / 1000.0);
        let line2 = format!("{}  \u{00b7}  {:.0} M HIGH{}", surf_name(d.surf[i]), d.elev[i], corner.unwrap_or_default());
        let tw = b.text_width(&line2, 14.0 * u, false).max(b.text_width_b(&line1, 18.0 * u, true, 0.08)) + 32.0 * u;
        let (mut x, mut y) = (ms[0] + 22.0 * u, ms[1] + 18.0 * u);
        if x + tw > w - m {
            x = ms[0] - 22.0 * u - tw;
        }
        if y + 70.0 * u > h - m {
            y = ms[1] - 88.0 * u;
        }
        b.rrect_g(x, y, tw, 66.0 * u, 10.0 * u, fa(PANEL_TOP), fa(PANEL_BOT));
        b.rrect_ring(x, y, tw, 66.0 * u, 10.0 * u, 1.2 * u, fa(alpha(surf_col(d.surf[i]), 0.7)));
        b.text(x + 16.0 * u, y + 22.0 * u, 18.0 * u, &line1, fa(TEXT), Align::Left, true, 0.08);
        b.text(x + 16.0 * u, y + 46.0 * u, 14.0 * u, &line2, fa(DIM), Align::Left, false, 0.0);
    }
}

fn hint_width(b: &HudBuilder, key: &str, what: &str, u: f32) -> f32 {
    let px = 15.0 * u;
    b.text_width_b(key, px, false, 0.08) + 16.0 * u + 8.0 * u + b.text_width(what, px, false)
}
