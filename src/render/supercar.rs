//! The supercar ("super"): a low mid-engined wedge with big haunches, a cab-forward canopy, a rear
//! wing and a full-width tail lamp. Built like the hatch in car.rs: authored once in reference space
//! and warped to the `CarDef` (x = metres from the centreline, y = metres above the road,
//! z = metres behind the front axle), for a 2.00 x 1.14 x 4.66 m car on 0.345 m tyres.
use super::car::{BLACK, CARBON, DARK, Grid, Kit, M_CABIN, Mat, PAINT, PANE_FRONT_SIDE, PANE_REAR, PANE_REAR_SIDE, PANE_SCREEN, Ref, STEEL, glass_pane, warp_ref};
use super::geom::{M_HEAD, M_RIM, M_TAIL, MeshBuilder};
use crate::car_def::CarDef;
use glam::{Quat, Vec3, vec3};

const SUPER: Ref = Ref { width: 2.00, tire: 0.345, wheelbase: 2.70, nose: -1.08, tail: 3.58, height: 1.14, arch: 0.50, belt: 0.70 };
/// Paint position offset that picks the supercar's livery in car.wgsl.
const LIVERY_SUPER: Vec3 = vec3(0.0, 0.0, 300.0);
const WB: f32 = 2.70;
const RR: f32 = 0.345;
const NOSE: f32 = -1.08;
const TAIL: f32 = 3.58;
/// Wheel-opening radius cut out of the body sides.
const CUT: f32 = 0.45;
/// Columns round each wheel opening.
const ARCH_SEGS: usize = 28;
/// Canopy: the bottom of the side glass sits on the body at BELT; the roof is at ROOF.
const BELT: f32 = 0.74;
const ROOF: f32 = 1.13;
/// Foot of the windscreen.
const COWL: f32 = 0.62;

fn warp(def: &CarDef) -> impl Fn(Vec3) -> Vec3 + '_ {
    warp_ref(def, &SUPER)
}

// ------------------------------------------------------------------ body shell
/// Half width along the car.
const HW: [(f32, f32); 10] = [(-1.08, 0.84), (-0.98, 0.93), (-0.70, 0.985), (0.0, 1.0), (0.60, 0.975), (1.30, 0.93), (1.90, 0.95), (2.70, 1.0), (3.30, 0.985), (3.58, 0.93)];
/// Height of the shoulder / wing crest.
const SH: [(f32, f32); 11] = [(-1.08, 0.40), (-0.98, 0.50), (-0.70, 0.64), (-0.30, 0.78), (0.0, 0.85), (0.45, 0.80), (1.20, 0.72), (1.90, 0.78), (2.60, 0.89), (3.30, 0.87), (3.58, 0.80)];
/// Height on the centreline: a low bonnet between the wings, the engine deck behind the canopy.
const TOP: [(f32, f32); 10] = [(-1.08, 0.38), (-0.98, 0.46), (-0.70, 0.55), (-0.20, 0.68), (0.40, 0.74), (0.70, 0.72), (2.50, 0.72), (2.90, 0.83), (3.30, 0.87), (3.58, 0.82)];

/// Smooth (monotone cubic) lookup in a profile table: the body flows nose to tail without the
/// creases a straight-line lookup leaves at every key. Clamped at both ends.
fn sm(x: f32, k: &[(f32, f32)]) -> f32 {
    let n = k.len();
    if x <= k[0].0 {
        return k[0].1;
    }
    if x >= k[n - 1].0 {
        return k[n - 1].1;
    }
    let i = (0..n - 1).find(|&i| x < k[i + 1].0).unwrap_or(n - 2);
    let h = |j: usize| k[j + 1].0 - k[j].0;
    let d = |j: usize| (k[j + 1].1 - k[j].1) / h(j);
    // slopes at the keys: weighted harmonic mean, flat at a peak or a dip, so nothing overshoots
    let m = |j: usize| -> f32 {
        if j == 0 {
            return d(0);
        }
        if j == n - 1 {
            return d(n - 2);
        }
        let (a, b) = (d(j - 1), d(j));
        if a * b <= 0.0 {
            return 0.0;
        }
        let (w1, w2) = (2.0 * h(j) + h(j - 1), h(j) + 2.0 * h(j - 1));
        (w1 + w2) / (w1 / a + w2 / b)
    };
    let t = (x - k[i].0) / h(i);
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * k[i].1 + (t3 - 2.0 * t2 + t) * h(i) * m(i) + (-2.0 * t3 + 3.0 * t2) * k[i + 1].1 + (t3 - t2) * h(i) * m(i + 1)
}

/// Rails added between each pair of the section's seven key rails.
const SUB: usize = 3;
/// Rails in the finished section.
const RAILS: usize = 6 * SUB + 1;
/// The finished rail of key rail `r` (0..=6).
const fn key(r: usize) -> usize {
    r * SUB
}

/// The body's cross-section at z, sill round to the centreline: the seven key rails joined by a
/// centripetal Catmull-Rom curve, level where it meets its mirror image on the centreline.
fn section(z: f32) -> [Vec3; RAILS] {
    let k = key_section(z);
    let mut out = [Vec3::ZERO; RAILS];
    let ghost0 = k[0] * 2.0 - k[1];
    let ghost7 = vec3(-k[5].x, k[5].y, z);
    let pt = |i: i32| if i < 0 { ghost0 } else if i > 6 { ghost7 } else { k[i as usize] };
    for seg in 0..6 {
        let (p0, p1, p2, p3) = (pt(seg as i32 - 1), pt(seg as i32), pt(seg as i32 + 1), pt(seg as i32 + 2));
        let kt = |a: Vec3, b: Vec3| a.distance(b).max(1e-4).sqrt();
        let (t1, t2, t3) = (kt(p0, p1), kt(p0, p1) + kt(p1, p2), kt(p0, p1) + kt(p1, p2) + kt(p2, p3));
        for j in 0..SUB {
            let t = t1 + (t2 - t1) * j as f32 / SUB as f32;
            let a1 = p0 * ((t1 - t) / t1) + p1 * (t / t1);
            let a2 = p1 * ((t2 - t) / (t2 - t1)) + p2 * ((t - t1) / (t2 - t1));
            let a3 = p2 * ((t3 - t) / (t3 - t2)) + p3 * ((t - t2) / (t3 - t2));
            let b1 = a1 * ((t2 - t) / t2) + a2 * (t / t2);
            let b2 = a2 * ((t3 - t) / (t3 - t1)) + a3 * ((t - t1) / (t3 - t1));
            out[key(seg) + j] = b1 * ((t2 - t) / (t2 - t1)) + b2 * ((t - t1) / (t2 - t1));
        }
    }
    out[RAILS - 1] = k[6];
    out
}

/// The seven key rails of the cross-section at z.
fn key_section(z: f32) -> [Vec3; 7] {
    let (w, sh, top) = (sm(z, &HW), sm(z, &SH), sm(z, &TOP));
    let yb = 0.13 + 0.03 * ((z + 0.9) / 0.4).clamp(0.0, 1.0);
    let p = [
        (0.93 * w, yb),
        (w, yb + 0.09),
        (w, yb + (sh - yb) * 0.50),
        (0.99 * w, yb + (sh - yb) * 0.84),
        (0.92 * w, sh),
        (0.58 * w, sh + (top - sh) * 0.78),
        (0.0, top),
    ];
    p.map(|(x, y)| vec3(x, y, z))
}

/// The shell: columns nose to tail, rows the seven rails. Rails under a wheel opening fold onto its edge.
fn shell() -> Grid {
    let mut zs = vec![NOSE, -1.075, -1.065, -1.05, -1.02, -0.98, -0.92, -0.86, -0.80, -0.71, -0.62];
    let arch = |zs: &mut Vec<f32>, za: f32| {
        for i in 0..=ARCH_SEGS {
            zs.push(za - CUT * (i as f32 / ARCH_SEGS as f32 * std::f32::consts::PI).cos());
        }
    };
    arch(&mut zs, 0.0);
    zs.extend([0.62, 0.90, 1.30, 1.66, 1.70, 2.06, 2.10]);
    arch(&mut zs, WB);
    zs.extend([3.20, 3.28, 3.35, 3.42, 3.48, 3.52, 3.545, 3.56, 3.572, TAIL]);
    // no long flat stretches: split any gap over 12 cm
    let mut fine = vec![zs[0]];
    for w in zs.windows(2) {
        let n = ((w[1] - w[0]) / 0.12).ceil().max(1.0) as usize;
        for j in 1..=n {
            fine.push(w[0] + (w[1] - w[0]) * j as f32 / n as f32);
        }
    }
    let mut cols = Vec::new();
    let zs = fine;
    for z in zs {
        let mut c = section(z).to_vec();
        for za in [0.0, WB] {
            let d = (z - za).abs();
            if d <= CUT + 1e-4 {
                let y = RR + (CUT * CUT - d * d).max(0.0).sqrt();
                // only the side rails: the bonnet between the wings sits lower than the arch tops
                let i = (0..key(4)).rev().find(|&i| c[i].y <= y).unwrap_or(0);
                let t = ((y - c[i].y) / (c[i + 1].y - c[i].y)).clamp(0.0, 1.0);
                let edge = c[i].lerp(c[i + 1], t);
                for p in c.iter_mut().take(key(4) + 1) {
                    if p.y < y {
                        *p = edge;
                    }
                }
            }
        }
        // round the nose and tail off in plan and in profile
        let end = ((z - NOSE).min(TAIL - z) / 0.06).clamp(0.0, 1.0);
        let round = (1.0 - (1.0 - end).powi(2)).sqrt();
        for p in c.iter_mut() {
            p.x *= 0.94 + 0.06 * round;
        }
        cols.push(c);
    }
    Grid { p: cols, core: |m| vec3(0.0, 0.40, m.z.clamp(0.2, 2.5)) }
}

/// Columns of the shell nearest these z.
fn col_at(g: &Grid, z: f32) -> usize {
    (0..g.p.len()).min_by(|&a, &b| (g.p[a][0].z - z).abs().total_cmp(&(g.p[b][0].z - z).abs())).unwrap()
}

/// A point on column `c` of the shell, `r` counted in key rails (4.5 = halfway from rail 4 to 5),
/// following the curve between them.
fn rail(g: &Grid, c: usize, r: f32) -> Vec3 {
    let f = (r * SUB as f32).clamp(0.0, (RAILS - 1) as f32);
    let i = (f as usize).min(RAILS - 2);
    g.p[c][i].lerp(g.p[c][i + 1], f - i as f32)
}

/// Flat cap over one end of the shell (fan from the middle).
fn cap(k: &mut Kit, c: &[Vec3], facing: f32, m: Mat) {
    let mid = c.iter().sum::<Vec3>() / c.len() as f32;
    let mid = vec3(0.0, mid.y, mid.z);
    for w in c.windows(2) {
        k.quad([mid, w[0], w[1], mid], Vec3::Z * facing, m);
    }
    k.quad([mid, vec3(0.0, c[0].y, c[0].z), c[0], mid], Vec3::Z * facing, m);
}

// ------------------------------------------------------------------ canopy
/// (height, half width) up the canopy side; the last rows round the cant rail into the roof.
const CAB_ROWS: [(f32, f32); 6] = [(BELT, 0.86), (0.79, 0.84), (1.06, 0.63), (1.09, 0.605), (1.115, 0.565), (ROOF, 0.52)];
/// The roof row.
const CAB_TOP: usize = CAB_ROWS.len() - 1;
fn lift(y: f32) -> f32 {
    ((y - BELT) / (ROOF - BELT)).clamp(0.0, 1.0)
}
/// Front edge of the canopy at a height: a steeply raked windscreen.
fn cab_front(y: f32) -> f32 {
    COWL + (1.44 - COWL) * lift(y)
}
/// Back edge: a long fastback glass down to the engine deck.
fn cab_back(y: f32) -> f32 {
    3.0 - (3.0 - 2.06) * lift(y).powf(0.8)
}
/// Window columns front -> back: pillar, door glass, pillar, quarter glass, buttress.
const CAB_COLS: [f32; 6] = [0.0, 0.07, 0.50, 0.55, 0.66, 1.0];

struct Cab {
    side: Grid,
    roof: Grid,
    screen: Grid,
    back: Grid,
}

fn cab() -> Cab {
    let side = Grid {
        p: CAB_COLS.iter().map(|u| CAB_ROWS.iter().map(|&(y, x)| vec3(x, y, cab_front(y) + (cab_back(y) - cab_front(y)) * u)).collect()).collect(),
        core: |m| vec3(0.0, m.y - 0.2, m.z),
    };
    let fx = [0.0, 0.5, 0.86, 1.0];
    let crown = |x: f32, w: f32| 0.035 * (1.0 - (x / w).powi(2));
    // the roof gets more columns across than the glass, so its crown is a curve
    let roof_fx = [0.0, 0.2, 0.4, 0.58, 0.74, 0.86, 0.94, 1.0];
    let roof = Grid {
        p: roof_fx.iter().map(|f| side.p.iter().map(|c| { let e = c[CAB_TOP]; vec3(e.x * f, e.y + crown(e.x * f, e.x), e.z) }).collect()).collect(),
        core: |m| m - Vec3::Y,
    };
    let across = |c: &Vec<Vec3>| -> Vec<Vec<Vec3>> {
        fx.iter().map(|f| c.iter().enumerate().map(|(r, e)| vec3(e.x * f, e.y + if r == CAB_TOP { crown(e.x * f, e.x) } else { 0.0 }, e.z)).collect()).collect()
    };
    let screen = Grid { p: across(&side.p[0]), core: |m| m + vec3(0.0, -1.0, 1.5) };
    let back = Grid { p: across(side.p.last().unwrap()), core: |m| m - vec3(0.0, 1.0, 0.8) };
    Cab { side, roof, screen, back }
}

// ------------------------------------------------------------------ outside
/// Outside of the supercar without its glass.
pub fn build_body(def: &CarDef) -> MeshBuilder {
    let v = vec3;
    let mut k = Kit::new(true);
    k.rp_shift = LIVERY_SUPER;
    let s = shell();
    let n = s.p.len();
    // side intake ahead of the rear wheel, sunk into the body
    let (i0, i1) = (col_at(&s, 1.70), col_at(&s, 2.06));
    s.emit(&mut k, &|c, r| match r / SUB {
        0 => Some(CARBON),
        2 if (i0..i1).contains(&c) => None,
        _ => Some(PAINT),
    });
    s.sink(&mut k, (i0, i1), (key(2), key(3)), 0.06, Some(DARK), BLACK);
    // Three recessed cooling vanes in each rear brake/engine intake.
    for side in [-1.0f32, 1.0] {
        for j in 0..3 {
            let z = 1.75 + j as f32 * 0.105;
            let y = 0.46 + j as f32 * 0.018;
            let p = v(side * (sm(z, &HW) - 0.016), y, z);
            k.bx(p, v(0.009, 0.009, 0.043), Quat::from_rotation_y(side * -0.16), CARBON);
        }
    }
    cap(&mut k, &s.p[0], -1.0, PAINT);
    cap(&mut k, &s.p[n - 1], 1.0, PAINT);

    // ---- canopy
    let c = cab();
    let cols = c.side.p.len() - 1;
    let glass_col = |col: usize| col % 2 == 1 && col < cols;
    c.side.emit(&mut k, &|col, r| match r {
        1 if glass_col(col) => None,
        1 if col == cols - 1 => Some(BLACK),
        _ => Some(PAINT),
    });
    for col in (1..cols).step_by(2) {
        c.side.sink(&mut k, (col, col + 1), (1, 2), 0.012, None, BLACK);
    }
    c.roof.emit(&mut k, &|_, _| Some(PAINT));
    c.screen.emit(&mut k, &|col, r| match (col, r) {
        (2, _) => Some(PAINT),
        (_, 1) => None,
        (_, 0) => Some(BLACK),
        _ => Some(PAINT),
    });
    c.screen.sink(&mut k, (0, 2), (1, 2), 0.008, None, BLACK);
    // Pair of low-profile wiper arms resting at the foot of the steep screen.
    for side in [-1.0f32, 1.0] {
        let screen_pt = |u: f32, row: f32| {
            let r = row.floor() as usize;
            let t = row.fract();
            let centre = c.screen.p[0][r].lerp(c.screen.p[0][r + 1], t);
            let edge = c.screen.p[1][r].lerp(c.screen.p[1][r + 1], t);
            let p = centre.lerp(edge, u);
            v(side * p.x, p.y + 0.006, p.z)
        };
        let pivot = screen_pt(0.10, 0.18);
        let elbow = screen_pt(0.30, 0.34);
        let tip = screen_pt(0.46, 0.22);
        k.tube(&[pivot, elbow, tip], 0.006, BLACK);
        let blade_a = screen_pt(0.30, 0.34);
        let blade_b = screen_pt(0.47, 0.34);
        k.tube(&[blade_a, blade_b], 0.0045, DARK);
    }
    c.back.emit(&mut k, &|col, r| if r == 1 && col < 2 { None } else { Some(PAINT) });
    c.back.sink(&mut k, (0, 2), (1, 2), 0.010, None, BLACK);
    // the canopy's foot along the body, so no daylight shows under it
    k.quad([v(0.86, BELT, cab_front(BELT)), v(0.86, BELT, cab_back(BELT)), v(0.0, BELT - 0.03, cab_back(BELT)), v(0.0, BELT - 0.03, cab_front(BELT))], Vec3::Y, DARK);

    // ---- flush handles and side markers; the paint shader draws panel shut lines in surface space.
    for side in [-1.0f32, 1.0] {
        let flank = |z: f32, y: f32| {
            let c = section(z);
            let i = (0..RAILS - 1).find(|&i| c[i].y <= y && c[i + 1].y >= y).unwrap_or(RAILS - 2);
            let t = ((y - c[i].y) / (c[i + 1].y - c[i].y).max(1e-4)).clamp(0.0, 1.0);
            let p = c[i].lerp(c[i + 1], t);
            v(side * (p.x + 0.002), y, z)
        };
        // A shallow black recess and a narrow painted pull, just above the belt line.
        let handle = flank(1.02, 0.68);
        k.bx(handle, v(0.006, 0.018, 0.060), Quat::IDENTITY, (M_CABIN, [0.025, 0.024, 0.023]));
        k.bx(handle + v(side * 0.008, 0.004, 0.0), v(0.003, 0.004, 0.034), Quat::IDENTITY, PAINT);

        // Small amber side repeater ahead of the front wheel arch.
        let marker = flank(-0.34, 0.57);
        k.bx(marker, v(0.004, 0.012, 0.045), Quat::IDENTITY, (19.0, [1.0, 0.32, 0.035]));
    }

    // ---- wheel wells: a black lip round each opening, dark inside
    for z0 in [0.0, WB] {
        well(&mut k, z0);
    }

    // ---- nose: splitter, intakes, lamps
    k.hexa(
        [v(0.0, 0.085, NOSE - 0.07), v(0.90, 0.085, NOSE - 0.03), v(0.92, 0.085, -0.55), v(0.0, 0.085, -0.55)],
        [v(0.0, 0.115, NOSE - 0.07), v(0.90, 0.115, NOSE - 0.03), v(0.92, 0.115, -0.55), v(0.0, 0.115, -0.55)],
        CARBON,
    );
    let fz = NOSE - 0.004;
    k.bx(v(0.0, 0.235, fz), v(0.34, 0.075, 0.012), Quat::IDENTITY, DARK);
    for i in 0..3 {
        k.bx(v(0.0, 0.19 + i as f32 * 0.045, fz - 0.012), v(0.34, 0.006, 0.006), Quat::IDENTITY, CARBON);
    }
    let sz = -1.04;
    k.bx(v(0.64, 0.24, sz), v(0.16, 0.085, 0.03), Quat::from_rotation_y(-0.35), DARK);
    k.bx(v(0.64, 0.24, sz - 0.02), v(0.16, 0.012, 0.012), Quat::from_rotation_y(-0.35), CARBON);
    // headlamps: slim blades on the top of the nose, a running-light line over them
    let (h0, h1) = (col_at(&s, -0.98), col_at(&s, -0.62));
    for c in h0..h1 {
        let at = |c: usize, t: f32| rail(&s, c, 4.0 + t) + v(0.0, 0.006, 0.0);
        k.quad([at(c, 0.06), at(c + 1, 0.06), at(c + 1, 0.38), at(c, 0.38)], Vec3::Y, (M_HEAD, [1.0, 0.0, 0.0]));
        k.quad([at(c, 0.42), at(c + 1, 0.42), at(c + 1, 0.50), at(c, 0.50)], Vec3::Y, (M_HEAD, [0.0, 0.0, 0.0]));
        k.quad([at(c, 0.38), at(c + 1, 0.38), at(c + 1, 0.42), at(c, 0.42)], Vec3::Y, BLACK);
        k.quad([at(c, 0.0), at(c + 1, 0.0), at(c + 1, 0.06), at(c, 0.06)], Vec3::Y, BLACK);
    }
    // ---- mirrors on stalks from the doors
    k.tube(&[v(0.88, 0.80, 0.78), v(0.99, 0.85, 0.80)], 0.016, BLACK);
    // a rounded pod: a rounded-rectangle face, swept forward into a shorter, smaller nose
    let pod = |grow: f32| -> Vec<Vec3> {
        let (c, h, r) = (v(1.025, 0.875, 0.0), v(0.075, 0.045, 0.0) * grow, 0.032 * grow);
        (0..16)
            .map(|i| {
                let q = i / 4;
                let a = (i % 4) as f32 / 3.0 * std::f32::consts::FRAC_PI_2 + q as f32 * std::f32::consts::FRAC_PI_2;
                let sx = if q == 0 || q == 3 { 1.0 } else { -1.0 };
                let sy = if q < 2 { 1.0 } else { -1.0 };
                c + v(sx * (h.x - r) + r * a.cos(), sy * (h.y - r) + r * a.sin(), 0.0)
            })
            .collect()
    };
    let (back, mid, nose) = (pod(1.0), pod(0.92), pod(0.55));
    let mz = |p: Vec3, z: f32| v(p.x, p.y, z);
    for i in 0..16 {
        let j = (i + 1) % 16;
        let out = back[i] + back[j] - v(2.05, 1.75, 0.0);
        k.quad([mz(back[i], 0.862), mz(back[j], 0.862), mz(mid[j], 0.80), mz(mid[i], 0.80)], out, PAINT);
        k.quad([mz(mid[i], 0.80), mz(mid[j], 0.80), mz(nose[j], 0.745), mz(nose[i], 0.745)], out - Vec3::Z, PAINT);
        k.tri(v(1.025, 0.875, 0.735), mz(nose[j], 0.745), mz(nose[i], 0.745), PAINT);
    }
    // A narrow black gasket around convex mirror glass. The face is a shallow dome, so its
    // changing normals move the environment reflection as the camera moves across it.
    let mirror_rows = [0.86f32, 0.70, 0.48, 0.24, 0.0];
    for pair in mirror_rows.windows(2) {
        let outer: Vec<Vec3> = pod(pair[0]).into_iter().map(|p| mz(p, 0.866 + (1.0 - pair[0]) * 0.006)).collect();
        let inner: Vec<Vec3> = pod(pair[1]).into_iter().map(|p| mz(p, 0.866 + (1.0 - pair[1]) * 0.006)).collect();
        for i in 0..16 {
            let j = (i + 1) % 16;
            if pair[0] == mirror_rows[0] {
                k.quad([mz(back[i], 0.862), mz(back[j], 0.862), outer[j] - Vec3::Z * 0.008, outer[i] - Vec3::Z * 0.008], Vec3::Z, BLACK);
            }
            k.quad([outer[i], outer[j], inner[j], inner[i]], Vec3::Z, (17.0, [0.78, 0.86, 0.92]));
        }
    }

    // ---- engine deck: louvres behind the glass
    for i in 0..5 {
        let z = 3.04 + i as f32 * 0.05;
        let y = sm(z, &TOP) + 0.004;
        k.bx(v(0.0, y, z), v(0.34, 0.006, 0.012), Quat::IDENTITY, BLACK);
    }
    // Fine black mesh across the lower nose intake, behind the horizontal grille bars.
    for side in [-1.0f32, 1.0] {
        // Small carbon front canards with alloy fasteners add a readable, functional aero edge.
        k.hexa(
            [v(side * 0.66, 0.235, -0.86), v(side * 0.91, 0.235, -0.86), v(side * 0.91, 0.245, -0.58), v(side * 0.66, 0.245, -0.58)],
            [v(side * 0.78, 0.125, -0.91), v(side * 1.01, 0.125, -0.91), v(side * 1.01, 0.145, -0.40), v(side * 0.80, 0.145, -0.40)],
            CARBON,
        );
        k.tube(&[v(side * 0.82, 0.23, -0.72), v(side * 0.91, 0.15, -0.68)], 0.012, BLACK);
        for z in [-0.81f32, -0.53] {
            k.cyl(v(side * 0.93, 0.146, z), v(side * 0.93, 0.151, z), [0.012, 0.012], 8, 0, true, (M_RIM, [0.52, 0.54, 0.56]));
        }
        for i in 0..7 {
            let x = side * (0.07 + i as f32 * 0.075);
            k.bx(v(x, 0.235, fz + 0.006), v(0.0025, 0.058, 0.002), Quat::IDENTITY, CARBON);
        }
    }

    // ---- rear wing on two swan-neck uprights
    let wy = 1.10;
    let (wz0, wz1) = (3.18, 3.50);
    for x in [0.50f32] {
        let base = sm(3.36, &TOP) - 0.01;
        k.hexa(
            [v(x - 0.012, base, 3.30), v(x + 0.012, base, 3.30), v(x + 0.012, base, 3.44), v(x - 0.012, base, 3.44)],
            [v(x - 0.012, wy + 0.04, 3.36), v(x + 0.012, wy + 0.04, 3.36), v(x + 0.012, wy + 0.04, 3.46), v(x - 0.012, wy + 0.04, 3.46)],
            CARBON,
        );
    }
    // the blade: an aerofoil section (NACA 4-digit thickness on a straight, raked chord)
    let foil = {
        let half = |c: f32| 5.0 * 0.046 * (0.2969 * c.sqrt() - 0.126 * c - 0.3516 * c * c + 0.2843 * c.powi(3) - 0.1036 * c.powi(4));
        let at = |c: f32, side: f32| {
            let (z, y) = (wz0 + (wz1 - wz0) * c, wy + 0.018 + 0.052 * c);
            // the chord rises 52 mm over its length: offset the thickness square to it
            let n = vec3(0.0, wz1 - wz0, -0.052).normalize();
            vec3(0.0, y, z) + n * half(c) * side
        };
        let cs = [0.0f32, 0.015, 0.05, 0.11, 0.2, 0.32, 0.46, 0.62, 0.78, 0.9, 1.0];
        let mut o: Vec<Vec3> = cs.iter().map(|&c| at(c, 1.0)).collect();
        o.extend(cs.iter().rev().skip(1).take(cs.len() - 2).map(|&c| at(c, -1.0)));
        o
    };
    k.prism(&foil, Vec3::X * 0.95, CARBON);
    k.hexa(
        [v(0.95, wy - 0.07, wz0 - 0.04), v(0.965, wy - 0.07, wz0 - 0.04), v(0.965, wy - 0.07, wz1 + 0.03), v(0.95, wy - 0.07, wz1 + 0.03)],
        [v(0.95, wy + 0.13, wz0 - 0.04), v(0.965, wy + 0.13, wz0 - 0.04), v(0.965, wy + 0.13, wz1 + 0.03), v(0.95, wy + 0.13, wz1 + 0.03)],
        PAINT,
    );

    // ---- tail: a full-width lamp strip, reversing lamps, diffuser, quad exhausts
    let tz = TAIL + 0.004;
    k.hexa(
        [v(0.0, 0.70, tz - 0.02), v(0.84, 0.70, tz - 0.02), v(0.84, 0.74, tz - 0.02), v(0.0, 0.74, tz - 0.02)],
        [v(0.0, 0.70, tz), v(0.84, 0.70, tz), v(0.84, 0.74, tz), v(0.0, 0.74, tz)],
        (M_TAIL, [1.0, 0.0, 0.0]),
    );
    k.hexa(
        [v(0.70, 0.60, tz - 0.02), v(0.84, 0.60, tz - 0.02), v(0.84, 0.66, tz - 0.02), v(0.70, 0.66, tz - 0.02)],
        [v(0.70, 0.60, tz), v(0.84, 0.60, tz), v(0.84, 0.66, tz), v(0.70, 0.66, tz)],
        (M_TAIL, [2.0, 0.0, 0.0]),
    );
    k.hexa(
        [v(0.0, 0.10, 2.95), v(0.80, 0.10, 2.95), v(0.82, 0.18, TAIL + 0.03), v(0.0, 0.18, TAIL + 0.03)],
        [v(0.0, 0.14, 2.95), v(0.80, 0.14, 2.95), v(0.82, 0.27, TAIL + 0.01), v(0.0, 0.27, TAIL + 0.01)],
        CARBON,
    );
    for x in [0.08f32, 0.21, 0.34, 0.47, 0.60, 0.73] {
        k.hexa(
            [v(x, 0.08, 3.0), v(x + 0.014, 0.08, 3.0), v(x + 0.014, 0.12, TAIL + 0.04), v(x, 0.12, TAIL + 0.04)],
            [v(x, 0.14, 3.0), v(x + 0.014, 0.14, 3.0), v(x + 0.014, 0.25, TAIL + 0.03), v(x, 0.25, TAIL + 0.03)],
            BLACK,
        );
    }
    for x in [0.07f32, 0.23] {
        let p = v(x, 0.43, TAIL - 0.12);
        k.cyl(p, p + Vec3::Z * 0.17, [0.045, 0.048], 12, 0, false, STEEL);
        k.cyl(p + Vec3::Z * 0.03, p + Vec3::Z * 0.17, [0.038, 0.040], 12, 0, true, DARK);
        k.bx(p + Vec3::Z * 0.08, v(0.035, 0.035, 0.002), Quat::IDENTITY, DARK);
    }

    // ---- one-sided: number plate
    k.mirror = false;
    let pz = TAIL + 0.006;
    k.text([v(-0.20, 0.55, pz), v(0.20, 0.55, pz), v(0.20, 0.645, pz), v(-0.20, 0.645, pz)], 2.0);
    k.finish(&warp(def), 26.0)
}

/// One wheel opening on the right: a black lip round the edge and a dark well behind it.
fn well(k: &mut Kit, z0: f32) {
    let v = vec3;
    const N: usize = ARCH_SEGS;
    let ang = |i: usize| (i as f32 / N as f32) * std::f32::consts::PI;
    let ring = |i: usize, r: f32, x: f32| v(x, RR + r * ang(i).sin(), z0 + r * ang(i).cos());
    let w = sm(z0, &HW);
    // the inner face stays under the bonnet's valley between the wings
    const IN: f32 = 0.80;
    for i in 0..N {
        let hint = -(ring(i, CUT, 0.9) - v(0.9, RR, z0));
        k.quad([ring(i, CUT, IN), ring(i + 1, CUT, IN), ring(i + 1, CUT, w), ring(i, CUT, w)], hint, BLACK);
    }
    let c = v(IN, RR, z0);
    for i in 0..N {
        k.quad([c, ring(i, CUT, IN), ring(i + 1, CUT, IN), c], Vec3::X, DARK);
    }
}

/// All the glass.
pub fn build_glass(def: &CarDef) -> MeshBuilder {
    let c = cab();
    let mut k = Kit::new(true);
    let mut shift = |g: &Grid, cs: &[usize], d: f32, kind: &dyn Fn(usize) -> f32| {
        for &col in cs {
            let q = g.cell(col, 1);
            let n = g.out(&q);
            glass_pane(&mut k, q.map(|p| p - n * d), n, kind(col));
        }
    };
    shift(&c.side, &[1, 3], 0.012, &|col| if col == 1 { PANE_FRONT_SIDE } else { PANE_REAR_SIDE });
    shift(&c.screen, &[0, 1], 0.008, &|_| PANE_SCREEN);
    shift(&c.back, &[0, 1], 0.010, &|_| PANE_REAR);
    k.finish(&warp(def), 40.0)
}

// ------------------------------------------------------------------ inside
/// The cockpit. `lite`: only what shows through the windows from outside.
pub fn build_interior(def: &CarDef, lite: bool) -> MeshBuilder {
    let v = vec3;
    let c = cab();
    let mut k = Kit::new(true);
    let lining = (M_CABIN, [0.03, 0.03, 0.033]);
    let leather = (M_CABIN, [0.10, 0.012, 0.008]);
    let dash = (M_CABIN, [0.02, 0.02, 0.022]);
    let cols = c.side.p.len() - 1;
    let glass_col = |col: usize| col % 2 == 1 && col < cols;
    c.side.emit_inside(&mut k, &|col, r| if r == 1 && glass_col(col) { None } else { Some(lining) });
    c.roof.emit_inside(&mut k, &|_, _| Some(lining));
    c.screen.emit_inside(&mut k, &|col, r| if r == 1 && col < 2 { None } else { Some(lining) });
    c.back.emit_inside(&mut k, &|col, r| if r == 1 && col < 2 { None } else { Some(lining) });
    // floor, bulkhead to the engine, door insides
    let fl = 0.20;
    k.quad([v(0.0, fl, 0.60), v(0.84, fl, 0.60), v(0.84, fl, 2.30), v(0.0, fl, 2.30)], Vec3::Y, dash);
    k.quad([v(0.0, fl, 2.30), v(0.84, fl, 2.30), v(0.84, BELT, 2.30), v(0.0, BELT, 2.30)], -Vec3::Z, lining);
    k.quad([v(0.84, fl, 0.60), v(0.84, fl, 2.30), v(0.84, BELT, 2.30), v(0.84, BELT, 0.60)], -Vec3::X, lining);
    // dashboard under the screen
    k.hexa(
        [v(0.0, 0.40, 0.80), v(0.80, 0.40, 0.80), v(0.80, 0.58, 1.10), v(0.0, 0.58, 1.10)],
        [v(0.0, 0.76, 0.80), v(0.80, 0.76, 0.80), v(0.80, 0.80, 1.05), v(0.0, 0.80, 1.05)],
        dash,
    );
    // low carbon-shell buckets
    let seat = |k: &mut Kit, x: f32, m: Mat| {
        k.hexa(
            [v(x - 0.25, 0.22, 1.50), v(x + 0.25, 0.22, 1.50), v(x + 0.25, 0.22, 1.98), v(x - 0.25, 0.22, 1.98)],
            [v(x - 0.25, 0.34, 1.48), v(x + 0.25, 0.34, 1.48), v(x + 0.25, 0.30, 1.98), v(x - 0.25, 0.30, 1.98)],
            m,
        );
        k.hexa(
            [v(x - 0.25, 0.28, 1.92), v(x + 0.25, 0.28, 1.92), v(x + 0.25, 0.28, 2.04), v(x - 0.25, 0.28, 2.04)],
            [v(x - 0.21, 0.98, 2.16), v(x + 0.21, 0.98, 2.16), v(x + 0.21, 0.98, 2.26), v(x - 0.21, 0.98, 2.26)],
            m,
        );
        // Fine contrasting piping follows the carbon bucket's shoulder and cushion bolsters.
        let stitch = (M_CABIN, [0.20, 0.025, 0.018]);
        for side in [-1.0f32, 1.0] {
            k.tube(&[
                v(x + side * 0.19, 0.36, 1.54),
                v(x + side * 0.19, 0.38, 1.88),
                v(x + side * 0.16, 0.58, 2.01),
                v(x + side * 0.15, 0.91, 2.13),
            ], 0.0035, stitch);
        }
        // Two dark harness pass-throughs in each seat back.
        for side in [-1.0f32, 1.0] {
            k.bx(v(x + side * 0.105, 0.79, 2.105), v(0.036, 0.010, 0.018), Quat::from_rotation_x(-0.22), (M_CABIN, [0.008, 0.008, 0.009]));
        }
    };
    seat(&mut k, 0.40, leather);
    if lite {
        return k.finish(&warp(def), 30.0);
    }
    let alu = (super::geom::M_RIM, [0.30, 0.30, 0.31]);
    let yellow = (M_CABIN, [0.75, 0.42, 0.02]);
    // seat bolsters and harness slots, door cards with pulls
    for x in [0.17f32, 0.63] {
        k.bx(v(x, 0.40, 1.74), v(0.03, 0.08, 0.24), Quat::IDENTITY, leather);
        k.bx(v(x, 0.72, 2.12), v(0.03, 0.22, 0.05), Quat::from_rotation_x(-0.42), leather);
    }
    k.hexa(
        [v(0.83, 0.44, 0.80), v(0.83, 0.44, 1.90), v(0.83, 0.50, 1.90), v(0.83, 0.50, 0.80)],
        [v(0.76, 0.44, 0.80), v(0.76, 0.44, 1.90), v(0.76, 0.50, 1.90), v(0.76, 0.50, 0.80)],
        leather,
    );
    k.tube(&[v(0.80, 0.56, 1.00), v(0.80, 0.56, 1.40)], 0.012, alu);
    for i in 0..4 {
        let z = 0.95 + i as f32 * 0.25;
        k.bx(v(0.825, 0.36, z), v(0.008, 0.05, 0.09), Quat::IDENTITY, dash);
    }
    // sun visors, grab handle in the roof
    k.bx(v(0.36, ROOF - 0.03, cab_front(ROOF) + 0.10), v(0.22, 0.008, 0.08), Quat::IDENTITY, lining);
    // ---- one-sided: the driver sits on the left
    k.mirror = false;
    seat(&mut k, -0.40, leather);
    for x in [-0.63f32, -0.17] {
        k.bx(v(x, 0.40, 1.74), v(0.03, 0.08, 0.24), Quat::IDENTITY, leather);
        k.bx(v(x, 0.72, 2.12), v(0.03, 0.22, 0.05), Quat::from_rotation_x(-0.42), leather);
    }
    for x in [-0.47f32, -0.33] {
        k.tube(&[v(x, 0.34, 1.72), v(x, 0.95, 2.14)], 0.016, yellow);
    }
    let dx = -0.40;
    // a wide screen for the dials under a carbon hood
    k.hexa(
        [v(dx - 0.22, 0.78, 1.00), v(dx + 0.22, 0.78, 1.00), v(dx + 0.22, 0.78, 1.16), v(dx - 0.22, 0.78, 1.16)],
        [v(dx - 0.20, 0.86, 0.98), v(dx + 0.20, 0.86, 0.98), v(dx + 0.20, 0.84, 1.12), v(dx - 0.20, 0.84, 1.12)],
        (M_CABIN, [0.022, 0.022, 0.025]),
    );
    k.bx(v(dx, 0.80, 1.165), v(0.17, 0.04, 0.004), Quat::from_rotation_x(-0.35), (M_CABIN, [0.01, 0.03, 0.06]));
    for x in [-0.09f32, 0.09] {
        let c = v(dx + x, 0.80, 1.17);
        k.cyl(c, c + v(0.0, 0.006, 0.006), [0.045, 0.042], 18, 2, false, (M_CABIN, [0.006, 0.006, 0.007]));
        k.cyl(c + v(0.0, 0.002, 0.002), c + v(0.0, 0.008, 0.008), [0.047, 0.047], 18, 0, true, alu);
        k.bx(c + v(0.015, 0.012, 0.009), v(0.028, 0.002, 0.001), Quat::from_rotation_z(0.6), (M_CABIN, [0.85, 0.20, 0.02]));
    }
    for i in 0..10 {
        let c = if i > 7 { [0.8, 0.06, 0.03] } else if i > 5 { [0.8, 0.5, 0.05] } else { [0.1, 0.6, 0.2] };
        k.bx(v(dx - 0.09 + i as f32 * 0.02, 0.845, 1.13), v(0.007, 0.004, 0.002), Quat::IDENTITY, (M_CABIN, c));
    }
    k.cyl(v(dx, 0.66, 1.08), v(dx, 0.76, 1.24), [0.04, 0.034], 8, 0, false, dash);
    // floating centre console: a screen, a row of switches, the gear selector
    k.hexa(
        [v(-0.12, fl, 0.90), v(0.12, fl, 0.90), v(0.12, fl, 1.90), v(-0.12, fl, 1.90)],
        [v(-0.10, 0.62, 0.95), v(0.10, 0.62, 0.95), v(0.10, 0.36, 1.90), v(-0.10, 0.36, 1.90)],
        dash,
    );
    k.bx(v(0.0, 0.66, 0.98), v(0.10, 0.06, 0.006), Quat::from_rotation_x(-0.5), (M_CABIN, [0.01, 0.04, 0.07]));
    for i in 0..5 {
        k.bx(v(-0.06 + i as f32 * 0.03, 0.53, 1.30), v(0.008, 0.006, 0.014), Quat::from_rotation_x(-0.25), if i == 2 { (M_CABIN, [0.75, 0.04, 0.02]) } else { alu });
    }
    k.cyl(v(0.0, 0.46, 1.55), v(0.0, 0.50, 1.55), [0.03, 0.03], 12, 2, false, alu);
    // shift paddles behind the wheel, rear-view mirror, pedals
    for x in [-0.15f32, 0.15] {
        k.bx(v(dx + x, 0.80, 1.36), v(0.05, 0.03, 0.004), Quat::from_rotation_x(-0.45), alu);
    }
    k.tube(&[v(0.0, ROOF - 0.01, cab_front(ROOF) + 0.08), v(0.0, 1.08, cab_front(1.08) + 0.10)], 0.006, dash);
    k.bx(v(0.0, 1.07, cab_front(1.07) + 0.11), v(0.09, 0.022, 0.01), Quat::IDENTITY, dash);
    for (x, w) in [(-0.50f32, 0.03f32), (-0.40, 0.045), (-0.29, 0.06)] {
        k.bx(v(x, 0.30, 0.82), v(w, 0.05, 0.006), Quat::from_rotation_x(0.6), alu);
    }
    k.finish(&warp(def), 30.0)
}

pub fn steering_wheel_mount(def: &CarDef) -> (Vec3, f32) {
    (warp(def)(vec3(-0.40, 0.76, 1.40)), 0.42)
}

pub fn driver_eye(def: &CarDef) -> Vec3 {
    warp(def)(vec3(-0.40, 1.01, 1.86))
}

pub fn hood_eye(def: &CarDef) -> Vec3 {
    warp(def)(vec3(0.0, 0.88, 0.50))
}
