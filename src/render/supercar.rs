//! The supercar ("super"): a low mid-engined wedge with big haunches, a cab-forward canopy, a rear
//! wing and a full-width tail lamp. Built like the hatch in car.rs: authored once in reference space
//! and warped to the `CarDef` (x = metres from the centreline, y = metres above the road,
//! z = metres behind the front axle), for a 2.00 x 1.14 x 4.66 m car on 0.345 m tyres.
use super::car::{BLACK, CARBON, DARK, Grid, Kit, M_CABIN, Mat, PAINT, PANE_FRONT_SIDE, PANE_REAR, PANE_REAR_SIDE, PANE_SCREEN, Ref, STEEL, glass_pane, pl, warp_ref};
use super::geom::{M_HEAD, M_TAIL, MeshBuilder};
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

/// The body's cross-section at z, sill round to the centreline: seven rails.
fn section(z: f32) -> [Vec3; 7] {
    let (w, sh, top) = (pl(z, &HW), pl(z, &SH), pl(z, &TOP));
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
    let mut zs = vec![NOSE, -1.06, -1.02, -0.92, -0.80, -0.62];
    let arch = |zs: &mut Vec<f32>, za: f32| {
        for i in 0..=14 {
            zs.push(za - CUT * (i as f32 / 14.0 * std::f32::consts::PI).cos());
        }
    };
    arch(&mut zs, 0.0);
    zs.extend([0.62, 0.90, 1.30, 1.66, 1.70, 2.06, 2.10]);
    arch(&mut zs, WB);
    zs.extend([3.28, 3.42, 3.52, 3.56, TAIL]);
    let mut cols = Vec::new();
    for z in zs {
        let mut c = section(z).to_vec();
        for za in [0.0, WB] {
            let d = (z - za).abs();
            if d <= CUT + 1e-4 {
                let y = RR + (CUT * CUT - d * d).max(0.0).sqrt();
                // only the side rails: the bonnet between the wings sits lower than the arch tops
                let i = (0..4).rev().find(|&i| c[i].y <= y).unwrap_or(0);
                let t = ((y - c[i].y) / (c[i + 1].y - c[i].y)).clamp(0.0, 1.0);
                let edge = c[i].lerp(c[i + 1], t);
                for p in c.iter_mut().take(5) {
                    if p.y < y {
                        *p = edge;
                    }
                }
            }
        }
        // round the nose and tail off in plan
        let end = ((z - NOSE).min(TAIL - z) / 0.06).clamp(0.0, 1.0);
        for p in c.iter_mut() {
            p.x *= 0.94 + 0.06 * end.sqrt();
        }
        cols.push(c);
    }
    Grid { p: cols, core: |m| vec3(0.0, 0.40, m.z.clamp(0.2, 2.5)) }
}

/// Columns of the shell nearest these z.
fn col_at(g: &Grid, z: f32) -> usize {
    (0..g.p.len()).min_by(|&a, &b| (g.p[a][6].z - z).abs().total_cmp(&(g.p[b][6].z - z).abs())).unwrap()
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
const CAB_ROWS: [(f32, f32); 4] = [(BELT, 0.86), (0.79, 0.84), (1.06, 0.63), (ROOF, 0.52)];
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
    let roof = Grid {
        p: fx.iter().map(|f| side.p.iter().map(|c| { let e = c[3]; vec3(e.x * f, e.y + crown(e.x * f, e.x), e.z) }).collect()).collect(),
        core: |m| m - Vec3::Y,
    };
    let across = |c: &Vec<Vec3>| -> Vec<Vec<Vec3>> {
        fx.iter().map(|f| c.iter().enumerate().map(|(r, e)| vec3(e.x * f, e.y + if r == 3 { crown(e.x * f, e.x) } else { 0.0 }, e.z)).collect()).collect()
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
    s.emit(&mut k, &|c, r| match r {
        0 => Some(CARBON),
        2 if (i0..i1).contains(&c) => None,
        _ => Some(PAINT),
    });
    s.sink(&mut k, (i0, i1), (2, 3), 0.06, Some(DARK), BLACK);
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
    c.back.emit(&mut k, &|col, r| if r == 1 && col < 2 { None } else { Some(PAINT) });
    c.back.sink(&mut k, (0, 2), (1, 2), 0.010, None, BLACK);
    // the canopy's foot along the body, so no daylight shows under it
    k.quad([v(0.86, BELT, cab_front(BELT)), v(0.86, BELT, cab_back(BELT)), v(0.0, BELT - 0.03, cab_back(BELT)), v(0.0, BELT - 0.03, cab_front(BELT))], Vec3::Y, DARK);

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
        let at = |c: usize, t: f32| s.p[c][4].lerp(s.p[c][5], t) + v(0.0, 0.006, 0.0);
        k.quad([at(c, 0.06), at(c + 1, 0.06), at(c + 1, 0.38), at(c, 0.38)], Vec3::Y, (M_HEAD, [1.0, 0.0, 0.0]));
        k.quad([at(c, 0.42), at(c + 1, 0.42), at(c + 1, 0.50), at(c, 0.50)], Vec3::Y, (M_HEAD, [0.0, 0.0, 0.0]));
        k.quad([at(c, 0.38), at(c + 1, 0.38), at(c + 1, 0.42), at(c, 0.42)], Vec3::Y, BLACK);
        k.quad([at(c, 0.0), at(c + 1, 0.0), at(c + 1, 0.06), at(c, 0.06)], Vec3::Y, BLACK);
    }
    // ---- mirrors on stalks from the doors
    k.tube(&[v(0.88, 0.80, 0.78), v(0.99, 0.85, 0.80)], 0.016, BLACK);
    k.hexa(
        [v(0.95, 0.83, 0.76), v(1.10, 0.83, 0.80), v(1.10, 0.83, 0.86), v(0.95, 0.83, 0.86)],
        [v(0.95, 0.92, 0.76), v(1.10, 0.92, 0.80), v(1.10, 0.92, 0.86), v(0.95, 0.92, 0.86)],
        PAINT,
    );
    k.quad([v(0.955, 0.835, 0.862), v(1.095, 0.835, 0.862), v(1.095, 0.915, 0.862), v(0.955, 0.915, 0.862)], Vec3::Z, (super::geom::M_RIM, [0.16, 0.17, 0.19]));

    // ---- engine deck: louvres behind the glass
    for i in 0..5 {
        let z = 3.04 + i as f32 * 0.05;
        let y = pl(z, &TOP) + 0.004;
        k.bx(v(0.0, y, z), v(0.34, 0.006, 0.012), Quat::IDENTITY, BLACK);
    }

    // ---- rear wing on two swan-neck uprights
    let wy = 1.10;
    let (wz0, wz1) = (3.18, 3.50);
    for x in [0.50f32] {
        let base = pl(3.36, &TOP) - 0.01;
        k.hexa(
            [v(x - 0.012, base, 3.30), v(x + 0.012, base, 3.30), v(x + 0.012, base, 3.44), v(x - 0.012, base, 3.44)],
            [v(x - 0.012, wy + 0.04, 3.36), v(x + 0.012, wy + 0.04, 3.36), v(x + 0.012, wy + 0.04, 3.46), v(x - 0.012, wy + 0.04, 3.46)],
            CARBON,
        );
    }
    k.hexa(
        [v(0.0, wy, wz0), v(0.95, wy, wz0), v(0.95, wy + 0.055, wz1), v(0.0, wy + 0.055, wz1)],
        [v(0.0, wy + 0.035, wz0 - 0.005), v(0.95, wy + 0.035, wz0 - 0.005), v(0.95, wy + 0.085, wz1), v(0.0, wy + 0.085, wz1)],
        CARBON,
    );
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
    for x in [0.16f32, 0.36, 0.56] {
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
    const N: usize = 20;
    let ang = |i: usize| (i as f32 / N as f32) * std::f32::consts::PI;
    let ring = |i: usize, r: f32, x: f32| v(x, RR + r * ang(i).sin(), z0 + r * ang(i).cos());
    let w = pl(z0, &HW);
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
