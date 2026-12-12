//! Outdoor scene data: physically based sky table, terrain mesh, low-poly trees, rocks, grass.
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec2, Vec3, Vec4};

use super::geom::{Instance, MeshBuilder, Vertex, M_PROP, M_SEA, M_WATER};
use crate::world::{World, CELL, HALF_EXTENT, N, ROAD_HALF_WIDTH};

// ------------------------------------------------------------------------------------------ sky
pub const SKY_W: u32 = 256;
pub const SKY_H: u32 = 96;

pub struct Sky {
    /// RGBA16F texels: azimuth across, sqrt(elevation) down (row 0 = horizon).
    pub texels: Vec<u16>,
    pub sun_color: Vec3,
    pub amb_up: Vec3,
    pub amb_down: Vec3,
}

fn f16(v: f32) -> u16 {
    let v = v.clamp(0.0, 60000.0);
    if v < 6.2e-5 {
        return 0;
    }
    let b = v.to_bits();
    let e = ((b >> 23) & 0xff) as i32 - 112;
    ((e as u16) << 10) | ((b >> 13) & 0x3ff) as u16
}

/// Signed half float.
pub fn f16s(v: f32) -> u16 {
    f16(v.abs()) | if v < 0.0 { 0x8000 } else { 0 }
}

fn exp3(v: Vec3) -> Vec3 {
    Vec3::new((-v.x).exp(), (-v.y).exp(), (-v.z).exp())
}

const RE: f32 = 6_360_000.0;
const RA: f32 = 6_420_000.0;
const HR: f32 = 7994.0;
const HM: f32 = 1200.0;
const BR: Vec3 = Vec3::new(5.8e-6, 13.5e-6, 33.1e-6);
const BM: f32 = 7.0e-6;
const BO: Vec3 = Vec3::new(0.65e-6, 1.88e-6, 0.085e-6);

fn exit_dist(o: Vec3, d: Vec3) -> f32 {
    let b = o.dot(d);
    let c = o.length_squared() - RA * RA;
    -b + (b * b - c).max(0.0).sqrt()
}

/// Optical depths (rayleigh, mie, ozone) along a ray to the edge of the atmosphere.
fn optical(o: Vec3, d: Vec3, n: usize) -> Vec3 {
    let ds = exit_dist(o, d) / n as f32;
    let mut s = Vec3::ZERO;
    for i in 0..n {
        let h = (o + d * (ds * (i as f32 + 0.5))).length() - RE;
        let h = h.max(0.0);
        s += Vec3::new((-h / HR).exp(), (-h / HM).exp(), (1.0 - ((h - 25_000.0) / 15_000.0).abs()).max(0.0)) * ds;
    }
    s
}

fn extinction(od: Vec3) -> Vec3 {
    exp3(BR * od.x + Vec3::splat(BM * 1.1 * od.y) + BO * od.z)
}

fn scatter(dir: Vec3, sun: Vec3, e: f32) -> Vec3 {
    let o = Vec3::new(0.0, RE + 200.0, 0.0);
    let n = 28;
    let far = exit_dist(o, dir);
    let mu = dir.dot(sun);
    let pr = 0.0597 * (1.0 + mu * mu);
    let g = 0.76f32;
    let pm = 0.1194 * (1.0 - g * g) * (1.0 + mu * mu) / ((2.0 + g * g) * (1.0 + g * g - 2.0 * g * mu).powf(1.5));
    let (mut od, mut sum) = (Vec3::ZERO, Vec3::ZERO);
    let mut t0 = 0.0f32;
    for i in 0..n {
        // quadratic step distribution: most detail in the dense air near the ground
        let t1 = far * ((i + 1) as f32 / n as f32).powi(2);
        let ds = t1 - t0;
        let p = o + dir * (t0 + t1) * 0.5;
        t0 = t1;
        let h = (p.length() - RE).max(0.0);
        let rho = Vec3::new((-h / HR).exp(), (-h / HM).exp(), (1.0 - ((h - 25_000.0) / 15_000.0).abs()).max(0.0)) * ds;
        od += rho;
        let tr = extinction(od - rho * 0.5 + optical(p, sun, 8));
        // the isotropic term approximates light that has scattered more than once
        sum += tr * (BR * (rho.x * (pr + 0.028)) + Vec3::splat(BM * rho.y * (pm + 0.02)));
    }
    sum * e
}

/// Time-of-day presets.
pub struct Tod {
    pub name: &'static str,
    pub sun: Vec3,
    pub energy: f32,
    pub tint: Vec3,
    pub night: f32,
}
pub fn tods() -> [Tod; 4] {
    let t = |name, x: f32, y: f32, z: f32, energy, tint, night| Tod { name, sun: Vec3::new(x, y, z).normalize(), energy, tint, night };
    [
        t("MORNING", 0.58, 0.42, -0.62, 22.0, Vec3::ONE, 0.0),
        t("MIDDAY", 0.35, 0.95, -0.40, 19.0, Vec3::ONE, 0.0),
        t("SUNSET", -0.78, 0.14, -0.55, 26.0, Vec3::new(1.08, 0.98, 0.95), 0.0),
        t("NIGHT", 0.42, 0.55, 0.50, 0.95, Vec3::new(0.55, 0.82, 1.25), 1.0),
    ]
}

pub fn build_sky(tod: &Tod) -> Sky {
    let sun = tod.sun;
    let e = tod.energy;
    let mut texels = Vec::with_capacity((SKY_W * SKY_H * 4) as usize);
    let (mut up, mut horizon, mut wsum, mut hsum) = (Vec3::ZERO, Vec3::ZERO, 0.0, 0.0);
    for j in 0..SKY_H {
        let v = j as f32 / (SKY_H - 1) as f32;
        let el = v * v * std::f32::consts::FRAC_PI_2;
        for i in 0..SKY_W {
            let az = ((i as f32 + 0.5) / SKY_W as f32 - 0.5) * std::f32::consts::TAU;
            let d = Vec3::new(el.cos() * az.cos(), el.sin().max(0.002), el.cos() * az.sin()).normalize();
            let c = scatter(d, sun, e) * tod.tint;
            texels.extend([f16(c.x), f16(c.y), f16(c.z), f16(1.0)]);
            // solid-angle and cosine weights (d(el) is proportional to v)
            let w = el.cos() * el.sin() * v;
            up += c * w;
            wsum += w;
            if el < 0.35 {
                horizon += c * v;
                hsum += v;
            }
        }
    }
    let up = up / wsum;
    let horizon = horizon / hsum;
    let sun_color = extinction(optical(Vec3::new(0.0, RE + 200.0, 0.0), sun, 32)) * e / std::f32::consts::PI * tod.tint;
    let bounce = Vec3::new(0.16, 0.15, 0.08) * (sun_color * sun.y + up);
    Sky { texels, sun_color, amb_up: up, amb_down: bounce * 0.75 + horizon * 0.08 }
}

// ------------------------------------------------------------------------------------------ terrain
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct TerrainVert {
    pub pos: [f32; 3],
    pub nxz: [i16; 2],
}

pub const CHUNK: usize = 100; // cells per chunk side
pub const CHUNKS: usize = (N - 1) / CHUNK;
pub const LODS: [usize; 3] = [1, 2, 5];

pub struct Terrain {
    pub verts: Vec<TerrainVert>,
    pub idx: Vec<u32>,
    /// index range per LOD
    pub lods: Vec<std::ops::Range<u32>>,
    /// (base_vertex, centre, radius)
    pub chunks: Vec<(i32, Vec3, f32)>,
}

pub fn build_terrain(w: &World) -> Terrain {
    let h = w.height_grid();
    let mut verts = Vec::with_capacity(N * N * 2);
    for j in 0..N {
        for i in 0..N {
            let (i0, i1) = (i.saturating_sub(1), (i + 1).min(N - 1));
            let (j0, j1) = (j.saturating_sub(1), (j + 1).min(N - 1));
            let dx = (h[j * N + i1] - h[j * N + i0]) / ((i1 - i0) as f32 * CELL);
            let dz = (h[j1 * N + i] - h[j0 * N + i]) / ((j1 - j0) as f32 * CELL);
            let n = Vec3::new(-dx, 1.0, -dz).normalize();
            verts.push(TerrainVert {
                pos: [-HALF_EXTENT + i as f32 * CELL, h[j * N + i], -HALF_EXTENT + j as f32 * CELL],
                nxz: [(n.x * 32767.0) as i16, (n.z * 32767.0) as i16],
            });
        }
    }
    // second, lowered copy of the grid: feet of the skirts that hide cracks between LODs
    for k in 0..N * N {
        let mut v = verts[k];
        v.pos[1] -= 2.5;
        verts.push(v);
    }
    let drop = (N * N) as u32;
    let mut idx = Vec::new();
    let mut lods = Vec::new();
    for &st in &LODS {
        let start = idx.len() as u32;
        let at = |i: usize, j: usize| (j * N + i) as u32;
        for j in (0..CHUNK).step_by(st) {
            for i in (0..CHUNK).step_by(st) {
                let (a, b, c, d) = (at(i, j), at(i + st, j), at(i, j + st), at(i + st, j + st));
                idx.extend([a, c, b, b, c, d]);
            }
        }
        for k in (0..CHUNK).step_by(st) {
            for (a, b) in [(at(k, 0), at(k + st, 0)), (at(k, CHUNK), at(k + st, CHUNK)), (at(0, k), at(0, k + st)), (at(CHUNK, k), at(CHUNK, k + st))] {
                idx.extend([a, b, a + drop, b, b + drop, a + drop]);
            }
        }
        lods.push(start..idx.len() as u32);
    }
    let mut chunks = Vec::new();
    for cj in 0..CHUNKS {
        for ci in 0..CHUNKS {
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for j in 0..=CHUNK {
                for i in 0..=CHUNK {
                    let y = h[(cj * CHUNK + j) * N + ci * CHUNK + i];
                    lo = lo.min(y);
                    hi = hi.max(y);
                }
            }
            let half = CHUNK as f32 * CELL * 0.5;
            let c = Vec3::new(-HALF_EXTENT + (ci as f32 * 2.0 + 1.0) * half, (lo + hi) * 0.5, -HALF_EXTENT + (cj as f32 * 2.0 + 1.0) * half);
            chunks.push((((cj * N + ci) * CHUNK) as i32, c, (half * half * 2.0 + (hi - lo + 5.0).powi(2) * 0.25).sqrt()));
        }
    }
    Terrain { verts, idx, lods, chunks }
}

/// RG8 map: R = distance to road centre (0..12.75 m), G = tree canopy occlusion.
pub fn build_ground_map(w: &World, sun: Vec3) -> Vec<u8> {
    // R distance to the road, G canopy shade (added below), B tarmac, A mud
    let mut px: Vec<u8> = w.road_dist_grid().iter().zip(w.asphalt_grid()).zip(w.mud_grid()).flat_map(|((d, a), m)| [(d.min(12.75) * 20.0) as u8, 0, (a * 255.0) as u8, (m * 255.0) as u8]).collect();
    // the road through a tunnel lies in deep shade, lightening towards each end
    for t in &w.tunnels {
        let n = t.path.len();
        for (o, c) in t.path.iter().enumerate() {
            let shade = 1.0 - (-(o.min(n - 1 - o) as f32 * 2.0) / 5.0).exp();
            for dj in -8..=8 {
                for di in -8..=8 {
                    let (i, j) = ((c.x + HALF_EXTENT) as i32 + di, (c.z + HALF_EXTENT) as i32 + dj);
                    if i < 0 || j < 0 || i >= N as i32 || j >= N as i32 {
                        continue;
                    }
                    let k = (j as usize * N + i as usize) * 4 + 1;
                    px[k] = px[k].max((shade * 255.0) as u8);
                }
            }
        }
    }
    for t in &w.trees {
        let r = 3.6 * t.scale;
        let (cx, cz) = (t.pos.x - sun.x * 2.0 * t.scale + HALF_EXTENT, t.pos.z - sun.z * 2.0 * t.scale + HALF_EXTENT);
        let ri = r.ceil() as i32;
        for dj in -ri..=ri {
            for di in -ri..=ri {
                let (i, j) = (cx as i32 + di, cz as i32 + dj);
                if i < 0 || j < 0 || i >= N as i32 || j >= N as i32 {
                    continue;
                }
                let d = ((i as f32 - cx).powi(2) + (j as f32 - cz).powi(2)).sqrt() / r;
                let a = (1.0 - d * d).max(0.0) * 170.0;
                let k = (j as usize * N + i as usize) * 4 + 1;
                px[k] = (px[k] as f32 + a).min(255.0) as u8;
            }
        }
    }
    px
}

// ------------------------------------------------------------------------------------------ plants
/// Vertex colour alpha for the plant shader.
const P_BARK: f32 = 0.0;
const P_LEAF: f32 = 1.0;
const P_GRASS: f32 = 2.0;
const P_ROCK: f32 = 3.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct PlantInst {
    pub pos: [f32; 3],
    pub scale: f32,
    pub yaw: f32,
    pub tint: [f32; 3],
}

struct Rng(u32);
impl Rng {
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 & 0x00FF_FFFF) as f32 / 16_777_216.0
    }
    fn r(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
}

fn tri(mb: &mut MeshBuilder, p: [Vec3; 3], out: Vec3, c: [[f32; 3]; 3], kind: f32) {
    let mut n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
    if n.dot(out) < 0.0 {
        n = -n;
    }
    for k in 0..3 {
        mb.idx.push(mb.verts.len() as u32);
        mb.verts.push(Vertex { pos: p[k].to_array(), nrm: n.to_array(), col: [c[k][0], c[k][1], c[k][2], kind] });
    }
}

fn scale3(c: [f32; 3], s: f32) -> [f32; 3] {
    [c[0] * s, c[1] * s, c[2] * s]
}

fn trunk(mb: &mut MeshBuilder, r0: f32, r1: f32, h: f32, segs: usize, c: [f32; 3], bands: bool) {
    let rows = if bands { 6 } else { 1 };
    for k in 0..rows {
        let (t0, t1) = (k as f32 / rows as f32, (k + 1) as f32 / rows as f32);
        let col = if bands && k % 2 == 1 { scale3(c, 0.45) } else { c };
        for i in 0..segs {
            let at = |q: usize, t: f32| {
                let a = q as f32 / segs as f32 * std::f32::consts::TAU;
                let r = r0 + (r1 - r0) * t;
                Vec3::new(a.cos() * r, h * t, a.sin() * r)
            };
            let (a, b, d, e) = (at(i, t0), at(i + 1, t0), at(i, t1), at(i + 1, t1));
            let out = (a + b) * Vec3::new(1.0, 0.0, 1.0);
            tri(mb, [a, b, e], out, [col; 3], P_BARK);
            tri(mb, [a, e, d], out, [col; 3], P_BARK);
        }
    }
}

/// A tapered round branch from `a` to `b`, `rows` rings long (birch bark gets dark bands).
fn limb(mb: &mut MeshBuilder, a: Vec3, b: Vec3, r0: f32, r1: f32, segs: usize, rows: usize, c: [f32; 3], bands: bool, seed: u32) {
    let ax = (b - a).normalize_or_zero();
    let side = if ax.y.abs() > 0.9 { Vec3::X } else { Vec3::Y }.cross(ax).normalize();
    let up = ax.cross(side);
    let mut rng = Rng(seed | 1);
    for k in 0..rows {
        let (t0, t1) = (k as f32 / rows as f32, (k + 1) as f32 / rows as f32);
        let col = if bands && rng.f() < 0.35 { scale3(c, 0.42) } else { scale3(c, 0.9 + 0.2 * rng.f()) };
        for i in 0..segs {
            let at = |q: usize, t: f32| {
                let ang = q as f32 / segs as f32 * std::f32::consts::TAU;
                let r = r0 + (r1 - r0) * t;
                a + (b - a) * t + (side * ang.cos() + up * ang.sin()) * r
            };
            let (p0, p1, p2, p3) = (at(i, t0), at(i + 1, t0), at(i, t1), at(i + 1, t1));
            let mid = (p0 + p1 + p2 + p3) * 0.25;
            let out = mid - (a + (b - a) * ((t0 + t1) * 0.5));
            tri(mb, [p0, p1, p3], out, [col; 3], P_BARK);
            tri(mb, [p0, p3, p2], out, [col; 3], P_BARK);
        }
    }
}

/// Conifer: layered whorls of drooping, jagged branch skirts up a flared trunk. Each skirt is
/// domed (inner ring higher than the drooping tips), dark inside and lighter at the new growth on
/// the tips, and the layers lean and twist a little so no two trees read as stacked cones.
fn conifer(layers: usize, points: usize, width: f32, height: f32, c: [f32; 3], seed: u32, hi: bool) -> MeshBuilder {
    let mut mb = MeshBuilder::default();
    let mut rng = Rng(seed);
    let bark = [0.085, 0.052, 0.032];
    trunk(&mut mb, 0.20, 0.05, height * 0.9, if hi { 7 } else { 5 }, bark, false);
    if hi {
        // root flare where the trunk meets the ground
        limb(&mut mb, Vec3::new(0.0, -0.1, 0.0), Vec3::new(0.0, 0.55, 0.0), 0.36, 0.19, 7, 1, scale3(bark, 0.85), false, seed);
    }
    let light = [c[0] * 1.55 + 0.012, c[1] * 1.45 + 0.010, c[2] * 1.2];
    for l in 0..layers {
        let f = l as f32 / layers as f32;
        let y0 = height * (0.13 + 0.80 * f);
        let r = width * (1.0 - f).powf(0.8) * rng.r(0.88, 1.1) + 0.12;
        let lean = Vec3::new(rng.r(-0.05, 0.05), 0.0, rng.r(-0.05, 0.05)) * r;
        let tip = Vec3::new(rng.r(-0.04, 0.04), y0 + height * (0.30 - 0.08 * f), rng.r(-0.04, 0.04));
        let spin = rng.r(0.0, 6.28);
        let n = points * 2;
        let mut outer = Vec::with_capacity(n);
        let mut inner = Vec::with_capacity(n);
        for i in 0..n {
            let a = spin + i as f32 / n as f32 * std::f32::consts::TAU + rng.r(-0.08, 0.08);
            let pt = i % 2 == 0;
            let rr = r * if pt { rng.r(0.88, 1.12) } else { rng.r(0.58, 0.70) };
            let droop = if pt { -0.24 * r } else { 0.08 * r };
            let d = Vec3::new(a.cos(), 0.0, a.sin());
            outer.push(d * rr + lean + Vec3::Y * (y0 + droop + rng.r(-0.05, 0.05)));
            // the skirt bulges up half way out before the branch tips droop
            inner.push(d * rr * 0.5 + lean * 0.5 + Vec3::Y * (y0 + 0.05 * r + if pt { 0.02 } else { 0.10 } * r));
        }
        let hub = Vec3::new(0.0, y0 + 0.16 * r, 0.0);
        for i in 0..n {
            let j = (i + 1) % n;
            let sh = rng.r(0.85, 1.15);
            let (ca, cb) = if i % 2 == 0 { (1.0, 0.0) } else { (0.0, 1.0) };
            let col = |k: f32, s: f32| -> [f32; 3] { std::array::from_fn(|q| (c[q] * (1.0 - k) + light[q] * k) * s * sh) };
            let up = Vec3::Y;
            if hi {
                // upper surface: tip to the domed ring, then the domed ring out to the jagged edge
                tri(&mut mb, [tip, inner[i], inner[j]], up, [col(0.0, 0.72), col(0.0, 0.95), col(0.0, 0.95)], P_LEAF);
                tri(&mut mb, [inner[i], outer[i], outer[j]], up + (outer[i] - inner[i]) * 0.3, [col(0.0, 0.95), col(ca, 1.2), col(cb, 1.2)], P_LEAF);
                tri(&mut mb, [inner[i], outer[j], inner[j]], up + (outer[j] - inner[j]) * 0.3, [col(0.0, 0.95), col(cb, 1.2), col(0.0, 0.95)], P_LEAF);
            } else {
                tri(&mut mb, [tip, outer[i], outer[j]], up, [col(0.0, 0.75), col(ca, 1.2), col(cb, 1.2)], P_LEAF);
            }
            tri(&mut mb, [hub, outer[i], outer[j]], -Vec3::Y, [scale3(c, 0.28), scale3(c, 0.55), scale3(c, 0.55)], P_LEAF);
        }
    }
    mb
}

fn icosphere(sub: usize) -> Vec<[Vec3; 3]> {
    let t = (1.0 + 5f32.sqrt()) / 2.0;
    let v: Vec<Vec3> = [(-1.0, t, 0.0), (1.0, t, 0.0), (-1.0, -t, 0.0), (1.0, -t, 0.0), (0.0, -1.0, t), (0.0, 1.0, t), (0.0, -1.0, -t), (0.0, 1.0, -t), (t, 0.0, -1.0), (t, 0.0, 1.0), (-t, 0.0, -1.0), (-t, 0.0, 1.0)]
        .iter()
        .map(|&(x, y, z)| Vec3::new(x, y, z).normalize())
        .collect();
    let f = [[0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8], [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1]];
    let mut tris: Vec<[Vec3; 3]> = f.iter().map(|q| [v[q[0]], v[q[1]], v[q[2]]]).collect();
    for _ in 0..sub {
        tris = tris
            .iter()
            .flat_map(|&[a, b, c]| {
                let (ab, bc, ca) = ((a + b).normalize(), (b + c).normalize(), (c + a).normalize());
                [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
            })
            .collect();
    }
    tris
}

/// Deterministic per-position lumpiness, so shared corners move together and no gaps open.
fn lump(p: Vec3, k: f32, seed: f32) -> f32 {
    ((p.x * 3.1 + seed).sin() * (p.y * 2.7 + seed * 1.7).cos() + (p.z * 3.7 - seed).sin()) * 0.5 * k
}

fn blob(mb: &mut MeshBuilder, c: Vec3, r: Vec3, sub: usize, col: [f32; 3], seed: f32, rough: f32, kind: f32) {
    for t in icosphere(sub) {
        let p = t.map(|v| c + v * r * (1.0 + lump(v, rough, seed)));
        let mid = (t[0] + t[1] + t[2]) / 3.0;
        let cols = t.map(|v| scale3(col, if kind == P_LEAF { 0.75 + 0.4 * v.y } else { 0.9 + 0.1 * v.y } * (1.0 + lump(mid, 0.18, seed * 2.0))));
        tri(mb, p, mid, cols, kind);
    }
}

/// Broadleaf (birch / oak style): a banded trunk that forks into limbs, each carrying a cluster of
/// lumpy leaf clumps, so the crown has gaps and depth instead of being one ball.
fn broadleaf(hi: bool) -> MeshBuilder {
    let mut mb = MeshBuilder::default();
    let c = [0.105, 0.125, 0.022];
    let bark = [0.46, 0.43, 0.38];
    if !hi {
        trunk(&mut mb, 0.15, 0.06, 5.2, 4, bark, false);
        blob(&mut mb, Vec3::new(0.0, 5.8, 0.0), Vec3::new(2.0, 2.7, 2.0), 1, c, 1.0, 0.14, P_LEAF);
        blob(&mut mb, Vec3::new(0.6, 4.6, 0.3), Vec3::new(1.2, 1.0, 1.2), 0, c, 2.0, 0.14, P_LEAF);
        return mb;
    }
    let mut rng = Rng(0xB1C4_0D17);
    let fork = Vec3::new(0.05, 3.4, -0.03);
    limb(&mut mb, Vec3::new(0.0, -0.15, 0.0), fork, 0.19, 0.12, 7, 6, bark, true, 3);
    limb(&mut mb, Vec3::new(0.0, -0.1, 0.0), Vec3::new(0.0, 0.5, 0.0), 0.28, 0.16, 7, 1, scale3(bark, 0.7), false, 4);
    // leader carries on up the middle; three or four limbs spread out from the fork
    let leader = Vec3::new(-0.1, 7.0, 0.1);
    limb(&mut mb, fork, leader, 0.12, 0.04, 6, 4, bark, true, 5);
    let mut ends = vec![leader];
    let n = 4;
    for k in 0..n {
        let a = k as f32 / n as f32 * std::f32::consts::TAU + rng.r(-0.4, 0.4);
        let len = rng.r(2.0, 2.8);
        let up = rng.r(0.55, 0.85);
        let d = Vec3::new(a.cos() * (1.0 - up * 0.5), up, a.sin() * (1.0 - up * 0.5)).normalize();
        let base = fork + Vec3::Y * rng.r(-0.3, 0.6);
        let end = base + d * len;
        limb(&mut mb, base, end, 0.08, 0.03, 5, 3, bark, true, 10 + k as u32);
        ends.push(end);
    }
    // leaf clumps round each branch end, plus a few filling the middle of the crown
    let mut seed = 1.0;
    for (k, e) in ends.iter().enumerate() {
        let big = if k == 0 { 1.35 } else { 1.0 };
        for _ in 0..3 {
            let off = Vec3::new(rng.r(-0.7, 0.7), rng.r(-0.35, 0.6), rng.r(-0.7, 0.7));
            let r = rng.r(0.85, 1.25) * big;
            // clumps higher up and further out catch more light
            let lit = 0.92 + 0.12 * ((e.y + off.y - 4.0) / 4.0).clamp(0.0, 1.0);
            blob(&mut mb, *e + off, Vec3::new(r, r * rng.r(0.75, 0.9), r), 1, scale3(c, lit * rng.r(0.9, 1.1)), seed, 0.2, P_LEAF);
            seed += 1.37;
        }
    }
    for _ in 0..3 {
        let p = Vec3::new(rng.r(-0.8, 0.8), rng.r(4.6, 5.8), rng.r(-0.8, 0.8));
        blob(&mut mb, p, Vec3::splat(rng.r(1.0, 1.3)), 1, scale3(c, 0.78), seed, 0.18, P_LEAF);
        seed += 1.37;
    }
    mb
}

fn rock() -> MeshBuilder {
    let mut mb = MeshBuilder::default();
    blob(&mut mb, Vec3::new(0.0, 0.18, 0.0), Vec3::new(0.62, 0.42, 0.5), 1, [0.21, 0.20, 0.185], 3.3, 0.22, P_ROCK);
    mb
}

fn grass() -> MeshBuilder {
    let mut mb = MeshBuilder::default();
    let mut rng = Rng(0x51F1_5EED);
    let (lo, hi) = ([0.035, 0.050, 0.012], [0.125, 0.150, 0.045]);
    for _ in 0..11 {
        let a = rng.r(0.0, 6.28);
        let base = Vec3::new(rng.r(-0.22, 0.22), -0.04, rng.r(-0.22, 0.22));
        let lean = Vec3::new(a.cos(), 0.0, a.sin()) * rng.r(0.06, 0.24);
        let side = Vec3::new(-a.sin(), 0.0, a.cos()) * 0.017;
        let h = rng.r(0.20, 0.46);
        let mid = base + lean * 0.35 + Vec3::Y * h * 0.6;
        let tip = base + lean + Vec3::Y * h;
        let mc = [0, 1, 2].map(|i| lo[i] + (hi[i] - lo[i]) * 0.5);
        tri(&mut mb, [base - side, base + side, mid + side * 0.7], Vec3::Y, [lo, lo, mc], P_GRASS);
        tri(&mut mb, [base - side, mid + side * 0.7, mid - side * 0.7], Vec3::Y, [lo, mc, mc], P_GRASS);
        tri(&mut mb, [mid - side * 0.7, mid + side * 0.7, tip], Vec3::Y, [mc, mc, hi], P_GRASS);
    }
    for v in &mut mb.verts {
        v.nrm = [0.0, 1.0, 0.0];
    }
    mb
}

/// One plant species: near mesh, far mesh, and its instances bucketed into chunks.
pub struct Species {
    pub hi: MeshBuilder,
    pub lo: Option<MeshBuilder>,
    pub insts: Vec<PlantInst>,
    /// (instance range, centre, radius)
    pub chunks: Vec<(std::ops::Range<u32>, Vec3, f32)>,
    /// drawn thinned out below Ultra (instances are shuffled within each chunk)
    pub thin: bool,
    pub lod_dist: f32,
    pub max_dist: f32,
    pub shadow_dist: f32,
}

fn species(hi: MeshBuilder, lo: Option<MeshBuilder>, mut insts: Vec<PlantInst>, cell: f32, tall: f32, lod_dist: f32, max_dist: f32, shadow_dist: f32) -> Species {
    let key = |p: &PlantInst| ((p.pos[0] / cell).floor() as i32, (p.pos[2] / cell).floor() as i32);
    // random order inside each chunk, so drawing the first part of a chunk thins it out evenly
    let mix = |p: &PlantInst| {
        let h = p.pos[0].to_bits().wrapping_mul(0x9E37_79B1) ^ p.pos[2].to_bits().wrapping_mul(0x85EB_CA77);
        (h ^ (h >> 15)).wrapping_mul(0xC2B2_AE3D)
    };
    insts.sort_by_key(|p| (key(p), mix(p)));
    let mut chunks = Vec::new();
    let mut i = 0;
    while i < insts.len() {
        let k = key(&insts[i]);
        let start = i;
        let (mut lo_y, mut hi_y) = (f32::MAX, f32::MIN);
        while i < insts.len() && key(&insts[i]) == k {
            lo_y = lo_y.min(insts[i].pos[1]);
            hi_y = hi_y.max(insts[i].pos[1] + tall);
            i += 1;
        }
        let c = Vec3::new((k.0 as f32 + 0.5) * cell, (lo_y + hi_y) * 0.5, (k.1 as f32 + 0.5) * cell);
        let r = (cell * cell * 0.5 + (hi_y - lo_y).powi(2) * 0.25).sqrt() + 3.0;
        chunks.push((start as u32..i as u32, c, r));
    }
    Species { hi, lo, insts, chunks, thin: false, lod_dist, max_dist, shadow_dist }
}

pub fn build_plants(w: &World) -> Vec<Species> {
    let mut rng = Rng(0xA5A5_1234);
    let mut kinds: [Vec<PlantInst>; 3] = Default::default();
    for t in &w.trees {
        let b = rng.r(0.78, 1.2);
        let tint = if t.kind == 2 {
            // a few turn autumn yellow / orange
            let a = if rng.f() < 0.3 { rng.r(0.5, 1.6) } else { rng.r(0.0, 0.3) };
            [b * (1.0 + a), b * (1.0 + a * 0.25), b * (1.0 - a * 0.2)]
        } else {
            [b * rng.r(0.9, 1.2), b, b * rng.r(0.85, 1.1)]
        };
        kinds[(t.kind as usize).min(2)].push(PlantInst { pos: t.pos.to_array(), scale: t.scale, yaw: t.yaw, tint });
    }
    let (mut tufts, mut rocks) = (Vec::new(), Vec::new());
    let n = w.centerline.len();
    for i in 0..n {
        let (a, b) = (w.centerline[i], w.centerline[(i + 1) % n]);
        let dir = (b - a).normalize();
        let side = Vec3::new(-dir.z, 0.0, dir.x).normalize();
        // nothing grows inside a tunnel, nor on the rock round its bore
        let bored = w.tunnels.iter().any(|t| (i + n + 1 - t.start) % n < t.len + 2);
        let place = |off: f32, along: f32| {
            let p = a + side * off + dir * along;
            let gi = ((p.x + HALF_EXTENT) / CELL).round().clamp(0.0, (N - 1) as f32) as usize;
            let gj = ((p.z + HALF_EXTENT) / CELL).round().clamp(0.0, (N - 1) as f32) as usize;
            (Vec3::new(p.x, w.height(p.x, p.z), p.z), w.road_dist_grid()[gj * N + gi])
        };
        for s in [-1.0f32, 1.0] {
            // twice what lower presets draw: they show an even half of it, Ultra all of it
            for _ in 0..190 {
                let off = ROAD_HALF_WIDTH + 0.6 + 20.0 * rng.f().powf(1.6);
                let (p, d) = place(s * off, rng.r(0.0, 2.0));
                let patch = crate::world::fbm(p.x * 0.3, p.z * 0.3, 77, 2);
                if d < ROAD_HALF_WIDTH + 0.5 + patch * 1.3 || (bored && off < crate::world::TUNNEL_SLOT + 1.5) || p.y < w.sea_level() + 3.2 {
                    continue;
                }
                let dry = crate::world::fbm(p.x * 0.05, p.z * 0.05, 5, 2);
                let b = rng.r(0.75, 1.2);
                tufts.push(PlantInst { pos: p.to_array(), scale: rng.r(0.6, 1.25) * (0.6 + patch), yaw: rng.r(0.0, 6.28), tint: [b * (0.8 + dry * 0.9), b * (0.85 + dry * 0.35), b] });
            }
        }
    }
    for (p, scale, yaw) in &w.rocks {
        let g = rng.r(0.8, 1.2);
        rocks.push(PlantInst { pos: p.to_array(), scale: *scale, yaw: *yaw, tint: [g, g, g] });
    }
    let pine = [0.040, 0.070, 0.022];
    let spruce = [0.026, 0.056, 0.026];
    let [k0, k1, k2] = kinds;
    vec![
        species(conifer(6, 8, 2.3, 8.6, pine, 11, true), Some(conifer(3, 4, 2.3, 8.6, pine, 11, false)), k0, 70.0, 15.0, 150.0, 1e9, 130.0),
        species(conifer(10, 7, 1.9, 9.8, spruce, 29, true), Some(conifer(4, 4, 1.9, 9.8, spruce, 29, false)), k1, 70.0, 17.0, 150.0, 1e9, 130.0),
        species(broadleaf(true), Some(broadleaf(false)), k2, 70.0, 14.0, 130.0, 1e9, 130.0),
        species(rock(), None, rocks, 70.0, 2.0, 1e9, 260.0, 60.0),
        Species { thin: true, ..species(grass(), None, tufts, 30.0, 0.8, 1e9, 95.0, 0.0) },
    ]
}

// ------------------------------------------------------------------------------------------ stage dressing
/// Start gate, built in its own local space (road runs along Z).
pub fn build_gate() -> MeshBuilder {
    let mut mb = MeshBuilder::default();
    let hw = ROAD_HALF_WIDTH + 1.3;
    for s in [-1.0f32, 1.0] {
        mb.add_box(Vec3::new(s * hw, 2.2, 0.0), Vec3::new(0.22, 3.2, 0.22), Quat::IDENTITY, [0.05, 0.05, 0.055], M_PROP);
        mb.add_box(Vec3::new(s * hw, 1.2, 0.0), Vec3::new(0.30, 1.0, 0.30), Quat::IDENTITY, [0.62, 0.05, 0.03], M_PROP);
    }
    mb.add_box(Vec3::new(0.0, 5.0, 0.0), Vec3::new(hw + 0.3, 0.5, 0.18), Quat::IDENTITY, [0.62, 0.05, 0.03], M_PROP);
    for row in 0..2 {
        for k in 0..18 {
            let c = if (k + row) % 2 == 0 { [0.8; 3] } else { [0.02; 3] };
            let x = (k as f32 - 8.5) * 0.5;
            mb.add_box(Vec3::new(x, 4.87 + row as f32 * 0.26, 0.0), Vec3::new(0.25, 0.13, 0.2), Quat::IDENTITY, c, M_PROP);
        }
    }
    mb
}

pub fn stage_instances(w: &World) -> (Vec<Instance>, Vec<Instance>) {
    let white = [1.0; 4];
    let n = w.centerline.len();
    let frame = |i: usize| {
        let d = (w.centerline[(i + 1) % n] - w.centerline[i % n]).normalize();
        (w.centerline[i % n], d)
    };
    let mut posts = Vec::new();
    for i in (0..n).step_by(8) {
        let (p, d) = frame(i);
        let (_, d2) = frame(i + 8);
        // reflector posts mark the outside of bends (and every so often on straights)
        let turn = d.x * d2.z - d.z * d2.x;
        let side = Vec3::new(-d.z, 0.0, d.x).normalize();
        let s = if turn > 0.06 { -1.0 } else if turn < -0.06 { 1.0 } else if i % 24 == 0 { 1.0 } else { continue };
        let q = p + side * (s * (ROAD_HALF_WIDTH + 1.0));
        let yaw = (-d.x).atan2(-d.z);
        // bridges have railings instead, and tunnels walls
        if w.deck_height(p.x, p.z).is_some() || w.river_dist(q.x, q.z) < 24.0 || w.tunnels.iter().any(|t| (i + n + 6 - t.start) % n < t.len + 12) {
            continue;
        }
        posts.push(Instance::new(Mat4::from_rotation_translation(Quat::from_rotation_y(yaw), Vec3::new(q.x, w.height(q.x, q.z) - 0.1, q.z)), white));
    }
    let (p, d) = frame(crate::world::GATE_INDEX);
    let gate = Instance::new(Mat4::from_rotation_translation(Quat::from_rotation_y((-d.x).atan2(-d.z)), p), white);
    (posts, vec![gate])
}

/// Tunnel materials (mesh shader): a glowing lamp; dressed stone blocks; the concrete lining.
/// The stone and the lining carry their own surface coordinates in the vertex colour instead of a
/// colour: (metres across, metres up, shade) and (metres along, height above the road, daylight).
pub const M_LAMP: f32 = 12.0;
pub const M_STONE: f32 = 13.0;
pub const M_LINING: f32 = 14.0;

/// Cross-section of a tunnel bore: (across, up) from the road centre, from the left kerb, over the
/// walkway, up the wall and round the arched roof to the right kerb.
fn tunnel_profile() -> Vec<Vec2> {
    use crate::world::{TUNNEL_CROWN, TUNNEL_HALF, TUNNEL_WALL};
    let kerb = TUNNEL_HALF - 1.0;
    let mut v = vec![Vec2::new(-kerb, -0.3), Vec2::new(-kerb, 0.28), Vec2::new(-TUNNEL_HALF, 0.28)];
    for k in 0..=16 {
        let a = std::f32::consts::PI * (1.0 - k as f32 / 16.0);
        v.push(Vec2::new(TUNNEL_HALF * a.cos(), TUNNEL_WALL + (TUNNEL_CROWN - TUNNEL_WALL) * a.sin()));
    }
    v.extend([Vec2::new(TUNNEL_HALF, 0.28), Vec2::new(kerb, 0.28), Vec2::new(kerb, -0.3)]);
    v
}

/// Height of a tunnel's opening above the road, `u` metres across from its centre.
fn tunnel_arch(u: f32) -> f32 {
    use crate::world::{TUNNEL_CROWN, TUNNEL_HALF, TUNNEL_WALL};
    TUNNEL_WALL + (TUNNEL_CROWN - TUNNEL_WALL) * (1.0 - (u / TUNNEL_HALF).powi(2)).max(0.0).sqrt()
}

/// A box of dressed stone: its faces carry block coordinates, so the joints run true round it.
fn stone_box(mb: &mut MeshBuilder, c: Vec3, half: Vec3, rot: Quat, shade: f32) {
    for ax in 0..3 {
        for s in [-1.0f32, 1.0] {
            let n = Vec3::AXES[ax] * s;
            let (u, v) = (Vec3::AXES[(ax + 1) % 3], Vec3::AXES[(ax + 2) % 3]);
            let (hu, hv) = (half[(ax + 1) % 3], half[(ax + 2) % 3]);
            let corner = |a: f32, b: f32| n * half[ax] + u * a * hu + v * b * hv;
            let l = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
            // world-ish surface coordinates: across = the larger horizontal extent, up = height
            let uv = l.map(|p| {
                let w = rot * p + c;
                [w.x + w.z, w.y, shade]
            });
            mb.quad_c(l.map(|p| rot * p + c), [rot * n; 4], uv, M_STONE);
        }
    }
}

/// A tunnel: the lined bore with its walkways and lamps, a stone portal at each end, and the
/// hillside that roofs it over.
fn build_tunnel(mb: &mut MeshBuilder, t: &crate::world::Tunnel, snow: bool) {
    use crate::world::{TUNNEL_CROWN, TUNNEL_HALF, TUNNEL_SLOT, TUNNEL_WALL};
    let up = Vec3::Y;
    // the bore runs a metre out past each portal, into the headwall
    let (f0, f1) = ((t.path[1] - t.path[0]).normalize_or_zero(), (t.path[t.len] - t.path[t.len - 1]).normalize_or_zero());
    let mut p = vec![t.path[0] - f0 * 1.2];
    p.extend(t.path.iter().copied());
    p.push(t.path[t.len] + f1 * 1.2);
    let side = |i: usize| {
        let f = (p[(i + 1).min(p.len() - 1)] - p[i.saturating_sub(1)]) * Vec3::new(1.0, 0.0, 1.0);
        Vec3::new(-f.z, 0.0, f.x).normalize_or_zero()
    };
    // metres along, and how much daylight reaches in from the nearer end
    let mut along = vec![0.0f32];
    for i in 1..p.len() {
        along.push(along[i - 1] + (p[i] - p[i - 1]).length());
    }
    let total = *along.last().unwrap();
    let day = |a: f32| 0.08 + 0.92 * (-a.min(total - a).max(0.0) / 6.0).exp();
    let prof = tunnel_profile();
    // normals point into the bore
    let inward = |q: Vec2, q2: Vec2, s: Vec3| {
        let d = q2 - q;
        (s * d.y - up * d.x).normalize_or_zero()
    };
    for i in 0..p.len() - 1 {
        let (sa, sc) = (side(i), side(i + 1));
        let at = |c: Vec3, s: Vec3, q: Vec2| c + s * q.x + up * q.y;
        for k in 0..prof.len() - 1 {
            let (q0, q1) = (prof[k], prof[k + 1]);
            let mut n = inward(q0, q1, sa);
            // kerb faces look at the road, walkway tops up, walls and roof at the middle of the bore
            let mid = (q0 + q1) * 0.5;
            let to_axis = (Vec2::new(0.0, 2.5) - mid).normalize_or_zero();
            if Vec2::new(n.dot(sa), n.y).dot(to_axis) < 0.0 {
                n = -n;
            }
            let nc = { let m = Vec2::new(n.dot(sa), n.y); (sc * m.x + up * m.y).normalize_or_zero() };
            let uv = |a: f32, q: Vec2| [a, q.y, day(a)];
            mb.quad_c([at(p[i], sa, q0), at(p[i + 1], sc, q0), at(p[i + 1], sc, q1), at(p[i], sa, q1)], [n, nc, nc, n], [uv(along[i], q0), uv(along[i + 1], q0), uv(along[i + 1], q1), uv(along[i], q1)], M_LINING);
        }
        let f = (p[i + 1] - p[i]).normalize_or_zero();
        let yaw = Quat::from_rotation_arc(Vec3::Z, f);
        // strip lights along the crown every 12 m, and small amber guide lamps low on both walls
        if i % 6 == 3 && i + 2 < p.len() {
            let top = p[i] + up * (TUNNEL_CROWN - 0.1);
            mb.add_box(top, Vec3::new(0.16, 0.05, 0.7), yaw, [1.0, 0.82, 0.55], M_LAMP);
            mb.add_box(top + up * 0.06, Vec3::new(0.22, 0.04, 0.78), yaw, [0.06, 0.06, 0.06], M_PROP);
        }
        if i % 3 == 1 && i + 2 < p.len() {
            for s in [-1.0f32, 1.0] {
                let q = p[i] + sa * s * (TUNNEL_HALF - 0.04) + up * 0.95;
                mb.add_box(q, Vec3::new(0.05, 0.05, 0.09), yaw, [1.0, 0.45, 0.08], M_LAMP);
            }
        }
    }
    // the hillside over the bore
    let ground = if snow { [0.82, 0.84, 0.88] } else { [0.085, 0.095, 0.032] };
    let rows = &t.cover;
    let cols = rows[0].len();
    let nrm = |r: usize, c: usize| {
        let a = rows[r.saturating_sub(1)][c] - rows[(r + 1).min(rows.len() - 1)][c];
        let b = rows[r][c.saturating_sub(1)] - rows[r][(c + 1).min(cols - 1)];
        let n = a.cross(b).normalize_or_zero();
        if n.y < 0.0 { -n } else { n }
    };
    for r in 0..rows.len() - 1 {
        for c in 0..cols - 1 {
            let q = [rows[r][c], rows[r + 1][c], rows[r + 1][c + 1], rows[r][c + 1]];
            mb.quad(q, [nrm(r, c), nrm(r + 1, c), nrm(r + 1, c + 1), nrm(r, c + 1)], ground, M_PROP);
            // and its underside, so it shades the road whichever faces the shadow pass draws
            mb.quad(q.map(|v| v - Vec3::Y * 0.3), [-Vec3::Y; 4], [0.02; 3], M_PROP);
        }
    }
    // portals: a dressed-stone headwall with a flat coping, pilasters, and a ring of voussoirs with
    // a keystone round the arch
    for (end, row, out) in [(0usize, &rows[0], -1.0f32), (p.len() - 1, &rows[rows.len() - 1], 1.0)] {
        let s = side(end);
        let face = (Vec3::new(s.z, 0.0, -s.x) * out).normalize_or_zero();
        let fr = p[end];
        let reach = TUNNEL_SLOT + 1.5;
        let top = row.iter().map(|v| v.y).fold(f32::MIN, f32::max) - fr.y + 0.6;
        let thick = 1.2;
        // (x, y, z) = (across, up, out of the wall), kept right-handed at both ends
        let rot = Quat::from_mat3(&glam::Mat3::from_cols(s * -out, up, face));
        let pt = |u: f32, y: f32, back: f32| fr + s * u + up * y - face * back;
        let uv = |u: f32, y: f32| [u, y, 1.0];
        // the face, with the arch cut out
        let mut us: Vec<f32> = vec![-reach];
        us.extend((0..=24).map(|k| -TUNNEL_HALF + 2.0 * TUNNEL_HALF * k as f32 / 24.0));
        us.push(reach);
        for w in us.windows(2) {
            let (u0, u1) = (w[0], w[1]);
            let inside = (u0 + u1).abs() * 0.5 < TUNNEL_HALF;
            let lo = |u: f32| if inside { tunnel_arch(u) } else { -0.8 };
            mb.quad_c([pt(u0, lo(u0), 0.0), pt(u1, lo(u1), 0.0), pt(u1, top, 0.0), pt(u0, top, 0.0)], [face; 4], [uv(u0, lo(u0)), uv(u1, lo(u1)), uv(u1, top), uv(u0, top)], M_STONE);
            // the back, seen only from the hill above
            mb.quad_c([pt(u0, top - 3.0, thick), pt(u1, top - 3.0, thick), pt(u1, top, thick), pt(u0, top, thick)], [-face; 4], [uv(u0, top - 3.0), uv(u1, top - 3.0), uv(u1, top), uv(u0, top)], M_STONE);
            // the soffit of the arch, through the thickness of the wall
            if inside {
                let (a0, a1) = (tunnel_arch(u0), tunnel_arch(u1));
                let n = -up;
                mb.quad_c([pt(u0, a0, 0.0), pt(u1, a1, 0.0), pt(u1, a1, thick), pt(u0, a0, thick)], [n; 4], [uv(u0, 0.0), uv(u1, 0.0), uv(u1, thick), uv(u0, thick)], M_STONE);
            }
        }
        // the ends of the wall
        for sg in [-1.0f32, 1.0] {
            let u = sg * reach;
            mb.quad_c([pt(u, -0.8, 0.0), pt(u, -0.8, thick), pt(u, top, thick), pt(u, top, 0.0)], [s * sg; 4], [uv(0.0, -0.8), uv(thick, -0.8), uv(thick, top), uv(0.0, top)], M_STONE);
        }
        // coping along the top and a plinth along the foot
        // under snow on a winter stage
        stone_box(mb, pt(0.0, top + 0.18, thick * 0.5 - 0.15), Vec3::new(reach + 0.3, 0.2, thick * 0.5 + 0.3), rot, if snow { 3.3 } else { 1.25 });
        for sg in [-1.0f32, 1.0] {
            let c = (reach + TUNNEL_HALF) * 0.5 + 0.2;
            stone_box(mb, pt(sg * c, 0.15, -0.12), Vec3::new((reach - TUNNEL_HALF) * 0.5 - 0.2, 0.45, 0.14), rot, 0.8);
            // pilasters either side of the arch
            stone_box(mb, pt(sg * (TUNNEL_HALF + 1.0), (top - 0.6) * 0.5, -0.15), Vec3::new(0.55, (top + 0.6) * 0.5, 0.16), rot, 1.12);
        }
        // voussoirs: wedge blocks round the arch, the keystone proud of the rest
        let n = 15;
        for k in 0..n {
            let a = std::f32::consts::PI * (k as f32 + 0.5) / n as f32;
            let (ca, sa) = (a.cos(), a.sin());
            let rx = TUNNEL_HALF + 0.42;
            let ry = TUNNEL_CROWN - TUNNEL_WALL + 0.42;
            let c = Vec2::new(-rx * ca, TUNNEL_WALL + ry * sa);
            let tangent = Vec2::new(rx * sa, ry * ca).normalize();
            let roll = tangent.y.atan2(tangent.x * -out);
            let key = k == n / 2;
            let r = rot * Quat::from_rotation_z(roll);
            let len = std::f32::consts::PI * (rx + ry) * 0.5 / n as f32 * 0.5 - 0.03;
            stone_box(mb, pt(c.x, c.y + if key { 0.12 } else { 0.0 }, if key { -0.2 } else { -0.1 }), Vec3::new(len, if key { 0.62 } else { 0.45 }, if key { 0.22 } else { 0.12 }), r, if key { 1.35 } else { 1.18 });
        }
        // the springers the arch rests on
        for sg in [-1.0f32, 1.0] {
            stone_box(mb, pt(sg * (TUNNEL_HALF + 0.42), TUNNEL_WALL - 0.2, -0.12), Vec3::new(0.5, 0.2, 0.15), rot, 1.3);
        }
    }
}

/// Bridges and rivers, in world space.
pub fn build_structures(w: &World) -> MeshBuilder {
    use crate::world::DECK_HALF;
    let mut mb = MeshBuilder::default();
    let plank = [0.115, 0.095, 0.075];
    let beam = [0.12, 0.10, 0.08];
    let steel = [0.42, 0.11, 0.05];
    let concrete = [0.36, 0.355, 0.33];
    for b in &w.bridges {
        let d = &b.deck;
        let side = |i: usize| {
            let f = (d[(i + 1).min(d.len() - 1)] - d[i.saturating_sub(1)]) * Vec3::new(1.0, 0.0, 1.0);
            Vec3::new(-f.z, 0.0, f.x).normalize_or_zero()
        };
        let (top, under) = (0.04, 0.65);
        for i in 0..d.len() - 1 {
            let (a, c) = (d[i], d[i + 1]);
            let (sa, sc) = (side(i) * DECK_HALF, side(i + 1) * DECK_HALF);
            let up = Vec3::Y;
            // deck, its edges and underside
            mb.quad([a - sa + up * top, c - sc + up * top, c + sc + up * top, a + sa + up * top], [up; 4], plank, M_PROP);
            mb.quad([a - sa - up * under, c - sc - up * under, c + sc - up * under, a + sa - up * under], [-up; 4], beam, M_PROP);
            for s in [-1.0f32, 1.0] {
                let n = (sa * s).normalize_or_zero();
                mb.quad([a + sa * s + up * top, c + sc * s + up * top, c + sc * s - up * under, a + sa * s - up * under], [n; 4], beam, M_PROP);
                // railing: posts and two rails
                let pa = a + sa * s * 0.97;
                let pc = c + sc * s * 0.97;
                mb.beam(pa, pa + up * 1.05, 0.06, steel, M_PROP);
                mb.beam(pa + up * 1.0, pc + up * 1.0, 0.05, steel, M_PROP);
                mb.beam(pa + up * 0.55, pc + up * 0.55, 0.035, steel, M_PROP);
            }
            if i + 2 == d.len() {
                for s in [-1.0f32, 1.0] {
                    let pc = c + sc * s * 0.97;
                    mb.beam(pc, pc + up * 1.05, 0.06, steel, M_PROP);
                }
            }
            // a pier every 8 m, from the river bed up to the deck
            if i % 4 == 2 && i + 3 < d.len() {
                let bed = w.height(a.x, a.z);
                if a.y - bed > 1.5 {
                    let yaw = Quat::from_rotation_arc(Vec3::X, side(i));
                    let h = (a.y - under - bed + 1.0) * 0.5;
                    mb.add_box(Vec3::new(a.x, bed - 1.0 + h, a.z), Vec3::new(DECK_HALF - 0.6, h, 0.45), yaw, concrete, M_PROP);
                }
            }
        }
    }
    for t in &w.tunnels {
        build_tunnel(&mut mb, t, w.snow);
    }
    for run in &w.water {
        for pair in run.windows(2) {
            let ((a, sa), (c, sc)) = (pair[0], pair[1]);
            mb.quad([a - sa, c - sc, c + sc, a + sa], [Vec3::Y; 4], [0.0; 3], M_WATER);
        }
    }
    if w.coast.is_some() {
        build_sea(&mut mb, w);
    }
    if mb.idx.is_empty() {
        // GPU buffers cannot be empty: one invisible triangle
        mb.quad([Vec3::ZERO; 4], [Vec3::Y; 4], [0.0; 3], M_PROP);
    }
    mb
}

/// The open sea: a flat sheet at sea level wherever the land dips below it, finely meshed over the
/// stage so each vertex knows how deep the water is (for the shallows and the surf), then out to
/// the horizon on the seaward side.
fn build_sea(mb: &mut MeshBuilder, w: &World) {
    let y = w.sea_level();
    let depth = |x: f32, z: f32| y - w.height(x, z);
    let mut sheet = |x0: f32, z0: f32, step: f32, x1: f32, z1: f32| {
        let mut z = z0;
        while z < z1 - 1e-3 {
            let mut x = x0;
            while x < x1 - 1e-3 {
                let c = [(x, z), (x + step, z), (x + step, z + step), (x, z + step)];
                let d = c.map(|(a, b)| depth(a, b));
                let (cx, cz) = (x + step * 0.5, z + step * 0.5);
                if d.iter().any(|&v| v > -0.4) && cx.hypot(cz) < 1010.0 {
                    mb.quad_c(c.map(|(a, b)| Vec3::new(a, y, b)), [Vec3::Y; 4], d.map(|v| [v.clamp(-3.0, 40.0), 0.0, 0.0]), M_SEA);
                }
                x += step;
            }
            z += step;
        }
    };
    // fine over the stage, coarse round it to just past the corners of the map
    sheet(-HALF_EXTENT, -HALF_EXTENT, 4.0, HALF_EXTENT, HALF_EXTENT);
    let e = 1008.0;
    sheet(-e, -e, 16.0, e, -HALF_EXTENT);
    sheet(-e, HALF_EXTENT, 16.0, e, e);
    sheet(-e, -HALF_EXTENT, 16.0, -HALF_EXTENT, HALF_EXTENT);
    sheet(HALF_EXTENT, -HALF_EXTENT, 16.0, e, HALF_EXTENT);
    // and on to the horizon all round (behind the hills on the landward side)
    let segs = 160;
    for k in 0..segs {
        let a0 = k as f32 / segs as f32 * std::f32::consts::TAU;
        let a1 = (k + 1) as f32 / segs as f32 * std::f32::consts::TAU;
        let am = (a0 + a1) * 0.5;
        let at = |a: f32, r: f32| Vec3::new(a.cos() * r, y, a.sin() * r);
        let (lo, hi) = (998.0, 30_000.0);
        mb.quad_c([at(a0 - 0.002, lo), at(a1 + 0.002, lo), at(a1 + 0.002, hi), at(a0 - 0.002, hi)], [Vec3::Y; 4], [[40.0, 0.0, 0.0]; 4], M_SEA);
    }
}

// ------------------------------------------------------------------------------------------ culling
pub struct Frustum([Vec4; 5]);
impl Frustum {
    pub fn new(vp: &Mat4) -> Self {
        let m = vp.transpose(); // columns are now the rows of vp
        let (x, y, w) = (m.x_axis, m.y_axis, m.w_axis);
        Frustum([w + x, w - x, w + y, w - y, w].map(|p| p / p.truncate().length().max(1e-6)))
    }
    pub fn sees(&self, c: Vec3, r: f32) -> bool {
        self.0.iter().all(|p| p.truncate().dot(c) + p.w > -r)
    }
}

// ------------------------------------------------------------------------------------------ near-ground patch
/// Half-size (m) of the finely meshed square around the car where ruts are real geometry.
pub const PATCH_HALF: f32 = 14.0;
pub const PATCH_STEP: f32 = 0.125;

/// Vertices are (x offset, skirt flag, z offset).
pub fn build_patch() -> (Vec<[f32; 3]>, Vec<u32>) {
    let n = (PATCH_HALF * 2.0 / PATCH_STEP) as usize + 1;
    let mut v = Vec::with_capacity(n * n + 4 * n);
    for j in 0..n {
        for i in 0..n {
            v.push([i as f32 * PATCH_STEP - PATCH_HALF, 0.0, j as f32 * PATCH_STEP - PATCH_HALF]);
        }
    }
    let mut idx = Vec::with_capacity((n - 1) * (n - 1) * 6);
    for j in 0..n - 1 {
        for i in 0..n - 1 {
            let a = (j * n + i) as u32;
            let (b, c, d) = (a + 1, a + n as u32, a + n as u32 + 1);
            idx.extend([a, c, b, b, c, d]);
        }
    }
    for edge in 0..4 {
        for k in 0..n - 1 {
            let at = |k: usize| match edge { 0 => k, 1 => (n - 1) * n + k, 2 => k * n, _ => k * n + n - 1 };
            let (p, q) = (at(k), at(k + 1));
            let base = v.len() as u32;
            for src in [p, q] {
                let mut w = v[src];
                w[1] = 1.0;
                v.push(w);
            }
            idx.extend([p as u32, q as u32, base, q as u32, base + 1, base]);
        }
    }
    (v, idx)
}
