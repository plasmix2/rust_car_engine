//! The minivan built from code: the fallback when the real Silencina model (see van.rs) is not installed. A 2009 Toyota Sienna. A jellybean shell lofted from
//! cross sections along the car (nose to tail), wheel arches cut into the sill, a steeply raked
//! windscreen, a sliding-door greenhouse and a three-row cabin. Authored directly in metres:
//! x from the centreline, h above the road, d behind the nose (so the 5.08 m body fits `size`).
use super::car::{BLACK, DARK, Kit, M_CABIN, Mat, PAINT, PANE_FRONT_SIDE, PANE_REAR, PANE_REAR_SIDE, PANE_SCREEN, STEEL, WHITE, glass_pane};
use super::geom::{M_HEAD, M_TAIL, MeshBuilder};
use crate::car_def::CarDef;
use glam::{Quat, Vec3, vec3};

/// Added to the reference position that paint carries: the shader's van livery (plain paint, shut lines).
pub(super) const LIVERY_VAN: Vec3 = vec3(0.0, 0.0, 500.0);

/// One cross section: distance from the nose, floor height, half width at the sill, height of the
/// widest line, belt height, half width at the belt, roof height, half width at the roof edge.
#[derive(Clone, Copy)]
struct Sec {
    d: f32,
    hb: f32,
    wm: f32,
    hs: f32,
    hg: f32,
    wg: f32,
    ht: f32,
    wt: f32,
}
const fn sec(d: f32, hb: f32, wm: f32, hs: f32, hg: f32, wg: f32, ht: f32, wt: f32) -> Sec {
    Sec { d, hb, wm, hs, hg, wg, ht, wt }
}
const LEN: f32 = 5.08;
const SECS: [Sec; 16] = [
    sec(0.00, 0.50, 0.66, 0.68, 0.72, 0.64, 0.74, 0.56),
    sec(0.07, 0.40, 0.84, 0.70, 0.78, 0.82, 0.84, 0.72),
    sec(0.30, 0.34, 0.94, 0.74, 0.88, 0.92, 0.93, 0.80),
    sec(0.70, 0.32, 0.975, 0.80, 0.95, 0.955, 0.99, 0.85),
    sec(1.30, 0.32, 0.995, 0.88, 1.02, 0.98, 1.05, 0.89),
    sec(1.55, 0.32, 0.995, 0.92, 1.05, 0.985, 1.17, 0.88),
    sec(1.80, 0.32, 0.995, 0.94, 1.07, 0.985, 1.43, 0.86),
    sec(2.05, 0.32, 0.995, 0.95, 1.08, 0.985, 1.65, 0.85),
    sec(2.30, 0.32, 0.995, 0.95, 1.08, 0.985, 1.745, 0.83),
    sec(2.60, 0.32, 0.995, 0.95, 1.08, 0.98, 1.75, 0.82),
    sec(4.30, 0.32, 0.995, 0.97, 1.10, 0.975, 1.745, 0.81),
    sec(4.72, 0.34, 0.99, 0.98, 1.12, 0.965, 1.70, 0.79),
    sec(4.88, 0.36, 0.98, 0.98, 1.13, 0.95, 1.55, 0.76),
    sec(4.98, 0.38, 0.96, 0.96, 1.14, 0.93, 1.27, 0.72),
    sec(5.05, 0.40, 0.92, 0.90, 1.00, 0.89, 1.08, 0.66),
    sec(5.08, 0.45, 0.80, 0.82, 0.92, 0.78, 0.96, 0.56),
];
/// Window runs along the side: front door, sliding door, rear quarter.
const WINDOWS: [(f32, f32, f32); 3] = [(1.72, 2.52, PANE_FRONT_SIDE), (2.68, 3.84, PANE_REAR_SIDE), (4.02, 4.52, PANE_REAR_SIDE)];
const SCREEN: (f32, f32) = (1.55, 2.30);
const BACK_GLASS: (f32, f32) = (4.72, 4.98);
const ARCH: f32 = 0.43;

/// Where the van sits in body space.
struct Frame {
    z0: f32,
    cg: f32,
    axle_f: f32,
    axle_r: f32,
    hub: f32,
}
impl Frame {
    fn new(def: &CarDef) -> Self {
        let zf = -def.body.cg_to_front_axle;
        let zr = zf + def.body.wheelbase;
        let z0 = (zf + zr) * 0.5 - 0.03 - def.body.size[2] * 0.5;
        Frame { z0, cg: def.body.cg_height, axle_f: zf - z0, axle_r: zr - z0, hub: def.tires.radius }
    }
    /// A point in authoring space (x, height, distance from the nose).
    fn p(&self, x: f32, h: f32, d: f32) -> Vec3 {
        vec3(x, h, d)
    }
    /// Authoring space -> body space (origin at the centre of mass, nose towards -z).
    fn warp(&self) -> impl Fn(Vec3) -> Vec3 {
        let (z0, cg) = (self.z0, self.cg);
        move |p: Vec3| vec3(p.x, p.y - cg, p.z + z0)
    }
    fn to_body(&self, x: f32, h: f32, d: f32) -> Vec3 {
        (self.warp())(vec3(x, h, d))
    }
    /// Height of the arch roof over a wheel at distance `d` from the nose, 0 where there is none.
    fn lift(&self, d: f32) -> f32 {
        let a = ARCH + self.hub - 0.30;
        [self.axle_f, self.axle_r]
            .iter()
            .map(|&ax| {
                let dx = (d - ax).abs();
                if dx < a { self.hub + (a * a - dx * dx).sqrt() } else { 0.0 }
            })
            .fold(0.0, f32::max)
    }
}

/// Section parameters at any distance (linear between table rows).
fn at(d: f32) -> Sec {
    let i = SECS.iter().position(|s| s.d >= d).unwrap_or(SECS.len() - 1).max(1);
    let (a, b) = (SECS[i - 1], SECS[i]);
    let t = ((d - a.d) / (b.d - a.d)).clamp(0.0, 1.0);
    let l = |x: f32, y: f32| x + (y - x) * t;
    sec(d, l(a.hb, b.hb), l(a.wm, b.wm), l(a.hs, b.hs), l(a.hg, b.hg), l(a.wg, b.wg), l(a.ht, b.ht), l(a.wt, b.wt))
}

/// The eight profile points (x, h) of a section, floor centre round to the roof centre.
fn profile(f: &Frame, d: f32) -> [(f32, f32); 8] {
    let s = at(d);
    let lift = f.lift(d);
    let ha = s.hb.max(lift);
    let h3 = s.hs.max(ha + 0.10);
    let h4 = s.hg.max(h3 + 0.03);
    let h5 = (s.ht - 0.07).max(h4 + 0.005);
    let ht = s.ht.max(h5 + 0.01);
    [(0.0, s.hb), (s.wm - 0.28, ha), (s.wm - 0.03, ha), (s.wm, h3), (s.wg, h4), (s.wt, h5), (s.wt - 0.12, ht), (0.0, ht)]
}

/// Section distances: the table, the window and glass edges, and a fine run through each wheel arch.
fn stations(f: &Frame) -> Vec<f32> {
    let mut v: Vec<f32> = SECS.iter().map(|s| s.d).collect();
    for w in WINDOWS {
        v.extend([w.0, w.1]);
    }
    v.extend([SCREEN.0, SCREEN.1, BACK_GLASS.0, BACK_GLASS.1, 1.38, 2.58, 3.92]);
    let a = ARCH + f.hub - 0.30;
    for ax in [f.axle_f, f.axle_r] {
        for i in 0..=14 {
            v.push(ax - a - 0.02 + (2.0 * a + 0.04) * i as f32 / 14.0);
        }
    }
    v.retain(|d| (0.0..=LEN).contains(d));
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v.dedup_by(|a, b| (*a - *b).abs() < 0.012);
    v
}

fn in_run(d: f32, r: (f32, f32)) -> bool {
    d > r.0 - 1e-3 && d < r.1 + 1e-3
}

pub fn door_place(def: &CarDef) -> super::door::Place {
    let f = Frame::new(def);
    super::door::Place { z0: f.z0, cg: f.cg }
}

pub fn build_body(def: &CarDef) -> MeshBuilder {
    let f = Frame::new(def);
    let mut k = Kit::new(true);
    k.rp_shift = LIVERY_VAN;
    let st = stations(&f);
    let rows: Vec<[(f32, f32); 8]> = st.iter().map(|&d| profile(&f, d)).collect();
    let grey = (M_CABIN, [0.012, 0.012, 0.013]);
    for i in 0..st.len() - 1 {
        let (d0, d1) = (st[i], st[i + 1]);
        let dm = 0.5 * (d0 + d1);
        let arch = f.lift(d0) > 0.0 && f.lift(d1) > 0.0;
        for j in 0..7 {
            let (a, b) = (rows[i], rows[i + 1]);
            let q = [f.p(a[j].0, a[j].1, d0), f.p(a[j + 1].0, a[j + 1].1, d0), f.p(b[j + 1].0, b[j + 1].1, d1), f.p(b[j].0, b[j].1, d1)];
            let cen = (q[0] + q[1] + q[2] + q[3]) * 0.25;
            let hint = cen - f.p(0.0, 0.5 * (a[0].1 + a[7].1), dm);
            let m: Option<Mat> = match j {
                0 => Some(DARK),
                3 if dm < 0.60 => Some((M_HEAD, [1.0, 0.0, 0.0])),
                1 => Some(if arch { DARK } else { grey }),
                4 if WINDOWS.iter().any(|w| in_run(dm, (w.0, w.1))) => None,
                6 if in_run(dm, SCREEN) || in_run(dm, BACK_GLASS) => None,
                _ => Some(PAINT),
            };
            if let Some(m) = m {
                k.quad(q, hint, m);
            }
        }
    }
    // end caps: tail face and nose
    let cap = |k: &mut Kit, p: &[(f32, f32); 8], d: f32, away: f32, m: Mat| {
        let c = f.p(0.0, 0.5 * (p[0].1 + p[7].1), d);
        for j in 0..7 {
            let (a, b) = (f.p(p[j].0, p[j].1, d), f.p(p[j + 1].0, p[j + 1].1, d));
            if (a - c).cross(b - c).z * away > 0.0 { k.tri(c, a, b, m) } else { k.tri(c, b, a, m) }
        }
    };
    cap(&mut k, &rows[rows.len() - 1], LEN, 1.0, PAINT);
    cap(&mut k, &rows[0], 0.0, -1.0, PAINT);

    let v = |x: f32, h: f32, d: f32| f.p(x, h, d);
    // --- nose: grille, intake, lamps
    k.quad([v(0.38, 0.62, 0.02), v(-0.0, 0.62, 0.02), v(-0.0, 0.76, 0.02), v(0.38, 0.76, 0.03)], -Vec3::Z, BLACK);
    k.quad([v(0.42, 0.45, 0.07), v(0.0, 0.45, 0.07), v(0.0, 0.60, 0.04), v(0.42, 0.60, 0.04)], -Vec3::Z, DARK);
    let chrome = (super::geom::M_RIM, [0.60, 0.60, 0.62]);
    k.quad([v(0.40, 0.768, 0.03), v(0.0, 0.768, 0.03), v(0.0, 0.782, 0.03), v(0.40, 0.782, 0.03)], -Vec3::Z, chrome);
    // fog lamps
    k.bx(v(0.62, 0.50, 0.15), vec3(0.07, 0.035, 0.02), Quat::IDENTITY, (M_HEAD, [1.0, 0.0, 0.0]));
    // --- tail
    k.prism(&[v(0.74, 0.86, 5.02), v(0.92, 0.86, 4.97), v(0.93, 0.86, 4.84), v(0.80, 0.86, 4.90)], vec3(0.0, 0.34, 0.0), (M_TAIL, [1.0, 0.0, 0.0]));
    k.quad([v(0.28, 0.58, 5.07), v(-0.28, 0.58, 5.07), v(-0.28, 0.72, 5.07), v(0.28, 0.72, 5.07)], Vec3::Z, WHITE);
    k.quad([v(0.28, 0.40, 5.09), v(-0.28, 0.40, 5.09), v(-0.28, 0.46, 5.09), v(0.28, 0.46, 5.09)], Vec3::Z, BLACK);
    // --- wipers on the steep screen
    for (d0, d1) in [(1.62, 1.70)] {
        k.tube(&[v(0.12, 1.12, d0), v(0.60, 1.15, d1 + 0.02)], 0.005, BLACK);
    }
    // --- roof rails
    for side in [1.0f32] {
        k.tube(&[v(side * 0.72, 1.775, 2.62), v(side * 0.72, 1.775, 4.55)], 0.016, STEEL);
        for d in [2.7, 3.5, 4.4] {
            k.tube(&[v(side * 0.72, 1.76, d), v(side * 0.72, 1.785, d)], 0.014, STEEL);
        }
    }
    // --- mirrors and door handles
    k.bx(v(1.07, 1.15, 1.90), vec3(0.05, 0.075, 0.06), Quat::from_rotation_y(0.2), PAINT);
    k.bx(v(1.03, 1.12, 1.92), vec3(0.04, 0.012, 0.02), Quat::IDENTITY, BLACK);
    for d in [2.34, 3.28] {
        k.bx(v(1.0, 1.03, d), vec3(0.01, 0.014, 0.06), Quat::IDENTITY, STEEL);
    }
    // sliding door rail under the quarter window
    k.bx(v(0.995, 1.05, 3.55), vec3(0.01, 0.012, 0.50), Quat::IDENTITY, BLACK);
    // bumper strips
    k.quad([v(0.93, 0.46, 0.45), v(0.93, 0.46, 1.0), v(0.96, 0.60, 1.0), v(0.94, 0.60, 0.45)], Vec3::X, BLACK);
    k.finish(&f.warp(), 40.0)
}

/// The glass cell under each paint hole: side windows, windscreen, tail window.
pub fn build_glass(def: &CarDef) -> MeshBuilder {
    let f = Frame::new(def);
    let mut k = Kit::new(true);
    let st = stations(&f);
    let rows: Vec<[(f32, f32); 8]> = st.iter().map(|&d| profile(&f, d)).collect();
    for i in 0..st.len() - 1 {
        let (d0, d1) = (st[i], st[i + 1]);
        let dm = 0.5 * (d0 + d1);
        let (a, b) = (rows[i], rows[i + 1]);
        let mut put = |j: usize, kind: f32, in_by: f32| {
            let q = [f.p(a[j].0, a[j].1, d0), f.p(a[j + 1].0, a[j + 1].1, d0), f.p(b[j + 1].0, b[j + 1].1, d1), f.p(b[j].0, b[j].1, d1)];
            let n = (q[2] - q[0]).cross(q[3] - q[1]).normalize_or_zero();
            let c = (q[0] + q[1] + q[2] + q[3]) * 0.25 - f.p(0.0, 0.5 * (a[0].1 + a[7].1), dm);
            let n = if n.dot(c) < 0.0 { -n } else { n };
            glass_pane(&mut k, q.map(|p| p - n * in_by), n, kind);
        };
        if let Some(w) = WINDOWS.iter().find(|w| in_run(dm, (w.0, w.1))) {
            put(4, w.2, 0.010);
        }
        if in_run(dm, SCREEN) {
            put(6, PANE_SCREEN, 0.008);
        }
        if in_run(dm, BACK_GLASS) {
            put(6, PANE_REAR, 0.008);
        }
    }
    k.finish(&f.warp(), 40.0)
}

/// The cabin: grey plastics, cloth seats in three rows, flat floor, headliner.
pub fn build_interior(def: &CarDef, lite: bool) -> MeshBuilder {
    let f = Frame::new(def);
    let mut k = Kit::new(true);
    let v = |x: f32, h: f32, d: f32| f.p(x, h, d);
    let lining = (M_CABIN, [0.10, 0.098, 0.092]);
    let cloth = (M_CABIN, [0.14, 0.125, 0.105]);
    let carpet = (M_CABIN, [0.075, 0.07, 0.065]);
    let plastic = (M_CABIN, [0.17, 0.165, 0.15]);
    let st = stations(&f);
    let rows: Vec<[(f32, f32); 8]> = st.iter().map(|&d| profile(&f, d)).collect();
    // inside of the shell: door cards, pillars, headliner
    for i in 0..st.len() - 1 {
        let (d0, d1) = (st[i], st[i + 1]);
        if lite || d0 < 1.30 || d1 > 5.0 {
            continue;
        }
        let dm = 0.5 * (d0 + d1);
        for j in 2..7 {
            let glass = (j == 4 && WINDOWS.iter().any(|w| in_run(dm, (w.0, w.1)))) || (j == 6 && (in_run(dm, SCREEN) || in_run(dm, BACK_GLASS)));
            if glass {
                continue;
            }
            let (a, b) = (rows[i][j], rows[i][j + 1]);
            let (c, e) = (rows[i + 1][j], rows[i + 1][j + 1]);
            let q = [v(a.0, a.1, d0), v(b.0, b.1, d0), v(e.0, e.1, d1), v(c.0, c.1, d1)];
            let cen = (q[0] + q[1] + q[2] + q[3]) * 0.25;
            k.quad(q, v(0.0, 0.5 * (rows[i][0].1 + rows[i][7].1), dm) - cen, lining);
        }
    }
    // floor, firewall, tailgate lining
    let fl = 0.42;
    k.quad([v(0.0, fl, 1.40), v(0.93, fl, 1.40), v(0.93, fl, 4.92), v(0.0, fl, 4.92)], Vec3::Y, carpet);
    k.quad([v(0.0, fl, 1.40), v(0.93, fl, 1.40), v(0.93, 1.02, 1.40), v(0.0, 1.02, 1.40)], Vec3::Z, plastic);
    k.quad([v(0.0, fl, 4.92), v(0.88, fl, 4.92), v(0.88, 1.20, 4.92), v(0.0, 1.20, 4.92)], -Vec3::Z, lining);
    // dashboard: a deep grey wedge with the centre stack and a hooded binnacle
    k.hexa(
        [v(0.0, 0.55, 1.40), v(0.95, 0.55, 1.40), v(0.95, 0.82, 1.62), v(0.0, 0.82, 1.62)],
        [v(0.0, 0.98, 1.40), v(0.95, 0.98, 1.40), v(0.95, 0.99, 1.78), v(0.0, 0.99, 1.78)],
        plastic,
    );
    k.bx(v(0.0, 0.90, 1.66), vec3(0.14, 0.16, 0.05), Quat::IDENTITY, lining);
    k.bx(v(0.0, 0.80, 1.72), vec3(0.07, 0.34, 0.15), Quat::IDENTITY, plastic);
    // front captain seats
    let seat = |k: &mut Kit, x: f32, d: f32, w: f32, back_h: f32| {
        k.hexa(
            [v(x - w, 0.44, d), v(x + w, 0.44, d), v(x + w, 0.44, d + 0.52), v(x - w, 0.44, d + 0.52)],
            [v(x - w, 0.60, d), v(x + w, 0.60, d), v(x + w, 0.57, d + 0.52), v(x - w, 0.57, d + 0.52)],
            cloth,
        );
        k.hexa(
            [v(x - w, 0.57, d + 0.46), v(x + w, 0.57, d + 0.46), v(x + w, 0.57, d + 0.60), v(x - w, 0.57, d + 0.60)],
            [v(x - w, back_h, d + 0.58), v(x + w, back_h, d + 0.58), v(x + w, back_h, d + 0.72), v(x - w, back_h, d + 0.72)],
            cloth,
        );
        k.bx(v(x, back_h + 0.10, d + 0.67), vec3(0.11, 0.08, 0.05), Quat::IDENTITY, cloth);
    };
    seat(&mut k, 0.38, 1.98, 0.23, 1.20);
    if !lite {
        seat(&mut k, 0.40, 3.02, 0.23, 1.18);
        // third row bench
        seat(&mut k, 0.44, 4.00, 0.43, 1.10);
        // centre console between the front seats
        k.bx(v(0.0, 0.62, 2.45), vec3(0.075, 0.18, 0.40), Quat::IDENTITY, plastic);
        // door pulls and pockets
        k.bx(v(0.90, 0.88, 2.20), vec3(0.03, 0.025, 0.14), Quat::IDENTITY, plastic);
        // rear-view mirror and map lamp on the roof
        k.bx(v(0.0, 1.55, 2.02), vec3(0.11, 0.025, 0.012), Quat::IDENTITY, plastic);
    }
    k.finish(&f.warp(), 40.0)
}

pub fn steering_wheel_mount(def: &CarDef) -> (Vec3, f32) {
    (Frame::new(def).to_body(-0.38, 0.87, 1.90), 0.62)
}

pub fn driver_eye(def: &CarDef) -> Vec3 {
    Frame::new(def).to_body(-0.38, 1.30, 2.55)
}

pub fn hood_eye(def: &CarDef) -> Vec3 {
    Frame::new(def).to_body(0.0, 1.22, 1.30)
}
