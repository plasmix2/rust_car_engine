//! The garage: a workshop the car stands in while it is chosen, painted and set up. It sits far
//! above the stage, so nothing of the world shows (the renderer skips the world while it is open).
//! Built in metres around the car: floor at y = 0, the car on a turntable at the middle, its nose
//! towards -z and the roller door.
use glam::{Quat, Vec3};

use super::geom::MeshBuilder;

/// Where the garage floor's centre is in the world.
pub const ORIGIN: Vec3 = Vec3::new(0.0, 600.0, 0.0);
/// Half the room across (x) and along (z), and its height.
pub const HALF_X: f32 = 8.0;
pub const HALF_Z: f32 = 9.0;
pub const HEIGHT: f32 = 5.2;
/// Radius of the turntable the car stands on.
pub const TABLE_R: f32 = 3.3;

/// lit like a prop, with no shading tricks
const M_PROP: f32 = 7.0;
/// glows (ceiling panels, the turntable's ring)
const M_GLOW: f32 = 12.0;
/// floor and walls: catches the car's soft shadow and a little reflection (scene shader case 13)
const M_ROOM: f32 = 13.0;

const ORANGE: [f32; 3] = [0.80, 0.20, 0.012];

fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32
}

fn flat(b: &mut MeshBuilder, p: [Vec3; 4], c: [f32; 3], m: f32) {
    let n = (p[1] - p[0]).cross(p[3] - p[0]).normalize_or_zero();
    b.quad(p, [n; 4], c, m);
}

/// A horizontal rectangle at height y facing up (or down), x0..x1 by z0..z1.
fn floor_rect(b: &mut MeshBuilder, x0: f32, x1: f32, z0: f32, z1: f32, y: f32, c: [f32; 3], m: f32, up: bool) {
    let n = if up { Vec3::Y } else { Vec3::NEG_Y };
    b.quad([Vec3::new(x0, y, z0), Vec3::new(x1, y, z0), Vec3::new(x1, y, z1), Vec3::new(x0, y, z1)], [n; 4], c, m);
}

/// The room itself: floor, walls, ceiling and its lights. Casts no shadows (the ceiling would
/// put the whole room in the dark).
pub fn build_shell() -> MeshBuilder {
    let mut b = MeshBuilder::default();
    let (hx, hz, h) = (HALF_X, HALF_Z, HEIGHT);

    // ---- polished concrete floor in 1 m slabs, each a shade apart
    let (nx, nz) = ((hx * 2.0) as i32, (hz * 2.0) as i32);
    for i in 0..nx {
        for j in 0..nz {
            let (x0, z0) = (-hx + i as f32, -hz + j as f32);
            let k = 0.92 + 0.10 * hash(i, j);
            let c = [0.105 * k, 0.102 * k, 0.098 * k];
            // the turntable covers the middle
            let (cx, cz) = (x0 + 0.5, z0 + 0.5);
            if (cx * cx + cz * cz).sqrt() < TABLE_R - 0.75 {
                continue;
            }
            floor_rect(&mut b, x0, x0 + 1.0, z0, z0 + 1.0, 0.0, c, M_ROOM, true);
        }
    }
    // ---- turntable: a dark disc, a fine glowing ring round its rim
    let segs = 72;
    let ring = |b: &mut MeshBuilder, r0: f32, r1: f32, y: f32, c: [f32; 3], m: f32| {
        for s in 0..segs {
            let a0 = s as f32 / segs as f32 * std::f32::consts::TAU;
            let a1 = (s + 1) as f32 / segs as f32 * std::f32::consts::TAU;
            let p = |r: f32, a: f32| Vec3::new(r * a.cos(), y, r * a.sin());
            b.quad([p(r0, a0), p(r1, a0), p(r1, a1), p(r0, a1)], [Vec3::Y; 4], c, m);
        }
    };
    ring(&mut b, 0.0, TABLE_R, 0.012, [0.035, 0.036, 0.040], M_ROOM);
    ring(&mut b, TABLE_R, TABLE_R + 0.06, 0.014, [1.0, 0.45, 0.10], M_GLOW);
    ring(&mut b, TABLE_R + 0.06, TABLE_R + 0.9, 0.004, [0.07, 0.07, 0.072], M_ROOM);
    // fill between the slabs that were left out and the outer ring
    for i in 0..nx {
        for j in 0..nz {
            let (x0, z0) = (-hx + i as f32, -hz + j as f32);
            let (cx, cz) = (x0 + 0.5, z0 + 0.5);
            if (cx * cx + cz * cz).sqrt() < TABLE_R - 0.75 {
                floor_rect(&mut b, x0, x0 + 1.0, z0, z0 + 1.0, -0.002, [0.07, 0.07, 0.072], M_ROOM, true);
            }
        }
    }
    // painted bay lines either side
    for sx in [-1.0f32, 1.0] {
        let x = sx * 5.2;
        floor_rect(&mut b, x - 0.06, x + 0.06, -6.0, 6.0, 0.003, [0.55, 0.42, 0.02], M_ROOM, true);
        for z in [-6.0f32, 6.0] {
            let (a, c) = if sx < 0.0 { (-hx + 0.4, x) } else { (x, hx - 0.4) };
            floor_rect(&mut b, a, c, z - 0.06, z + 0.06, 0.003, [0.55, 0.42, 0.02], M_ROOM, true);
        }
    }

    // ---- walls: dark lower panels, an orange stripe, lighter panels above with seams
    let wall = |b: &mut MeshBuilder, a: Vec3, c: Vec3, inward: Vec3| {
        let len = (c - a).length();
        let along = (c - a) / len;
        let bands: [(f32, f32, [f32; 3]); 5] = [
            (0.0, 0.14, [0.02, 0.02, 0.022]),
            (0.14, 1.20, [0.045, 0.046, 0.05]),
            (1.20, 1.32, ORANGE),
            (1.32, 4.6, [0.13, 0.13, 0.135]),
            (4.6, HEIGHT, [0.06, 0.06, 0.065]),
        ];
        let panel = 2.0;
        let n = (len / panel).round().max(1.0) as i32;
        for k in 0..n {
            let s0 = a + along * (k as f32 * len / n as f32);
            let s1 = a + along * ((k + 1) as f32 * len / n as f32);
            for (bi, (y0, y1, col)) in bands.iter().enumerate() {
                let shade = if bi == 3 { 0.9 + 0.12 * hash(k, (a.x + a.z) as i32) } else { 1.0 };
                let c = [col[0] * shade, col[1] * shade, col[2] * shade];
                let m = if bi == 2 { M_PROP } else { M_ROOM };
                b.quad([s0 + Vec3::Y * *y0, s1 + Vec3::Y * *y0, s1 + Vec3::Y * *y1, s0 + Vec3::Y * *y1], [inward; 4], c, m);
            }
            // a dark seam between panels
            let seam = s1 + inward * 0.01;
            b.quad([seam - along * 0.015 + Vec3::Y * 1.32, seam + along * 0.015 + Vec3::Y * 1.32, seam + along * 0.015 + Vec3::Y * 4.6, seam - along * 0.015 + Vec3::Y * 4.6], [inward; 4], [0.03, 0.03, 0.032], M_ROOM);
        }
    };
    wall(&mut b, Vec3::new(-hx, 0.0, -hz), Vec3::new(hx, 0.0, -hz), Vec3::Z);
    wall(&mut b, Vec3::new(hx, 0.0, hz), Vec3::new(-hx, 0.0, hz), Vec3::NEG_Z);
    wall(&mut b, Vec3::new(-hx, 0.0, hz), Vec3::new(-hx, 0.0, -hz), Vec3::X);
    wall(&mut b, Vec3::new(hx, 0.0, -hz), Vec3::new(hx, 0.0, hz), Vec3::NEG_X);

    // ---- roller door in the far wall, ahead of the car: ribbed slats in a steel frame
    let (dw, dh) = (3.6, 4.0);
    let z = -hz + 0.03;
    let slats = 28;
    for i in 0..slats {
        let y0 = i as f32 / slats as f32 * dh;
        let y1 = (i + 1) as f32 / slats as f32 * dh;
        let ym = (y0 + y1) * 0.5;
        let up = Vec3::new(0.0, 0.5, 1.0).normalize();
        let dn = Vec3::new(0.0, -0.5, 1.0).normalize();
        let c = [0.20, 0.205, 0.21];
        b.quad([Vec3::new(-dw, y0, z), Vec3::new(dw, y0, z), Vec3::new(dw, ym, z + 0.02), Vec3::new(-dw, ym, z + 0.02)], [dn; 4], c, M_PROP);
        b.quad([Vec3::new(-dw, ym, z + 0.02), Vec3::new(dw, ym, z + 0.02), Vec3::new(dw, y1, z), Vec3::new(-dw, y1, z)], [up; 4], c, M_PROP);
    }
    for sx in [-1.0f32, 1.0] {
        b.add_box(Vec3::new(sx * (dw + 0.1), dh * 0.5, z + 0.05), Vec3::new(0.1, dh * 0.5 + 0.1, 0.06), Quat::IDENTITY, [0.05, 0.05, 0.055], M_PROP);
    }
    b.add_box(Vec3::new(0.0, dh + 0.25, z + 0.12), Vec3::new(dw + 0.2, 0.25, 0.14), Quat::IDENTITY, [0.05, 0.05, 0.055], M_PROP);

    // ---- ceiling, with three rows of long light panels in housings
    floor_rect(&mut b, -hx, hx, -hz, hz, h, [0.025, 0.025, 0.028], M_ROOM, false);
    for x in [-4.0f32, 0.0, 4.0] {
        b.add_box(Vec3::new(x, h - 0.06, 0.0), Vec3::new(0.26, 0.06, 6.3), Quat::IDENTITY, [0.03, 0.03, 0.032], M_PROP);
        floor_rect(&mut b, x - 0.18, x + 0.18, -6.1, 6.1, h - 0.125, [1.0, 0.97, 0.92], M_GLOW, false);
    }
    // a light box on each side wall, above the stripe
    for sx in [-1.0f32, 1.0] {
        let x = sx * (hx - 0.04);
        for z in [-4.5f32, 0.0, 4.5] {
            let n = Vec3::new(-sx, 0.0, 0.0);
            let p = |dz: f32, y: f32| Vec3::new(x, y, z + dz);
            b.quad([p(-1.2, 3.6), p(1.2, 3.6), p(1.2, 3.75), p(-1.2, 3.75)], [n; 4], [0.9, 0.86, 0.8], M_GLOW);
        }
    }
    b
}

/// Things standing about the workshop. They cast shadows.
pub fn build_props() -> MeshBuilder {
    let mut b = MeshBuilder::default();
    let (hx, hz) = (HALF_X, HALF_Z);
    let steel = [0.30, 0.31, 0.33];
    let dark = [0.03, 0.03, 0.035];

    // ---- tool chests along the right wall: red, with drawer lines and handles
    for (k, z) in [-3.6f32, -2.2, -0.8].iter().enumerate() {
        let x = hx - 0.35;
        let red = if k == 1 { [0.55, 0.03, 0.02] } else { [0.62, 0.04, 0.025] };
        let hgt = if k == 1 { 1.0 } else { 0.95 };
        b.add_box(Vec3::new(x, 0.08 + hgt * 0.5, *z), Vec3::new(0.3, hgt * 0.5, 0.62), Quat::IDENTITY, red, M_PROP);
        for d in 0..6 {
            let y = 0.08 + 0.1 + d as f32 * hgt / 6.5;
            b.add_box(Vec3::new(x - 0.305, y + 0.06, *z), Vec3::new(0.01, 0.005, 0.6), Quat::IDENTITY, dark, M_PROP);
            b.add_box(Vec3::new(x - 0.32, y + 0.035, *z), Vec3::new(0.012, 0.012, 0.22), Quat::IDENTITY, steel, M_PROP);
        }
        // casters
        for (dx, dz) in [(-0.22, -0.55), (0.22, -0.55), (-0.22, 0.55), (0.22, 0.55)] {
            b.add_box(Vec3::new(x + dx, 0.04, z + dz), Vec3::new(0.03, 0.04, 0.04), Quat::IDENTITY, dark, M_PROP);
        }
        // a rubber mat on top
        b.add_box(Vec3::new(x, 0.08 + hgt + 0.006, *z), Vec3::new(0.3, 0.006, 0.62), Quat::IDENTITY, dark, M_PROP);
    }
    // a few tools on top of the middle chest
    b.add_box(Vec3::new(hx - 0.4, 1.12, -2.1), Vec3::new(0.12, 0.04, 0.2), Quat::from_rotation_y(0.4), [0.75, 0.55, 0.02], M_PROP);
    b.add_box(Vec3::new(hx - 0.35, 1.11, -2.5), Vec3::new(0.02, 0.02, 0.16), Quat::from_rotation_y(-0.3), steel, M_PROP);

    // ---- workbench along the left wall, a pegboard behind it
    let x = -hx + 0.45;
    b.add_box(Vec3::new(x, 0.92, -1.5), Vec3::new(0.38, 0.04, 1.6), Quat::IDENTITY, [0.24, 0.14, 0.07], M_PROP);
    for (dx, dz) in [(-0.32, -1.5), (0.32, -1.5), (-0.32, 1.5), (0.32, 1.5)] {
        b.add_box(Vec3::new(x + dx, 0.45, -1.5 + dz), Vec3::new(0.03, 0.45, 0.03), Quat::IDENTITY, [0.12, 0.12, 0.13], M_PROP);
    }
    b.add_box(Vec3::new(x, 0.25, -1.5), Vec3::new(0.34, 0.015, 1.52), Quat::IDENTITY, [0.12, 0.12, 0.13], M_PROP);
    b.add_box(Vec3::new(-hx + 0.03, 1.75, -1.5), Vec3::new(0.02, 0.6, 1.6), Quat::IDENTITY, [0.16, 0.16, 0.17], M_PROP);
    // spanners hanging on the board, smallest to largest
    for i in 0..9 {
        let len = 0.12 + i as f32 * 0.025;
        b.add_box(Vec3::new(-hx + 0.06, 1.85 - len * 0.5, -2.6 + i as f32 * 0.14), Vec3::new(0.008, len * 0.5, 0.012), Quat::IDENTITY, steel, M_PROP);
    }
    b.add_box(Vec3::new(x, 1.06, -0.6), Vec3::new(0.16, 0.1, 0.22), Quat::IDENTITY, [0.08, 0.2, 0.45], M_PROP);

    // ---- stacks of tyres in the corners
    let tyre: Vec<(f32, f32)> = vec![(0.0, 0.21), (0.0, 0.31), (0.02, 0.335), (0.2, 0.335), (0.22, 0.31), (0.22, 0.21), (0.0, 0.21)];
    for (cx, cz, n) in [(-hx + 0.6, hz - 0.7, 5), (-hx + 1.35, hz - 0.8, 3), (hx - 0.7, hz - 0.7, 4), (-hx + 0.6, -hz + 1.0, 4), (-hx + 1.3, -hz + 0.8, 2)] {
        for k in 0..n {
            let mut m = MeshBuilder::default();
            let prof: Vec<(f32, f32)> = tyre.iter().map(|(y, r)| (y + k as f32 * 0.222, *r)).collect();
            m.lathe(&prof, 22, 1, [0.025, 0.025, 0.027], M_PROP, false);
            let off = Vec3::new(cx, 0.0, cz);
            let base = b.verts.len() as u32;
            for v in &m.verts {
                let mut v = *v;
                v.pos = (Vec3::from(v.pos) + off).to_array();
                b.verts.push(v);
            }
            b.idx.extend(m.idx.iter().map(|i| i + base));
        }
    }

    // ---- oil drums
    for (cx, cz, c) in [(hx - 0.55, -hz + 0.6, [0.04, 0.12, 0.40]), (hx - 1.25, -hz + 0.55, [0.50, 0.05, 0.02])] {
        let prof = [(0.0, 0.0), (0.0, 0.29), (0.3, 0.3), (0.32, 0.285), (0.34, 0.3), (0.58, 0.3), (0.6, 0.285), (0.62, 0.3), (0.88, 0.29), (0.88, 0.0)];
        let mut m = MeshBuilder::default();
        m.lathe(&prof, 24, 1, c, M_PROP, false);
        let base = b.verts.len() as u32;
        for v in &m.verts {
            let mut v = *v;
            v.pos = (Vec3::from(v.pos) + Vec3::new(cx, 0.0, cz)).to_array();
            b.verts.push(v);
        }
        b.idx.extend(m.idx.iter().map(|i| i + base));
    }

    // ---- shelving at the back left with boxes on it
    let sx = -hx + 0.35;
    for z in [3.0f32, 5.0] {
        for dx in [-0.25f32, 0.25] {
            b.add_box(Vec3::new(sx + dx, 1.1, z), Vec3::new(0.025, 1.1, 0.025), Quat::IDENTITY, [0.35, 0.18, 0.02], M_PROP);
        }
    }
    for y in [0.3f32, 0.9, 1.5, 2.1] {
        b.add_box(Vec3::new(sx, y, 4.0), Vec3::new(0.3, 0.02, 1.05), Quat::IDENTITY, [0.18, 0.18, 0.19], M_PROP);
        for (k, z) in [3.3f32, 3.9, 4.6].iter().enumerate() {
            if hash(k as i32, (y * 10.0) as i32) < 0.3 {
                continue;
            }
            let hgt = 0.14 + 0.18 * hash((y * 7.0) as i32, k as i32);
            let col = if hash(k as i32 + 3, (y * 3.0) as i32) > 0.5 { [0.30, 0.20, 0.10] } else { [0.20, 0.22, 0.25] };
            b.add_box(Vec3::new(sx, y + 0.02 + hgt * 0.5, *z), Vec3::new(0.24, hgt * 0.5, 0.25), Quat::IDENTITY, col, M_PROP);
        }
    }

    // ---- a two-post lift in the right bay
    for z in [2.2f32, 5.4] {
        let x = 6.5;
        b.add_box(Vec3::new(x, 1.9, z), Vec3::new(0.16, 1.9, 0.16), Quat::IDENTITY, ORANGE, M_PROP);
        b.add_box(Vec3::new(x, 0.03, z), Vec3::new(0.32, 0.03, 0.32), Quat::IDENTITY, dark, M_PROP);
        b.add_box(Vec3::new(x - 0.5, 0.55, z), Vec3::new(0.5, 0.04, 0.06), Quat::IDENTITY, [0.12, 0.12, 0.13], M_PROP);
    }
    b.add_box(Vec3::new(6.5, 3.84, 3.8), Vec3::new(0.12, 0.08, 1.75), Quat::IDENTITY, ORANGE, M_PROP);

    // ---- a trolley jack and a creeper by the turntable
    b.add_box(Vec3::new(-4.1, 0.08, 2.4), Vec3::new(0.18, 0.06, 0.4), Quat::from_rotation_y(0.5), [0.55, 0.05, 0.03], M_PROP);
    b.add_box(Vec3::new(-3.83, 0.2, 2.0), Vec3::new(0.02, 0.02, 0.45), Quat::from_rotation_y(0.5) * Quat::from_rotation_x(0.6), steel, M_PROP);
    b.add_box(Vec3::new(4.3, 0.09, -3.0), Vec3::new(0.25, 0.025, 0.5), Quat::from_rotation_y(-0.3), [0.06, 0.06, 0.07], M_PROP);
    b
}

/// Moves a mesh built around the garage's floor centre to where the garage is in the world.
pub fn place(mut b: MeshBuilder) -> MeshBuilder {
    for v in &mut b.verts {
        v.pos = (Vec3::from(v.pos) + ORIGIN).to_array();
    }
    b
}
