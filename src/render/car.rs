//! The rally hatchback: every car mesh, built in code.
//!
//! Panels are authored once, in "reference space", and warped to any `CarDef` at the end:
//!   x = metres from the centreline, y = metres above the road, z = metres behind the front axle,
//!   for a 1.86 x 1.43 x 4.02 m car with a 2.54 m wheelbase on 0.325 m tyres.
//! Paint vertices (M_PAINT) carry their reference position in `col.rgb`; car.wgsl paints the livery from it.
use super::geom::{M_GLASS, M_HEAD, M_PAINT, M_RIM, M_TAIL, M_TIRE, M_TRIM, MeshBuilder, Vertex};
use crate::car_def::{BodyStyle, CarDef};
use glam::{Mat4, Quat, Vec3, vec3};
use std::collections::HashMap;

/// Paint position offsets that pick the livery in car.wgsl: rally (none), street, truck.
const LIVERY_STREET: Vec3 = vec3(0.0, 0.0, 100.0);
pub(super) const LIVERY_TRUCK: Vec3 = vec3(0.0, 0.0, 200.0);
/// The Doomsday's army livery (the pickup's shape).
pub(super) const LIVERY_NUKE: Vec3 = vec3(0.0, 0.0, 400.0);
/// Mud flaps on the hatch: top edge height and distance behind each axle (reference space).
const FLAP_TOP: f32 = 0.33;
const FLAP_Z: f32 = 0.4375;

/// Plain clear-coat in `col.rgb`, no livery.
pub const M_COAT: f32 = 8.0;
/// Matt cabin surface.
pub const M_CABIN: f32 = 9.0;
/// Brake caliper: the vertex shader takes the wheel's spin back out.
pub const M_CALIPER: f32 = 10.0;
/// Lettering: col = (u, v, text id).
pub const M_TEXT: f32 = 11.0;
/// A warning lamp that blinks (col = its colour when lit); faster while a warhead is armed.
pub const M_BEACON: f32 = 16.0;

pub(super) type Mat = (f32, [f32; 3]);
pub(super) const PAINT: Mat = (M_PAINT, [0.0; 3]);
pub(super) const GLASS: Mat = (M_GLASS, [0.02; 3]);
pub(super) const BLACK: Mat = (M_TRIM, [0.012, 0.012, 0.014]);
pub(super) const DARK: Mat = (M_CABIN, [0.004, 0.004, 0.005]);
pub(super) const CARBON: Mat = (M_TRIM, [0.022, 0.022, 0.025]);
pub(super) const WHITE: Mat = (M_COAT, [0.62, 0.62, 0.60]);
pub(super) const ACCENT: Mat = (M_COAT, [0.80, 0.16, 0.012]);
pub(super) const STEEL: Mat = (M_RIM, [0.50, 0.50, 0.50]);

/// Packs the lamp state into the body instance's `tint.w`. All inputs 0..1.
pub fn lights(brake: f32, reverse: bool, night: f32) -> f32 {
    (brake.clamp(0.0, 1.0) * 15.0).round() + if reverse { 16.0 } else { 0.0 } + 32.0 * (night.clamp(0.0, 1.0) * 15.0).round()
}

// ------------------------------------------------------------------ triangle kit
#[derive(Clone, Copy)]
struct Tri {
    p: [Vec3; 3],
    m: f32,
    c: [[f32; 3]; 3],
}

pub(super) struct Kit {
    t: Vec<Tri>,
    /// Also add everything reflected in x = 0.
    pub(super) mirror: bool,
    /// Added to the reference position paint carries, so the shader can tell bodies apart (see `livery`).
    pub(super) rp_shift: Vec3,
}

impl Kit {
    pub(super) fn new(mirror: bool) -> Self {
        Kit { t: Vec::new(), mirror, rp_shift: Vec3::ZERO }
    }
    pub(super) fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3, m: Mat) {
        if (b - a).cross(c - a).length() < 1e-7 {
            return;
        }
        self.t.push(Tri { p: [a, b, c], m: m.0, c: [m.1; 3] });
        if self.mirror {
            let f = |v: Vec3| vec3(-v.x, v.y, v.z);
            self.t.push(Tri { p: [f(a), f(c), f(b)], m: m.0, c: [m.1; 3] });
        }
    }
    /// Quad turned to face along `hint`.
    pub(super) fn quad(&mut self, p: [Vec3; 4], hint: Vec3, m: Mat) {
        let n = (p[2] - p[0]).cross(p[3] - p[1]);
        let q = if n.dot(hint) >= 0.0 { p } else { [p[3], p[2], p[1], p[0]] };
        // split across the shorter diagonal
        if q[0].distance_squared(q[2]) <= q[1].distance_squared(q[3]) {
            self.tri(q[0], q[1], q[2], m);
            self.tri(q[0], q[2], q[3], m);
        } else {
            self.tri(q[0], q[1], q[3], m);
            self.tri(q[1], q[2], q[3], m);
        }
    }
    /// Six-sided block: four corners of one face, then the matching four of the opposite face.
    pub(super) fn hexa(&mut self, a: [Vec3; 4], b: [Vec3; 4], m: Mat) {
        let mid = (a.iter().sum::<Vec3>() + b.iter().sum::<Vec3>()) / 8.0;
        let mut f = |p: [Vec3; 4]| {
            let c = (p[0] + p[1] + p[2] + p[3]) * 0.25;
            self.quad(p, c - mid, m);
        };
        f(a);
        f(b);
        for i in 0..4 {
            let j = (i + 1) % 4;
            f([a[i], a[j], b[j], b[i]]);
        }
    }
    pub(super) fn bx(&mut self, c: Vec3, h: Vec3, q: Quat, m: Mat) {
        let f = |z: f32| [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| c + q * (h * vec3(x, y, z)));
        self.hexa(f(-1.0), f(1.0), m);
    }
    /// Convex outline pushed along `ext`.
    pub(super) fn prism(&mut self, o: &[Vec3], ext: Vec3, m: Mat) {
        let mid = o.iter().sum::<Vec3>() / o.len() as f32;
        for i in 0..o.len() {
            let (a, b) = (o[i], o[(i + 1) % o.len()]);
            self.quad([a, b, b + ext, a + ext], (a + b) * 0.5 - mid, m);
            for (e, s) in [(Vec3::ZERO, -1.0f32), (ext, 1.0)] {
                let n = (a - mid).cross(b - mid).dot(ext * s);
                if n >= 0.0 { self.tri(mid + e, a + e, b + e, m) } else { self.tri(mid + e, b + e, a + e, m) }
            }
        }
    }
    /// Cone / cylinder from a to b. `caps`: 1 = at a, 2 = at b, 3 = both; `inside` = face inwards.
    pub(super) fn cyl(&mut self, a: Vec3, b: Vec3, r: [f32; 2], n: usize, caps: u8, inside: bool, m: Mat) {
        let d = (b - a).normalize();
        let u = d.any_orthonormal_vector();
        let v = d.cross(u);
        let dir = |i: usize| {
            let t = ((i % n) as f32 + 0.5) / n as f32 * std::f32::consts::TAU;
            u * t.cos() + v * t.sin()
        };
        for i in 0..n {
            let (e, f) = (dir(i), dir(i + 1));
            // a flat ring has no outward side of its own: face it along the axis
            let h = if inside { -(e + f) } else { e + f } + d * (r[0] - r[1]).signum() * 0.2;
            self.quad([a + e * r[0], a + f * r[0], b + f * r[1], b + e * r[1]], h, m);
            if caps & 1 != 0 {
                self.tri(a, a + f * r[0], a + e * r[0], m);
            }
            if caps & 2 != 0 {
                self.tri(b, b + e * r[1], b + f * r[1], m);
            }
        }
    }
    pub(super) fn tube(&mut self, pts: &[Vec3], r: f32, m: Mat) {
        for w in pts.windows(2) {
            self.cyl(w[0], w[1], [r, r], 6, 3, false, m);
        }
    }
    /// Lettering panel; p = bottom-left, bottom-right, top-right, top-left as read.
    pub(super) fn text(&mut self, p: [Vec3; 4], id: f32) {
        self.text_part(p, id, 0.0, 1.0);
    }
    /// The slice u0..u1 of a lettering panel.
    fn text_part(&mut self, p: [Vec3; 4], id: f32, u0: f32, u1: f32) {
        let uv = [[u0, 0.0, id], [u1, 0.0, id], [u1, 1.0, id], [u0, 1.0, id]];
        self.t.push(Tri { p: [p[0], p[1], p[2]], m: M_TEXT, c: [uv[0], uv[1], uv[2]] });
        self.t.push(Tri { p: [p[0], p[2], p[3]], m: M_TEXT, c: [uv[0], uv[2], uv[3]] });
    }

    /// Warp to body space, work out normals (smooth across bends gentler than `crease_deg`), emit.
    pub(super) fn finish(self, warp: &dyn Fn(Vec3) -> Vec3, crease_deg: f32) -> MeshBuilder {
        let cc = crease_deg.to_radians().cos();
        let key = |p: Vec3, m: f32| [(p.x * 2000.0).round() as i32, (p.y * 2000.0).round() as i32, (p.z * 2000.0).round() as i32, m as i32];
        let mut at: HashMap<[i32; 4], Vec<Vec3>> = HashMap::new();
        let mut faces: Vec<([Vec3; 3], Vec3)> = Vec::with_capacity(self.t.len());
        for t in &self.t {
            let w = t.p.map(warp);
            let n = (w[1] - w[0]).cross(w[2] - w[0]);
            for p in w {
                at.entry(key(p, t.m)).or_default().push(n);
            }
            faces.push((w, n));
        }
        let mut mb = MeshBuilder::default();
        for (t, (w, n)) in self.t.iter().zip(&faces) {
            let fnm = n.normalize_or_zero();
            for k in 0..3 {
                let mut s = Vec3::ZERO;
                for o in &at[&key(w[k], t.m)] {
                    if o.normalize_or_zero().dot(fnm) > cc {
                        s += *o;
                    }
                }
                let c = if t.m == M_PAINT { (t.p[k] + self.rp_shift).to_array() } else { t.c[k] };
                mb.idx.push(mb.verts.len() as u32);
                mb.verts.push(Vertex { pos: w[k].to_array(), nrm: s.try_normalize().unwrap_or(fnm).to_array(), col: [c[0], c[1], c[2], t.m] });
            }
        }
        mb
    }
}

/// Sheet of points [column][row].
pub(super) struct Grid {
    pub(super) p: Vec<Vec<Vec3>>,
    /// Panels face away from this point (given the panel's own centre).
    pub(super) core: fn(Vec3) -> Vec3,
}

impl Grid {
    pub(super) fn at(&self, c: f32, r: f32) -> Vec3 {
        let ci = (c as usize).min(self.p.len() - 2);
        let ri = (r as usize).min(self.p[0].len() - 2);
        let (u, v) = (c - ci as f32, r - ri as f32);
        self.p[ci][ri].lerp(self.p[ci + 1][ri], u).lerp(self.p[ci][ri + 1].lerp(self.p[ci + 1][ri + 1], u), v)
    }
    pub(super) fn cell(&self, c: usize, r: usize) -> [Vec3; 4] {
        [self.p[c][r], self.p[c + 1][r], self.p[c + 1][r + 1], self.p[c][r + 1]]
    }
    pub(super) fn out(&self, q: &[Vec3; 4]) -> Vec3 {
        let m = (q[0] + q[1] + q[2] + q[3]) * 0.25;
        let n = (q[2] - q[0]).cross(q[3] - q[1]).normalize_or_zero();
        if n.dot(m - (self.core)(m)) < 0.0 { -n } else { n }
    }
    pub(super) fn emit(&self, k: &mut Kit, f: &dyn Fn(usize, usize) -> Option<Mat>) {
        for c in 0..self.p.len() - 1 {
            for r in 0..self.p[0].len() - 1 {
                if let Some(m) = f(c, r) {
                    let q = self.cell(c, r);
                    k.quad(q, self.out(&q), m);
                }
            }
        }
    }
    /// The same sheet seen from the other side.
    pub(super) fn emit_inside(&self, k: &mut Kit, f: &dyn Fn(usize, usize) -> Option<Mat>) {
        for c in 0..self.p.len() - 1 {
            for r in 0..self.p[0].len() - 1 {
                if let Some(m) = f(c, r) {
                    let q = self.cell(c, r);
                    let n = self.out(&q);
                    k.quad(q, -n, m);
                }
            }
        }
    }
    /// Sink cells cs x rs by `d`: a floor plus the walls around it.
    pub(super) fn sink(&self, k: &mut Kit, cs: (usize, usize), rs: (usize, usize), d: f32, floor: Option<Mat>, wall: Mat) {
        let mut n = Vec3::ZERO;
        for c in cs.0..cs.1 {
            for r in rs.0..rs.1 {
                n += self.out(&self.cell(c, r));
            }
        }
        let off = -n.normalize() * d;
        let mut mid = Vec3::ZERO;
        for c in cs.0..=cs.1 {
            for r in rs.0..=rs.1 {
                mid += self.p[c][r] / ((cs.1 - cs.0 + 1) * (rs.1 - rs.0 + 1)) as f32;
            }
        }
        if let Some(fm) = floor {
            for c in cs.0..cs.1 {
                for r in rs.0..rs.1 {
                    let q = self.cell(c, r);
                    k.quad(q.map(|p| p + off), n, fm);
                }
            }
        }
        let mut wallq = |a: Vec3, b: Vec3| {
            if k.mirror && a.x.abs() < 1e-4 && b.x.abs() < 1e-4 {
                return;
            }
            k.quad([a, b, b + off, a + off], mid - (a + b) * 0.5, wall);
        };
        for c in cs.0..cs.1 {
            wallq(self.p[c][rs.0], self.p[c + 1][rs.0]);
            wallq(self.p[c][rs.1], self.p[c + 1][rs.1]);
        }
        for r in rs.0..rs.1 {
            wallq(self.p[cs.0][r], self.p[cs.0][r + 1]);
            wallq(self.p[cs.1][r], self.p[cs.1][r + 1]);
        }
    }
}

// ------------------------------------------------------------------ reference space -> CarDef
const RW: f32 = 1.86;
const RR: f32 = 0.325;
const WB: f32 = 2.54;
const NOSE: f32 = -0.79;
const TAIL: f32 = 3.25;

/// Piecewise-linear lookup, extrapolating at both ends.
pub(super) fn pl(x: f32, k: &[(f32, f32)]) -> f32 {
    let n = k.len();
    let i = (1..n - 1).find(|&i| x < k[i].0).unwrap_or(n - 1);
    let (a, b) = (k[i - 1], k[i]);
    a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0)
}

/// The proportions a body is authored at.
pub(super) struct Ref {
    pub width: f32,
    pub tire: f32,
    pub wheelbase: f32,
    pub nose: f32,
    pub tail: f32,
    pub height: f32,
    /// half the length of a wheel arch: it keeps its shape round the tyre
    pub arch: f32,
    /// height up to which the body scales with the tyre, not the roof
    pub belt: f32,
}
const HATCH: Ref = Ref { width: RW, tire: RR, wheelbase: WB, nose: NOSE, tail: TAIL, height: 1.43, arch: 0.53, belt: 0.80 };

/// Reference space -> body space (origin at the centre of mass).
pub(super) fn warp_ref<'a>(def: &'a CarDef, r: &'a Ref) -> impl Fn(Vec3) -> Vec3 + 'a {
    let [w, h, l] = def.body.size;
    let s = def.tires.radius / r.tire;
    let (zf, zr) = (-def.body.cg_to_front_axle, -def.body.cg_to_front_axle + def.body.wheelbase);
    let zc = (zf + zr) * 0.5 - 0.03;
    let a = r.arch;
    let zk = [(r.nose, zc - l * 0.5), (-a, zf - a * s), (a, zf + a * s), (r.wheelbase - a, zr - a * s), (r.wheelbase + a, zr + a * s), (r.tail, zc + l * 0.5)];
    let yk = [(0.0, 0.0), (r.belt, r.belt * s), (r.height, h)];
    let (sx, cg) = (w / r.width, def.body.cg_height);
    move |p: Vec3| vec3(p.x * sx, pl(p.y, &yk) - cg, pl(p.z, &zk))
}

fn warp(def: &CarDef) -> impl Fn(Vec3) -> Vec3 + '_ {
    warp_ref(def, &HATCH)
}

// ------------------------------------------------------------------ the shape
type V2 = (f32, f32);
/// Side of the car, sill to window line: (z, seven (x, y) rails).
const SIDE: [(f32, [V2; 7]); 7] = [
    (-0.45, [(0.80, 0.17), (0.835, 0.26), (0.845, 0.42), (0.84, 0.50), (0.835, 0.63), (0.82, 0.725), (0.755, 0.810)]),
    (0.00, [(0.80, 0.19), (0.845, 0.28), (0.86, 0.44), (0.855, 0.52), (0.86, 0.67), (0.855, 0.80), (0.775, 0.890)]),
    (0.50, [(0.80, 0.20), (0.85, 0.29), (0.862, 0.45), (0.845, 0.54), (0.862, 0.69), (0.862, 0.83), (0.79, 0.955)]),
    (1.20, [(0.80, 0.20), (0.852, 0.30), (0.862, 0.46), (0.832, 0.57), (0.860, 0.73), (0.868, 0.85), (0.80, 0.975)]),
    (2.00, [(0.80, 0.20), (0.855, 0.30), (0.866, 0.46), (0.842, 0.57), (0.872, 0.74), (0.882, 0.87), (0.80, 1.00)]),
    (2.54, [(0.80, 0.22), (0.855, 0.30), (0.87, 0.46), (0.86, 0.56), (0.878, 0.73), (0.885, 0.885), (0.79, 1.015)]),
    (2.99, [(0.77, 0.24), (0.83, 0.32), (0.85, 0.46), (0.845, 0.56), (0.845, 0.70), (0.84, 0.88), (0.755, 1.02)]),
];
fn side(z: f32) -> [Vec3; 7] {
    let i = (1..SIDE.len() - 1).find(|&i| z <= SIDE[i].0).unwrap_or(SIDE.len() - 1);
    let (a, b) = (&SIDE[i - 1], &SIDE[i]);
    let t = (z - a.0) / (b.0 - a.0);
    std::array::from_fn(|k| vec3(a.1[k].0 + (b.1[k].0 - a.1[k].0) * t, a.1[k].1 + (b.1[k].1 - a.1[k].1) * t, z))
}

/// Front bumper: (z, y, x scale) of each rail on the centreline; (x, dz) of each column.
const NOSE_R: [(f32, f32, f32); 7] = [(-0.70, 0.17, 0.96), (-0.765, 0.24, 1.0), (-0.785, 0.42, 1.0), (-0.775, 0.49, 1.0), (-0.755, 0.61, 0.99), (-0.735, 0.695, 0.975), (-0.665, 0.785, 0.93)];
const NOSE_C: [V2; 5] = [(0.0, 0.0), (0.34, 0.012), (0.46, 0.03), (0.66, 0.085), (0.79, 0.185)];
const TAIL_R: [(f32, f32, f32); 7] = [(-0.07, 0.25, 0.93), (-0.015, 0.33, 0.98), (0.0, 0.44, 1.0), (0.0, 0.58, 1.0), (-0.05, 0.64, 0.965), (-0.055, 0.85, 0.955), (-0.075, 1.02, 0.91)];
const TAIL_C: [V2; 4] = [(0.79, 3.10), (0.66, 3.175), (0.40, 3.22), (0.0, 3.235)];
/// Wheel-opening radius cut out of the side panels (hidden under the flares).
const CUT: f32 = 0.43;
/// Visible wheel opening.
const OPEN: f32 = 0.388;

struct Shape {
    /// Bumper to bumper, half the car: rows are the seven rails.
    shell: Grid,
    nose: usize,  // first side column
    tail: usize,  // first tail column
    hood: Grid,   // columns across (centre -> edge), rows front -> cowl
    screen: Grid, // columns across, rows bottom -> top
    cabin: Grid,  // side windows: columns front -> back, rows bottom -> top
    roof: Grid,   // columns across, rows front -> back
    rear: Grid,   // tailgate window: columns across, rows bottom -> top
}

const HOOD_F: [f32; 5] = [0.0, 0.43, 0.58, 0.835, 1.0];
const ROOF_F: [f32; 5] = [0.0, 0.5, 0.79, 0.95, 1.0];
fn along(p: &[Vec3], f: &[f32], x: f32) -> Vec3 {
    let i = (1..f.len() - 1).find(|&i| x <= f[i]).unwrap_or(f.len() - 1);
    p[i - 1].lerp(p[i], (x - f[i - 1]) / (f[i] - f[i - 1]))
}
fn bands(a: &[Vec3], b: &[Vec3], v: &[f32]) -> Vec<Vec<Vec3>> {
    a.iter().zip(b).map(|(p, q)| v.iter().map(|t| p.lerp(*q, *t)).collect()).collect()
}

fn shape() -> Shape {
    // ---- shell
    let mut cols: Vec<Vec<Vec3>> = Vec::new();
    for (x, dz) in NOSE_C {
        cols.push(NOSE_R.iter().map(|r| vec3(x * r.2, r.1 + 0.02 * (x / 0.79).powi(3) * ((r.1 - 0.4) / 0.40).max(0.0), r.0 + dz)).collect());
    }
    // headlamps slant up towards the grille
    for (i, y) in [(2, 0.684), (3, 0.668), (4, 0.655)] {
        cols[i][4].y = y;
        cols[i][5].y += 0.012;
    }
    let nose = cols.len();
    let mut zs = vec![-0.45];
    let arch = |zs: &mut Vec<f32>, za: f32| {
        for i in 0..=12 {
            zs.push(za - CUT * (i as f32 / 12.0 * std::f32::consts::PI).cos());
        }
    };
    arch(&mut zs, 0.0);
    zs.extend([0.45, 0.50, 0.85, 1.20, 1.64, 2.0, 2.09]);
    arch(&mut zs, WB);
    zs.push(2.99);
    for z in zs {
        let mut c = side(z).to_vec();
        for za in [0.0, WB] {
            let d = (z - za).abs();
            if d <= CUT + 1e-4 {
                let y = RR + (CUT * CUT - d * d).max(0.0).sqrt();
                // rails under the opening collapse onto its edge
                let i = (0..6).rev().find(|&i| c[i].y <= y).unwrap_or(0);
                let t = ((y - c[i].y) / (c[i + 1].y - c[i].y)).clamp(0.0, 1.0);
                let edge = c[i].lerp(c[i + 1], t);
                for p in c.iter_mut() {
                    if p.y < y {
                        *p = edge;
                    }
                }
            }
        }
        cols.push(c);
    }
    let tail = cols.len();
    for (x, z) in TAIL_C {
        cols.push(TAIL_R.iter().map(|r| vec3(x * r.2, r.1, z + r.0)).collect());
    }
    let shell = Grid { p: cols, core: |m| vec3(0.0, 0.45, m.z.clamp(-0.1, 2.7)) };

    // ---- bonnet
    let ctr = [(-0.665, 0.785), (-0.57, 0.828), (-0.38, 0.872), (-0.13, 0.917), (0.11, 0.954), (0.34, 0.987)];
    let ez = [0.0, -0.45, -0.25, 0.0, 0.25, 0.50];
    let mut hood: Vec<Vec<Vec3>> = vec![Vec::new(); 5];
    for (j, (cz, cy)) in ctr.into_iter().enumerate() {
        for (i, col) in hood.iter_mut().enumerate() {
            if j == 0 {
                col.push(shell.p[i][6]);
                continue;
            }
            let e = side(ez[j])[6];
            let f = HOOD_F[i];
            let f2 = f * f;
            let drop = match i {
                2 => 0.016,
                3 => 0.006,
                _ => 0.0,
            };
            col.push(vec3(e.x * f, cy + (e.y - cy) * f2 - drop, cz + (e.z - cz) * f2));
        }
    }
    let hood = Grid { p: hood, core: |m| m - Vec3::Y };

    // ---- roof
    let edge = [(0.56, 1.362, 1.18), (0.585, 1.385, 1.75), (0.58, 1.368, 2.30), (0.545, 1.332, 2.78)];
    let mid = [(1.394, 1.09), (1.425, 1.72), (1.408, 2.31), (1.364, 2.85)];
    let roof: Vec<Vec<Vec3>> = ROOF_F
        .iter()
        .map(|f| {
            (0..4)
                .map(|j| {
                    let (e, m, g) = (edge[j], mid[j], f * f);
                    vec3(e.0 * f, m.0 + (e.1 - m.0) * g, m.1 + (e.2 - m.1) * g)
                })
                .collect()
        })
        .collect();
    let roof = Grid { p: roof, core: |m| m - Vec3::Y };
    let redge = |z: f32| vec3(pl(z, &edge.map(|e| (e.2, e.0))), pl(z, &edge.map(|e| (e.2, e.1))), z);

    // ---- windscreen
    let last = hood.p.iter().map(|c| c[5]).collect::<Vec<_>>();
    let top0 = roof.p.iter().map(|c| c[0]).collect::<Vec<_>>();
    let fs = [0.0, 0.43, 0.5, 0.58, 0.79, 0.835, 0.95, 1.0];
    let base: Vec<Vec3> = fs.iter().map(|f| along(&last, &HOOD_F, *f)).collect();
    let top: Vec<Vec3> = fs.iter().map(|f| along(&top0, &ROOF_F, *f)).collect();
    let screen = Grid { p: bands(&base, &top, &[0.0, 0.06, 0.83, 0.96, 1.0]), core: |m| m + vec3(0.0, -1.0, 1.0) };

    // ---- side windows
    let lines = [(0.50, 1.18), (0.60, 1.235), (1.20, 1.43), (1.60, 1.63), (1.68, 1.70), (2.0, 1.93), (2.44, 2.28), (2.54, 2.37), (2.99, 2.78)];
    let b: Vec<Vec3> = lines.iter().map(|l| side(l.0)[6]).collect();
    let t: Vec<Vec3> = lines.iter().map(|l| redge(l.1)).collect();
    let cabin = Grid { p: bands(&b, &t, &[0.0, 0.09, 0.90, 1.0]), core: |m| vec3(0.0, m.y - 0.3, m.z) };

    // ---- tailgate window
    let n = shell.p.len();
    let b: Vec<Vec3> = [n - 1, n - 2, n - 3, n - 4, n - 5].iter().map(|&i| shell.p[i][6]).collect();
    let t: Vec<Vec3> = roof.p.iter().map(|c| c[3]).collect();
    let rear = Grid { p: bands(&b, &t, &[0.0, 0.10, 0.88, 1.0]), core: |m| m - vec3(0.0, 0.3, 1.0) };
    Shape { shell, nose, tail, hood, screen, cabin, roof, rear }
}

/// Wheel-arch flare round the opening at z0, right-hand side.
fn flare(k: &mut Kit, z0: f32, top: f32) {
    const N: usize = 16;
    let ring = |i: usize, w: usize| -> Vec3 {
        let th = (-14.0 + 208.0 * i as f32 / N as f32).to_radians();
        let (s, c) = th.sin_cos();
        let out = ((c.abs() / 0.535).powi(5) + (s.abs() / top).powi(5)).powf(-0.2);
        // the skirts below the hub tuck in
        let out = out - 0.07 * ((0.15 - s) / 0.4).clamp(0.0, 1.0);
        let (r, x) = match w {
            0 => (OPEN, 0.74),
            1 => (OPEN, 0.934),
            2 => (OPEN + 0.022, 0.950),
            3 => (OPEN + (out - OPEN) * 0.70, 0.942),
            _ => (out, 0.775),
        };
        vec3(x, RR + r * s, z0 + r * c)
    };
    for i in 0..N {
        let rad = (ring(i, 0) + ring(i + 1, 0)) * 0.5 - vec3(0.74, RR, z0);
        let hints = [-rad, Vec3::X - rad * 0.2, Vec3::X, Vec3::X + rad];
        for w in 0..4 {
            let m = if w < 2 { BLACK } else { PAINT };
            k.quad([ring(i, w), ring(i + 1, w), ring(i + 1, w + 1), ring(i, w + 1)], hints[w], m);
        }
    }
    for (i, h) in [(0, vec3(0.0, -1.0, 0.3)), (N, vec3(0.0, -1.0, -0.3))] {
        k.quad([ring(i, 1), ring(i, 2), ring(i, 3), ring(i, 4)], h, BLACK);
    }
}

/// Outside of the car without any glass. Draw `build_glass` after it, alpha blended.
pub fn build_body(def: &CarDef) -> MeshBuilder {
    if def.body.style == BodyStyle::Boat {
        return super::boat::build_body(def);
    }
    if def.body.style == BodyStyle::Van {
        return super::van::build_body(def);
    }
    if def.body.style == BodyStyle::Super {
        return super::supercar::build_body(def);
    }
    if def.body.style.is_truck() {
        return super::truck::build_body(def);
    }
    let rally = def.body.style == BodyStyle::Rally;
    let s = shape();
    let v = vec3;
    let mut k = Kit::new(true);
    if !rally {
        k.rp_shift = LIVERY_STREET;
    }

    // ---- panels
    let tl = s.tail;
    s.shell.emit(&mut k, &|c, r| {
        let open = match c {
            0 => r == 1 || r == 3,
            2 => r == 1 || r == 4 || r == 5,
            3 => r == 4 || r == 5,
            _ => (c + 1 >= tl && c < tl + 2 && r == 5) || (c == tl && r == 1),
        };
        if open {
            return None;
        }
        Some(if r == 0 || (r == 1 && c >= tl) { CARBON } else { PAINT })
    });
    s.hood.emit(&mut k, &|c, r| if rally && c == 2 && (r == 2 || r == 3) { None } else { Some(PAINT) });
    s.roof.emit(&mut k, &|_, _| Some(PAINT));
    let nf = s.screen.p.len() - 1;
    s.screen.emit(&mut k, &|c, r| match (c, r) {
        (c, _) if c == nf - 1 => Some(PAINT),
        (_, 1) => None,
        (_, 2) => Some(PAINT),
        _ => Some(BLACK),
    });
    s.screen.sink(&mut k, (0, nf - 1), (1, 2), 0.006, None, BLACK);
    s.cabin.emit(&mut k, &|c, r| match (c, r) {
        (1 | 2 | 4 | 5, 1) => None,
        (3, _) => Some(BLACK),
        (1..=5, 0) => Some(BLACK),
        _ => Some(PAINT),
    });
    s.cabin.sink(&mut k, (1, 3), (1, 2), 0.012, None, BLACK);
    s.cabin.sink(&mut k, (4, 6), (1, 2), 0.012, None, BLACK);
    s.rear.emit(&mut k, &|c, r| match (c, r) {
        (0 | 1, 1) => None,
        (0 | 1, _) => Some(BLACK),
        _ => Some(PAINT),
    });
    s.rear.sink(&mut k, (0, 2), (1, 2), 0.010, None, BLACK);

    // ---- openings
    s.shell.sink(&mut k, (0, 1), (1, 2), 0.09, Some(DARK), BLACK);
    s.shell.sink(&mut k, (0, 1), (3, 4), 0.05, Some(DARK), BLACK);
    s.shell.sink(&mut k, (2, 3), (1, 2), 0.07, Some(DARK), BLACK);
    s.shell.sink(&mut k, (tl, tl + 1), (1, 2), 0.04, Some(DARK), BLACK);
    if rally {
        s.hood.sink(&mut k, (2, 3), (2, 4), 0.03, Some(DARK), BLACK);
    }
    for i in 0..if rally { 4 } else { 0 } {
        let r = 2.25 + i as f32 * 0.46;
        let (a, b) = (s.hood.at(2.02, r), s.hood.at(2.98, r));
        let q = Quat::from_rotation_z((b.y - a.y).atan2(b.x - a.x)) * Quat::from_rotation_x(0.35);
        k.bx((a + b) * 0.5 - Vec3::Y * 0.008, v((b.x - a.x) * 0.5, 0.004, 0.032), q, CARBON);
    }
    // grille bars
    for (r0, cnt) in [(3usize, 2), (1usize, 3)] {
        for i in 0..cnt {
            let r = r0 as f32 + (i as f32 + 0.5) / cnt as f32;
            let (a, b) = (s.shell.at(0.0, r), s.shell.at(1.0, r));
            let (d, e, u, w) = (Vec3::Z * 0.028, Vec3::Z * 0.048, Vec3::Y * 0.014, Vec3::Y * 0.02);
            k.hexa([a + d, b + d, b + d + u, a + d + u], [a + e, b + e, b + e + w, a + e + w], CARBON);
        }
    }
    let (a, b) = (s.shell.at(2.5, 1.0), s.shell.at(2.5, 2.0));
    k.bx((a + b) * 0.5 + Vec3::Z * 0.035, v(0.006, 0.09, 0.02), Quat::IDENTITY, CARBON);

    // ---- headlights: dark housing, two lamps, a running-light blade
    s.shell.sink(&mut k, (2, 4), (4, 6), 0.030, Some((M_TRIM, [0.02, 0.022, 0.026])), BLACK);
    let hn = v(0.35, 0.18, -1.0).normalize();
    for (c, r, rad) in [(2.46, 5.02, 0.031), (3.20, 5.02, 0.031)] {
        let p = s.shell.at(c, r) + v(0.0, -0.006, 0.030);
        let d = hn * 0.022;
        k.cyl(p, p + d, [rad * 1.35, rad * 1.18], 8, 0, false, STEEL);
        k.cyl(p, p + d * 1.1, [rad * 1.18, rad * 0.9], 8, 2, false, (M_HEAD, [1.0, 0.0, 0.0]));
    }
    let blade = [s.shell.at(2.06, 4.12), s.shell.at(3.0, 4.12), s.shell.at(3.90, 4.16), s.shell.at(3.93, 5.1)];
    for w in blade.windows(2) {
        let o = v(0.004, 0.0, 0.004);
        let (a, b) = (w[0] + o, w[1] + o);
        let up = if (b - a).y.abs() > 0.03 { v(-0.012, 0.0, -0.008) } else { Vec3::Y * 0.009 };
        let back = Vec3::Z * 0.03;
        k.hexa([a, b, b + up, a + up], [a + back, b + back, b + back + up, a + back + up], (M_HEAD, [0.0; 3]));
    }

    // ---- tail lights
    s.shell.sink(&mut k, (tl - 1, tl + 2), (5, 6), 0.016, Some((M_TAIL, [0.0; 3])), BLACK);
    let tlp = |c: f32, r: f32| s.shell.at(tl as f32 + c, r) + v(0.0, 0.0, -0.006);
    for (c0, c1, r0, r1, kind) in [(-0.75f32, 1.95f32, 5.62, 5.84, 1.0), (-0.75, -0.2, 5.14, 5.62, 1.0), (1.1, 1.9, 5.16, 5.40, 2.0)] {
        let c = [c0, 0f32.clamp(c0, c1), 1f32.clamp(c0, c1), c1];
        for w in c.windows(2) {
            if w[1] - w[0] > 0.01 {
                let q = [tlp(w[0], r0), tlp(w[1], r0), tlp(w[1], r1), tlp(w[0], r1)];
                k.hexa(q, q.map(|p| p + v(-0.012, 0.0, -0.012)), (M_TAIL, [kind, 0.0, 0.0]));
            }
        }
    }
    // dark bar joining the lamps
    let q = [tlp(1.98, 5.2), tlp(3.0, 5.2), tlp(3.0, 5.80), tlp(1.98, 5.80)].map(|p| p + Vec3::Z * 0.010);
    k.quad(q, Vec3::Z, CARBON);

    // ---- flares, wheel wells, sills, floor
    flare(&mut k, 0.0, 0.49);
    flare(&mut k, WB, 0.51);
    for z0 in [0.0, WB] {
        let c = v(0.46, RR, z0);
        k.cyl(c, c + Vec3::X * 0.36, [0.48, 0.48], 18, 0, true, DARK);
        for i in 0..18 {
            let t = |i: usize| {
                let a = i as f32 / 18.0 * std::f32::consts::TAU;
                c + v(0.0, a.sin(), a.cos()) * 0.5
            };
            k.quad([c, t(i), t(i + 1), c], Vec3::X, DARK);
        }
        // mud flap bracket: the flap itself is its own mesh and swings (see `build_flap`)
        if rally {
            k.bx(v(0.7925, FLAP_TOP + 0.012, z0 + FLAP_Z), v(0.14, 0.012, 0.02), Quat::IDENTITY, CARBON);
        }
    }
    k.hexa(
        [v(0.70, 0.135, 0.46), v(0.89, 0.15, 0.50), v(0.895, 0.15, 2.06), v(0.70, 0.135, 2.10)],
        [v(0.70, 0.25, 0.46), v(0.872, 0.205, 0.46), v(0.88, 0.205, 2.10), v(0.70, 0.25, 2.10)],
        CARBON,
    );
    let fl = |x: f32, z: f32| v(x, 0.17, z);
    k.quad([fl(0.0, -0.70), fl(0.46, -0.66), fl(0.46, 3.1), fl(0.0, 3.1)], -Vec3::Y, DARK);
    k.quad([fl(0.46, 0.45), fl(0.80, 0.45), fl(0.80, 2.09), fl(0.46, 2.09)], -Vec3::Y, DARK);

    // ---- splitter and corner planes
    if rally {
        // sump guard: a bare alloy plate under the nose, and a tow strap
        k.hexa(
            [v(0.0, 0.10, -0.80), v(0.50, 0.10, -0.78), v(0.50, 0.11, 0.30), v(0.0, 0.11, 0.30)],
            [v(0.0, 0.118, -0.80), v(0.50, 0.118, -0.78), v(0.50, 0.128, 0.30), v(0.0, 0.128, 0.30)],
            (M_RIM, [0.30, 0.30, 0.31]),
        );
        // bonnet pins
        for r in [0.6f32, 4.4] {
            let p = s.hood.at(3.35, r);
            k.cyl(p - Vec3::Y * 0.004, p + Vec3::Y * 0.010, [0.014, 0.012], 8, 2, false, STEEL);
            k.tube(&[p + v(0.0, 0.012, -0.018), p + v(0.0, 0.012, 0.018)], 0.003, ACCENT);
        }
    }
    let sp = [(0.0, -0.845), (0.42, -0.835), (0.70, -0.755), (0.865, -0.60), (0.865, -0.45), (0.0, -0.45)].map(|p| v(p.0, 0.135, p.1));
    k.prism(&sp, Vec3::Y * 0.022, CARBON);
    k.hexa(
        [v(0.855, 0.15, -0.64), v(0.872, 0.15, -0.62), v(0.872, 0.15, -0.44), v(0.855, 0.15, -0.44)],
        [v(0.855, 0.19, -0.62), v(0.872, 0.19, -0.60), v(0.872, 0.27, -0.44), v(0.855, 0.27, -0.44)],
        if rally { ACCENT } else { CARBON },
    );
    k.hexa(
        [v(0.66, 0.425, -0.70), v(0.76, 0.425, -0.70), v(0.90, 0.455, -0.50), v(0.80, 0.455, -0.50)],
        [v(0.66, 0.437, -0.70), v(0.76, 0.437, -0.70), v(0.90, 0.467, -0.50), v(0.80, 0.467, -0.50)],
        CARBON,
    );

    // ---- mirrors, door handles
    k.hexa(
        [v(0.83, 0.985, 0.60), v(0.975, 1.0, 0.635), v(0.985, 1.01, 0.72), v(0.84, 0.99, 0.71)],
        [v(0.84, 1.075, 0.64), v(0.955, 1.07, 0.665), v(0.975, 1.085, 0.72), v(0.83, 1.085, 0.71)],
        PAINT,
    );
    k.quad([v(0.845, 1.0, 0.722), v(0.975, 1.015, 0.727), v(0.965, 1.078, 0.727), v(0.838, 1.078, 0.716)], Vec3::Z, (M_RIM, [0.16, 0.17, 0.19]));
    k.hexa(
        [v(0.76, 0.95, 0.63), v(0.79, 0.95, 0.63), v(0.79, 0.95, 0.69), v(0.76, 0.95, 0.69)],
        [v(0.83, 1.0, 0.64), v(0.86, 1.0, 0.64), v(0.86, 1.0, 0.70), v(0.83, 1.0, 0.70)],
        CARBON,
    );
    for z in [1.50, 2.16] {
        let p = side(z)[5];
        k.bx(v(p.x + 0.004, p.y - 0.035, z), v(0.014, 0.012, 0.065), Quat::IDENTITY, CARBON);
    }

    if rally {
        rally_wing_and_scoop(&mut k);
    } else {
        // a small lip over the tailgate glass
        k.hexa(
            [v(0.0, 1.355, 2.84), v(0.60, 1.335, 2.80), v(0.58, 1.32, 2.95), v(0.0, 1.335, 2.99)],
            [v(0.0, 1.385, 2.84), v(0.60, 1.36, 2.80), v(0.58, 1.34, 2.97), v(0.0, 1.355, 3.01)],
            PAINT,
        );
        k.hexa(
            [v(0.0, 1.343, 2.99), v(0.13, 1.34, 2.985), v(0.13, 1.34, 3.002), v(0.0, 1.343, 3.008)],
            [v(0.0, 1.353, 2.99), v(0.13, 1.35, 2.985), v(0.13, 1.35, 3.0), v(0.0, 1.353, 3.006)],
            (M_TAIL, [1.0, 0.0, 0.0]),
        );
    }
    finish_hatch(k, &s, def, rally)
}

fn rally_wing_and_scoop(k: &mut Kit) {
    let v = vec3;
    // ---- rear wing
    let wx = 0.715;
    k.hexa(
        [v(0.0, 1.425, 2.83), v(wx, 1.425, 2.83), v(wx, 1.478, 3.19), v(0.0, 1.478, 3.19)],
        [v(0.0, 1.452, 2.85), v(wx, 1.452, 2.85), v(wx, 1.494, 3.18), v(0.0, 1.494, 3.18)],
        WHITE,
    );
    k.hexa(
        [v(0.0, 1.503, 3.17), v(wx, 1.503, 3.17), v(wx, 1.55, 3.285), v(0.0, 1.55, 3.285)],
        [v(0.0, 1.517, 3.165), v(wx, 1.517, 3.165), v(wx, 1.562, 3.275), v(0.0, 1.562, 3.275)],
        ACCENT,
    );
    let ep = [(2.74, 1.385), (2.80, 1.50), (3.22, 1.585), (3.31, 1.585), (3.32, 1.36), (3.20, 1.245), (2.95, 1.245)].map(|p| v(wx, p.1, p.0));
    k.prism(&ep, Vec3::X * 0.022, PAINT);
    let st = [(2.50, 1.375), (2.86, 1.335), (3.10, 1.47), (2.90, 1.445)].map(|p| v(0.30, p.1, p.0));
    k.prism(&st, Vec3::X * 0.022, CARBON);
    k.hexa(
        [v(0.0, 1.335, 2.80), v(0.52, 1.315, 2.74), v(0.50, 1.325, 2.93), v(0.0, 1.34, 2.99)],
        [v(0.0, 1.372, 2.80), v(0.53, 1.345, 2.74), v(0.50, 1.342, 2.94), v(0.0, 1.357, 3.0)],
        CARBON,
    );
    // high brake lamp
    k.hexa(
        [v(0.0, 1.343, 2.99), v(0.13, 1.34, 2.985), v(0.13, 1.34, 3.002), v(0.0, 1.343, 3.008)],
        [v(0.0, 1.353, 2.99), v(0.13, 1.35, 2.985), v(0.13, 1.35, 3.0), v(0.0, 1.353, 3.006)],
        (M_TAIL, [1.0, 0.0, 0.0]),
    );
    // struts from the D pillars to the end plates
    k.hexa(
        [v(0.60, 1.22, 2.80), v(0.63, 1.20, 2.80), v(0.63, 1.20, 2.95), v(0.60, 1.20, 2.95)],
        [v(0.71, 1.27, 2.92), v(0.725, 1.26, 2.92), v(0.725, 1.26, 3.10), v(0.71, 1.27, 3.10)],
        CARBON,
    );

    // ---- roof scoop
    k.hexa(
        [v(0.0, 1.395, 1.27), v(0.20, 1.39, 1.30), v(0.12, 1.40, 1.82), v(0.0, 1.41, 1.84)],
        [v(0.0, 1.492, 1.33), v(0.16, 1.482, 1.35), v(0.10, 1.425, 1.80), v(0.0, 1.43, 1.84)],
        PAINT,
    );
    k.quad([v(0.0, 1.412, 1.272), v(0.172, 1.408, 1.301), v(0.146, 1.472, 1.338), v(0.0, 1.481, 1.315)], -Vec3::Z, DARK);
}

fn finish_hatch(mut k: Kit, s: &Shape, def: &CarDef, rally: bool) -> MeshBuilder {
    let v = vec3;
    let n = s.shell.p.len();

    // ---- diffuser, plate recess, tow loops
    k.hexa(
        [v(0.0, 0.16, 2.80), v(0.56, 0.16, 2.80), v(0.58, 0.27, 3.22), v(0.0, 0.27, 3.22)],
        [v(0.0, 0.20, 2.80), v(0.56, 0.20, 2.80), v(0.60, 0.345, 3.205), v(0.0, 0.345, 3.205)],
        CARBON,
    );
    for x in [0.10, 0.30, 0.50] {
        k.hexa(
            [v(x, 0.12, 2.86), v(x + 0.012, 0.12, 2.86), v(x + 0.012, 0.15, 3.25), v(x, 0.15, 3.25)],
            [v(x, 0.19, 2.86), v(x + 0.012, 0.19, 2.86), v(x + 0.012, 0.31, 3.235), v(x, 0.31, 3.235)],
            BLACK,
        );
    }
    k.hexa(
        [v(0.0, 0.40, 3.18), v(0.40, 0.40, 3.17), v(0.40, 0.40, 3.222), v(0.0, 0.40, 3.238)],
        [v(0.0, 0.565, 3.18), v(0.40, 0.565, 3.17), v(0.40, 0.565, 3.222), v(0.0, 0.565, 3.238)],
        CARBON,
    );
    if rally {
        k.bx(v(0.50, 0.375, 3.235), v(0.016, 0.045, 0.02), Quat::IDENTITY, ACCENT);
        k.bx(v(0.40, 0.30, -0.785), v(0.016, 0.045, 0.025), Quat::IDENTITY, ACCENT);
    }
    // wipers
    let (a, b) = (s.hood.p[0][5] + v(0.02, 0.014, 0.03), s.hood.at(2.6, 5.0) + v(0.0, 0.02, 0.04));
    k.tube(&[a, b], 0.007, BLACK);

    // ---- one-sided bits
    k.mirror = false;
    for x in [-0.045, 0.045] {
        let p = v(x, 0.30, 3.16);
        k.cyl(p, p + Vec3::Z * 0.12, [0.038, 0.040], 10, 0, false, STEEL);
        k.cyl(p + Vec3::Z * 0.02, p + Vec3::Z * 0.12, [0.034, 0.036], 10, 0, true, DARK);
        k.bx(p + Vec3::Z * 0.06, v(0.03, 0.03, 0.002), Quat::IDENTITY, DARK);
    }
    let pz = 3.2405;
    k.text([v(-0.20, 0.435, pz), v(0.20, 0.435, pz), v(0.20, 0.535, pz), v(-0.20, 0.535, pz)], 2.0);
    // aerial
    k.cyl(v(0.40, 1.385, 1.95), v(0.40, 1.65, 2.09), [0.005, 0.003], 5, 0, false, BLACK);
    k.cyl(v(0.40, 1.38, 1.94), v(0.40, 1.41, 1.95), [0.02, 0.012], 8, 2, false, BLACK);

    // windscreen banner and tailgate name
    let strip = |x: f32, t: f32| {
        let pts: Vec<Vec3> = s.screen.p.iter().map(|c| c[2].lerp(c[3], t)).collect();
        let i = (1..pts.len() - 1).find(|&i| pts[i].x >= x.abs()).unwrap_or(pts.len() - 1);
        let p = pts[i - 1].lerp(pts[i], (x.abs() - pts[i - 1].x) / (pts[i].x - pts[i - 1].x));
        v(x, p.y, p.z) + v(0.0, 0.006, -0.006)
    };
    for (u, x0, x1) in if rally { vec![(0.0, 0.24, 0.0), (0.5, 0.0, -0.24)] } else { vec![] } {
        k.text_part([strip(x0, 0.12), strip(x1, 0.12), strip(x1, 0.88), strip(x0, 0.88)], 0.0, u, u + 0.5);
    }
    let (z0, z1) = (s.shell.at((n - 1) as f32, 5.3).z + 0.016, s.shell.at((n - 1) as f32, 5.7).z + 0.016);
    k.text([v(-0.20, 0.905, z0), v(0.20, 0.905, z0), v(0.20, 0.97, z1), v(-0.20, 0.97, z1)], 0.0);

    k.finish(&warp(def), 24.0)
}

/// All window glass. Outside faces only, so it never blocks the view from within.
pub fn build_glass(def: &CarDef) -> MeshBuilder {
    if def.body.style == BodyStyle::Boat {
        return super::boat::build_glass(def);
    }
    if def.body.style == BodyStyle::Van {
        return super::van::build_glass(def);
    }
    if def.body.style == BodyStyle::Super {
        return super::supercar::build_glass(def);
    }
    if def.body.style.is_truck() {
        return super::truck::build_glass(def);
    }
    let s = shape();
    let mut k = Kit::new(true);
    let nf = s.screen.p.len() - 1;
    let mut shift = |g: &Grid, cs: std::ops::Range<usize>, d: f32, kind: f32| {
        for c in cs {
            let q = g.cell(c, 1);
            let n = g.out(&q);
            glass_pane(&mut k, q.map(|p| p - n * d), n, kind);
        }
    };
    shift(&s.screen, 0..nf - 1, 0.006, PANE_SCREEN);
    shift(&s.cabin, 1..3, 0.012, PANE_FRONT_SIDE);
    shift(&s.cabin, 4..6, 0.012, PANE_REAR_SIDE);
    shift(&s.rear, 0..2, 0.010, PANE_REAR);
    k.finish(&warp(def), 40.0)
}

/// Kinds of window, carried in the glass's `col.r` (car.wgsl turns them into the slots of `GLASS_SLOTS`).
pub(super) const PANE_SCREEN: f32 = 0.0;
pub(super) const PANE_FRONT_SIDE: f32 = 1.0;
pub(super) const PANE_REAR_SIDE: f32 = 2.0;
pub(super) const PANE_REAR: f32 = 3.0;
/// Flying broken glass: no cracks of its own.
pub const PANE_SHARD: f32 = 9.0;

/// One window: its outside face, and an inside face (`col.g` = 1) that only shows the cracks, so they
/// can be seen from the driver's seat without the glass misting the view.
pub(super) fn glass_pane(k: &mut Kit, q: [Vec3; 4], n: Vec3, kind: f32) {
    k.quad(q, n, (M_GLASS, [kind, 0.0, 0.0]));
    k.quad(q.map(|p| p - n * 0.003), -n, (M_GLASS, [kind, 1.0, 0.0]));
}

/// Window slots, as car.wgsl and the renderer number them: windscreen, front left, front right,
/// rear left, rear right, rear window. Left is -x, the driver's side.
pub const GLASS_SLOTS: usize = 6;

/// Which slot a glass vertex belongs to, from its kind and side; None for shards and inside faces.
pub fn glass_slot(col: [f32; 4], pos: [f32; 3]) -> Option<usize> {
    if col[3] != M_GLASS || col[1] > 0.5 {
        return None;
    }
    let right = (pos[0] > 0.0) as usize;
    match col[0] as i32 {
        0 => Some(0),
        1 => Some(1 + right),
        2 => Some(3 + right),
        3 => Some(5),
        _ => None,
    }
}

/// A window's middle, outward normal and rough radius (body space), per slot.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pane {
    pub centre: Vec3,
    pub normal: Vec3,
    pub radius: f32,
}

pub fn glass_panes(def: &CarDef) -> [Option<Pane>; GLASS_SLOTS] {
    let mb = build_glass(def);
    let mut sums = [(Vec3::ZERO, Vec3::ZERO, 0usize); GLASS_SLOTS];
    for v in &mb.verts {
        if let Some(i) = glass_slot(v.col, v.pos) {
            sums[i].0 += Vec3::from(v.pos);
            sums[i].1 += Vec3::from(v.nrm);
            sums[i].2 += 1;
        }
    }
    std::array::from_fn(|i| {
        let (p, n, c) = sums[i];
        if c == 0 {
            return None;
        }
        let centre = p / c as f32;
        let radius = mb.verts.iter().filter(|v| glass_slot(v.col, v.pos) == Some(i)).map(|v| Vec3::from(v.pos).distance(centre)).fold(0.0, f32::max);
        Some(Pane { centre, normal: n.normalize_or_zero(), radius })
    })
}

/// A sliver of broken glass, about 2-3 cm across, for the shards that fly when a window goes.
pub fn build_shard() -> MeshBuilder {
    let mut k = Kit::new(false);
    let m = (M_GLASS, [PANE_SHARD, 0.0, 0.0]);
    let o = [vec3(0.0, 0.0, 0.012), vec3(0.011, 0.0, -0.008), vec3(-0.013, 0.0, -0.006), vec3(0.003, 0.0, 0.0)];
    k.prism(&o[..3], Vec3::Y * 0.003, m);
    k.finish(&|p| p, 10.0)
}

/// Everything inside, except the steering wheel. Only drawn from the driver's seat: see `build_interior_lite`.
pub fn build_interior(def: &CarDef) -> MeshBuilder {
    if def.body.style == BodyStyle::Boat {
        return super::boat::build_interior(def, false);
    }
    if def.body.style == BodyStyle::Van {
        return super::van::build_interior(def, false);
    }
    if def.body.style == BodyStyle::Super {
        return super::supercar::build_interior(def, false);
    }
    if def.body.style.is_truck() {
        return super::truck::build_interior(def, false);
    }
    if def.body.style == BodyStyle::Street {
        return street_interior(def);
    }
    let s = shape();
    let v = vec3;
    let mut k = Kit::new(true);
    let lining = (M_CABIN, [0.058, 0.058, 0.063]);
    let orange = (M_CABIN, [0.45, 0.09, 0.008]);
    let nf = s.screen.p.len() - 1;
    // ---- linings: the inside of every panel
    s.roof.emit_inside(&mut k, &|_, _| Some((M_CABIN, [0.05, 0.05, 0.052])));
    s.screen.emit_inside(&mut k, &|c, r| if r == 1 && c < nf - 1 { None } else { Some(lining) });
    s.cabin.emit_inside(&mut k, &|c, r| if r == 1 && matches!(c, 1 | 2 | 4 | 5) { None } else { Some(lining) });
    s.rear.emit_inside(&mut k, &|c, r| if r == 1 && c < 2 { None } else { Some(lining) });
    let (a, b) = (s.nose, s.tail);
    s.shell.emit_inside(&mut k, &|c, r| if c >= a + 14 && c <= b + 3 && r < 7 { Some(lining) } else { None });
    // floor, firewall, rear bulkhead
    k.quad([v(0.0, 0.24, 0.40), v(0.85, 0.24, 0.40), v(0.85, 0.24, 3.0), v(0.0, 0.24, 3.0)], Vec3::Y, lining);
    k.quad([v(0.0, 0.2, 0.51), v(0.87, 0.2, 0.51), v(0.87, 0.95, 0.51), v(0.0, 0.95, 0.51)], Vec3::Z, lining);
    k.hexa(
        [v(0.0, 0.24, 2.2), v(0.80, 0.24, 2.2), v(0.80, 0.24, 3.0), v(0.0, 0.24, 3.0)],
        [v(0.0, 0.74, 2.2), v(0.80, 0.74, 2.2), v(0.78, 0.80, 3.0), v(0.0, 0.80, 3.0)],
        lining,
    );
    // door caps hide the joint between glass and panel
    let zs = [0.50, 0.85, 1.20, 1.64, 2.0, 2.54, 2.99];
    for w in zs.windows(2) {
        let (p, q) = (side(w[0])[6], side(w[1])[6]);
        let f = |dx: f32, dy: f32| v(dx, dy, 0.0);
        let sec = |p: Vec3| [p + f(-0.07, -0.06), p + f(0.0, -0.06), p + f(-0.004, 0.018), p + f(-0.06, 0.014)];
        k.hexa(sec(p), sec(q), lining);
    }
    // ---- roll cage
    let cage = (M_CABIN, [0.20, 0.20, 0.205]);
    k.tube(&[v(0.74, 0.34, 0.66), v(0.74, 0.80, 1.60)], 0.02, cage);
    k.tube(&[v(0.74, 0.80, 0.66), v(0.74, 0.34, 1.60)], 0.02, cage);
    let (a0, a1, a2) = (v(0.72, 0.26, 0.64), v(0.725, 0.93, 0.66), v(0.525, 1.325, 1.235));
    let (h0, h1) = (v(0.72, 0.26, 1.74), v(0.54, 1.34, 1.74));
    k.tube(&[a0, a1, a2, h1], 0.02, cage);
    k.tube(&[a2, v(0.0, 1.355, 1.20)], 0.02, cage);
    k.tube(&[h0, v(0.74, 0.95, 1.72), h1, v(0.0, 1.37, 1.74)], 0.022, cage);
    k.tube(&[h1, v(0.60, 0.75, 2.62)], 0.02, cage);
    k.tube(&[v(0.0, 0.85, 1.75), h1], 0.018, cage);
    k.tube(&[v(0.0, 0.85, 1.75), v(0.72, 0.40, 1.74)], 0.018, cage);
    k.tube(&[v(0.73, 0.74, 1.73), v(0.0, 0.74, 1.73)], 0.018, cage);

    // ---- dashboard
    let dash = (M_CABIN, [0.046, 0.046, 0.050]);
    let top = (M_CABIN, [0.060, 0.060, 0.064]);
    k.quad([v(0.0, 1.003, 0.365), v(0.775, 0.972, 0.52), v(0.755, 0.945, 0.66), v(0.0, 0.960, 0.66)], Vec3::Y, dash);
    k.quad([v(0.0, 0.960, 0.66), v(0.755, 0.945, 0.66), v(0.755, 0.915, 0.84), v(0.0, 0.925, 0.84)], Vec3::Y, top);
    k.quad([v(0.0, 0.925, 0.84), v(0.755, 0.915, 0.84), v(0.75, 0.83, 0.88), v(0.0, 0.835, 0.88)], v(0.0, 0.3, 1.0), dash);
    k.quad([v(0.0, 0.835, 0.88), v(0.75, 0.83, 0.88), v(0.75, 0.64, 0.78), v(0.0, 0.64, 0.78)], Vec3::Z, dash);
    k.quad([v(0.0, 0.64, 0.78), v(0.75, 0.64, 0.78), v(0.75, 0.62, 0.48), v(0.0, 0.62, 0.48)], -Vec3::Y, dash);
    k.hexa(
        [v(0.10, 0.842, 0.878), v(0.74, 0.838, 0.878), v(0.74, 0.838, 0.886), v(0.10, 0.842, 0.886)],
        [v(0.10, 0.850, 0.876), v(0.74, 0.846, 0.876), v(0.74, 0.846, 0.884), v(0.10, 0.850, 0.884)],
        orange,
    );
    k.bx(v(0.66, 0.878, 0.865), v(0.055, 0.032, 0.012), Quat::from_rotation_x(-0.45), DARK);
    k.cyl(v(0.66, 0.878, 0.868), v(0.66, 0.882, 0.882), [0.034, 0.030], 10, 0, false, cage);

    // ---- seats
    let shell_c = (M_CABIN, [0.022, 0.022, 0.025]);
    let cloth = (M_CABIN, [0.018, 0.035, 0.11]);
    let (sx, w) = (0.36, 0.21);
    k.hexa(
        [v(sx - w, 0.34, 1.20), v(sx + w, 0.34, 1.20), v(sx + w, 0.28, 1.66), v(sx - w, 0.28, 1.66)],
        [v(sx - w, 0.50, 1.18), v(sx + w, 0.50, 1.18), v(sx + w, 0.42, 1.66), v(sx - w, 0.42, 1.66)],
        cloth,
    );
    for q in [-1.0f32, 1.0] {
        let x = sx + q * w;
        k.hexa(
            [v(x - 0.025, 0.30, 1.18), v(x + 0.025, 0.30, 1.18), v(x + 0.025, 0.28, 1.68), v(x - 0.025, 0.28, 1.68)],
            [v(x - 0.025, 0.56, 1.20), v(x + 0.025, 0.56, 1.20), v(x + 0.025, 0.62, 1.66), v(x - 0.025, 0.62, 1.66)],
            shell_c,
        );
        // shoulder and head wings
        k.hexa(
            [v(x - 0.025, 0.56, 1.50), v(x + 0.025, 0.56, 1.50), v(x + 0.025, 0.56, 1.70), v(x - 0.025, 0.56, 1.70)],
            [v(x - 0.02, 0.96, 1.62), v(x + 0.02, 0.96, 1.62), v(x + 0.02, 0.96, 1.80), v(x - 0.02, 0.96, 1.80)],
            shell_c,
        );
        let hx = sx + q * 0.155;
        k.hexa(
            [v(hx - 0.015, 0.98, 1.60), v(hx + 0.015, 0.98, 1.60), v(hx + 0.02, 0.98, 1.80), v(hx - 0.01, 0.98, 1.80)],
            [v(hx - 0.015, 1.19, 1.63), v(hx + 0.015, 1.19, 1.63), v(hx + 0.015, 1.19, 1.82), v(hx - 0.015, 1.19, 1.82)],
            shell_c,
        );
        // harness
        let (b0, b1) = (sx + q * 0.07, sx + q * 0.06);
        k.hexa(
            [v(b0 - 0.025, 0.50, 1.625), v(b0 + 0.025, 0.50, 1.625), v(b0 + 0.025, 0.50, 1.64), v(b0 - 0.025, 0.50, 1.64)],
            [v(b1 - 0.025, 0.98, 1.70), v(b1 + 0.025, 0.98, 1.70), v(b1 + 0.025, 0.98, 1.72), v(b1 - 0.025, 0.98, 1.72)],
            orange,
        );
    }
    let w2 = w * 0.85;
    k.hexa(
        [v(sx - w, 0.30, 1.63), v(sx + w, 0.30, 1.63), v(sx + w, 0.30, 1.72), v(sx - w, 0.30, 1.72)],
        [v(sx - w2, 1.22, 1.75), v(sx + w2, 1.22, 1.75), v(sx + w2, 1.22, 1.83), v(sx - w2, 1.22, 1.83)],
        cloth,
    );

    // door cards: bare carbon panels with a pull strap, and the window net on the driver's door
    for (z0, z1) in [(0.62f32, 1.60f32)] {
        let p = side(0.5 * (z0 + z1));
        let x = p[4].x - 0.05;
        k.quad([v(x, 0.30, z0), v(x, 0.30, z1), v(x, 0.92, z1), v(x, 0.92, z0)], -Vec3::X, CARBON);
        k.bx(v(x - 0.01, 0.80, 1.20), v(0.006, 0.012, 0.12), Quat::IDENTITY, orange);
    }
    // pedal box, foot rest
    for (x, w) in [(0.46f32, 0.05f32)] {
        k.bx(v(x, 0.38, 0.64), v(w, 0.05, 0.006), Quat::from_rotation_x(0.45), STEEL);
    }

    // ---- one-sided: the driver sits on the left
    k.mirror = false;
    let dx = -0.36;
    for (x, w) in [(-0.46f32, 0.03f32), (-0.36, 0.04), (-0.26, 0.05)] {
        k.bx(v(x, 0.36, 0.62), v(w, 0.045, 0.006), Quat::from_rotation_x(0.5), STEEL);
    }
    // fire extinguisher on the tunnel, intercom box, rear-view mirror on the cage
    k.cyl(v(-0.05, 0.32, 1.50), v(-0.05, 0.32, 1.86), [0.05, 0.05], 12, 3, false, (M_COAT, [0.55, 0.02, 0.01]));
    k.bx(v(0.05, 0.36, 1.48), v(0.04, 0.03, 0.05), Quat::IDENTITY, DARK);
    k.bx(v(0.0, 1.32, 1.02), v(0.11, 0.028, 0.01), Quat::IDENTITY, DARK);
    k.tube(&[v(0.0, 1.355, 1.20), v(0.0, 1.34, 1.03)], 0.007, DARK);
    // co-driver's pace-note book on the dash and footrest
    k.bx(v(0.30, 0.50, 0.70), v(0.16, 0.01, 0.10), Quat::from_rotation_x(0.6), STEEL);
    // instrument pod
    k.hexa(
        [v(dx - 0.15, 0.90, 0.70), v(dx + 0.15, 0.90, 0.70), v(dx + 0.15, 0.90, 0.85), v(dx - 0.15, 0.90, 0.85)],
        [v(dx - 0.13, 1.00, 0.70), v(dx + 0.13, 1.00, 0.70), v(dx + 0.13, 0.985, 0.83), v(dx - 0.13, 0.985, 0.83)],
        dash,
    );
    let sc = |x: f32, y: f32| v(dx + x, y, 0.852 - (y - 0.90) * 0.22);
    k.quad([sc(-0.115, 0.912), sc(0.115, 0.912), sc(0.105, 0.972), sc(-0.105, 0.972)], Vec3::Z, (M_CABIN, [0.01, 0.06, 0.08]));
    for i in 0..9 {
        let c = match i {
            0..5 => [0.1, 0.6, 0.2],
            5..7 => [0.8, 0.5, 0.05],
            _ => [0.8, 0.06, 0.03],
        };
        k.bx(sc(-0.088 + i as f32 * 0.022, 0.962) + Vec3::Z * 0.002, v(0.008, 0.004, 0.002), Quat::IDENTITY, (M_CABIN, c));
    }
    k.bx(sc(0.0, 0.932) + Vec3::Z * 0.002, v(0.018, 0.013, 0.002), Quat::IDENTITY, (M_CABIN, [0.5, 0.5, 0.5]));
    k.cyl(v(dx, 0.80, 0.80), v(dx, 0.865, 0.975), [0.035, 0.03], 8, 0, false, shell_c);
    // centre console with switches
    k.hexa(
        [v(-0.13, 0.30, 0.80), v(0.13, 0.30, 0.80), v(0.13, 0.30, 1.22), v(-0.13, 0.30, 1.22)],
        [v(-0.11, 0.80, 0.82), v(0.11, 0.80, 0.82), v(0.10, 0.44, 1.22), v(-0.10, 0.44, 1.22)],
        shell_c,
    );
    for i in 0..8 {
        let t = 0.26 + (i / 4) as f32 * 0.10;
        let p = v((i % 4) as f32 * 0.045 - 0.068, 0.80 - 0.36 * t, 0.82 + 0.40 * t);
        let c = [[0.6, 0.05, 0.02], [0.5, 0.5, 0.5], [0.05, 0.3, 0.6], [0.6, 0.4, 0.05]][i * 3 % 4];
        k.bx(p + Vec3::Y * 0.012, v(0.011, 0.012, 0.011), Quat::IDENTITY, (M_CABIN, c));
    }
    // co-driver's screen, sequential shifter, hydraulic handbrake
    k.bx(v(0.0, 0.905, 0.855), v(0.09, 0.045, 0.012), Quat::from_rotation_x(-0.45), dash);
    k.tube(&[v(-0.10, 0.45, 1.08), v(-0.12, 0.80, 1.02)], 0.012, STEEL);
    k.cyl(v(-0.12, 0.78, 1.025), v(-0.122, 0.85, 1.01), [0.022, 0.02], 8, 3, false, orange);
    k.tube(&[v(-0.03, 0.45, 1.10), v(-0.04, 0.74, 1.10)], 0.012, STEEL);
    k.cyl(v(-0.04, 0.66, 1.10), v(-0.04, 0.78, 1.10), [0.018, 0.018], 8, 3, false, shell_c);
    k.finish(&warp(def), 30.0)
}

/// What you see of the cabin through the windows from outside: dark linings, seats and dash, a few
/// hundred triangles. The full interior is drawn only from the driver's seat.
pub fn build_interior_lite(def: &CarDef) -> MeshBuilder {
    if def.body.style == BodyStyle::Boat {
        return super::boat::build_interior(def, true);
    }
    if def.body.style == BodyStyle::Van {
        return super::van::build_interior(def, true);
    }
    if def.body.style == BodyStyle::Super {
        return super::supercar::build_interior(def, true);
    }
    if def.body.style.is_truck() {
        return super::truck::build_interior(def, true);
    }
    let s = shape();
    let v = vec3;
    let mut k = Kit::new(true);
    let lining = (M_CABIN, [0.03, 0.03, 0.033]);
    let nf = s.screen.p.len() - 1;
    s.roof.emit_inside(&mut k, &|_, _| Some(lining));
    s.screen.emit_inside(&mut k, &|c, r| if r == 1 && c < nf - 1 { None } else { Some(lining) });
    s.cabin.emit_inside(&mut k, &|c, r| if r == 1 && matches!(c, 1 | 2 | 4 | 5) { None } else { Some(lining) });
    s.rear.emit_inside(&mut k, &|c, r| if r == 1 && c < 2 { None } else { Some(lining) });
    k.quad([v(0.0, 0.24, 0.40), v(0.85, 0.24, 0.40), v(0.85, 0.24, 3.0), v(0.0, 0.24, 3.0)], Vec3::Y, lining);
    k.hexa(
        [v(0.0, 0.62, 0.48), v(0.80, 0.62, 0.48), v(0.80, 0.64, 0.80), v(0.0, 0.64, 0.80)],
        [v(0.0, 1.0, 0.40), v(0.78, 0.97, 0.52), v(0.75, 0.83, 0.88), v(0.0, 0.835, 0.88)],
        lining,
    );
    let seat = (M_CABIN, if def.body.style == BodyStyle::Rally { [0.018, 0.035, 0.11] } else { [0.03, 0.03, 0.032] });
    for x in [0.36f32] {
        k.bx(v(x, 0.40, 1.42), v(0.21, 0.07, 0.24), Quat::IDENTITY, seat);
        k.bx(v(x, 0.82, 1.74), v(0.20, 0.38, 0.06), Quat::from_rotation_x(-0.12), seat);
    }
    if def.body.style == BodyStyle::Rally {
        let cage = (M_CABIN, [0.20, 0.20, 0.205]);
        k.tube(&[v(0.72, 0.26, 1.74), v(0.74, 0.95, 1.72), v(0.54, 1.34, 1.74), v(0.0, 1.37, 1.74)], 0.022, cage);
        k.tube(&[v(0.72, 0.26, 0.64), v(0.725, 0.93, 0.66), v(0.525, 1.325, 1.235), v(0.54, 1.34, 1.74)], 0.02, cage);
    } else {
        k.bx(v(0.36, 0.42, 2.35), v(0.40, 0.08, 0.24), Quat::IDENTITY, seat);
        k.bx(v(0.36, 0.78, 2.58), v(0.40, 0.30, 0.06), Quat::from_rotation_x(-0.18), seat);
    }
    k.finish(&warp(def), 30.0)
}

/// The road car's cabin: proper seats with headrests, a rear bench, soft dash, centre stack, no cage.
fn street_interior(def: &CarDef) -> MeshBuilder {
    let s = shape();
    let v = vec3;
    let mut k = Kit::new(true);
    let lining = (M_CABIN, [0.11, 0.105, 0.10]);
    let soft = (M_CABIN, [0.035, 0.034, 0.036]);
    let leather = (M_CABIN, [0.05, 0.022, 0.012]);
    let alu = (M_RIM, [0.30, 0.30, 0.31]);
    let nf = s.screen.p.len() - 1;
    s.roof.emit_inside(&mut k, &|_, _| Some((M_CABIN, [0.16, 0.155, 0.15])));
    s.screen.emit_inside(&mut k, &|c, r| if r == 1 && c < nf - 1 { None } else { Some(lining) });
    s.cabin.emit_inside(&mut k, &|c, r| if r == 1 && matches!(c, 1 | 2 | 4 | 5) { None } else { Some(lining) });
    s.rear.emit_inside(&mut k, &|c, r| if r == 1 && c < 2 { None } else { Some(lining) });
    let (a, b) = (s.nose, s.tail);
    s.shell.emit_inside(&mut k, &|c, r| if c >= a + 14 && c <= b + 3 && r < 7 { Some(soft) } else { None });
    // carpet, firewall, boot floor
    k.quad([v(0.0, 0.26, 0.40), v(0.85, 0.26, 0.40), v(0.85, 0.26, 3.0), v(0.0, 0.26, 3.0)], Vec3::Y, (M_CABIN, [0.02, 0.02, 0.021]));
    k.quad([v(0.0, 0.2, 0.51), v(0.87, 0.2, 0.51), v(0.87, 0.95, 0.51), v(0.0, 0.95, 0.51)], Vec3::Z, soft);
    // door cards: armrest, pull, speaker grille, a strip of trim
    for (z0, z1) in [(0.62, 1.60), (1.66, 2.36)] {
        let p = side(0.5 * (z0 + z1));
        let x = p[4].x - 0.06;
        k.hexa(
            [v(x, 0.66, z0 + 0.05), v(x, 0.66, z1 - 0.05), v(x, 0.70, z1 - 0.05), v(x, 0.70, z0 + 0.05)],
            [v(x - 0.07, 0.66, z0 + 0.05), v(x - 0.07, 0.66, z1 - 0.05), v(x - 0.07, 0.70, z1 - 0.05), v(x - 0.07, 0.70, z0 + 0.05)],
            leather,
        );
        k.bx(v(x - 0.005, 0.86, 0.5 * (z0 + z1)), v(0.006, 0.012, (z1 - z0) * 0.42), Quat::IDENTITY, alu);
        k.cyl(v(x, 0.42, z0 + 0.20), v(x - 0.012, 0.42, z0 + 0.20), [0.07, 0.07], 14, 2, false, (M_CABIN, [0.012, 0.012, 0.013]));
    }
    // dashboard: a soft top that rolls into the doors
    let dash = soft;
    k.quad([v(0.0, 1.003, 0.365), v(0.775, 0.972, 0.52), v(0.755, 0.945, 0.66), v(0.0, 0.960, 0.66)], Vec3::Y, dash);
    k.quad([v(0.0, 0.960, 0.66), v(0.755, 0.945, 0.66), v(0.755, 0.915, 0.84), v(0.0, 0.925, 0.84)], Vec3::Y, dash);
    k.quad([v(0.0, 0.925, 0.84), v(0.755, 0.915, 0.84), v(0.75, 0.83, 0.90), v(0.0, 0.835, 0.90)], v(0.0, 0.3, 1.0), dash);
    k.quad([v(0.0, 0.835, 0.90), v(0.75, 0.83, 0.90), v(0.75, 0.64, 0.80), v(0.0, 0.64, 0.80)], Vec3::Z, dash);
    k.quad([v(0.0, 0.64, 0.80), v(0.75, 0.64, 0.80), v(0.75, 0.62, 0.48), v(0.0, 0.62, 0.48)], -Vec3::Y, dash);
    k.hexa(
        [v(0.10, 0.80, 0.895), v(0.74, 0.80, 0.895), v(0.74, 0.80, 0.905), v(0.10, 0.80, 0.905)],
        [v(0.10, 0.815, 0.893), v(0.74, 0.815, 0.893), v(0.74, 0.815, 0.903), v(0.10, 0.815, 0.903)],
        alu,
    );
    // air vents at the ends of the dash
    k.bx(v(0.68, 0.79, 0.905), v(0.05, 0.03, 0.006), Quat::IDENTITY, (M_CABIN, [0.008, 0.008, 0.009]));
    // seats: bolstered fronts with headrests, a bench behind
    for (sx, z) in [(0.36f32, 1.42f32)] {
        k.hexa(
            [v(sx - 0.22, 0.34, z - 0.24), v(sx + 0.22, 0.34, z - 0.24), v(sx + 0.22, 0.32, z + 0.24), v(sx - 0.22, 0.32, z + 0.24)],
            [v(sx - 0.22, 0.50, z - 0.26), v(sx + 0.22, 0.50, z - 0.26), v(sx + 0.22, 0.46, z + 0.24), v(sx - 0.22, 0.46, z + 0.24)],
            leather,
        );
        for q in [-1.0f32, 1.0] {
            k.bx(v(sx + q * 0.20, 0.52, z), v(0.035, 0.05, 0.22), Quat::IDENTITY, leather);
        }
        k.hexa(
            [v(sx - 0.22, 0.46, z + 0.20), v(sx + 0.22, 0.46, z + 0.20), v(sx + 0.22, 0.46, z + 0.30), v(sx - 0.22, 0.46, z + 0.30)],
            [v(sx - 0.20, 1.02, z + 0.33), v(sx + 0.20, 1.02, z + 0.33), v(sx + 0.20, 1.02, z + 0.42), v(sx - 0.20, 1.02, z + 0.42)],
            leather,
        );
        k.bx(v(sx, 1.10, z + 0.40), v(0.12, 0.07, 0.045), Quat::from_rotation_x(-0.15), leather);
        k.tube(&[v(sx - 0.06, 1.02, z + 0.38), v(sx - 0.06, 1.06, z + 0.39)], 0.006, alu);
        k.tube(&[v(sx + 0.06, 1.02, z + 0.38), v(sx + 0.06, 1.06, z + 0.39)], 0.006, alu);
    }
    k.hexa(
        [v(0.0, 0.32, 2.10), v(0.74, 0.32, 2.10), v(0.74, 0.32, 2.55), v(0.0, 0.32, 2.55)],
        [v(0.0, 0.50, 2.08), v(0.74, 0.50, 2.08), v(0.74, 0.48, 2.55), v(0.0, 0.48, 2.55)],
        leather,
    );
    k.hexa(
        [v(0.0, 0.48, 2.48), v(0.74, 0.48, 2.48), v(0.74, 0.48, 2.60), v(0.0, 0.48, 2.60)],
        [v(0.0, 0.98, 2.62), v(0.72, 0.98, 2.62), v(0.72, 0.98, 2.72), v(0.0, 0.98, 2.72)],
        leather,
    );
    // ---- one-sided
    k.mirror = false;
    let dx = -0.36;
    // binnacle with two dials
    k.hexa(
        [v(dx - 0.17, 0.90, 0.72), v(dx + 0.17, 0.90, 0.72), v(dx + 0.17, 0.90, 0.88), v(dx - 0.17, 0.90, 0.88)],
        [v(dx - 0.16, 1.00, 0.70), v(dx + 0.16, 1.00, 0.70), v(dx + 0.16, 0.99, 0.83), v(dx - 0.16, 0.99, 0.83)],
        dash,
    );
    for x in [-0.075f32, 0.075] {
        let c = v(dx + x, 0.935, 0.86);
        k.cyl(c, c + v(0.0, 0.01, 0.006), [0.058, 0.055], 18, 2, false, (M_CABIN, [0.006, 0.006, 0.007]));
        k.cyl(c + v(0.0, 0.004, 0.003), c + v(0.0, 0.012, 0.007), [0.060, 0.060], 18, 0, true, alu);
        k.bx(c + v(0.018, 0.016, 0.009), v(0.03, 0.002, 0.001), Quat::from_rotation_z(0.6), (M_CABIN, [0.8, 0.18, 0.02]));
    }
    k.cyl(v(dx, 0.80, 0.80), v(dx, 0.865, 0.975), [0.035, 0.03], 8, 0, false, soft);
    // centre stack: screen, climate knobs, gear lever in a leather boot
    k.hexa(
        [v(-0.13, 0.30, 0.80), v(0.13, 0.30, 0.80), v(0.13, 0.30, 1.30), v(-0.13, 0.30, 1.30)],
        [v(-0.11, 0.86, 0.86), v(0.11, 0.86, 0.86), v(0.10, 0.48, 1.30), v(-0.10, 0.48, 1.30)],
        soft,
    );
    k.bx(v(0.0, 0.89, 0.86), v(0.10, 0.06, 0.008), Quat::from_rotation_x(-0.2), (M_CABIN, [0.01, 0.03, 0.05]));
    for x in [-0.06f32, 0.0, 0.06] {
        k.cyl(v(x, 0.70, 0.905), v(x, 0.695, 0.93), [0.018, 0.016], 10, 2, false, alu);
    }
    k.cyl(v(0.0, 0.55, 1.10), v(0.0, 0.58, 1.10), [0.05, 0.03], 8, 0, false, leather);
    k.tube(&[v(0.0, 0.57, 1.10), v(0.0, 0.66, 1.08)], 0.01, alu);
    k.cyl(v(0.0, 0.66, 1.08), v(0.0, 0.70, 1.08), [0.024, 0.02], 10, 2, false, leather);
    // rear-view mirror and pedals
    k.tube(&[v(0.0, 1.38, 0.98), v(0.0, 1.33, 0.99)], 0.008, soft);
    k.bx(v(0.0, 1.31, 1.0), v(0.12, 0.03, 0.012), Quat::IDENTITY, soft);
    for (x, w) in [(-0.46f32, 0.03f32), (-0.36, 0.04), (-0.26, 0.05)] {
        k.bx(v(x, 0.36, 0.62), v(w, 0.04, 0.006), Quat::from_rotation_x(0.5), alu);
    }
    k.finish(&warp(def), 30.0)
}

/// Four-lamp pod for the bonnet; show it at night. Uses the body's matrix and tint.
pub fn build_lightpod(def: &CarDef) -> MeshBuilder {
    if def.body.style != BodyStyle::Rally {
        return MeshBuilder::default();
    }
    let s = shape();
    let v = vec3;
    let mut k = Kit::new(true);
    let base = s.hood.at(0.0, 0.75).y;
    for (x, z, r) in [(0.125, -0.665, 0.098), (0.355, -0.640, 0.098)] {
        let c = v(x, base + 0.085, z);
        let f = v(0.06 * x, -0.05, -1.0).normalize();
        k.cyl(c - f * 0.10, c + f * 0.03, [r * 0.66, r], 14, 0, false, CARBON);
        k.cyl(c - f * 0.10, c - f * 0.13, [r * 0.66, r * 0.25], 14, 2, false, CARBON);
        k.cyl(c + f * 0.005, c + f * 0.03, [r * 0.86, r], 14, 0, true, STEEL);
        k.cyl(c + f * 0.005, c + f * 0.018, [r * 0.87, r * 0.4], 14, 2, false, (M_HEAD, [1.0, 1.0, 0.0]));
        k.bx(v(x, base - 0.01, z + 0.06), v(0.015, 0.05, 0.05), Quat::IDENTITY, STEEL);
    }
    // cowl joining the lamps to the bonnet
    k.hexa(
        [v(0.0, base - 0.04, -0.62), v(0.44, base - 0.06, -0.58), v(0.40, base + 0.0, -0.28), v(0.0, base + 0.02, -0.30)],
        [v(0.0, base + 0.085, -0.60), v(0.43, base + 0.06, -0.57), v(0.38, base + 0.035, -0.34), v(0.0, base + 0.055, -0.36)],
        CARBON,
    );
    k.finish(&warp(def), 30.0)
}

// ------------------------------------------------------------------ steering wheel and eyes
/// Steering wheel centred on the origin; its axis is +Z, pointing at the driver.
pub fn build_steering_wheel(def: &CarDef) -> MeshBuilder {
    if let Some(mb) = super::van::build_steering_wheel(def) {
        return mb;
    }
    use std::f32::consts::{FRAC_PI_2, PI, TAU};
    let mut k = Kit::new(false);
    const N: usize = 28;
    const M: usize = 8;
    let (big, small) = (0.165, 0.0155);
    let suede = (M_CABIN, [0.012, 0.012, 0.013]);
    let p = |i: usize, j: usize| {
        let (a, b) = ((i % N) as f32 / N as f32 * TAU, (j % M) as f32 / M as f32 * TAU);
        // slightly flat bottom
        let rr = big + small * b.cos();
        let y = (a.cos() * rr).max(-0.145 - small * b.cos());
        vec3(a.sin() * rr, y, small * 1.1 * b.sin())
    };
    for i in 0..N {
        for j in 0..M {
            let q = [p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1)];
            let a = (i as f32 + 0.5) / N as f32 * TAU;
            let mid = (q[0] + q[2]) * 0.5;
            let m = if i == 0 || i == N - 1 { (M_CABIN, [0.75, 0.42, 0.02]) } else { suede };
            k.quad(q, mid - vec3(a.sin() * big, (a.cos() * big).max(-0.145), 0.0), m);
        }
    }
    let alu = (M_CABIN, [0.06, 0.06, 0.065]);
    let hub: Vec<Vec3> = (0..8)
        .map(|i| {
            let a = (i as f32 + 0.5) / 8.0 * TAU;
            vec3(a.cos() * 0.058, a.sin() * 0.052, -0.035)
        })
        .collect();
    k.prism(&hub, Vec3::Z * 0.03, suede);
    for (a, w) in [(0.12f32, 0.022f32), (PI - 0.12, 0.022), (-FRAC_PI_2, 0.030)] {
        let d = vec3(a.cos(), a.sin(), 0.0);
        let t = vec3(-d.y, d.x, 0.0) * w;
        let (i, o) = (d * 0.045 - Vec3::Z * 0.028, d * if d.y < -0.5 { 0.142 } else { 0.160 } - Vec3::Z * 0.004);
        let th = Vec3::Z * 0.008;
        k.hexa([i - t, i + t, i + t + th, i - t + th], [o - t * 0.7, o + t * 0.7, o + t * 0.7 + th, o - t * 0.7 + th], alu);
    }
    for (x, y, c) in [(-0.075, 0.022, [0.55, 0.03, 0.02]), (0.075, 0.022, [0.02, 0.35, 0.10]), (-0.075, -0.004, [0.05, 0.2, 0.5]), (0.075, -0.004, [0.6, 0.35, 0.02])] {
        k.cyl(vec3(x, y, -0.02), vec3(x, y, -0.004), [0.009, 0.008], 8, 2, false, (M_CABIN, c));
    }
    let b = vec3(0.0, 0.0, -0.005);
    k.cyl(b, b + Vec3::Z * 0.006, [0.026, 0.024], 10, 2, false, (M_CABIN, [0.45, 0.09, 0.008]));
    k.finish(&|p| p, 50.0)
}

/// A lighter copy of a car, for weak machines, shadows and long distances.
pub struct CarLod {
    pub body: MeshBuilder,
    pub interior: MeshBuilder,
    pub interior_lite: MeshBuilder,
    pub steering: MeshBuilder,
    pub wheel: MeshBuilder,
}

/// The lighter copies of a car, heaviest first. Empty for cars that are light as they are.
pub fn build_lods(def: &CarDef) -> Vec<CarLod> {
    if def.body.style == BodyStyle::Van { super::van::build_lods(def) } else { Vec::new() }
}

/// Where the steering wheel sits (body space) and how far its face tilts up, in radians.
pub fn steering_wheel_mount(def: &CarDef) -> (Vec3, f32) {
    if def.body.style == BodyStyle::Boat {
        return super::boat::steering_wheel_mount(def);
    }
    if def.body.style == BodyStyle::Van {
        return super::van::steering_wheel_mount(def);
    }
    if def.body.style == BodyStyle::Super {
        return super::supercar::steering_wheel_mount(def);
    }
    if def.body.style.is_truck() {
        return super::truck::steering_wheel_mount(def);
    }
    (warp(def)(vec3(-0.36, 0.885, 1.02)), 0.36)
}

/// Body-space matrix for the steering wheel; `angle` in radians, positive = turned right.
pub fn steering_wheel_matrix(def: &CarDef, angle: f32) -> Mat4 {
    let (p, t) = steering_wheel_mount(def);
    Mat4::from_translation(p) * Mat4::from_rotation_x(-t) * Mat4::from_rotation_z(-angle)
}

/// Driver's eyes, body space. Look along -Z.
pub fn driver_eye(def: &CarDef) -> Vec3 {
    if def.body.style == BodyStyle::Boat {
        return super::boat::driver_eye(def);
    }
    if def.body.style == BodyStyle::Van {
        return super::van::driver_eye(def);
    }
    if def.body.style == BodyStyle::Super {
        return super::supercar::driver_eye(def);
    }
    if def.body.style.is_truck() {
        return super::truck::driver_eye(def);
    }
    warp(def)(vec3(-0.36, 1.145, 1.46))
}

/// Bonnet camera, body space.
pub fn hood_eye(def: &CarDef) -> Vec3 {
    if def.body.style == BodyStyle::Boat {
        return super::boat::hood_eye(def);
    }
    if def.body.style == BodyStyle::Van {
        return super::van::hood_eye(def);
    }
    if def.body.style == BodyStyle::Super {
        return super::supercar::hood_eye(def);
    }
    if def.body.style.is_truck() {
        return super::truck::hood_eye(def);
    }
    warp(def)(vec3(0.0, 1.17, 0.36))
}

// ------------------------------------------------------------------ mud flaps
/// One mud flap, hinged along its top edge at the origin and hanging down -Y, in body-space metres.
/// Drawn four times (see `flap_hinges`), each swinging on its own.
pub fn build_flap(def: &CarDef) -> MeshBuilder {
    let Some(&Flap { len, width: w, .. }) = flap_hinges(def).first() else { return MeshBuilder::default() };
    let mut k = Kit::new(false);
    let rubber = (M_TRIM, [0.026, 0.026, 0.029]);
    let t = 0.009;
    // a stiff top strip, then the flap that thins and flares a little at the bottom
    k.hexa(
        [vec3(-w * 0.5, -len, -t), vec3(w * 0.5, -len, -t), vec3(w * 0.5, -len, t * 0.6), vec3(-w * 0.5, -len, t * 0.6)],
        [vec3(-w * 0.47, -0.02, -t), vec3(w * 0.47, -0.02, -t), vec3(w * 0.47, -0.02, t), vec3(-w * 0.47, -0.02, t)],
        rubber,
    );
    k.bx(vec3(0.0, -0.012, 0.0), vec3(w * 0.5, 0.012, t * 1.6), Quat::IDENTITY, (M_TRIM, [0.012, 0.012, 0.014]));
    // a white logo block on the back face
    k.bx(vec3(0.0, -len * 0.62, t * 0.7), vec3(w * 0.32, len * 0.10, 0.002), Quat::IDENTITY, (M_COAT, [0.50, 0.50, 0.48]));
    k.finish(&|p| p, 30.0)
}

/// A mud flap's hinge (body space) and size in metres.
#[derive(Clone, Copy, Debug)]
pub struct Flap {
    pub hinge: Vec3,
    pub len: f32,
    pub width: f32,
}

/// The mud flaps, in wheel order. Empty for cars without them.
pub fn flap_hinges(def: &CarDef) -> Vec<Flap> {
    match def.body.style {
        BodyStyle::Street | BodyStyle::Super | BodyStyle::Boat | BodyStyle::Van => Vec::new(),
        BodyStyle::Pickup | BodyStyle::Raid | BodyStyle::Nuke => super::truck::flap_hinges(def),
        BodyStyle::Rally => {
            let wp = warp(def);
            let w = 0.265 * def.body.size[0] / RW;
            [(-1.0f32, 0.0f32), (1.0, 0.0), (-1.0, WB), (1.0, WB)]
                .iter()
                .map(|&(sx, z0)| {
                    let top = wp(vec3(0.7925 * sx, FLAP_TOP, z0 + FLAP_Z));
                    let bot = wp(vec3(0.7925 * sx, 0.055, z0 + FLAP_Z));
                    Flap { hinge: top, len: top.y - bot.y, width: w }
                })
                .collect()
        }
    }
}

// ------------------------------------------------------------------ wheel
/// Supercar tread: groove depth (fraction of the radius) and how far the lateral grooves sweep
/// back, in segments per unit of tyre width.
const TREAD_FLOOR: f32 = 0.978;
const TREAD_SWEEP: f32 = 5.0;
/// Gravel tyre, eight-spoke rim, brake disc and caliper. Axle along X, both faces finished.
pub fn build_wheel(def: &CarDef) -> MeshBuilder {
    if def.body.style == BodyStyle::Van {
        return super::van::build_wheel(def);
    }
    build_wheel_generic(def)
}

/// The wheel built from code, for every car without a model of its own.
pub(super) fn build_wheel_generic(def: &CarDef) -> MeshBuilder {
    use std::f32::consts::TAU;
    let (r, w) = (def.tires.radius, def.tires.width);
    let mut k = Kit::new(false);
    // the supercar: low-profile road tyres on big rims, so everything inside the tread grows. It is
    // the high-detail car: twice the segments round, a cut tread pattern and a rounded shoulder.
    let low = def.body.style == BodyStyle::Super;
    let n_seg: usize = if low { 64 } else { 28 };
    let rr = move |x: f32| if !low || x >= 0.955 { x } else if x >= 0.60 { 0.955 - (0.955 - x) * 0.55 } else { x * (0.955 - 0.355 * 0.55) / 0.60 };
    let at = |a: f32, rad: f32, t: f32| {
        let ph = t / n_seg as f32 * TAU;
        let rad = rr(rad);
        vec3(a * w, rad * r * ph.cos(), rad * r * ph.sin())
    };
    let rubber = (M_TIRE, [0.020, 0.019, 0.018]);
    let groove = (M_TIRE, [0.045, 0.036, 0.027]);
    // floor of the supercar's tread grooves: in shade, so darker than the rubber on top
    let floor = (M_TIRE, [0.009, 0.009, 0.009]);
    let dusty = (M_TIRE, [0.045, 0.037, 0.029]);
    let rimc = (M_RIM, [0.74, 0.74, 0.72]);
    let dark = (M_RIM, [0.10, 0.10, 0.11]);
    for i in 0..n_seg {
        let t = i as f32;
        for s in [-1.0f32, 1.0] {
            let mut strip = |a0: f32, r0: f32, a1: f32, r1: f32, hint: (f32, f32), m: Mat| {
                let q = [at(a0 * s, r0, t), at(a0 * s, r0, t + 1.0), at(a1 * s, r1, t + 1.0), at(a1 * s, r1, t)];
                let rad = ((q[0] + q[1]) * vec3(0.0, 1.0, 1.0)).normalize();
                k.quad(q, Vec3::X * hint.0 * s + rad * hint.1, m);
            };
            if low {
                // performance tread: a solid centre rib, two deep circumferential grooves, and
                // the groove floor under the cut blocks (see below); the shoulder rolls round
                strip(0.0, 1.0, 0.07, 1.0, (0.0, 1.0), rubber);
                strip(0.07, 1.0, 0.07, TREAD_FLOOR, (1.0, 0.0), rubber);
                strip(0.07, TREAD_FLOOR, 0.455, TREAD_FLOOR, (0.0, 1.0), floor);
                strip(0.455, TREAD_FLOOR, 0.466, 0.962, (1.0, 1.0), rubber);
                strip(0.466, 0.962, 0.473, 0.94, (1.0, 0.6), rubber);
                strip(0.473, 0.94, 0.475, 0.91, (1.0, 0.2), rubber);
            } else {
                strip(0.0, 0.955, 0.43, 0.955, (0.0, 1.0), groove);
                strip(0.43, 0.955, 0.475, 0.91, (1.0, 1.0), rubber);
            }
            if low {
                strip(0.475, 0.91, 0.494, 0.865, (1.0, 0.2), dusty);
                strip(0.494, 0.865, 0.50, 0.82, (1.0, 0.0), dusty);
            } else {
                strip(0.475, 0.91, 0.50, 0.82, (1.0, 0.1), dusty);
            }
            strip(0.50, 0.82, 0.475, 0.72, (1.0, -0.1), rubber);
            strip(0.475, 0.72, 0.44, 0.685, (1.0, -0.6), rubber);
            // rim: lip, step, barrel
            strip(0.455, 0.70, 0.465, 0.665, (1.0, 0.0), rimc);
            strip(0.465, 0.665, 0.42, 0.63, (1.0, -1.0), rimc);
            strip(0.42, 0.63, 0.0, 0.60, (0.0, -1.0), dark);
        }
        // tread blocks: two centre rows and the shoulders, staggered
        if low {
            // directional V: the lateral grooves sweep back from the centre rib to the shoulder
            for s in [-1.0f32, 1.0] {
                let block = |k: &mut Kit, a0: f32, a1: f32, t0: f32, t1: f32, top1: f32| {
                    let sw = |a: f32| a * TREAD_SWEEP;
                    let c = |a: f32, rad: f32, t: f32| at(a * s, rad, t + sw(a));
                    let lo = [c(a0, TREAD_FLOOR - 0.006, t0), c(a1, TREAD_FLOOR - 0.006, t0), c(a1, TREAD_FLOOR - 0.006, t1), c(a0, TREAD_FLOOR - 0.006, t1)];
                    let hi = [c(a0, 1.0, t0), c(a1, top1, t0), c(a1, top1, t1), c(a0, 1.0, t1)];
                    k.hexa(lo, hi, rubber);
                };
                // middle row: long blocks every other segment, a thin sipe across each
                if i % 2 == 0 {
                    block(&mut k, 0.10, 0.255, t + 0.10, t + 0.95, 1.0);
                    block(&mut k, 0.10, 0.255, t + 1.05, t + 1.90, 1.0);
                }
                // shoulder row: one block per segment, dropping a touch towards the edge
                block(&mut k, 0.285, 0.455, t + 0.12, t + 0.88, 0.99);
            }
            continue;
        }
        for (row, (a0, a1)) in [(-0.49f32, -0.27f32), (-0.21, 0.02), (0.06, 0.21), (0.27, 0.49)].into_iter().enumerate() {
            let t = i as f32 + if row % 2 == 0 { 0.0 } else { 0.5 };
            let sl = if row < 2 { 0.22 } else { -0.22 };
            let shoulder = |a: f32| if a.abs() > 0.45 { (0.905, 0.972) } else { (0.95, 1.0) };
            let ((b0, t0), (b1, t1)) = (shoulder(a0), shoulder(a1));
            let lo = [at(a0, b0, t + 0.16 - sl), at(a1, b1, t + 0.16 + sl), at(a1, b1, t + 0.84 + sl), at(a0, b0, t + 0.84 - sl)];
            let hi = [at(a0 * 0.975, t0, t + 0.22 - sl), at(a1 * 0.975, t1, t + 0.22 + sl), at(a1 * 0.975, t1, t + 0.78 + sl), at(a0 * 0.975, t0, t + 0.78 - sl)];
            k.hexa(lo, hi, rubber);
        }
    }
    for s in [-1.0f32, 1.0] {
        // spokes
        for j in 0..8 {
            let q = Quat::from_rotation_x(j as f32 / 8.0 * TAU);
            let f = |a: f32, y: f32, z: f32| q * vec3(a * w * s, rr(y) * r, z * r);
            k.hexa(
                [f(0.36, 0.10, -0.055), f(0.36, 0.10, 0.055), f(0.22, 0.10, 0.036), f(0.22, 0.10, -0.036)],
                [f(0.425, 0.63, -0.036), f(0.425, 0.63, 0.036), f(0.26, 0.62, 0.036), f(0.26, 0.62, -0.036)],
                rimc,
            );
        }
        let x = Vec3::X * w * s;
        k.cyl(x * 0.2, x * 0.38, [rr(0.17) * r, rr(0.15) * r], 16, 2, false, rimc);
        k.cyl(x * 0.38, x * 0.43, [0.062 * r, 0.052 * r], 6, 2, false, ACCENT);
        for j in 0..5 {
            let o = Quat::from_rotation_x((j as f32 + 0.5) / 5.0 * TAU) * (Vec3::Y * rr(0.108) * r);
            k.cyl(x * 0.37 + o, x * 0.395 + o, [0.02 * r, 0.018 * r], 6, 2, false, dark);
        }
        if low {
            // Exposed titanium rim fasteners around the inner bead seat.
            for bolt in 0..10 {
                let a = bolt as f32 / 10.0 * TAU;
                let p = vec3(s * w * 0.438, 0.585 * r * a.sin(), 0.585 * r * a.cos());
                k.cyl(p, p + Vec3::X * s * 0.006, [0.009 * r, 0.008 * r], 6, 3, false, (M_RIM, [0.52, 0.54, 0.56]));
            }
        }
        // brake disc
        let rotor = if low { (18.0, [0.20, 0.205, 0.21]) } else { (M_RIM, [0.30, 0.29, 0.28]) };
        k.cyl(x * 0.06, x * 0.065, [rr(0.50) * r, rr(0.495) * r], if low { 40 } else { 24 }, 2, false, rotor);
        if low {
            // Cross-drilled carbon-ceramic rotor: dark bores and floating-hat fasteners on both faces.
            for face in [-1.0f32, 1.0] {
                for hole in 0..12 {
                    let a = hole as f32 / 12.0 * TAU + 0.13;
                    let p = vec3(face * 0.066, 0.405 * r * a.sin(), 0.405 * r * a.cos());
                    k.cyl(p, p + Vec3::X * face * 0.002, [0.010 * r, 0.010 * r], 6, 3, false, dark);
                }
                for bolt in 0..6 {
                    let a = bolt as f32 / 6.0 * TAU;
                    let p = vec3(face * 0.067, 0.285 * r * a.sin(), 0.285 * r * a.cos());
                    k.cyl(p, p + Vec3::X * face * 0.004, [0.012 * r, 0.011 * r], 8, 3, false, rimc);
                }
            }
        }
        k.cyl(x * 0.06, x * 0.16, [rr(0.26) * r, rr(0.24) * r], 16, 2, false, dark);
    }
    k.cyl(Vec3::X * w * -0.06, Vec3::X * w * 0.06, [rr(0.50) * r, rr(0.50) * r], 24, 0, false, (M_RIM, [0.22, 0.21, 0.20]));
    // caliper, at the back of the disc
    let cp = |a: f32, rad: f32, deg: f32| {
        let t = deg.to_radians();
        vec3(a * w, rr(rad) * r * t.sin(), rr(rad) * r * t.cos())
    };
    for d in [-26.0, 0.0] {
        let f = |d: f32| [cp(-0.17, 0.30, d), cp(0.17, 0.30, d), cp(0.17, 0.545, d), cp(-0.17, 0.545, d)];
        k.hexa(f(d), f(d + 26.0), (M_CALIPER, if low { [0.85, 0.55, 0.02] } else { [0.75, 0.10, 0.02] }));
        if low {
            // Dark vent and logo recesses on the visible outer caliper face.
            for side in [-1.0f32, 1.0] {
                let face = |rad: f32, deg: f32| cp(side * 0.176, rad, deg);
                k.quad([face(0.385, d + 8.0), face(0.385, d + 18.0), face(0.400, d + 18.0), face(0.400, d + 8.0)], Vec3::X * side, (M_CABIN, [0.08, 0.045, 0.012]));
            }
        }
    }
    k.finish(&|p| p, 28.0)
}
