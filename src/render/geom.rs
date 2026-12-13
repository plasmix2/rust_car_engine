//! Procedural geometry: car body (data-driven from CarDef), wheels, props, world instances.
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};

use crate::car_def::CarDef;

pub const M_PAINT: f32 = 0.0;
pub const M_GLASS: f32 = 1.0;
pub const M_HEAD: f32 = 2.0;
pub const M_TAIL: f32 = 3.0;
pub const M_TIRE: f32 = 4.0;
pub const M_RIM: f32 = 5.0;
pub const M_TRIM: f32 = 6.0;
pub const M_PROP: f32 = 7.0;
pub const M_WATER: f32 = 11.0;
/// open sea; col.r = depth of water under the surface (m)
pub const M_SEA: f32 = 15.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub nrm: [f32; 3],
    pub col: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Instance {
    pub m: [[f32; 4]; 4],
    pub tint: [f32; 4],
}
impl Instance {
    pub fn new(m: Mat4, tint: [f32; 4]) -> Self {
        Instance { m: m.to_cols_array_2d(), tint }
    }
}

#[derive(Default)]
pub struct MeshBuilder {
    pub verts: Vec<Vertex>,
    pub idx: Vec<u32>,
}

type Mat = Option<(f32, [f32; 3])>;

impl MeshBuilder {
    /// Quad p00,p10,p11,p01 with per-vertex normals; winding is chosen to agree with the normals.
    pub fn quad(&mut self, p: [Vec3; 4], n: [Vec3; 4], c: [f32; 3], m: f32) {
        let g = (p[2] - p[0]).cross(p[3] - p[1]);
        let navg = n[0] + n[1] + n[2] + n[3];
        let base = self.verts.len() as u32;
        for i in 0..4 {
            self.verts.push(Vertex { pos: p[i].to_array(), nrm: n[i].to_array(), col: [c[0], c[1], c[2], m] });
        }
        let order: [u32; 6] = if g.dot(navg) >= 0.0 { [0, 1, 2, 0, 2, 3] } else { [0, 2, 1, 0, 3, 2] };
        self.idx.extend(order.iter().map(|i| base + i));
    }

    /// Like [`quad`](Self::quad), with a colour per corner.
    pub fn quad_c(&mut self, p: [Vec3; 4], n: [Vec3; 4], c: [[f32; 3]; 4], m: f32) {
        let g = (p[2] - p[0]).cross(p[3] - p[1]);
        let navg = n[0] + n[1] + n[2] + n[3];
        let base = self.verts.len() as u32;
        for i in 0..4 {
            self.verts.push(Vertex { pos: p[i].to_array(), nrm: n[i].to_array(), col: [c[i][0], c[i][1], c[i][2], m] });
        }
        let order: [u32; 6] = if g.dot(navg) >= 0.0 { [0, 1, 2, 0, 2, 3] } else { [0, 2, 1, 0, 3, 2] };
        self.idx.extend(order.iter().map(|i| base + i));
    }

    pub fn add_box(&mut self, center: Vec3, half: Vec3, rot: Quat, c: [f32; 3], m: f32) {
        for ax in 0..3 {
            for s in [-1.0f32, 1.0] {
                let n = Vec3::AXES[ax] * s;
                let u = Vec3::AXES[(ax + 1) % 3];
                let v = Vec3::AXES[(ax + 2) % 3];
                let hu = half[(ax + 1) % 3];
                let hv = half[(ax + 2) % 3];
                let f = |a: f32, b: f32| center + rot * (n * half[ax] + u * (hu * a) + v * (hv * b));
                let nw = rot * n;
                self.quad([f(-1.0, -1.0), f(1.0, -1.0), f(1.0, 1.0), f(-1.0, 1.0)], [nw; 4], c, m);
            }
        }
    }

    pub fn beam(&mut self, a: Vec3, b: Vec3, thick: f32, c: [f32; 3], m: f32) {
        let d = b - a;
        let l = d.length();
        if l < 1e-5 {
            return;
        }
        self.add_box((a + b) * 0.5, Vec3::new(thick, thick, l * 0.5), Quat::from_rotation_arc(Vec3::Z, d / l), c, m);
    }

    /// Surface of revolution. `axis` 0 = about X, 1 = about Y. profile = (axial, radius).
    pub fn lathe(&mut self, profile: &[(f32, f32)], segs: usize, axis: usize, c: [f32; 3], m: f32, flip: bool) {
        let np = profile.len();
        let mut nrm = Vec::with_capacity(np);
        for i in 0..np {
            let a = profile[i.saturating_sub(1)];
            let b = profile[(i + 1).min(np - 1)];
            let t = (b.0 - a.0, b.1 - a.1);
            let mut n = (-t.1, t.0);
            if flip {
                n = (-n.0, -n.1);
            }
            let l = (n.0 * n.0 + n.1 * n.1).sqrt().max(1e-6);
            nrm.push((n.0 / l, n.1 / l));
        }
        let at = |a: f32, r: f32, ph: f32| -> Vec3 {
            if axis == 0 { Vec3::new(a, r * ph.cos(), r * ph.sin()) } else { Vec3::new(r * ph.cos(), a, r * ph.sin()) }
        };
        for i in 0..np - 1 {
            for j in 0..segs {
                let p0 = j as f32 / segs as f32 * std::f32::consts::TAU;
                let p1 = (j + 1) as f32 / segs as f32 * std::f32::consts::TAU;
                let pos = [at(profile[i].0, profile[i].1, p0), at(profile[i + 1].0, profile[i + 1].1, p0), at(profile[i + 1].0, profile[i + 1].1, p1), at(profile[i].0, profile[i].1, p1)];
                let nn = [(i, p0), (i + 1, p0), (i + 1, p1), (i, p1)].map(|(k, ph)| at(nrm[k].0, nrm[k].1, ph));
                self.quad(pos, nn, c, m);
            }
        }
    }

    /// Loft between rows of points (each row a loop of k points). Smooth normals within `crease` (cos).
    pub fn loft(&mut self, rows: &[Vec<Vec3>], closed: bool, crease: f32, mat: &dyn Fn(usize, usize) -> Mat) {
        let ns = rows.len();
        let k = rows[0].len();
        let nq = if closed { k } else { k - 1 };
        let nseg = ns - 1;
        let mut fnm = vec![Vec3::ZERO; nseg * nq];
        for i in 0..nseg {
            let c0: Vec3 = rows[i].iter().sum::<Vec3>() / k as f32;
            let c1: Vec3 = rows[i + 1].iter().sum::<Vec3>() / k as f32;
            for q in 0..nq {
                let (p00, p01, p10, p11) = (rows[i][q], rows[i][(q + 1) % k], rows[i + 1][q], rows[i + 1][(q + 1) % k]);
                let mut n = (p11 - p00).cross(p01 - p10);
                let out = (p00 + p01 + p10 + p11) * 0.25 - (c0 + c1) * 0.5;
                if n.dot(out) < 0.0 {
                    n = -n;
                }
                fnm[i * nq + q] = if n.length() > 1e-9 { n.normalize() } else { Vec3::ZERO };
            }
        }
        for i in 0..nseg {
            for q in 0..nq {
                let own = fnm[i * nq + q];
                if own == Vec3::ZERO {
                    continue;
                }
                let Some((m, c)) = mat(i, q) else { continue };
                let corners = [(i, q), (i + 1, q), (i + 1, (q + 1) % k), (i, (q + 1) % k)];
                let mut pos = [Vec3::ZERO; 4];
                let mut nn = [Vec3::ZERO; 4];
                for (ci, &(gi, gq)) in corners.iter().enumerate() {
                    pos[ci] = rows[gi][gq];
                    let mut sum = Vec3::ZERO;
                    for si in [gi as i32 - 1, gi as i32] {
                        if si < 0 || si as usize >= nseg {
                            continue;
                        }
                        let qs = [gq as i32 - 1, gq as i32];
                        for sq in qs {
                            let sq = if closed { sq.rem_euclid(nq as i32) } else { sq };
                            if sq < 0 || sq as usize >= nq {
                                continue;
                            }
                            let f = fnm[si as usize * nq + sq as usize];
                            if f.dot(own) > crease {
                                sum += f;
                            }
                        }
                    }
                    nn[ci] = if sum.length() > 1e-6 { sum.normalize() } else { own };
                }
                self.quad(pos, nn, c, m);
            }
        }
    }

    pub fn cap(&mut self, row: &[Vec3], n: Vec3, c: [f32; 3], m: f32) {
        let ctr: Vec3 = row.iter().sum::<Vec3>() / row.len() as f32;
        for k in 0..row.len() {
            let (a, b) = (row[k], row[(k + 1) % row.len()]);
            // degenerate quad (ctr, a, b, ctr) -> single triangle
            self.quad([ctr, a, b, ctr], [n; 4], c, m);
        }
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

// (fraction along length from front, width fraction, top height fraction of h, belly lift metres)
const HULL: [(f32, f32, f32, f32); 10] = [
    (0.0, 0.78, 0.43, 0.10),
    (0.012, 0.90, 0.47, 0.06),
    (0.05, 0.97, 0.52, 0.0),
    (0.14, 1.0, 0.56, 0.0),
    (0.30, 1.0, 0.60, 0.0),
    (0.60, 1.0, 0.62, 0.0),
    (0.82, 0.99, 0.64, 0.0),
    (0.94, 0.95, 0.63, 0.0),
    (0.985, 0.90, 0.60, 0.04),
    (1.0, 0.84, 0.56, 0.09),
];
fn hull_at(f: f32) -> (f32, f32, f32) {
    let f = f.clamp(0.0, 1.0);
    for i in 0..HULL.len() - 1 {
        let (a, b) = (HULL[i], HULL[i + 1]);
        if f <= b.0 {
            let t = ((f - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
            return (lerp(a.1, b.1, t), lerp(a.2, b.2, t), lerp(a.3, b.3, t));
        }
    }
    let l = HULL[HULL.len() - 1];
    (l.1, l.2, l.3)
}

const PROFILE: [(f32, f32); 7] = [(0.0, 0.0), (0.80, 0.0), (1.0, 0.16), (1.0, 0.50), (0.95, 0.82), (0.64, 1.0), (0.0, 1.0)];

/// Car body in body space (+X right, +Y up, -Z forward; ground at y = -cg_height).
pub fn build_body(def: &CarDef) -> MeshBuilder {
    let [w, h, l] = def.body.size;
    let hw = w * 0.5;
    let ground = -def.body.cg_height;
    let gc = ground + 0.14;
    let zc = -def.body.cg_to_front_axle + def.body.wheelbase * 0.5;
    let (zf, zr) = (zc - l * 0.5, zc + l * 0.5);
    let r = def.tires.radius;
    let hub = ground + r;
    let axles = [-def.body.cg_to_front_axle, -def.body.cg_to_front_axle + def.body.wheelbase];
    let arch_r = r * 1.12;
    let mut mb = MeshBuilder::default();
    let paint = [1.0, 1.0, 1.0];
    let trim = [0.015, 0.015, 0.018];

    // ---- hull stations ----
    let mut zs: Vec<f32> = HULL.iter().map(|e| zf + e.0 * l).collect();
    for &za in &axles {
        for d in [-1.03f32, -0.98, -0.9, -0.75, -0.55, -0.3, 0.0, 0.3, 0.55, 0.75, 0.9, 0.98, 1.03] {
            zs.push(za + d * arch_r);
        }
    }
    zs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    zs.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    zs.retain(|z| *z >= zf - 1e-4 && *z <= zr + 1e-4);

    let mut rows: Vec<Vec<Vec3>> = Vec::new();
    for &z in &zs {
        let (wf, tf, lift) = hull_at((z - zf) / l);
        let yt = ground + tf * h;
        let belly = gc + lift;
        let mut yb = belly;
        for &za in &axles {
            let dz = (z - za).abs();
            if dz <= arch_r {
                yb = yb.max(hub + (arch_r * arch_r - dz * dz).sqrt());
            }
        }
        yb = yb.min(yt - 0.07);
        let half = hw * wf;
        let pt = |i: usize, sx: f32| -> Vec3 {
            let (xf, yf) = PROFILE[i];
            let y = if i == 0 { belly } else { yb + (yt - yb) * yf };
            Vec3::new(sx * half * xf, y, z)
        };
        let mut row = Vec::with_capacity(12);
        for i in 0..7 {
            row.push(pt(i, 1.0));
        }
        for i in (1..=5).rev() {
            row.push(pt(i, -1.0));
        }
        rows.push(row);
    }
    let hull_mat = |_s: usize, q: usize| -> Mat {
        if matches!(q, 0 | 1 | 10 | 11) { Some((6.0, trim)) } else { Some((0.0, paint)) }
    };
    mb.loft(&rows, true, 0.3, &hull_mat);
    mb.cap(&rows[0], -Vec3::Z, paint, M_PAINT);
    mb.cap(rows.last().unwrap(), Vec3::Z, paint, M_PAINT);

    // ---- cabin ----
    let hull_top = |z: f32| ground + hull_at((z - zf) / l).1 * h;
    let roof = ground + h;
    // (f, base offset, top y, base half width, top half width)
    let zf_ = |f: f32| zf + f * l;
    let st = |f: f32, top: Option<f32>, wb: f32, wt: f32| -> Vec<Vec3> {
        let z = zf_(f);
        let base = hull_top(z) - 0.04;
        let ty = top.unwrap_or(base + 0.01).max(base);
        vec![Vec3::new(wb * hw, base, z), Vec3::new(wt * hw, ty, z), Vec3::new(-wt * hw, ty, z), Vec3::new(-wb * hw, base, z)]
    };
    let cab = vec![st(0.31, None, 0.62, 0.60), st(0.465, Some(roof), 0.64, 0.52), st(0.63, Some(roof - 0.015), 0.64, 0.52), st(0.86, None, 0.62, 0.57)];
    let glass = [0.02, 0.025, 0.03];
    let cab_mat = |s: usize, q: usize| -> Mat {
        match (s, q) {
            (_, 3) => None,
            (0, _) => Some((M_GLASS, glass)),
            (1, 1) => Some((M_PAINT, paint)),
            (1, _) => Some((M_GLASS, glass)),
            (2, 1) => Some((M_GLASS, glass)),
            _ => Some((M_PAINT, paint)),
        }
    };
    mb.loft(&cab, true, 0.99, &cab_mat);
    for s in [-1.0f32, 1.0] {
        let tp = |i: usize| Vec3::new(cab[i][1].x * s, cab[i][1].y, cab[i][1].z);
        mb.beam(tp(0), tp(1), 0.028, paint, M_PAINT);
        mb.beam(tp(1), tp(2), 0.022, paint, M_PAINT);
        mb.beam(tp(2), tp(3), 0.03, paint, M_PAINT);
        // mirrors
        let mz = zf_(0.355);
        mb.add_box(Vec3::new(s * (0.64 * hw + 0.10), hull_top(mz) + 0.13, mz), Vec3::new(0.085, 0.045, 0.05), Quat::from_rotation_y(s * 0.2), paint, M_PAINT);
        mb.add_box(Vec3::new(s * (0.64 * hw + 0.03), hull_top(mz) + 0.07, mz), Vec3::new(0.035, 0.03, 0.03), Quat::IDENTITY, trim, M_TRIM);
    }

    // ---- lights, intakes, details ----
    for s in [-1.0f32, 1.0] {
        // headlight: slim LED strip + lens
        let hy = ground + 0.43 * h;
        mb.add_box(Vec3::new(s * hw * 0.60, hy, zf + 0.13), Vec3::new(0.19, 0.038, 0.07), Quat::from_rotation_y(s * 0.22), [1.0, 1.0, 1.0], M_HEAD);
        mb.add_box(Vec3::new(s * hw * 0.60, hy + 0.055, zf + 0.15), Vec3::new(0.20, 0.012, 0.06), Quat::from_rotation_y(s * 0.22), trim, M_TRIM);
        // taillight
        let ty = ground + 0.54 * h;
        mb.add_box(Vec3::new(s * hw * 0.64, ty, zr - 0.02), Vec3::new(0.21, 0.04, 0.05), Quat::from_rotation_y(-s * 0.12), [1.0, 1.0, 1.0], M_TAIL);
    }
    mb.add_box(Vec3::new(0.0, ground + 0.54 * h, zr - 0.015), Vec3::new(hw * 0.36, 0.012, 0.04), Quat::IDENTITY, [1.0, 1.0, 1.0], M_TAIL);
    mb.add_box(Vec3::new(0.0, ground + 0.255, zf + 0.04), Vec3::new(hw * 0.46, 0.075, 0.05), Quat::IDENTITY, trim, M_TRIM);
    mb.add_box(Vec3::new(0.0, ground + 0.25, zr - 0.04), Vec3::new(hw * 0.55, 0.07, 0.05), Quat::IDENTITY, trim, M_TRIM);
    // ducktail
    mb.add_box(Vec3::new(0.0, hull_top(zr - 0.3) + 0.01, zr - 0.28), Vec3::new(hw * 0.78, 0.018, 0.17), Quat::from_rotation_x(-0.1), paint, M_PAINT);
    mb
}

/// Wheel (tire + rim + brake disc + spokes), axle along X, centred at the origin.
pub fn build_wheel(def: &CarDef) -> MeshBuilder {
    let r = def.tires.radius;
    let w = def.tires.width;
    let mut mb = MeshBuilder::default();
    let seg = 32;
    let tire = [(-0.46 * w, 0.66 * r), (-0.50 * w, 0.76 * r), (-0.485 * w, 0.92 * r), (-0.38 * w, r), (0.38 * w, r), (0.485 * w, 0.92 * r), (0.50 * w, 0.76 * r), (0.46 * w, 0.66 * r)];
    mb.lathe(&tire, seg, 0, [1.0, 1.0, 1.0], M_TIRE, false);
    mb.lathe(&[(-0.46 * w, 0.62 * r), (0.46 * w, 0.62 * r)], seg, 0, [0.12, 0.12, 0.13], M_TRIM, true);
    let silver = [0.80, 0.81, 0.84];
    let dark = [0.22, 0.22, 0.25];
    for s in [-1.0f32, 1.0] {
        let (a_lip, a_disc, a_hub) = (0.47 * w * s, 0.36 * w * s, 0.47 * w * s);
        if s > 0.0 {
            mb.lathe(&[(a_lip, 0.69 * r), (a_lip, 0.60 * r)], seg, 0, silver, M_RIM, false);
            mb.lathe(&[(a_disc, 0.62 * r), (a_disc, 0.0)], seg, 0, dark, M_RIM, false);
            mb.lathe(&[(a_hub, 0.15 * r), (a_hub, 0.0)], seg, 0, silver, M_RIM, false);
        } else {
            mb.lathe(&[(a_lip, 0.60 * r), (a_lip, 0.69 * r)], seg, 0, silver, M_RIM, false);
            mb.lathe(&[(a_disc, 0.0), (a_disc, 0.62 * r)], seg, 0, dark, M_RIM, false);
            mb.lathe(&[(a_hub, 0.0), (a_hub, 0.15 * r)], seg, 0, silver, M_RIM, false);
        }
        for i in 0..5 {
            let q = Quat::from_rotation_x(i as f32 / 5.0 * std::f32::consts::TAU);
            mb.add_box(q * Vec3::new(0.415 * w * s, 0.37 * r, 0.0), Vec3::new(0.05 * w, 0.26 * r, 0.05 * r), q, silver, M_RIM);
        }
    }
    mb
}

/// A roadside marker post: a six-sided white post, slightly tapered, with a red band, a black
/// head with a pointed cap, and an amber reflector facing the road.
pub fn build_post() -> MeshBuilder {
    let mut mb = MeshBuilder::default();
    let r = |y: f32| 0.075 - 0.012 * y;
    let white = [0.9, 0.9, 0.88];
    for (y0, y1, c) in [(-0.1, 0.5, white), (0.5, 0.82, [0.85, 0.08, 0.06]), (0.82, 1.06, white), (1.06, 1.26, [0.04, 0.04, 0.045])] {
        mb.lathe(&[(y0, r(y0)), (y1, r(y1))], 6, 1, c, M_PROP, false);
    }
    mb.lathe(&[(1.26, r(1.26)), (1.36, 0.0)], 6, 1, [0.04, 0.04, 0.045], M_PROP, false);
    // reflector on the road side and a small white one on the back
    mb.add_box(Vec3::new(0.0, 1.16, 0.065), Vec3::new(0.03, 0.06, 0.012), Quat::IDENTITY, [1.0, 0.62, 0.08], M_PROP);
    mb.add_box(Vec3::new(0.0, 1.16, -0.065), Vec3::new(0.02, 0.04, 0.012), Quat::IDENTITY, [0.95; 3], M_PROP);
    mb
}
