//! The full-screen stage map (M): painted terrain, rivers, the road coloured by surface, bridges,
//! jumps, corners, trees when zoomed in, your trail, the ghost and other players, the waypoint and
//! the route to it, plus a legend, scale bar, compass and clickable buttons.
use super::*;
use super::menus::{DARK, ORANGE};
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

/// A square button with a symbol, registered as a hit box. Lights up in the menus' orange when
/// pointed at, like a picked row.
fn button(b: &mut HudBuilder, hits: &mut Vec<([f32; 4], Hit)>, hover: Option<Hit>, x: f32, y: f32, s: f32, id: u8, label: &str, u: f32, a: f32) {
    let hit = Hit::Map(id);
    let on = hover == Some(hit);
    b.rrect(x + 4.0 * u, y + 6.0 * u, s, s, 6.0 * u, [0.0, 0.0, 0.0, 0.30 * a]);
    if on {
        b.rrect_g(x, y, s, s, 6.0 * u, alpha(ACC, a), alpha(ORANGE, a));
    } else {
        b.rrect(x, y, s, s, 6.0 * u, [0.01, 0.012, 0.03, 0.78 * a]);
        b.rrect_g(x, y, s, s, 6.0 * u, [1.0, 1.0, 1.0, 0.10 * a], [1.0, 1.0, 1.0, 0.04 * a]);
    }
    b.text(x + s * 0.5, y + s * 0.5, s * 0.46, label, alpha(if on { DARK } else { TEXT }, a), Align::Center, false, 0.08);
    hits.push(([x, y, s, s], hit));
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
    // Outside the painted land the map fades into the same deep navy as the menus (or the open
    // sea), instead of stopping at a hard black edge.
    let bg = if d.sea { [0.10, 0.27, 0.48, 1.0] } else { [0.025, 0.03, 0.05, 1.0] };
    b.rect(0.0, 0.0, w, h, fa(bg));
    {
        let gn = map::GRID as isize + 1;
        let he = d.half;
        // coarser cells when zoomed out, so a cell is never much under 7 px
        let mut stride = 1isize;
        while d.cell * stride as f32 * z < 7.0 && stride < 16 {
            stride *= 2;
        }
        // how far past the edge the land fades out, in cells
        let feather = (160.0 / d.cell).ceil() as isize;
        let ix = |x: f32| ((x + he) / d.cell).floor() as isize;
        let (i0, i1) = ((ix(view_lo.x) - 1).max(-feather), (ix(view_hi.x) + 2).min(map::GRID as isize + feather));
        let (j0, j1) = ((ix(view_lo.y) - 1).max(-feather), (ix(view_hi.y) + 2).min(map::GRID as isize + feather));
        let (i0, j0) = (i0.div_euclid(stride) * stride, j0.div_euclid(stride) * stride);
        let p = |i: isize, j: isize| -> [f32; 2] { sp([-he + i as f32 * d.cell, -he + j as f32 * d.cell]).into() };
        // the average colour round the edge, which the land melts into past it (repeating the
        // edge cells outwards would smear them into stripes)
        let edge_mean = if d.sea {
            bg
        } else {
            let mut s = [0.0f32; 4];
            for k in 0..gn {
                for c in [d.colors[k as usize], d.colors[((gn - 1) * gn + k) as usize], d.colors[(k * gn) as usize], d.colors[(k * gn + gn - 1) as usize]] {
                    for n in 0..4 {
                        s[n] += c[n] / (4 * gn) as f32;
                    }
                }
            }
            s
        };
        let col = |i: isize, j: isize| {
            let c = d.colors[(j.clamp(0, gn - 1) * gn + i.clamp(0, gn - 1)) as usize];
            let out = (-i).max(i - (gn - 1)).max(-j).max(j - (gn - 1)).max(0) as f32 / feather as f32;
            let c = mix(c, edge_mean, (out * 3.0).min(1.0));
            let k = (1.0 - out).clamp(0.0, 1.0);
            let k = k * k * (3.0 - 2.0 * k);
            fa(mix(bg, c, k))
        };
        let mut j = j0;
        while j < j1 {
            let jn = j + stride;
            let mut i = i0;
            while i < i1 {
                let inn = i + stride;
                b.quad([p(i, j), p(inn, j), p(inn, jn), p(i, jn)], [col(i, j), col(inn, j), col(inn, jn), col(i, jn)]);
                i += stride;
            }
            j += stride;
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

    // ---------------- the open world's other roads ----------------
    for (pts, half, ms) in &d.extra {
        let w = (2.0 * half * z).max(3.5 * u);
        for (width, col) in [(w + 4.0 * u, fa([0.05, 0.05, 0.06, 0.85])), (w, fa(surf_col(*ms)))] {
            for pair in pts.windows(2) {
                let (a, c) = (sp(pair[0]), sp(pair[1]));
                if visible(a, width + 20.0) || visible(c, width + 20.0) {
                    seg(b, a, c, width, col);
                }
            }
        }
    }

    // ---------------- the road ----------------
    let n = d.road.len();
    let road_w = (2.0 * d.road_half * z).max(4.5 * u);
    let on_screen: Vec<bool> = (0..n).map(|i| visible(sp(d.road[i]), road_w + 20.0)).collect();
    let pass = |b: &mut HudBuilder, width: f32, col: &dyn Fn(usize) -> Col| {
        // (a point-to-point road does not join its end back to its start)
        for i in 0..if d.closed { n } else { n.saturating_sub(1) } {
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
            if !d.closed && (i + 1 >= n || i.abs_diff(hv) > 5) {
                continue;
            }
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
    // one line on a loop; on a point-to-point stage a start line and a finish line
    let lines: &[(usize, &str)] = if d.closed { &[(d.start, "START / FINISH")] } else { &[(d.start, "START"), (d.finish, "FINISH")] };
    for &(at, label) in lines.iter().filter(|_| n > 3) {
        let i = at % n;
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
        // a tag beside the line, on whichever side faces away from the middle of the stage, and
        // only while the car is not sitting on it
        let mid = sp([(d.lo[0] + d.hi[0]) * 0.5, (d.lo[1] + d.hi[1]) * 0.5]);
        let side = if (a - mid).dot(sd) >= 0.0 { sd } else { -sd };
        let tw = b.text_width_b(label, 14.0 * u, false, 0.08) + 20.0 * u;
        let lc = a + side * (road_w * 0.5 + 16.0 * u + tw * 0.5 * side.x.abs());
        if visible(a, 0.0) && lc.distance(sp(f.car)) > tw * 0.5 + 30.0 * u {
            b.rrect(lc.x - tw * 0.5, lc.y - 13.0 * u, tw, 26.0 * u, 4.0 * u, fa([0.01, 0.012, 0.03, 0.80]));
            b.text(lc.x, lc.y, 14.0 * u, label, fa(TEXT), Align::Center, false, 0.08);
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

    // ---------------- place names ----------------
    for (name, at) in &d.places {
        let s = sp(*at);
        if visible(s, 120.0 * u) {
            st(b, s.x, s.y, 17.0 * u, name, fa(TEXT), Align::Center, false, 0.12, u);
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
    // Laid out like the menus: the title block top left with the orange bar, facts in small
    // caps over italic values, white key caps along the bottom, and the scene darkened behind
    // the text rather than boxed in.
    let x0 = 90.0 * u;
    let open = 1.0 - (1.0 - fade).powi(3);
    let slide = (1.0 - open) * -50.0 * u;
    let lx = x0 + slide;
    // shade the left column and the top so the text reads on any ground
    {
        let sh = |a: f32| [0.01, 0.012, 0.03, a * fade];
        let cw = 560.0 * u;
        b.quad([[0.0, 0.0], [cw, 0.0], [cw, h], [0.0, h]], [sh(0.80), sh(0.0), sh(0.0), sh(0.86)]);
        b.quad([[0.0, 0.0], [w, 0.0], [w, 220.0 * u], [0.0, 220.0 * u]], [sh(0.55), sh(0.45), sh(0.0), sh(0.0)]);
        // and a little on the right, behind the buttons
        let rw = 240.0 * u;
        b.quad([[w - rw, 0.0], [w, 0.0], [w, h], [w - rw, h]], [sh(0.0), sh(0.45), sh(0.55), sh(0.0)]);
    }
    // title
    para(b, lx, 64.0 * u, 8.0 * u, 92.0 * u, 0.0, fa(ACC), fa(ORANGE));
    it(b, lx + 30.0 * u, 92.0 * u, 56.0 * u, "STAGE MAP", fa(TEXT), Align::Left, false, u);
    st(b, lx + 32.0 * u, 138.0 * u, 22.0 * u, &d.name.to_uppercase(), fa(ACC), Align::Left, false, 0.08, u);
    // facts, two to a row, as on the stage details page
    let mut facts: Vec<(String, String)> = vec![
        ("LENGTH".into(), format!("{:.2} KM", d.length / 1000.0)),
        ("YOU ARE AT".into(), format!("KM {:.2}", d.km_at(f.car_idx) / 1000.0)),
    ];
    if !f.free {
        let run = if f.lap == 0 { "STAGE".to_string() } else { format!("LAP {}", f.lap) };
        facts.push((format!("{run}  \u{00b7}  {:.0}%", f.progress.clamp(0.0, 1.0) * 100.0), fmt_time(f.time)));
        facts.push((if f.lap == 0 { "BEST TIME" } else { "BEST LAP" }.into(), f.best.map(fmt_time).unwrap_or_else(|| "None yet".into())));
    }
    let fy0 = 196.0 * u;
    let fw = 210.0 * u;
    for (k, (label, v)) in facts.iter().enumerate() {
        let (fx, fy) = (lx + (k % 2) as f32 * fw, fy0 + (k / 2) as f32 * 64.0 * u);
        st(b, fx, fy + 14.0 * u, 15.0 * u, label, fa(DIM), Align::Left, false, 0.08, u);
        it(b, fx, fy + 44.0 * u, 25.0 * u, v, fa(TEXT), Align::Left, false, u);
    }
    let mut y = fy0 + facts.len().div_ceil(2) as f32 * 64.0 * u + 26.0 * u;
    // waypoint: a row with a blue edge, like a picked row in the settings
    if let (Some(wp), Some((steps, _))) = (f.waypoint, f.route) {
        let (pw, ph) = (410.0 * u, 84.0 * u);
        b.rrect_g(lx, y, pw, ph, 6.0 * u, fa([1.0, 1.0, 1.0, 0.09]), fa([1.0, 1.0, 1.0, 0.04]));
        b.rrect(lx, y, 6.0 * u, ph, 3.0 * u, fa(ROUTE));
        st(b, lx + 24.0 * u, y + 24.0 * u, 15.0 * u, "WAYPOINT", fa(ROUTE), Align::Left, false, 0.08, u);
        let dist = steps as f32 * d.step_len();
        let dist_s = if dist >= 1000.0 { format!("{:.2} KM", dist / 1000.0) } else { format!("{:.0} M", dist) };
        it(b, lx + pw - 20.0 * u, y + 28.0 * u, 25.0 * u, &dist_s, fa(TEXT), Align::Right, false, u);
        let sub = format!("KM {:.2}  \u{00b7}  {}  \u{00b7}  {:.0} M HIGH", d.km_at(wp) / 1000.0, surf_name(d.surf[wp % n.max(1)]), d.elev[wp % n.max(1)]);
        st(b, lx + 24.0 * u, y + 60.0 * u, 15.0 * u, &sub, fa(DIM), Align::Left, false, 0.0, u);
        y += ph + 26.0 * u;
    }

    // legend, bottom left
    {
        let rows: [(&str, Col, u8); 8] = [
            ("Gravel", surf_col(map::MS_GRAVEL), 0),
            ("Tarmac", surf_col(map::MS_TARMAC), 0),
            ("Mud", surf_col(map::MS_MUD), 0),
            ("Snow", surf_col(map::MS_SNOW), 0),
            ("Water", [0.30, 0.58, 0.78, 1.0], 0),
            ("Route", ROUTE, 0),
            ("Jump", AMBER, 1),
            ("Corner, 1 tightest", RED, 1),
        ];
        // two columns, so it stays short
        let rh = 32.0 * u;
        let colw = 160.0 * u;
        let top = (h - 130.0 * u - 4.0 * rh).max(y + 40.0 * u);
        b.rect(lx, top - 9.0 * u, 4.0 * u, 18.0 * u, fa(DIM));
        st(b, lx + 14.0 * u, top, 18.0 * u, "LEGEND", fa(DIM), Align::Left, false, 0.08, u);
        for (k, (name, c, kind)) in rows.iter().enumerate() {
            let (cx, ry) = (lx + (k / 4) as f32 * colw, top + 38.0 * u + (k % 4) as f32 * rh);
            if *kind == 1 {
                b.disc(cx + 12.0 * u, ry, 9.0 * u, fa([0.0, 0.0, 0.0, 0.6]));
                b.disc(cx + 12.0 * u, ry, 7.5 * u, fa(*c));
            } else {
                b.rrect(cx, ry - 6.0 * u, 24.0 * u, 12.0 * u, 3.0 * u, fa([0.0, 0.0, 0.0, 0.6]));
                b.rrect(cx + 1.5 * u, ry - 4.5 * u, 21.0 * u, 9.0 * u, 2.5 * u, fa(*c));
            }
            st(b, cx + 36.0 * u, ry, 17.0 * u, name, fa(TEXT), Align::Left, false, 0.0, u);
        }
    }

    // compass and buttons, top right
    {
        let s = 52.0 * u;
        let x = w - x0 - s - slide;
        let mut by = 64.0 * u;
        let (cx, cy, r) = (x + s * 0.5, by + s * 0.5, s * 0.5);
        b.disc(cx, cy, r, fa([0.01, 0.012, 0.03, 0.75]));
        b.ring(cx, cy, r - 1.5 * u, r, fa([1.0, 1.0, 1.0, 0.18]));
        b.tri([[cx, cy - r * 0.68], [cx + r * 0.2, cy], [cx - r * 0.2, cy]], [fa(ACC), fa(ORANGE), fa(ORANGE)]);
        b.tri([[cx, cy + r * 0.68], [cx - r * 0.2, cy], [cx + r * 0.2, cy]], [fa([0.85, 0.87, 0.9, 1.0]); 3]);
        st(b, cx, by - 14.0 * u, 15.0 * u, "N", fa(TEXT), Align::Center, false, 0.08, u);
        by += s + 30.0 * u;
        let btns: [(u8, &str); 5] = [(map::BTN_ZOOM_IN, "+"), (map::BTN_ZOOM_OUT, "\u{2212}"), (map::BTN_CENTRE, "C"), (map::BTN_FIT, "F"), (map::BTN_CLOSE, "\u{00d7}")];
        for (k, (id, label)) in btns.into_iter().enumerate() {
            // a gap between the zoom pair, the view pair and close
            if k == 2 || k == 4 {
                by += 14.0 * u;
            }
            button(b, hits, hover, x, by, s, id, label, u, fade);
            by += s + 8.0 * u;
        }
    }

    // scale bar, bottom right
    {
        let target = 160.0 * u / z;
        let nice = [10.0, 20.0, 50.0, 100.0, 200.0, 250.0, 500.0, 1000.0];
        let len = nice.iter().copied().rev().find(|v| *v <= target).unwrap_or(10.0);
        let px = len * z;
        let (x1, sy) = (w - x0, h - 128.0 * u);
        let x0s = x1 - px;
        b.rrect(x0s - 2.0 * u, sy - 2.0 * u, px + 4.0 * u, 10.0 * u, 3.0 * u, fa([0.0, 0.0, 0.0, 0.55]));
        b.rrect_g(x0s, sy, px, 6.0 * u, 2.0 * u, fa([1.0, 1.0, 1.0, 0.95]), fa([0.80, 0.82, 0.86, 0.95]));
        b.rect(x0s + px * 0.5 - 0.75 * u, sy, 1.5 * u, 6.0 * u, fa(alpha(DARK, 0.6)));
        let label = if len >= 1000.0 { format!("{:.0} KM", len / 1000.0) } else { format!("{len:.0} M") };
        it(b, x1, sy - 20.0 * u, 20.0 * u, &label, fa(TEXT), Align::Right, false, u);
    }

    // key hints along the bottom, the same as in the menus; the view ones can be clicked
    {
        let hy = h - 60.0 * u;
        b.quad([[0.0, hy - 46.0 * u], [w, hy - 46.0 * u], [w, h], [0.0, h]], [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.02, 0.55 * fade], [0.0, 0.0, 0.02, 0.55 * fade]]);
        let mut list: Vec<(&str, &str, Option<u8>)> = vec![
            ("Drag", "Pan", None),
            ("Wheel", "Zoom", None),
            ("Click", "Set waypoint", None),
            ("Right click", "Clear", None),
            ("C", "Follow car", Some(map::BTN_CENTRE)),
            ("F", "Whole stage", Some(map::BTN_FIT)),
        ];
        if f.free && f.waypoint.is_some() {
            list.push(("Enter", "Drive there now", Some(map::BTN_TRAVEL)));
        }
        let mut hx = lx;
        for (k, dsc, id) in list {
            hx += key_hint(b, hits, hover, hx, hy, k, dsc, id, u, fade);
        }
        let cw = key_hint_width(b, "M", "Close", u);
        key_hint(b, hits, hover, w - x0 - cw - slide, hy, "M", "Close", Some(map::BTN_CLOSE), u, fade);
    }

    // tooltip at the pointer
    if let (Some(hv), Some(ms)) = (f.hover, f.mouse) {
        let i = hv % n.max(1);
        let corner = d.notes.iter().find(|(at, _, _)| (*at as i32 - i as i32).abs() < 6).map(|(_, side, sev)| format!("  \u{00b7}  {} {}", if *side < 0.0 { "LEFT" } else { "RIGHT" }, sev));
        let line1 = format!("KM {:.2}", d.km_at(i) / 1000.0);
        let line2 = format!("{}  \u{00b7}  {:.0} M HIGH{}", surf_name(d.surf[i]), d.elev[i], corner.unwrap_or_default());
        let tw = b.text_width_b(&line2, 15.0 * u, false, 0.08).max(b.text_width_b(&line1, 22.0 * u, false, 0.08)) + 44.0 * u;
        let th = 70.0 * u;
        let (mut x, mut y) = (ms[0] + 22.0 * u, ms[1] + 18.0 * u);
        if x + tw > w - 20.0 * u {
            x = ms[0] - 22.0 * u - tw;
        }
        if y + th > h - 110.0 * u {
            y = ms[1] - 18.0 * u - th;
        }
        b.rrect(x + 5.0 * u, y + 8.0 * u, tw, th, 6.0 * u, fa([0.0, 0.0, 0.0, 0.35]));
        b.rrect(x, y, tw, th, 6.0 * u, fa([0.02, 0.025, 0.05, 0.92]));
        b.rrect(x, y, 6.0 * u, th, 3.0 * u, fa(surf_col(d.surf[i])));
        it(b, x + 22.0 * u, y + 25.0 * u, 22.0 * u, &line1, fa(TEXT), Align::Left, false, u);
        st(b, x + 22.0 * u, y + 52.0 * u, 15.0 * u, &line2, fa(DIM), Align::Left, false, 0.08, u);
    }
}

/// A white key cap and what it does, as in the menus' hint bar. Returns the width used.
fn key_hint(b: &mut HudBuilder, hits: &mut Vec<([f32; 4], Hit)>, hover: Option<Hit>, x: f32, y: f32, k: &str, what: &str, id: Option<u8>, u: f32, a: f32) -> f32 {
    let kw = b.text_width_b(k, 20.0 * u, false, 0.08) + 24.0 * u;
    let dw = b.text_width_b(what, 21.0 * u, false, 0.0);
    let on = id.is_some_and(|id| hover == Some(Hit::Map(id)));
    if let Some(id) = id {
        hits.push(([x - 8.0 * u, y - 24.0 * u, kw + dw + 28.0 * u, 48.0 * u], Hit::Map(id)));
    }
    if on {
        b.rrect(x - 8.0 * u, y - 24.0 * u, kw + dw + 28.0 * u, 48.0 * u, 8.0 * u, [1.0, 1.0, 1.0, 0.10 * a]);
    }
    let (c0, c1) = if on { (ACC, ORANGE) } else { ([1.0, 1.0, 1.0, 0.95], [0.80, 0.82, 0.86, 0.95]) };
    b.rrect_g(x, y - 17.0 * u, kw, 34.0 * u, 6.0 * u, alpha(c0, c0[3] * a), alpha(c1, c1[3] * a));
    b.text(x + kw * 0.5, y, 20.0 * u, k, alpha(DARK, a), Align::Center, false, 0.08);
    st(b, x + kw + 12.0 * u, y, 21.0 * u, what, alpha(TEXT, a), Align::Left, false, 0.0, u);
    kw + 12.0 * u + dw + 36.0 * u
}

fn key_hint_width(b: &HudBuilder, k: &str, what: &str, u: f32) -> f32 {
    b.text_width_b(k, 20.0 * u, false, 0.08) + 24.0 * u + 12.0 * u + b.text_width_b(what, 21.0 * u, false, 0.0)
}
