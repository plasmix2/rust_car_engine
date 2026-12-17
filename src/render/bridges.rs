//! Bridges and guardrails, in world space, in the game's low-poly style: flat-shaded facets, a few
//! tones per material, chunky shapes that read from a moving car.
//!
//! Every bridge has the same deck and railing line (that is what the car drives on and hits); the
//! kind only changes what holds it up.
use glam::{Quat, Vec2, Vec3};

use super::geom::{MeshBuilder, M_PROP};
use super::nature::{facet, shade, tapered, CONCRETE, MARK_RED, MARK_WHITE, STEEL, STONE, TIMBER};
use crate::world::{deck_side, BridgeKind, Bridge, Guardrail, World, DECK_HALF, RAIL_TOP};

const UP: Vec3 = Vec3::Y;
/// light dressed stone for the viaduct, and a paler one for its arch rings and copings
const ASHLAR: [f32; 3] = [0.34, 0.31, 0.27];
const ASHLAR_PALE: [f32; 3] = [0.46, 0.43, 0.38];
/// road surface on the modern decks, and the paint on it
const DECK_TAR: [f32; 3] = [0.085, 0.085, 0.09];
/// painted steel: off-white for the bowstring, dark for cables
const PAINT_WHITE: [f32; 3] = [0.70, 0.70, 0.67];
const CABLE: [f32; 3] = [0.10, 0.10, 0.11];
const PALE_CONCRETE: [f32; 3] = [0.50, 0.48, 0.44];
/// galvanised guardrail steel
const GALV: [f32; 3] = [0.46, 0.48, 0.49];

/// A cheap hash for per-block tone changes, 0..1.
fn h1(k: u32) -> f32 {
    let x = k.wrapping_mul(0x9E37_79B1) ^ (k >> 7).wrapping_mul(0x85EB_CA6B);
    (x >> 8) as f32 / (1u32 << 24) as f32
}

/// Deck centre and level side vector at a fractional deck index.
fn at(d: &[Vec3], u: f32) -> (Vec3, Vec3) {
    let i = (u.floor() as usize).min(d.len() - 2);
    let t = u - i as f32;
    (d[i].lerp(d[i + 1], t), deck_side(d, i).lerp(deck_side(d, i + 1), t).normalize_or_zero())
}

/// A box with a quad per face, from a centre line `a`..`b`, `half` = (across, up) sizes, oriented
/// with `across` level.
fn bar(mb: &mut MeshBuilder, a: Vec3, b: Vec3, half: Vec2, across: Vec3, col: [f32; 3]) {
    let f = (b - a).normalize_or_zero();
    let up = f.cross(across).normalize_or_zero();
    let up = if up.y < 0.0 { -up } else { up };
    let x = up.cross(f).normalize_or_zero();
    let ring = |c: Vec3| [c - x * half.x - up * half.y, c + x * half.x - up * half.y, c + x * half.x + up * half.y, c - x * half.x + up * half.y];
    let (ra, rb) = (ring(a), ring(b));
    let mid = (a + b) * 0.5;
    for k in 0..4 {
        let q = (k + 1) % 4;
        let face = [ra[k], ra[q], rb[q], rb[k]];
        let out = (face[0] + face[1] + face[2] + face[3]) * 0.25 - mid;
        let n = (face[1] - face[0]).cross(face[3] - face[0]).normalize_or_zero();
        let n = if n.dot(out) < 0.0 { -n } else { n };
        // lit from above: the top face a touch brighter, the underside darker
        let k = 0.78 + 0.22 * n.y.max(0.0) + 0.08 * (k % 2) as f32;
        mb.quad(face, [n; 4], shade(col, k), M_PROP);
    }
    mb.quad([ra[0], ra[1], ra[2], ra[3]], [-f; 4], shade(col, 0.85), M_PROP);
    mb.quad([rb[0], rb[1], rb[2], rb[3]], [f; 4], shade(col, 0.85), M_PROP);
}

pub fn build_bridge(mb: &mut MeshBuilder, w: &World, b: &Bridge) {
    let d = &b.deck;
    let m = d.len();
    let top = 0.06;
    let kind = b.kind;
    for i in 0..m - 1 {
        let (a, c) = (d[i], d[i + 1]);
        let (sa, sc) = (deck_side(d, i), deck_side(d, i + 1));
        let f = (c - a).normalize_or_zero();
        let rot = Quat::from_rotation_arc(Vec3::Z, f);
        // ---- the deck surface
        match kind {
            BridgeKind::Girder => {
                // timber planks laid across, two tones
                for k in 0..5 {
                    let (t0, t1) = (k as f32 / 5.0, (k + 1) as f32 / 5.0);
                    let (p0, p1) = (a.lerp(c, t0), a.lerp(c, t1));
                    let (s0, s1) = (sa.lerp(sc, t0) * DECK_HALF, sa.lerp(sc, t1) * DECK_HALF);
                    mb.quad([p0 - s0 + UP * top, p1 - s1 + UP * top, p1 + s1 + UP * top, p0 + s0 + UP * top], [UP; 4], TIMBER[(i * 5 + k) % 2], M_PROP);
                }
            }
            BridgeKind::StoneArch => {
                // setts: small dark stones in rows across, a few tones, the rows staggered
                for row in 0..4 {
                    let (t0, t1) = (row as f32 / 4.0, (row + 1) as f32 / 4.0);
                    let (p0, p1) = (a.lerp(c, t0), a.lerp(c, t1));
                    let (s0, s1) = (sa.lerp(sc, t0), sa.lerp(sc, t1));
                    let cols = 12;
                    for k in 0..=cols {
                        let st = if row % 2 == 0 { 0.0 } else { 0.5 };
                        let (x0, x1) = (((k as f32 - st) / cols as f32).max(0.0), ((k as f32 + 1.0 - st) / cols as f32).min(1.0));
                        if x1 <= x0 { continue; }
                        let (x0, x1) = ((x0 * 2.0 - 1.0) * DECK_HALF, (x1 * 2.0 - 1.0) * DECK_HALF);
                        let tone = 0.9 + 0.16 * h1((i * 64 + row * 16 + k) as u32 + 77);
                        let q = [p0 + s0 * x0, p1 + s1 * x0, p1 + s1 * x1, p0 + s0 * x1].map(|p| p + UP * top);
                        mb.quad(q, [UP; 4], shade([0.15, 0.145, 0.135], tone), M_PROP);
                    }
                }
            }
            _ => {
                // Tarmac with crisp edge lines, reflective studs and a broken centre stripe.
                let e = DECK_HALF - 0.55;
                let slab_tone = 0.97 + h1((i / 6) as u32 + 0x51) * 0.04;
                mb.quad([a - sa * e + UP * top, c - sc * e + UP * top, c + sc * e + UP * top, a + sa * e + UP * top], [UP; 4], shade(DECK_TAR, slab_tone), M_PROP);
                // Slightly polished wheel paths break up the broad deck and match road wear.
                for x in [-0.58f32, 0.58] {
                    let half = 0.31;
                    let x0 = x - half;
                    let x1 = x + half;
                    mb.quad([a + sa * x0 + UP * (top + 0.003), c + sc * x0 + UP * (top + 0.003), c + sc * x1 + UP * (top + 0.003), a + sa * x1 + UP * (top + 0.003)], [UP; 4], shade(DECK_TAR, 0.82 + h1(i as u32 + (x > 0.0) as u32) * 0.08), M_PROP);
                }
                // Short sealed slab joints catch a little less light than the surrounding asphalt.
                if i % 8 == 0 && i > 0 {
                    let half = 0.018;
                    mb.quad([a - f * half - sa * e + UP * (top + 0.004), a + f * half - sa * e + UP * (top + 0.004), a + f * half + sa * e + UP * (top + 0.004), a - f * half + sa * e + UP * (top + 0.004)], [UP; 4], [0.045, 0.045, 0.048], M_PROP);
                }
                if i % 4 < 2 {
                    let w = 0.055;
                    mb.quad([a - sa * w + UP * (top + 0.006), c - sc * w + UP * (top + 0.006), c + sc * w + UP * (top + 0.006), a + sa * w + UP * (top + 0.006)], [UP; 4], [0.82, 0.81, 0.75], M_PROP);
                }
                for s in [-1.0f32, 1.0] {
                    let (i0, i1) = (e, e - 0.18);
                    mb.quad([a + sa * (s * i1) + UP * (top + 0.005), c + sc * (s * i1) + UP * (top + 0.005), c + sc * (s * i0) + UP * (top + 0.005), a + sa * (s * i0) + UP * (top + 0.005)], [UP; 4], [0.75; 3], M_PROP);
                    // Flush amber cat's-eye markers at the road edge, spaced every 8 m.
                    if i % 4 == 0 {
                        let x = s * (e - 0.27);
                        let p0 = a + sa * x + UP * (top + 0.008);
                        let p1 = c + sc * x + UP * (top + 0.008);
                        let along = (p1 - p0).normalize_or_zero();
                        let side = along * 0.10;
                        let across = along.cross(UP) * 0.035;
                        let mid = (p0 + p1) * 0.5;
                        mb.quad([mid - side - across, mid + side - across, mid + side + across, mid - side + across], [UP; 4], [0.85, 0.53, 0.12], M_PROP);
                    }
                    // a raised concrete kerb out to the deck edge
                    let (k0, k1) = (e, DECK_HALF);
                    mb.quad([a + sa * (s * k0) + UP * (top + 0.15), c + sc * (s * k0) + UP * (top + 0.15), c + sc * (s * k1) + UP * (top + 0.15), a + sa * (s * k1) + UP * (top + 0.15)], [UP; 4], PALE_CONCRETE, M_PROP);
                    mb.quad([a + sa * (s * k0) + UP * top, c + sc * (s * k0) + UP * top, c + sc * (s * k0) + UP * (top + 0.15), a + sa * (s * k0) + UP * (top + 0.15)], [-sa * s; 4], shade(PALE_CONCRETE, 0.8), M_PROP);
                }
            }
        }
        // A dark expansion joint at each bank gives the road a visible, believable bridge entry.
        if i == 0 || i + 2 == m {
            let e = DECK_HALF - 0.52;
            let joint = if i == 0 { a } else { c };
            let side = if i == 0 { sa } else { sc };
            let half = 0.075;
            mb.quad([joint - f * half - side * e + UP * (top + 0.012), joint + f * half - side * e + UP * (top + 0.012), joint + f * half + side * e + UP * (top + 0.012), joint - f * half + side * e + UP * (top + 0.012)], [UP; 4], [0.025, 0.029, 0.032], M_PROP);
        }
        if kind != BridgeKind::StoneArch {
            let under = if kind == BridgeKind::Girder { shade(TIMBER[1], 0.6) } else { shade(CONCRETE, 0.7) };
            mb.quad([a - sa * DECK_HALF - UP * 0.3, c - sc * DECK_HALF - UP * 0.3, c + sc * DECK_HALF - UP * 0.3, a + sa * DECK_HALF - UP * 0.3], [-UP; 4], under, M_PROP);
        }
        // ---- the sides of the deck, and the railing
        for s in [-1.0f32, 1.0] {
            let (ea, ec) = (a + sa * s * DECK_HALF, c + sc * s * DECK_HALF);
            let n = sa * s;
            let pa = ea - n * 0.15 + UP * (top + 0.25);
            let pc = ec - sc * s * 0.15 + UP * (top + 0.25);
            let last = i + 2 == m;
            match kind {
                BridgeKind::Girder => {
                    // a deep plate girder along each side, rust-orange like the railings
                    let girder = 1.0;
                    let lo = UP * (top - girder);
                    mb.quad([ea + UP * (top + 0.25), ec + UP * (top + 0.25), ec + lo, ea + lo], [n; 4], STEEL, M_PROP);
                    mb.quad([ea + lo, ec + lo, ec + lo - n * 0.5, ea + lo - n * 0.5], [-UP; 4], shade(STEEL, 0.5), M_PROP);
                    mb.quad([ea + UP * (top + 0.25), ec + UP * (top + 0.25), ec + UP * (top + 0.25) - n * 0.3, ea + UP * (top + 0.25) - n * 0.3], [UP; 4], shade(STEEL, 1.1), M_PROP);
                    mb.add_box(ea + n * 0.06 + UP * (top + 0.25 - girder * 0.5 - 0.12), Vec3::new(0.06, girder * 0.5 + 0.12, 0.08), rot, shade(STEEL, 0.85), M_PROP);
                    // railing: chunky posts with white caps and a thick top rail
                    mb.add_box(pa + UP * 0.5, Vec3::new(0.09, 0.5, 0.09), rot, STEEL, M_PROP);
                    mb.add_box(pa + UP * 1.04, Vec3::new(0.11, 0.05, 0.11), rot, MARK_WHITE, M_PROP);
                    mb.beam(pa + UP * 0.9, pc + UP * 0.9, 0.07, STEEL, M_PROP);
                    mb.beam(pa + UP * 0.45, pc + UP * 0.45, 0.045, shade(STEEL, 0.9), M_PROP);
                    if last {
                        mb.add_box(pc + UP * 0.5, Vec3::new(0.09, 0.5, 0.09), rot, STEEL, M_PROP);
                        mb.add_box(pc + UP * 1.04, Vec3::new(0.11, 0.05, 0.11), rot, MARK_WHITE, M_PROP);
                    }
                }
                BridgeKind::StoneArch => {} // the parapet is part of the walls below
                _ => {
                    // a slim edge beam (steel on the truss and the arch, concrete under the cables)
                    let (col, depth) = match kind {
                        BridgeKind::Truss => (STEEL, 0.75),
                        BridgeKind::Bowstring => (PAINT_WHITE, 0.95),
                        _ => (PALE_CONCRETE, 0.6),
                    };
                    let lo = UP * (top - depth);
                    mb.quad([ea + UP * (top + 0.15), ec + UP * (top + 0.15), ec + lo, ea + lo], [n; 4], shade(col, 0.95), M_PROP);
                    mb.quad([ea + lo, ec + lo, ec + lo - n * 0.6, ea + lo - n * 0.6], [-UP; 4], shade(col, 0.45), M_PROP);
                    // railing: slim posts every 2 m and two tubes, steel on the truss, pale on the others
                    let rc = if kind == BridgeKind::Truss { shade(STEEL, 0.9) } else { [0.55, 0.56, 0.57] };
                    for (p, last_post) in [(pa, false), (pc, true)] {
                        if !last_post || last {
                            mb.add_box(p + UP * 0.42, Vec3::new(0.05, 0.42, 0.05), rot, rc, M_PROP);
                        }
                    }
                    mb.beam(pa + UP * 0.86, pc + UP * 0.86, 0.05, rc, M_PROP);
                    mb.beam(pa + UP * 0.48, pc + UP * 0.48, 0.035, shade(rc, 0.9), M_PROP);
                }
            }
        }
        // ---- stone piers every 10 m from the river bed under the girder bridge
        if kind == BridgeKind::Girder && i % 5 == 2 && i + 3 < m {
            let girder = 1.0;
            let bed = w.height(a.x, a.z);
            let foot = a - UP * (a.y - bed + 1.5);
            let head = a + UP * (top - girder - 0.35);
            if head.y - bed > 1.0 {
                tapered(mb, foot, head, Vec2::new(DECK_HALF - 0.4, 1.3), Vec2::new(DECK_HALF - 1.0, 0.75), sa, STONE);
                tapered(mb, head, head + UP * 0.35, Vec2::new(DECK_HALF + 0.2, 0.95), Vec2::new(DECK_HALF + 0.2, 0.95), sa, CONCRETE);
            }
        }
    }
    match kind {
        BridgeKind::StoneArch => stone_arches(mb, w, d),
        BridgeKind::Truss => truss(mb, d),
        BridgeKind::Suspension => suspension(mb, w, d),
        BridgeKind::Bowstring => bowstring(mb, d),
        BridgeKind::Girder => {}
    }
    // ---- abutments: blocks under each end, and a red and white marker board at the start
    let girder = match kind {
        BridgeKind::Girder => 1.0,
        BridgeKind::StoneArch => 1.2,
        BridgeKind::Bowstring => 0.95,
        BridgeKind::Truss => 0.75,
        BridgeKind::Suspension => 0.6,
    };
    let abut = if kind == BridgeKind::StoneArch { ASHLAR } else if kind == BridgeKind::Girder { STONE } else { CONCRETE };
    for (k, dir) in [(0usize, 1.0f32), (m - 1, -1.0)] {
        let a = d[k];
        let s = deck_side(d, k);
        let g = w.height(a.x, a.z).min(a.y - 1.2);
        tapered(mb, Vec3::new(a.x, g - 1.0, a.z), a + UP * (top - girder - 0.05), Vec2::new(DECK_HALF + 0.6, 1.6), Vec2::new(DECK_HALF + 0.3, 1.1), s, abut);
        let f = (d[(k as i32 + dir as i32) as usize] - a).normalize_or_zero() * dir;
        for sg in [-1.0f32, 1.0] {
            let q = a + s * sg * (DECK_HALF + 0.9) - f * 1.2;
            let base = Vec3::new(q.x, w.height(q.x, q.z), q.z);
            for j in 0..4 {
                let c = if j % 2 == 0 { MARK_RED } else { MARK_WHITE };
                mb.add_box(base + UP * (0.3 + j as f32 * 0.3), Vec3::new(0.14, 0.15, 0.14), Quat::from_rotation_arc(Vec3::Z, f), c, M_PROP);
            }
        }
    }
}

/// An old stone viaduct: round arches on piers with pointed cutwaters, spandrel walls up to a
/// parapet with a pale coping, the arch rings picked out in paler voussoirs.
fn stone_arches(mb: &mut MeshBuilder, w: &World, d: &[Vec3]) {
    let m = d.len();
    let (u0, u1) = (1.0f32, (m - 2) as f32);
    let k = (((u1 - u0) / 6.0).round() as usize).max(2);
    let span = (u1 - u0) / k as f32;
    let rise = span * 2.0 * 0.46; // in metres (deck points are 2 m apart)
    let crown_below = 1.15;
    let wall = DECK_HALF + 0.25;
    let par = 0.95;
    let top = 0.06;
    // the arch's underside at u, and whether it is clear of the ground there
    let intrados = |u: f32| {
        let t = ((u - u0) / span).fract();
        let x = 2.0 * t - 1.0;
        let (p, _) = at(d, u);
        p.y - crown_below - rise * (1.0 - (1.0 - x * x).max(0.0).sqrt())
    };
    let steps = ((u1 - u0) * 4.0) as usize;
    let mut prev: Option<(f32, Vec3, Vec3, f32)> = None;
    for j in 0..=steps {
        let u = u0 + (u1 - u0) * j as f32 / steps as f32;
        let (p, s) = at(d, u);
        let iy = intrados(u);
        if let Some((pu, pp, ps, piy)) = prev {
            let blk = (j / 2) as u32;
            let tone = 0.88 + 0.22 * h1(blk * 7 + 3);
            for sg in [-1.0f32, 1.0] {
                let (e0, e1) = (pp + ps * (sg * wall), p + s * (sg * wall));
                let g0 = w.height(e0.x, e0.z) - 0.6;
                let g1 = w.height(e1.x, e1.z) - 0.6;
                let (b0, b1) = (piy.max(g0), iy.max(g1));
                let n = (ps + s).normalize_or_zero() * sg;
                // outer face of the spandrel wall, from the arch (or the ground) to the coping
                let (t0, t1) = (Vec3::new(e0.x, pp.y + top + par, e0.z), Vec3::new(e1.x, p.y + top + par, e1.z));
                mb.quad([Vec3::new(e0.x, b0, e0.z), Vec3::new(e1.x, b1, e1.z), t1, t0], [n; 4], shade(ASHLAR, tone), M_PROP);
                // a projecting string course at deck level
                let sc = |e: Vec3, y: f32| Vec3::new(e.x, y, e.z) + n * 0.08;
                mb.quad([sc(e0, pp.y - 0.12), sc(e1, p.y - 0.12), sc(e1, p.y + 0.12), sc(e0, pp.y + 0.12)], [n; 4], shade(ASHLAR_PALE, 0.95), M_PROP);
                mb.quad([sc(e0, pp.y + 0.12), sc(e1, p.y + 0.12), Vec3::new(e1.x, p.y + 0.12, e1.z), Vec3::new(e0.x, pp.y + 0.12, e0.z)], [UP; 4], ASHLAR_PALE, M_PROP);
                // the arch ring: a band of pale voussoirs just proud of the wall, where the arch is clear
                if piy > g0 + 0.2 && iy > g1 + 0.2 {
                    let v = shade(ASHLAR_PALE, 0.86 + 0.2 * h1(j as u32 * 13 + 5));
                    let vo = |e: Vec3, y: f32| Vec3::new(e.x, y, e.z) + n * 0.06;
                    mb.quad([vo(e0, piy), vo(e1, iy), vo(e1, iy + 0.75), vo(e0, piy + 0.75)], [n; 4], v, M_PROP);
                }
                // parapet: inner face, and the coping on top
                let (i0, i1) = (pp + ps * (sg * (DECK_HALF - 0.25)), p + s * (sg * (DECK_HALF - 0.25)));
                mb.quad([i0 + UP * top, i1 + UP * top, i1 + UP * (top + par), i0 + UP * (top + par)], [-n; 4], shade(ASHLAR, tone * 0.92), M_PROP);
                let (c0o, c1o) = (pp + ps * (sg * (wall + 0.08)), p + s * (sg * (wall + 0.08)));
                let (c0i, c1i) = (pp + ps * (sg * (DECK_HALF - 0.33)), p + s * (sg * (DECK_HALF - 0.33)));
                let cy = top + par + 0.12;
                mb.quad([c0i + UP * cy, c1i + UP * cy, c1o + UP * cy, c0o + UP * cy], [UP; 4], ASHLAR_PALE, M_PROP);
                mb.quad([c0o + UP * (cy - 0.14), c1o + UP * (cy - 0.14), c1o + UP * cy, c0o + UP * cy], [n; 4], shade(ASHLAR_PALE, 0.85), M_PROP);
                mb.quad([c0i + UP * (cy - 0.14), c1i + UP * (cy - 0.14), c1i + UP * cy, c0i + UP * cy], [-n; 4], shade(ASHLAR_PALE, 0.8), M_PROP);
            }
            // the underside of the arch (its soffit), facing down and in
            let (a0, a1) = (Vec3::new(pp.x, piy, pp.z), Vec3::new(p.x, iy, p.z));
            let g = w.height(p.x, p.z).max(w.height(pp.x, pp.z)) - 0.6;
            if piy.min(iy) > g {
                let sn = (a0 - a1).cross(ps).normalize_or_zero();
                let sn = if sn.y > 0.0 { -sn } else { sn };
                mb.quad([a0 - ps * wall, a1 - s * wall, a1 + s * wall, a0 + ps * wall], [sn; 4], shade(ASHLAR, 0.55), M_PROP);
            }
            let _ = pu;
        }
        prev = Some((u, p, s, iy));
    }
    // piers between the arches, down into the river bed, with pointed cutwaters up and downstream
    for q in 1..k {
        let u = u0 + span * q as f32;
        let (p, s) = at(d, u);
        let spring = p.y - crown_below - rise;
        let bed = w.height(p.x, p.z);
        if spring < bed {
            continue;
        }
        let foot = Vec3::new(p.x, bed - 1.5, p.z);
        let head = Vec3::new(p.x, spring + 0.2, p.z);
        tapered(mb, foot, head, Vec2::new(wall + 0.15, 1.5), Vec2::new(wall, 1.2), s, ASHLAR);
        let f = s.cross(UP).normalize_or_zero();
        for sg in [-1.0f32, 1.0] {
            // a triangular prism, its point out beyond the wall, topped by a little pyramid
            let base = |y: f32, grow: f32| {
                let o = p + s * (sg * (wall + 0.15 * grow));
                (Vec3::new(o.x, y, o.z) - f * (1.2 + 0.2 * grow), Vec3::new(o.x, y, o.z) + f * (1.2 + 0.2 * grow), Vec3::new(o.x, y, o.z) + s * (sg * (1.6 + 0.3 * grow)))
            };
            let (l0, r0, t0) = base(foot.y, 1.0);
            let (l1, r1, t1) = base(spring - 0.6, 0.0);
            let out = s * sg;
            facet(mb, l0, t0, t1, out - f, shade(ASHLAR, 0.82));
            facet(mb, l0, t1, l1, out - f, shade(ASHLAR, 0.82));
            facet(mb, r0, t0, t1, out + f, shade(ASHLAR, 0.98));
            facet(mb, r0, t1, r1, out + f, shade(ASHLAR, 0.98));
            let apex = Vec3::new((l1.x + r1.x) * 0.5, spring + 0.5, (l1.z + r1.z) * 0.5);
            facet(mb, l1, t1, apex, out - f + UP, shade(ASHLAR_PALE, 0.9));
            facet(mb, r1, t1, apex, out + f + UP, ASHLAR_PALE);
        }
    }
}

/// A steel through-truss: a bottom chord along each deck edge, a top chord 5 m up, Warren
/// diagonals with verticals, sloping end posts, and lattice bracing overhead.
fn truss(mb: &mut MeshBuilder, d: &[Vec3]) {
    let m = d.len();
    let (i0, i1) = (1usize, m - 2);
    let panels = ((i1 - i0) / 2).max(2);
    let node = |j: usize| i0 as f32 + (i1 - i0) as f32 * j as f32 / panels as f32;
    let off = DECK_HALF + 0.2;
    let (lo, hi) = (0.3, 5.4);
    let tone = |k: f32| shade(STEEL, k);
    for sg in [-1.0f32, 1.0] {
        let bot = |j: usize| { let (p, s) = at(d, node(j)); p + s * (sg * off) + UP * lo };
        let topn = |j: usize| { let (p, s) = at(d, node(j)); p + s * (sg * off) + UP * hi };
        let across = |j: usize| at(d, node(j)).1;
        for j in 0..panels {
            let s = across(j);
            bar(mb, bot(j), bot(j + 1), Vec2::new(0.14, 0.2), s, tone(0.9));
            if j == 0 {
                // sloping end post
                bar(mb, bot(0), topn(1), Vec2::new(0.16, 0.16), s, tone(1.0));
            } else if j == panels - 1 {
                bar(mb, topn(j), bot(j + 1), Vec2::new(0.16, 0.16), s, tone(1.0));
            } else {
                bar(mb, topn(j), topn(j + 1), Vec2::new(0.16, 0.18), s, tone(1.05));
                // Warren diagonals, falling towards mid-span
                if j < panels / 2 {
                    bar(mb, topn(j), bot(j + 1), Vec2::new(0.08, 0.1), s, tone(0.92));
                } else {
                    bar(mb, bot(j), topn(j + 1), Vec2::new(0.08, 0.1), s, tone(0.92));
                }
            }
            if j > 0 {
                bar(mb, bot(j), topn(j), Vec2::new(0.08, 0.12), s, tone(0.85));
                // a gusset plate where the members meet the top chord
                mb.add_box(topn(j) - s * (sg * 0.02), Vec3::new(0.18, 0.32, 0.32), Quat::from_rotation_arc(Vec3::Z, s.cross(UP)), tone(0.75), M_PROP);
            }
        }
    }
    // overhead: a strut across at every top node and crossed bracing between them, with a deeper
    // portal beam and knee braces at each end
    let topn = |j: usize, sg: f32| { let (p, s) = at(d, node(j)); p + s * (sg * off) + UP * hi };
    for j in 1..panels {
        let s = at(d, node(j)).1;
        let f = s.cross(UP);
        let portal = j == 1 || j == panels - 1;
        bar(mb, topn(j, -1.0), topn(j, 1.0), if portal { Vec2::new(0.25, 0.3) } else { Vec2::new(0.1, 0.12) }, f, tone(0.95));
        if portal {
            for sg in [-1.0f32, 1.0] {
                bar(mb, topn(j, sg) - UP * 1.1, topn(j, sg) - s * (sg * 1.3), Vec2::new(0.07, 0.07), f, tone(0.85));
            }
        }
        if j + 1 < panels {
            bar(mb, topn(j, -1.0), topn(j + 1, 1.0), Vec2::new(0.06, 0.06), f, tone(0.8));
            bar(mb, topn(j, 1.0), topn(j + 1, -1.0), Vec2::new(0.06, 0.06), f, tone(0.8));
        }
    }
}

/// A small suspension bridge: a pale concrete tower on each bank, main cables sagging between them
/// and back down to anchor blocks, and hangers down to the deck.
fn suspension(mb: &mut MeshBuilder, w: &World, d: &[Vec3]) {
    use crate::world::{cable_anchor, suspension_towers, TOWER_OUT};
    let m = d.len();
    let (t0, t1) = suspension_towers(d);
    let height = 13.5;
    let sag_low = 1.4; // the cable's lowest point above the deck
    for &t in &[t0, t1] {
        let (p, s) = (d[t], deck_side(d, t));
        for sg in [-1.0f32, 1.0] {
            let leg = p + s * (sg * TOWER_OUT);
            let g = w.height(leg.x, leg.z).min(p.y - 1.0);
            let foot = Vec3::new(leg.x, g - 1.0, leg.z);
            let head = Vec3::new(leg.x, p.y + height, leg.z);
            tapered(mb, foot, head, Vec2::new(0.6, 0.75), Vec2::new(0.42, 0.5), s, PALE_CONCRETE);
            // a saddle on top for the cable
            mb.add_box(head + UP * 0.2, Vec3::new(0.5, 0.2, 0.6), Quat::from_rotation_arc(Vec3::X, s), CABLE, M_PROP);
            // a plinth at deck level
            tapered(mb, Vec3::new(leg.x, g - 0.5, leg.z), Vec3::new(leg.x, p.y - 0.4, leg.z), Vec2::new(0.9, 1.0), Vec2::new(0.8, 0.9), s, CONCRETE);
        }
        // crossbeams: one under the deck, one well over the cars, one at the top
        for (y, hh) in [(-0.75, 0.35), (6.0, 0.4), (height - 0.7, 0.55)] {
            let a = p - s * TOWER_OUT + UP * y;
            let b = p + s * TOWER_OUT + UP * y;
            bar(mb, a, b, Vec2::new(0.4, hh), s.cross(UP), shade(PALE_CONCRETE, 0.95));
        }
    }
    for sg in [-1.0f32, 1.0] {
        let edge = |i: usize| d[i] + deck_side(d, i) * (sg * TOWER_OUT);
        let top0 = edge(t0) + UP * (height + 0.35);
        let top1 = edge(t1) + UP * (height + 0.35);
        let low = (t0..=t1).map(|i| d[i].y).fold(f32::MAX, f32::min) + sag_low;
        let mid_y = (top0.y + top1.y) * 0.5;
        let sag = (mid_y - low).max(1.0);
        let cable = |i: usize| {
            let t = (i - t0) as f32 / (t1 - t0) as f32;
            let p = edge(i);
            Vec3::new(p.x, top0.y + (top1.y - top0.y) * t - sag * 4.0 * t * (1.0 - t), p.z)
        };
        for i in t0..t1 {
            mb.beam(cable(i), cable(i + 1), 0.09, CABLE, M_PROP);
        }
        for i in t0 + 1..t1 {
            let e = edge(i);
            let foot = Vec3::new(e.x, d[i].y + 0.1, e.z);
            mb.beam(foot, cable(i), 0.025, shade(CABLE, 1.8), M_PROP);
            // a short outrigger from the deck edge to the hanger
            let s = deck_side(d, i);
            bar(mb, d[i] + s * (sg * (DECK_HALF - 0.1)) - UP * 0.05, foot, Vec2::new(0.12, 0.12), s.cross(UP), shade(PALE_CONCRETE, 0.8));
        }
        // back stays down to the anchors
        for (k, t, top) in [(0usize, t0, top0), (m - 1, t1, top1)] {
            let a = cable_anchor(d, k, sg);
            let g = w.height(a.x, a.z);
            let anchor = Vec3::new(a.x, g + 0.9, a.z);
            mb.beam(top, anchor, 0.09, CABLE, M_PROP);
            let s = deck_side(d, k);
            tapered(mb, Vec3::new(a.x, g - 1.0, a.z), Vec3::new(a.x, g + 1.0, a.z), Vec2::new(0.9, 1.2), Vec2::new(0.7, 0.9), s, CONCRETE);
            let _ = t;
        }
    }
}

/// A bowstring (tied) arch: a painted steel arch rib over each deck edge, hangers down to a deep
/// tie girder, braced together overhead where the arches are high enough to clear the traffic.
fn bowstring(mb: &mut MeshBuilder, d: &[Vec3]) {
    let m = d.len();
    let (i0, i1) = (1usize, m - 2);
    let off = DECK_HALF + 0.35;
    let rise = ((i1 - i0) as f32 * 2.0 * 0.16).min(10.0);
    let steps = (i1 - i0) * 2;
    let rib = |u: f32, sg: f32| {
        let t = (u - i0 as f32) / (i1 - i0) as f32;
        let (p, s) = at(d, u);
        p + s * (sg * off) + UP * (0.3 + rise * 4.0 * t * (1.0 - t))
    };
    for sg in [-1.0f32, 1.0] {
        for k in 0..steps {
            let (ua, ub) = (i0 as f32 + k as f32 * 0.5, i0 as f32 + (k + 1) as f32 * 0.5);
            let s = at(d, ua).1;
            bar(mb, rib(ua, sg), rib(ub, sg), Vec2::new(0.22, 0.3), s, PAINT_WHITE);
        }
        // hangers every 4 m
        for i in (i0 + 2..i1 - 1).step_by(2) {
            let (p, s) = at(d, i as f32);
            let foot = p + s * (sg * off) + UP * 0.2;
            mb.beam(foot, rib(i as f32, sg), 0.035, shade(CABLE, 2.2), M_PROP);
        }
        // the springings: a heavy block where each arch meets the tie
        for u in [i0 as f32, i1 as f32] {
            let (p, s) = at(d, u);
            mb.add_box(p + s * (sg * off) + UP * 0.1, Vec3::new(0.35, 0.55, 0.9), Quat::from_rotation_arc(Vec3::Z, s.cross(UP)), shade(PAINT_WHITE, 0.85), M_PROP);
        }
    }
    // overhead bracing where it clears the cars by plenty
    let mut last: Option<f32> = None;
    for k in 0..=steps {
        let u = i0 as f32 + k as f32 * 0.5;
        if rib(u, 1.0).y - at(d, u).0.y < 6.2 || k % 3 != 0 {
            continue;
        }
        let f = at(d, u).1.cross(UP);
        bar(mb, rib(u, -1.0), rib(u, 1.0), Vec2::new(0.12, 0.16), f, shade(PAINT_WHITE, 0.92));
        if let Some(pu) = last {
            bar(mb, rib(pu, -1.0), rib(u, 1.0), Vec2::new(0.06, 0.06), f, shade(PAINT_WHITE, 0.8));
            bar(mb, rib(pu, 1.0), rib(u, -1.0), Vec2::new(0.06, 0.06), f, shade(PAINT_WHITE, 0.8));
        }
        last = Some(u);
    }
}

/// A run of W-beam guardrail: galvanised steel beam on dark posts with spacer blocks, an amber
/// reflector every few posts, and the ends turned down into the ground.
pub fn build_guardrail(mb: &mut MeshBuilder, w: &World, g: &Guardrail) {
    // the beam's cross-section: (towards the road from the post line, height above the road)
    const W: [(f32, f32); 7] = [(0.20, RAIL_TOP - 0.33), (0.28, RAIL_TOP - 0.29), (0.28, RAIL_TOP - 0.21), (0.22, RAIL_TOP - 0.165), (0.28, RAIL_TOP - 0.12), (0.28, RAIL_TOP - 0.04), (0.20, RAIL_TOP)];
    let n = g.pts.len();
    // ends: the beam dips down into the ground over the last 2 m
    let dip = |i: usize| if i == 0 || i + 1 == n { 0.45 } else { 0.0 };
    let sec = |i: usize, k: usize| {
        let (p, o) = (g.pts[i], g.out[i]);
        let (x, y) = W[k];
        p - o * x + UP * (y - dip(i))
    };
    for i in 0..n - 1 {
        let (oa, oc) = (g.out[i], g.out[i + 1]);
        let inward = -(oa + oc).normalize_or_zero();
        for k in 0..W.len() - 1 {
            let (a0, a1, c0, c1) = (sec(i, k), sec(i, k + 1), sec(i + 1, k), sec(i + 1, k + 1));
            let along = c0 - a0;
            let mut nrm = (a1 - a0).cross(along).normalize_or_zero();
            if nrm.dot(inward) < 0.0 {
                nrm = -nrm;
            }
            // the ridges catch the light, the valleys sit in shade
            let lit = 0.8 + 0.35 * nrm.y.max(0.0) + 0.15 * (1.0 - nrm.y.abs());
            mb.quad([a0, c0, c1, a1], [nrm; 4], shade(GALV, lit), M_PROP);
        }
        // back of the beam and its top edge
        let (b0, b1, b2, b3) = (sec(i, 0), sec(i + 1, 0), sec(i + 1, W.len() - 1), sec(i, W.len() - 1));
        let back = |p: Vec3, o: Vec3| p + o * 0.03;
        mb.quad([back(b0, oa), back(b1, oc), back(b2, oc), back(b3, oa)], [(oa + oc).normalize_or_zero(); 4], shade(GALV, 0.6), M_PROP);
        mb.quad([b3, b2, back(b2, oc), back(b3, oa)], [UP; 4], shade(GALV, 1.15), M_PROP);
    }
    for i in 0..n {
        let (p, o) = (g.pts[i], g.out[i]);
        let f = o.cross(UP);
        let rot = Quat::from_rotation_arc(Vec3::X, o);
        let ground = w.height(p.x, p.z).min(p.y) - 0.3;
        let top = p.y + RAIL_TOP - 0.06 - dip(i);
        // the post (an I-section, near enough), and a spacer block holding the beam off it
        mb.add_box(Vec3::new(p.x, (ground + top) * 0.5, p.z), Vec3::new(0.06, (top - ground) * 0.5, 0.075), rot, [0.13, 0.13, 0.14], M_PROP);
        mb.add_box(p - o * 0.13 + UP * (RAIL_TOP - 0.18 - dip(i)), Vec3::new(0.07, 0.14, 0.06), rot, [0.16, 0.16, 0.17], M_PROP);
        if i % 4 == 2 && i + 1 < n {
            let q = sec(i, 2) - o * 0.01 + f * 0.0;
            mb.add_box(q + UP * 0.03, Vec3::new(0.012, 0.045, 0.06), rot, [1.0, 0.62, 0.08], M_PROP);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::geom::MeshBuilder;

    /// Bridges and guardrails stay cheap: they go in the one static structures buffer, drawn in a
    /// single call (and once more for shadows).
    #[test]
    fn structures_stay_light() {
        for st in crate::stages::STAGES.iter() {
            let w = crate::world::World::generate_with(st.seed, st.layout());
            let (mut b, mut g) = (MeshBuilder::default(), MeshBuilder::default());
            for x in &w.bridges {
                super::build_bridge(&mut b, &w, x);
            }
            for x in &w.guardrails {
                super::build_guardrail(&mut g, &w, x);
            }
            println!("{}: bridges {} vertices, guardrails {} vertices", st.name, b.verts.len(), g.verts.len());
            assert!(b.verts.len() < 30_000 * w.bridges.len().max(1), "{}", st.name);
            assert!(g.verts.len() < 120_000, "{}", st.name);
        }
    }
}
