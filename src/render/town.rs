//! The open world's built things: houses, shops, tower blocks, warehouses and barns along the
//! roads, the lighthouse and the summit mast, and the paint on the tarmac.
use glam::{Quat, Vec2, Vec3};

use super::geom::{MeshBuilder, M_PROP};
use super::nature::M_LAMP;
use crate::world::{Building, RoadKind, World};

const GLASS: [f32; 3] = [0.055, 0.07, 0.09];
const FRAME: [f32; 3] = [0.75, 0.74, 0.70];
const DOOR: [f32; 3] = [0.20, 0.13, 0.08];
const ROOFS: [[f32; 3]; 4] = [[0.30, 0.10, 0.07], [0.20, 0.21, 0.23], [0.34, 0.22, 0.14], [0.16, 0.17, 0.16]];
const PAINT_WHITE: [f32; 3] = [0.78, 0.78, 0.74];
const PAINT_YELLOW: [f32; 3] = [0.80, 0.62, 0.16];

fn shade(c: [f32; 3], k: f32) -> [f32; 3] {
    [c[0] * k, c[1] * k, c[2] * k]
}

fn pick(b: &Building, salt: u32) -> f32 {
    let mut h = (b.pos.x.to_bits() ^ b.pos.z.to_bits().rotate_left(13) ^ salt.wrapping_mul(0x9E37_79B1)).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65_536.0
}

/// Windows (and a door) on one wall: `o` its bottom-left corner, `along` running across it, `out`
/// its outward normal.
#[allow(clippy::too_many_arguments)]
fn windows(mb: &mut MeshBuilder, o: Vec3, along: Vec3, out: Vec3, width: f32, height: f32, floor: f32, door: bool, shop: bool) {
    let up = Vec3::Y;
    let cols = ((width - 1.6) / 3.2).floor().max(1.0) as usize;
    let gap = width / cols as f32;
    let floors = ((height - 0.6) / floor).floor().max(1.0) as usize;
    let lift = out * 0.04;
    for f in 0..floors {
        for c in 0..cols {
            let mid = o + along * (gap * (c as f32 + 0.5)) + up * (f as f32 * floor) + lift;
            if f == 0 && door && c == cols / 2 {
                let (a, b) = (mid - along * 0.55, mid + along * 0.55);
                mb.quad([a + up * 0.05, b + up * 0.05, b + up * 2.15, a + up * 2.15], [out; 4], DOOR, M_PROP);
                continue;
            }
            if f == 0 && shop {
                // a wide shop window
                let (a, b) = (mid - along * (gap * 0.42), mid + along * (gap * 0.42));
                mb.quad([a + up * 0.5, b + up * 0.5, b + up * 2.6, a + up * 2.6], [out; 4], GLASS, M_PROP);
                continue;
            }
            let (w, h0, h1) = (0.55f32.min(gap * 0.3), floor * 0.33, floor * 0.80);
            let (a, b) = (mid - along * w, mid + along * w);
            mb.quad([a + up * (h0 - 0.08), b + up * (h0 - 0.08), b + up * (h1 + 0.08), a + up * (h1 + 0.08)], [out; 4], FRAME, M_PROP);
            let (a, b) = (a + along * 0.08, b - along * 0.08);
            mb.quad([a + up * h0 + out * 0.02, b + up * h0 + out * 0.02, b + up * h1 + out * 0.02, a + up * h1 + out * 0.02], [out; 4], GLASS, M_PROP);
        }
    }
}

/// A pitched roof over a box: ridge along `ridge` (unit), `span` the half width across it,
/// `len` half the length along it, sitting on `top` (centre of the wall tops).
fn pitched(mb: &mut MeshBuilder, top: Vec3, ridge: Vec3, across: Vec3, len: f32, span: f32, rise: f32, col: [f32; 3], wall: [f32; 3]) {
    let up = Vec3::Y;
    let over = 0.45;
    let (l, s) = (len + over, span + over);
    let peak = top + up * rise;
    let eave = -rise * over / span;
    for sd in [-1.0f32, 1.0] {
        let a = top + across * (s * sd) + up * eave;
        let quad = [a - ridge * l, a + ridge * l, peak + ridge * l, peak - ridge * l];
        let n = (across * sd * rise / span + up).normalize();
        mb.quad(quad, [n; 4], col, M_PROP);
        // underside of the overhang
        mb.quad(quad.map(|p| p - up * 0.12), [-up; 4], shade(col, 0.4), M_PROP);
    }
    // the gable ends, in the wall colour
    for e in [-1.0f32, 1.0] {
        let c = top + ridge * (len * e);
        let (a, b, p) = (c - across * span, c + across * span, c + up * rise);
        let n = ridge * e;
        mb.quad([a, b, p, p], [n; 4], wall, M_PROP);
    }
}

fn building(mb: &mut MeshBuilder, b: &Building) {
    let up = Vec3::Y;
    let rot = Quat::from_rotation_y(b.yaw);
    let (ax, az) = (rot * Vec3::X, rot * Vec3::Z);
    let (hx, tall, hz) = (b.size.x, b.size.y, b.size.z);
    let base = b.pos - up * 0.8;
    let h = tall + 0.8;
    let wall = b.color;
    match b.kind {
        5 => return lighthouse(mb, b),
        6 => return mast(mb, b),
        _ => {}
    }
    mb.add_box(base + up * (h * 0.5), Vec3::new(hx, h * 0.5, hz), rot, wall, M_PROP);
    // a plinth
    mb.add_box(base + up * 0.55, Vec3::new(hx + 0.12, 0.55, hz + 0.12), rot, shade(wall, 0.6), M_PROP);
    let floor = match b.kind {
        2 => tall + 1.0,
        3 => 3.3,
        4 => tall + 1.0,
        _ => 3.0,
    };
    // windows on all four walls; the front (+z) gets the door
    let foot = b.pos + up * 0.1;
    let faces = [(az, ax, hx, hz, true), (-az, -ax, hx, hz, false), (ax, -az, hz, hx, false), (-ax, az, hz, hx, false)];
    for (k, (out, along, half_w, half_d, front)) in faces.into_iter().enumerate() {
        let o = foot + out * half_d - along * half_w;
        match b.kind {
            2 | 4 => {
                if front || (b.kind == 4 && k == 1) {
                    // a big roller door / barn door
                    let w = (half_w * 0.9).min(4.0);
                    let mid = foot + out * (half_d + 0.04);
                    let dh = (tall * 0.75).min(5.0);
                    let col = if b.kind == 4 { [0.42, 0.10, 0.07] } else { [0.48, 0.50, 0.50] };
                    mb.quad([mid - along * w, mid + along * w, mid + along * w + up * dh, mid - along * w + up * dh], [out; 4], col, M_PROP);
                    if b.kind == 4 {
                        // white cross bracing
                        for (p, q) in [(mid - along * w, mid + along * w + up * dh), (mid + along * w, mid - along * w + up * dh)] {
                            let (p, q) = (p + out * 0.06, q + out * 0.06);
                            mb.beam(p, q, 0.09, FRAME, M_PROP);
                        }
                    }
                }
                if b.kind == 2 {
                    // a strip of high windows
                    let y = tall - 1.4;
                    for c in 0..((half_w * 2.0 / 4.0) as usize) {
                        let m = o + along * (2.0 + c as f32 * 4.0) + up * y + out * 0.04;
                        mb.quad([m - along * 1.2, m + along * 1.2, m + along * 1.2 + up * 0.7, m - along * 1.2 + up * 0.7], [out; 4], GLASS, M_PROP);
                    }
                }
            }
            _ => windows(mb, o, along, out, half_w * 2.0, tall, floor, front, front && b.kind == 1),
        }
    }
    let top = b.pos + up * tall;
    let roof = ROOFS[(pick(b, 7) * 4.0) as usize % 4];
    match b.kind {
        0 => pitched(mb, top, ax, az, hx, hz, hz * 0.75, roof, wall),
        4 => pitched(mb, top, az, ax, hz, hx, hx * 0.85, [0.22, 0.23, 0.24], wall),
        2 => pitched(mb, top, ax, az, hx, hz, hz * 0.22, [0.40, 0.42, 0.43], wall),
        _ => {
            // flat roof: a parapet round a dark deck, with plant on the top of tall ones
            mb.add_box(top + up * 0.02, Vec3::new(hx - 0.2, 0.04, hz - 0.2), rot, [0.12, 0.12, 0.12], M_PROP);
            for (c, hs) in [(az * hz, Vec3::new(hx, 0.4, 0.15)), (-az * hz, Vec3::new(hx, 0.4, 0.15)), (ax * hx, Vec3::new(0.15, 0.4, hz)), (-ax * hx, Vec3::new(0.15, 0.4, hz))] {
                mb.add_box(top + c + up * 0.4, hs, rot, shade(wall, 0.85), M_PROP);
            }
            if b.kind == 3 {
                mb.add_box(top + ax * (hx * 0.3) + up * 1.3, Vec3::new(hx * 0.25, 1.3, hz * 0.3), rot, [0.45, 0.46, 0.47], M_PROP);
            }
            if b.kind == 1 {
                // a coloured awning over the shop front
                let awn = [[0.65, 0.12, 0.08], [0.10, 0.35, 0.50], [0.15, 0.40, 0.20], [0.70, 0.52, 0.10]][(pick(b, 3) * 4.0) as usize % 4];
                let c = b.pos + az * (hz + 0.8) + up * 3.0;
                let (p0, p1) = (c - ax * hx * 0.85 - az * 0.8 + up * 0.5, c + ax * hx * 0.85 - az * 0.8 + up * 0.5);
                let (q0, q1) = (c - ax * hx * 0.85 + az * 0.8, c + ax * hx * 0.85 + az * 0.8);
                let n = (up + az * 0.6).normalize();
                mb.quad([p0, p1, q1, q0], [n; 4], awn, M_PROP);
                mb.quad([q0, q1, q1 - up * 0.35, q0 - up * 0.35], [az; 4], shade(awn, 0.8), M_PROP);
            }
        }
    }
}

fn lighthouse(mb: &mut MeshBuilder, b: &Building) {
    let up = Vec3::Y;
    let p = b.pos - up * 0.5;
    let h = b.size.y;
    let (r0, r1) = (b.size.x, b.size.x * 0.62);
    let bands = 6;
    let mut t = MeshBuilder::default();
    for k in 0..bands {
        let (a, c) = (k as f32 / bands as f32, (k + 1) as f32 / bands as f32);
        let col = if k % 2 == 0 { [0.85, 0.84, 0.80] } else { [0.62, 0.06, 0.04] };
        t.lathe(&[(a * h, r0 + (r1 - r0) * a), (c * h, r0 + (r1 - r0) * c)], 16, 1, col, M_PROP, false);
    }
    // gallery, glowing lantern, black cap
    t.lathe(&[(h, r1 + 0.9), (h + 0.3, r1 + 0.9)], 16, 1, [0.1, 0.1, 0.1], M_PROP, false);
    t.lathe(&[(h + 0.3, r1 * 0.75), (h + 2.6, r1 * 0.75)], 12, 1, [1.0, 0.85, 0.5], M_LAMP, false);
    t.lathe(&[(h + 2.6, r1 * 0.95), (h + 3.8, 0.2)], 12, 1, [0.08, 0.08, 0.08], M_PROP, false);
    for v in &mut t.verts {
        v.pos = (Vec3::from(v.pos) + p).to_array();
    }
    append(mb, t);
}

fn mast(mb: &mut MeshBuilder, b: &Building) {
    let up = Vec3::Y;
    let h = b.size.y;
    let rot = Quat::from_rotation_y(b.yaw);
    let (ax, az) = (rot * Vec3::X, rot * Vec3::Z);
    let w0 = b.size.x;
    let leg = |k: usize, y: f32| {
        let s = w0 * (1.0 - 0.8 * y / h);
        let (u, v) = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)][k];
        b.pos + ax * (s * u) + az * (s * v) + up * y
    };
    let seg = 8;
    for i in 0..seg {
        let (y0, y1) = (i as f32 / seg as f32 * h, (i + 1) as f32 / seg as f32 * h);
        let col = if i % 2 == 0 { b.color } else { [0.85, 0.85, 0.82] };
        for k in 0..4 {
            mb.beam(leg(k, y0), leg(k, y1), 0.12, col, M_PROP);
            mb.beam(leg(k, y0), leg((k + 1) % 4, y1), 0.05, col, M_PROP);
            mb.beam(leg(k, y1), leg((k + 1) % 4, y1), 0.06, col, M_PROP);
        }
    }
    // dishes and a red light on top
    mb.add_box(b.pos + up * (h * 0.7) + ax * 0.9, Vec3::new(0.08, 0.6, 0.6), rot, [0.8, 0.8, 0.8], M_PROP);
    mb.add_box(b.pos + up * (h * 0.55) - az * 0.9, Vec3::new(0.6, 0.6, 0.08), rot, [0.8, 0.8, 0.8], M_PROP);
    mb.add_box(b.pos + up * (h + 0.3), Vec3::splat(0.25), rot, [1.0, 0.12, 0.05], M_LAMP);
    mb.add_box(b.pos + up * 0.3, Vec3::new(w0 + 0.5, 0.3, w0 + 0.5), rot, [0.4, 0.4, 0.4], M_PROP);
}

fn append(mb: &mut MeshBuilder, t: MeshBuilder) {
    let base = mb.verts.len() as u32;
    mb.verts.extend(t.verts);
    mb.idx.extend(t.idx.into_iter().map(|i| i + base));
}

/// Lane markings on a road: a line `off` metres from the centre (`width` wide), dashed or solid.
fn paint_line(mb: &mut MeshBuilder, w: &World, pts: &[Vec3], closed: bool, off: f32, width: f32, dash: Option<(f32, f32)>, col: [f32; 3]) {
    let m = pts.len();
    let segs = if closed { m } else { m - 1 };
    let side = |i: usize| {
        let (a, b) = (pts[(i + m - 1) % m], pts[(i + 1) % m]);
        let (a, b) = if closed { (a, b) } else { (pts[i.saturating_sub(1)], pts[(i + 1).min(m - 1)]) };
        let f = Vec2::new(b.x - a.x, b.z - a.z).normalize_or_zero();
        Vec3::new(-f.y, 0.0, f.x)
    };
    let on_ground = |p: Vec3| Vec3::new(p.x, w.height(p.x, p.z) + 0.045, p.z);
    let mut along = 0.0f32;
    for i in 0..segs {
        let j = (i + 1) % m;
        let step = Vec2::new(pts[j].x - pts[i].x, pts[j].z - pts[i].z).length();
        let lit = dash.is_none_or(|(on, period)| along.rem_euclid(period) < on);
        along += step;
        if !lit {
            continue;
        }
        let (si, sj) = (side(i), side(j));
        let (ci, cj) = (pts[i] + si * off, pts[j] + sj * off);
        let q = [on_ground(ci - si * width * 0.5), on_ground(cj - sj * width * 0.5), on_ground(cj + sj * width * 0.5), on_ground(ci + si * width * 0.5)];
        mb.quad(q, [Vec3::Y; 4], col, M_PROP);
    }
}

/// Everything the open world adds to the structures mesh.
pub fn build_town(mb: &mut MeshBuilder, w: &World) {
    for b in &w.buildings {
        building(mb, b);
    }
    // the highway: a double yellow line down the middle, dashed white between the lanes (the
    // ground shader paints the edge lines)
    let ring = &w.centerline;
    for s in [-1.0f32, 1.0] {
        paint_line(mb, w, ring, true, s * 0.2, 0.13, None, PAINT_YELLOW);
        paint_line(mb, w, ring, true, s * 4.0, 0.15, Some((3.0, 9.0)), PAINT_WHITE);
    }
    for r in &w.roads {
        match r.kind {
            RoadKind::Main => paint_line(mb, w, &r.pts, r.closed, 0.0, 0.14, Some((3.0, 9.0)), PAINT_WHITE),
            RoadKind::Street => paint_line(mb, w, &r.pts, r.closed, 0.0, 0.12, Some((2.0, 6.0)), PAINT_WHITE),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The open world's structures stay a reasonable size for one draw call.
    #[test]
    fn town_mesh_is_modest() {
        let w = World::generate_island(211);
        let mut mb = MeshBuilder::default();
        build_town(&mut mb, &w);
        let all = super::super::nature::build_structures(&w);
        println!("town: {} vertices, {} triangles; all structures {} vertices", mb.verts.len(), mb.idx.len() / 3, all.verts.len());
        assert!(mb.verts.len() < 600_000);
        assert!(mb.verts.iter().all(|v| v.pos.iter().all(|c| c.is_finite())));
    }
}
