//! The off-road truck: a lifted crew-cab pickup ("pickup") or the same truck with a hardtop over the
//! bed ("raid"). Built like the hatch in car.rs: authored once in reference space, warped to the
//! `CarDef` (x = metres from the centreline, y = metres above the road, z = metres behind the front axle).
use super::car::{ACCENT, BLACK, CARBON, DARK, Grid, PANE_FRONT_SIDE, PANE_REAR, PANE_REAR_SIDE, PANE_SCREEN, glass_pane, Kit, LIVERY_NUKE, LIVERY_TRUCK, M_BEACON, M_CABIN, M_COAT, Mat, PAINT, Ref, STEEL, warp_ref};
use super::geom::{M_HEAD, M_RIM, M_TAIL, M_TRIM, MeshBuilder};
use crate::car_def::{BodyStyle, CarDef};
use glam::{Quat, Vec3, vec3};

const TRUCK: Ref = Ref { width: 2.04, tire: 0.42, wheelbase: 3.20, nose: -1.10, tail: 4.42, height: 1.98, arch: 0.62, belt: 1.0 };
const WB: f32 = 3.20;
const RR: f32 = 0.42;
/// Radius of the wheel-arch cut, round the hub.
const ARCH: f32 = 0.60;
/// Underside of the upper body, just over the arches.
const SILL_TOP: f32 = 0.98;
const BELT: f32 = 1.30;
const ROOF: f32 = 1.95;
const NOSE: f32 = -1.10;
const TAIL: f32 = 4.42;
const COWL: f32 = 0.95;
const SCREEN_TOP: f32 = 1.55;
/// The pickup's cab ends here and the bed starts a little behind.
const CAB_BACK: f32 = 2.62;
const BED_FRONT: f32 = 2.68;
/// The raid truck's hardtop runs nearly to the tail.
const RAID_BACK: f32 = 4.34;

const PLASTIC: Mat = (M_TRIM, [0.020, 0.020, 0.022]);
const CHROME: Mat = (M_RIM, [0.62, 0.62, 0.64]);

fn raid(def: &CarDef) -> bool {
    def.body.style == BodyStyle::Raid
}
fn nuke(def: &CarDef) -> bool {
    def.body.style == BodyStyle::Nuke
}
fn warp(def: &CarDef) -> impl Fn(Vec3) -> Vec3 + '_ {
    warp_ref(def, &TRUCK)
}

/// Side profile of the upper body, bottom centre round the +x side to the top centre.
const TUB: [(f32, f32); 8] = [(0.0, SILL_TOP), (0.94, SILL_TOP), (0.975, 1.05), (0.975, 1.22), (0.94, BELT), (0.78, 1.335), (0.40, 1.355), (0.0, 1.36)];

/// Sweep a profile along z. `secs`: (z, x scale, y squash towards the profile's top) for each section.
fn loft(k: &mut Kit, prof: &[(f32, f32)], secs: &[(f32, f32, f32)], mats: &dyn Fn(usize) -> Mat) {
    let top = prof.iter().map(|p| p.1).fold(f32::MIN, f32::max);
    let at = |s: &(f32, f32, f32), p: (f32, f32)| vec3(p.0 * s.1, top - (top - p.1) * s.2, s.0);
    for w in secs.windows(2) {
        for j in 0..prof.len() - 1 {
            let (a, b) = (prof[j], prof[j + 1]);
            let n = vec3(b.1 - a.1, -(b.0 - a.0), 0.0);
            k.quad([at(&w[0], a), at(&w[0], b), at(&w[1], b), at(&w[1], a)], n, mats(j));
        }
    }
}

/// Flat cap over the end of a loft (fan from the profile's middle).
fn cap(k: &mut Kit, prof: &[(f32, f32)], s: (f32, f32, f32), facing: f32, m: Mat) {
    let top = prof.iter().map(|p| p.1).fold(f32::MIN, f32::max);
    let at = |p: (f32, f32)| vec3(p.0 * s.1, top - (top - p.1) * s.2, s.0);
    let my = prof.iter().map(|p| p.1).sum::<f32>() / prof.len() as f32;
    let c = vec3(0.0, top - (top - my) * s.2, s.0);
    for w in prof.windows(2) {
        let (a, b) = (at(w[0]), at(w[1]));
        let ok = (a - c).cross(b - c).z * facing > 0.0;
        if ok { k.tri(c, a, b, m) } else { k.tri(c, b, a, m) }
    }
}

/// The cab's cross-section rows: (height, half width).
const CAB_ROWS: [(f32, f32); 4] = [(BELT, 0.94), (1.36, 0.925), (1.88, 0.825), (ROOF, 0.79)];
/// Front edge of the cab at a height: the windscreen leans back.
fn cab_front(y: f32) -> f32 {
    COWL + (SCREEN_TOP - COWL) * ((y - BELT) / (ROOF - BELT)).clamp(0.0, 1.0)
}
fn cab_back(def: &CarDef, y: f32) -> f32 {
    if raid(def) { RAID_BACK - 0.28 * ((y - BELT) / (ROOF - BELT)).clamp(0.0, 1.0).powi(2) } else { CAB_BACK - 0.04 * ((y - BELT) / (ROOF - BELT)) }
}
/// Window columns along the cab side, as fractions front -> back (pillar, glass, pillar, ...).
fn cab_cols(def: &CarDef) -> Vec<f32> {
    if raid(def) { vec![0.0, 0.05, 0.25, 0.29, 0.47, 0.51, 0.86, 1.0] } else { vec![0.0, 0.08, 0.45, 0.53, 0.89, 1.0] }
}

struct Cab {
    side: Grid,
    roof: Grid,
    screen: Grid,
    back: Grid,
}

fn cab(def: &CarDef) -> Cab {
    let cols = cab_cols(def);
    let side = Grid {
        p: cols
            .iter()
            .map(|u| CAB_ROWS.iter().map(|&(y, x)| vec3(x, y, cab_front(y) + (cab_back(def, y) - cab_front(y)) * u)).collect())
            .collect(),
        core: |m| vec3(0.0, m.y - 0.2, m.z),
    };
    let fx = [0.0, 0.5, 0.86, 1.0];
    let crown = |x: f32, w: f32| 0.03 * (1.0 - (x / w).powi(2));
    let roof = Grid {
        p: fx.iter().map(|f| side.p.iter().map(|c| { let e = c[3]; vec3(e.x * f, e.y + crown(e.x * f, e.x), e.z) }).collect()).collect(),
        core: |m| m - Vec3::Y,
    };
    let first = &side.p[0];
    let screen = Grid {
        p: fx.iter().map(|f| first.iter().enumerate().map(|(r, e)| vec3(e.x * f, e.y + if r == 3 { crown(e.x * f, e.x) } else { 0.0 }, e.z)).collect()).collect(),
        core: |m| m + vec3(0.0, -1.0, 1.5),
    };
    let last = side.p.last().unwrap();
    let back = Grid {
        p: fx.iter().map(|f| last.iter().enumerate().map(|(r, e)| vec3(e.x * f, e.y + if r == 3 { crown(e.x * f, e.x) } else { 0.0 }, e.z)).collect()).collect(),
        core: |m| m - vec3(0.0, 0.3, 1.5),
    };
    Cab { side, roof, screen, back }
}

/// Outside of the truck without its glass.
pub fn build_body(def: &CarDef) -> MeshBuilder {
    let v = vec3;
    let raid = raid(def);
    let mut k = Kit::new(true);
    k.rp_shift = if nuke(def) { LIVERY_NUKE } else { LIVERY_TRUCK };
    let tub_mat = |j: usize| if j == 0 { DARK } else { PAINT };

    // ---- front clip: bonnet and wings, nose rounded off
    loft(&mut k, &TUB, &[(NOSE, 0.93, 0.80), (NOSE + 0.06, 0.985, 0.96), (NOSE + 0.14, 1.0, 1.0), (COWL, 1.0, 1.0)], &tub_mat);
    cap(&mut k, &TUB, (NOSE, 0.93, 0.80), -1.0, PAINT);
    cap(&mut k, &TUB, (COWL, 1.0, 1.0), 1.0, DARK);
    // power bulge down the bonnet
    k.hexa(
        [v(0.0, 1.355, -0.70), v(0.36, 1.35, -0.70), v(0.36, 1.355, 0.90), v(0.0, 1.36, 0.90)],
        [v(0.0, 1.40, -0.60), v(0.30, 1.39, -0.60), v(0.30, 1.40, 0.90), v(0.0, 1.405, 0.90)],
        PAINT,
    );
    // ---- body sides under the cab (and along the bed / hardtop), open on top
    let side_prof = &TUB[0..5];
    // the end of the open-topped sides, closed along the belt line
    let side_cap: Vec<(f32, f32)> = TUB[0..5].iter().copied().chain([(0.0, BELT)]).collect();
    let rear_end = if raid { TAIL } else { CAB_BACK };
    loft(&mut k, side_prof, &[(COWL, 1.0, 1.0), (rear_end, 1.0, 1.0)], &tub_mat);
    if raid {
        cap(&mut k, &side_cap, (TAIL, 1.0, 1.0), 1.0, PAINT);
        // deck between the body sides and the hardtop
        k.quad([v(0.0, BELT, RAID_BACK), v(0.94, BELT, RAID_BACK), v(0.94, BELT, TAIL), v(0.0, BELT, TAIL)], Vec3::Y, PAINT);
    } else {
        cap(&mut k, &side_cap, (CAB_BACK, 1.0, 1.0), 1.0, PAINT);
        bed(&mut k, nuke(def));
    }

    // ---- cab
    let c = cab(def);
    let cols = c.side.p.len() - 1;
    let glass_col = |col: usize| col % 2 == 1 && col < cols;
    c.side.emit(&mut k, &|col, r| match r {
        1 if glass_col(col) => None,
        1 => Some(BLACK),
        _ => Some(PAINT),
    });
    for col in (1..cols).step_by(2) {
        c.side.sink(&mut k, (col, col + 1), (1, 2), 0.014, None, BLACK);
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

    // ---- lower body: bumper, sills, rear, and the panels round each arch
    let (fa, ra) = (0.0, WB);
    k.hexa(
        [v(0.0, 0.62, NOSE + 0.04), v(0.94, 0.62, NOSE + 0.08), v(0.94, 0.62, fa - ARCH), v(0.0, 0.62, fa - ARCH)],
        [v(0.0, SILL_TOP, NOSE), v(0.94, SILL_TOP, NOSE + 0.05), v(0.94, SILL_TOP, fa - ARCH), v(0.0, SILL_TOP, fa - ARCH)],
        PAINT,
    );
    k.hexa(
        [v(0.70, 0.52, fa + ARCH), v(0.94, 0.52, fa + ARCH), v(0.94, 0.52, ra - ARCH), v(0.70, 0.52, ra - ARCH)],
        [v(0.70, SILL_TOP, fa + ARCH), v(0.975, SILL_TOP, fa + ARCH), v(0.975, SILL_TOP, ra - ARCH), v(0.70, SILL_TOP, ra - ARCH)],
        PAINT,
    );
    k.hexa(
        [v(0.0, 0.66, ra + ARCH), v(0.94, 0.66, ra + ARCH), v(0.94, 0.66, TAIL - 0.04), v(0.0, 0.66, TAIL - 0.04)],
        [v(0.0, SILL_TOP, ra + ARCH), v(0.975, SILL_TOP, ra + ARCH), v(0.975, SILL_TOP, TAIL), v(0.0, SILL_TOP, TAIL)],
        PAINT,
    );
    for z0 in [fa, ra] {
        arch(&mut k, z0);
    }
    // rock sliders and side steps
    k.tube(&[v(0.99, 0.56, fa + ARCH + 0.05), v(1.0, 0.56, ra - ARCH - 0.05)], 0.035, CARBON);
    for z in [fa + ARCH + 0.3, 1.6, ra - ARCH - 0.3] {
        k.tube(&[v(0.80, 0.56, z), v(0.99, 0.56, z)], 0.025, CARBON);
    }

    // ---- frame, skid plates, suspension in the arches
    k.hexa(
        [v(0.36, 0.48, NOSE + 0.25), v(0.50, 0.48, NOSE + 0.25), v(0.50, 0.48, TAIL - 0.25), v(0.36, 0.48, TAIL - 0.25)],
        [v(0.36, 0.64, NOSE + 0.25), v(0.50, 0.64, NOSE + 0.25), v(0.50, 0.64, TAIL - 0.25), v(0.36, 0.64, TAIL - 0.25)],
        CARBON,
    );
    k.hexa(
        [v(0.0, 0.44, NOSE + 0.02), v(0.55, 0.44, NOSE + 0.04), v(0.55, 0.40, 0.4), v(0.0, 0.40, 0.4)],
        [v(0.0, 0.47, NOSE - 0.01), v(0.55, 0.47, NOSE + 0.01), v(0.55, 0.43, 0.4), v(0.0, 0.43, 0.4)],
        (M_RIM, [0.30, 0.30, 0.31]),
    );
    for z0 in [fa, ra] {
        // coil-over with a remote reservoir, and a trailing arm
        k.cyl(v(0.62, 0.50, z0 + 0.10), v(0.70, 1.02, z0 + 0.12), [0.05, 0.05], 10, 3, false, (M_COAT, [0.62, 0.30, 0.02]));
        k.cyl(v(0.62, 0.54, z0 + 0.10), v(0.69, 0.98, z0 + 0.12), [0.075, 0.075], 10, 0, false, (M_COAT, [0.03, 0.03, 0.035]));
        k.cyl(v(0.56, 0.86, z0 + 0.20), v(0.56, 1.02, z0 + 0.22), [0.035, 0.035], 8, 3, false, STEEL);
        k.tube(&[v(0.50, 0.40, z0), v(0.40, 0.46, z0 + 0.75)], 0.035, CARBON);
    }

    // ---- nose: grille, lamps, bumper
    let fz = NOSE - 0.005;
    k.hexa(
        [v(0.0, 0.95, fz), v(0.52, 0.95, fz), v(0.52, 1.26, fz), v(0.0, 1.26, fz)],
        [v(0.0, 0.95, fz + 0.03), v(0.52, 0.95, fz + 0.03), v(0.52, 1.26, fz + 0.03), v(0.0, 1.26, fz + 0.03)],
        DARK,
    );
    for i in 0..4 {
        let y = 0.99 + i as f32 * 0.075;
        k.bx(v(0.26, y, fz - 0.012), v(0.26, 0.012, 0.012), Quat::IDENTITY, CARBON);
    }
    k.bx(v(0.26, 1.27, fz - 0.01), v(0.27, 0.014, 0.016), Quat::IDENTITY, CHROME);
    // headlamps: a dark housing, two round lamps, a running-light strip under them
    k.bx(v(0.73, 1.15, NOSE + 0.035), v(0.19, 0.085, 0.05), Quat::IDENTITY, (M_TRIM, [0.02, 0.022, 0.026]));
    for x in [0.63f32, 0.83] {
        let p = v(x, 1.165, NOSE - 0.016);
        k.cyl(p, p - Vec3::Z * 0.018, [0.068, 0.062], 12, 0, false, CHROME);
        k.cyl(p, p - Vec3::Z * 0.022, [0.058, 0.05], 12, 2, false, (M_HEAD, [1.0, 0.0, 0.0]));
    }
    k.bx(v(0.73, 1.055, NOSE - 0.012), v(0.17, 0.01, 0.01), Quat::IDENTITY, (M_HEAD, [0.0; 3]));
    // steel bumper with a winch fairlead, tow hooks and fog lamps
    k.hexa(
        [v(0.0, 0.58, NOSE - 0.12), v(0.96, 0.58, NOSE - 0.06), v(0.96, 0.58, NOSE + 0.10), v(0.0, 0.58, NOSE + 0.10)],
        [v(0.0, 0.86, NOSE - 0.14), v(0.96, 0.86, NOSE - 0.08), v(0.96, 0.86, NOSE + 0.10), v(0.0, 0.86, NOSE + 0.10)],
        PLASTIC,
    );
    k.bx(v(0.0, 0.76, NOSE - 0.15), v(0.12, 0.04, 0.02), Quat::IDENTITY, STEEL);
    for x in [0.55f32] {
        k.bx(v(x, 0.64, NOSE - 0.15), v(0.025, 0.05, 0.03), Quat::IDENTITY, ACCENT);
        let p = v(0.80, 0.72, NOSE - 0.12);
        k.cyl(p, p - Vec3::Z * 0.03, [0.055, 0.05], 12, 0, false, CHROME);
        k.cyl(p, p - Vec3::Z * 0.034, [0.046, 0.04], 12, 2, false, (M_HEAD, [1.0, 0.0, 0.0]));
    }
    // ---- mirrors, handles, fuel door
    k.hexa(
        [v(0.93, 1.44, 1.10), v(1.14, 1.45, 1.12), v(1.14, 1.45, 1.18), v(0.93, 1.44, 1.17)],
        [v(0.93, 1.47, 1.10), v(1.14, 1.48, 1.12), v(1.14, 1.48, 1.18), v(0.93, 1.47, 1.17)],
        PLASTIC,
    );
    k.hexa(
        [v(1.06, 1.42, 1.10), v(1.20, 1.42, 1.10), v(1.20, 1.42, 1.17), v(1.06, 1.42, 1.17)],
        [v(1.06, 1.64, 1.12), v(1.20, 1.64, 1.12), v(1.20, 1.64, 1.17), v(1.06, 1.64, 1.17)],
        PLASTIC,
    );
    k.quad([v(1.065, 1.43, 1.172), v(1.195, 1.43, 1.172), v(1.195, 1.63, 1.172), v(1.065, 1.63, 1.172)], Vec3::Z, (M_RIM, [0.16, 0.17, 0.19]));
    let cols = cab_cols(def);
    let zat = |u: f32| cab_front(BELT) + (cab_back(def, BELT) - cab_front(BELT)) * u;
    for u in [cols[2] - 0.08, cols[4] - 0.08] {
        k.bx(v(0.955, 1.24, zat(u)), v(0.02, 0.016, 0.07), Quat::IDENTITY, PLASTIC);
    }

    // ---- roof: light bar on a rack (lit at night), aerial
    let ry = ROOF + 0.03;
    for z in [cab_front(ROOF) + 0.18, cab_front(ROOF) + 0.75] {
        k.tube(&[v(0.70, ry - 0.02, z), v(0.70, ry + 0.10, z), v(0.0, ry + 0.10, z)], 0.018, BLACK);
    }
    k.tube(&[v(0.70, ry + 0.10, cab_front(ROOF) + 0.18), v(0.70, ry + 0.10, cab_front(ROOF) + 0.75)], 0.018, BLACK);
    let bz = cab_front(ROOF) + 0.14;
    k.hexa(
        [v(0.0, ry + 0.11, bz - 0.06), v(0.72, ry + 0.11, bz - 0.06), v(0.72, ry + 0.11, bz + 0.08), v(0.0, ry + 0.11, bz + 0.08)],
        [v(0.0, ry + 0.24, bz - 0.06), v(0.72, ry + 0.24, bz - 0.06), v(0.72, ry + 0.24, bz + 0.08), v(0.0, ry + 0.24, bz + 0.08)],
        BLACK,
    );
    for i in 0..4 {
        let x = 0.09 + i as f32 * 0.18;
        let p = v(x, ry + 0.175, bz - 0.062);
        k.cyl(p, p - Vec3::Z * 0.012, [0.058, 0.052], 12, 0, false, CHROME);
        k.cyl(p, p - Vec3::Z * 0.016, [0.05, 0.042], 12, 2, false, (M_HEAD, [1.0, 1.0, 0.0]));
    }

    // ---- tail: lamps on the corners, bumper, plate, exhaust
    let tz = TAIL + 0.004;
    for (y0, y1, kind) in [(1.10f32, 1.28f32, 1.0f32), (1.03, 1.10, 2.0)] {
        k.hexa(
            [v(0.80, y0, tz), v(0.955, y0, tz), v(0.955, y1, tz), v(0.80, y1, tz)],
            [v(0.80, y0, tz - 0.02), v(0.955, y0, tz - 0.02), v(0.955, y1, tz - 0.02), v(0.80, y1, tz - 0.02)],
            (M_TAIL, [kind, 0.0, 0.0]),
        );
    }
    k.hexa(
        [v(0.0, 0.60, TAIL - 0.08), v(0.98, 0.60, TAIL - 0.08), v(0.98, 0.60, TAIL + 0.10), v(0.0, 0.60, TAIL + 0.10)],
        [v(0.0, 0.80, TAIL - 0.08), v(0.98, 0.80, TAIL - 0.08), v(0.98, 0.80, TAIL + 0.12), v(0.0, 0.80, TAIL + 0.12)],
        PLASTIC,
    );
    k.bx(v(0.30, 0.66, TAIL + 0.13), v(0.025, 0.05, 0.03), Quat::IDENTITY, ACCENT);
    // third brake lamp over the back glass
    let by = ROOF - 0.03;
    let bz = cab_back(def, ROOF) + 0.006;
    k.hexa(
        [v(0.0, by - 0.02, bz), v(0.18, by - 0.02, bz), v(0.18, by + 0.01, bz), v(0.0, by + 0.01, bz)],
        [v(0.0, by - 0.02, bz + 0.012), v(0.18, by - 0.02, bz + 0.012), v(0.18, by + 0.01, bz + 0.012), v(0.0, by + 0.01, bz + 0.012)],
        (M_TAIL, [1.0, 0.0, 0.0]),
    );

    // ---- one-sided: plate, exhaust, snorkel, aerial
    k.mirror = false;
    let pz = TAIL + 0.125;
    k.text([v(-0.20, 0.64, pz), v(0.20, 0.64, pz), v(0.20, 0.74, pz), v(-0.20, 0.74, pz)], 2.0);
    for x in [0.62f32, 0.70] {
        let p = v(x, 0.56, TAIL - 0.3);
        k.cyl(p, p + Vec3::Z * 0.42, [0.04, 0.042], 10, 0, false, STEEL);
        k.cyl(p + Vec3::Z * 0.05, p + Vec3::Z * 0.42, [0.034, 0.036], 10, 0, true, DARK);
    }
    // snorkel up the right A-pillar
    let a = |y: f32| v(0.99, y, cab_front(y) + 0.04);
    k.tube(&[v(0.99, 1.05, 0.70), v(1.0, 1.30, 0.85), a(1.40), a(1.85), a(2.0) + v(0.0, 0.05, 0.0)], 0.055, BLACK);
    let t = a(2.0) + v(0.0, 0.05, 0.0);
    k.bx(t + v(0.0, 0.04, -0.06), v(0.065, 0.06, 0.10), Quat::IDENTITY, BLACK);
    k.cyl(v(-0.65, ROOF + 0.02, 2.0), v(-0.65, ROOF + 0.70, 2.15), [0.006, 0.003], 5, 0, false, BLACK);
    k.finish(&warp(def), 26.0)
}

/// One wheel arch on the right: side panels down to the opening, a plastic flare, a dark well.
fn arch(k: &mut Kit, z0: f32) {
    let v = vec3;
    const N: usize = 18;
    let ang = |i: usize| (i as f32 / N as f32) * std::f32::consts::PI;
    let ring = |i: usize, r: f32, x: f32| v(x, RR + r * ang(i).sin(), z0 + r * ang(i).cos());
    for i in 0..N {
        // side panel between the opening and the sill line
        let (a, b) = (ring(i, ARCH, 0.975), ring(i + 1, ARCH, 0.975));
        let (ta, tb) = (v(0.975, SILL_TOP.max(a.y), a.z), v(0.975, SILL_TOP.max(b.y), b.z));
        k.quad([a, b, tb, ta], Vec3::X, PAINT);
        // flare: inner lip, front face, back onto the body
        let rs = [(ARCH - 0.01, 0.90), (ARCH - 0.01, 1.03), (ARCH + 0.10, 1.03), (ARCH + 0.13, 0.975)];
        let hints = [-(a - v(0.9, RR, z0)), Vec3::X, Vec3::X + (a - v(1.0, RR, z0))];
        for w in 0..3 {
            k.quad([ring(i, rs[w].0, rs[w].1), ring(i + 1, rs[w].0, rs[w].1), ring(i + 1, rs[w + 1].0, rs[w + 1].1), ring(i, rs[w + 1].0, rs[w + 1].1)], hints[w], PLASTIC);
        }
    }
    let c = v(0.5, RR, z0);
    k.cyl(c, c + Vec3::X * 0.45, [ARCH + 0.02, ARCH + 0.02], 20, 0, true, DARK);
    for i in 0..20 {
        let t = |i: usize| {
            let a = i as f32 / 20.0 * std::f32::consts::TAU;
            c + v(0.0, a.sin(), a.cos()) * (ARCH + 0.04)
        };
        k.quad([c, t(i), t(i + 1), c], Vec3::X, DARK);
    }
}

/// The pickup's open bed: walls with a rail, a liner, a tailgate, a sports bar and the spare wheel.
fn bed(k: &mut Kit, warhead: bool) {
    let v = vec3;
    let liner = (M_TRIM, [0.018, 0.018, 0.02]);
    let floor = 1.02;
    let xi = 0.86;
    // outside walls (the body sides continue past the cab), inner faces and the top rail
    loft(k, &TUB[0..5], &[(BED_FRONT, 1.0, 1.0), (TAIL, 1.0, 1.0)], &|j| if j == 0 { DARK } else { PAINT });
    k.quad([v(xi, floor, BED_FRONT), v(xi, floor, TAIL - 0.06), v(xi, BELT, TAIL - 0.06), v(xi, BELT, BED_FRONT)], -Vec3::X, liner);
    k.quad([v(xi, BELT, BED_FRONT), v(xi, BELT, TAIL), v(0.94, BELT, TAIL), v(0.94, BELT, BED_FRONT)], Vec3::Y, PLASTIC);
    k.quad([v(0.0, floor, BED_FRONT), v(xi, floor, BED_FRONT), v(xi, floor, TAIL - 0.06), v(0.0, floor, TAIL - 0.06)], Vec3::Y, liner);
    // ribs in the liner
    for i in 0..5 {
        let x = 0.12 + i as f32 * 0.17;
        k.bx(v(x, floor + 0.01, (BED_FRONT + TAIL) * 0.5), v(0.025, 0.012, (TAIL - BED_FRONT) * 0.46), Quat::IDENTITY, liner);
    }
    // front wall
    k.hexa(
        [v(0.0, floor, BED_FRONT), v(0.94, floor, BED_FRONT), v(0.94, BELT, BED_FRONT), v(0.0, BELT, BED_FRONT)],
        [v(0.0, floor, BED_FRONT + 0.04), v(xi, floor, BED_FRONT + 0.04), v(xi, BELT, BED_FRONT + 0.04), v(0.0, BELT, BED_FRONT + 0.04)],
        PAINT,
    );
    // the gap between cab and bed shows dark
    k.quad([v(0.0, SILL_TOP, CAB_BACK), v(0.94, SILL_TOP, CAB_BACK), v(0.94, SILL_TOP, BED_FRONT), v(0.0, SILL_TOP, BED_FRONT)], -Vec3::Y, DARK);
    // tailgate
    k.hexa(
        [v(0.0, floor - 0.02, TAIL - 0.06), v(xi, floor - 0.02, TAIL - 0.06), v(xi, BELT - 0.01, TAIL - 0.06), v(0.0, BELT - 0.01, TAIL - 0.06)],
        [v(0.0, floor - 0.02, TAIL), v(xi, floor - 0.02, TAIL), v(xi, BELT - 0.01, TAIL), v(0.0, BELT - 0.01, TAIL)],
        PAINT,
    );
    k.bx(v(0.0, 1.22, TAIL + 0.004), v(0.10, 0.02, 0.006), Quat::IDENTITY, PLASTIC);
    if warhead {
        self::warhead(k, floor);
        return;
    }
    // sports bar with a pair of grab handles
    let bar = (M_COAT, [0.03, 0.03, 0.033]);
    let (z0, z1) = (BED_FRONT + 0.14, BED_FRONT + 0.55);
    k.tube(&[v(0.88, BELT, z1), v(0.86, 1.80, z0 + 0.06), v(0.72, 1.86, z0), v(0.0, 1.86, z0)], 0.04, bar);
    k.tube(&[v(0.88, BELT, z0), v(0.86, 1.80, z0 + 0.06)], 0.04, bar);
    k.tube(&[v(0.86, 1.52, z0 + 0.03), v(0.0, 1.52, z0 + 0.03)], 0.03, bar);
    // spare wheel standing in the bed, strapped to the bar
    let c = v(0.0, floor + 0.43, z0 + 0.30);
    let tyre = (M_TRIM, [0.016, 0.016, 0.017]);
    k.mirror = false;
    k.cyl(c - Vec3::Z * 0.14, c + Vec3::Z * 0.14, [0.42, 0.42], 22, 0, false, tyre);
    for (z, s) in [(-0.14f32, -1.0f32), (0.14, 1.0)] {
        k.cyl(c + Vec3::Z * z, c + Vec3::Z * (z + s * 0.02), [0.42, 0.30], 22, 0, false, tyre);
        k.cyl(c + Vec3::Z * (z + s * 0.02), c + Vec3::Z * (z - s * 0.01), [0.30, 0.22], 16, 2, false, STEEL);
    }
    k.bx(c + v(0.0, 0.0, -0.17), v(0.03, 0.30, 0.008), Quat::IDENTITY, ACCENT);
    k.mirror = true;
}

/// The Doomsday's payload: a fat, finned warhead lying nose-back in the bed on two cradles, strapped
/// down, with an arming panel and a red lamp that blinks (faster and faster once it is armed).
fn warhead(k: &mut Kit, floor: f32) {
    let v = vec3;
    let shell = (M_COAT, [0.26, 0.28, 0.22]);
    let band = (M_COAT, [0.80, 0.52, 0.010]);
    let red = (M_COAT, [0.55, 0.035, 0.02]);
    let fin = (M_COAT, [0.075, 0.085, 0.045]);
    let strap = (M_TRIM, [0.014, 0.014, 0.016]);
    let wood = (M_CABIN, [0.16, 0.085, 0.035]);
    let r = 0.33;
    let y = floor + 0.04 + r + 0.07;
    let a = |z: f32| v(0.0, y, z);
    k.mirror = false;
    // tail cone, body, nose: the nose points out over the tailgate
    let prof: [(f32, f32, Mat); 9] = [
        (BED_FRONT + 0.16, 0.12, shell),
        (BED_FRONT + 0.48, 0.29, shell),
        (BED_FRONT + 0.56, r, shell),
        (BED_FRONT + 0.62, r, red),
        (BED_FRONT + 1.18, r, shell),
        (BED_FRONT + 1.30, r, band),
        (TAIL - 0.12, r * 0.86, band),
        (TAIL + 0.02, r * 0.55, shell),
        (TAIL + 0.10, r * 0.14, shell),
    ];
    for w in prof.windows(2) {
        k.cyl(a(w[0].0), a(w[1].0), [w[0].1, w[1].1], 24, 0, false, w[1].2);
    }
    k.cyl(a(TAIL + 0.10), a(TAIL + 0.125), [r * 0.14, 0.0], 12, 0, false, shell);
    k.cyl(a(BED_FRONT + 0.16), a(BED_FRONT + 0.14), [0.12, 0.0], 12, 0, false, fin);
    // four fins in an X, and the ring that braces their tips
    for i in 0..4 {
        let ang = std::f32::consts::FRAC_PI_4 + i as f32 * std::f32::consts::FRAC_PI_2;
        let d = v(ang.cos(), ang.sin(), 0.0);
        let q = Quat::from_rotation_z(ang);
        k.bx(a(BED_FRONT + 0.32) + d * 0.27, v(0.16, 0.012, 0.15), q, fin);
    }
    k.cyl(a(BED_FRONT + 0.20), a(BED_FRONT + 0.44), [0.43, 0.43], 24, 0, false, fin);
    k.cyl(a(BED_FRONT + 0.44), a(BED_FRONT + 0.20), [0.40, 0.40], 24, 0, true, fin);
    // cradles and ratchet straps
    for z in [BED_FRONT + 0.75, BED_FRONT + 1.48] {
        k.bx(v(0.0, floor + 0.10, z), v(0.40, 0.07, 0.07), Quat::IDENTITY, wood);
        k.cyl(a(z - 0.025), a(z + 0.025), [r + 0.012, r + 0.012], 24, 0, false, strap);
        for sx in [-1.0f32, 1.0] {
            k.tube(&[v(sx * 0.30, y - 0.12, z), v(sx * 0.80, floor + 0.02, z)], 0.018, strap);
        }
    }
    // arming panel on top, with a status lamp, and the stencilled stripe codes
    k.bx(a(BED_FRONT + 0.92) + v(0.0, r + 0.01, 0.0), v(0.11, 0.025, 0.09), Quat::IDENTITY, (M_TRIM, [0.03, 0.03, 0.035]));
    k.cyl(a(BED_FRONT + 0.92) + v(0.06, r + 0.035, 0.0), a(BED_FRONT + 0.92) + v(0.06, r + 0.07, 0.0), [0.022, 0.016], 10, 2, false, (M_BEACON, [3.0, 0.06, 0.02]));
    for i in 0..3 {
        let x = -0.05 + i as f32 * 0.035 - 0.03;
        k.bx(a(BED_FRONT + 0.92) + v(x, r + 0.04, -0.03), v(0.008, 0.01, 0.008), Quat::IDENTITY, (M_COAT, [0.5, 0.5, 0.45]));
    }
    // a rotating beacon on the cab roof, so everyone knows what is coming
    let ry = ROOF + 0.03;
    let bz = cab_front(ROOF) + 0.55;
    k.cyl(v(0.0, ry, bz), v(0.0, ry + 0.05, bz), [0.10, 0.10], 16, 3, false, (M_TRIM, [0.02, 0.02, 0.022]));
    k.cyl(v(0.0, ry + 0.05, bz), v(0.0, ry + 0.17, bz), [0.085, 0.075], 16, 0, false, (M_BEACON, [2.6, 0.05, 0.015]));
    k.cyl(v(0.0, ry + 0.17, bz), v(0.0, ry + 0.20, bz), [0.075, 0.03], 16, 2, false, (M_BEACON, [2.6, 0.05, 0.015]));
    k.mirror = true;
}

/// All the glass.
pub fn build_glass(def: &CarDef) -> MeshBuilder {
    let c = cab(def);
    let mut k = Kit::new(true);
    let cols = c.side.p.len() - 1;
    let mut shift = |g: &Grid, cs: &[usize], d: f32, kind: &dyn Fn(usize) -> f32| {
        for &col in cs {
            let q = g.cell(col, 1);
            let n = g.out(&q);
            glass_pane(&mut k, q.map(|p| p - n * d), n, kind(col));
        }
    };
    let side: Vec<usize> = (1..cols).step_by(2).collect();
    shift(&c.side, &side, 0.014, &|col| if col == 1 { PANE_FRONT_SIDE } else { PANE_REAR_SIDE });
    shift(&c.screen, &[0, 1], 0.008, &|_| PANE_SCREEN);
    shift(&c.back, &[0, 1], 0.010, &|_| PANE_REAR);
    k.finish(&warp(def), 40.0)
}

/// The cab inside. `lite`: only what shows through the windows from outside.
pub fn build_interior(def: &CarDef, lite: bool) -> MeshBuilder {
    let v = vec3;
    let c = cab(def);
    let mut k = Kit::new(true);
    let lining = (M_CABIN, [0.07, 0.068, 0.065]);
    let dash = (M_CABIN, [0.028, 0.028, 0.030]);
    let cloth = (M_CABIN, [0.05, 0.045, 0.04]);
    let cols = c.side.p.len() - 1;
    let glass_col = |col: usize| col % 2 == 1 && col < cols;
    c.side.emit_inside(&mut k, &|col, r| if r == 1 && glass_col(col) { None } else { Some(lining) });
    c.roof.emit_inside(&mut k, &|_, _| Some((M_CABIN, [0.11, 0.105, 0.10])));
    c.screen.emit_inside(&mut k, &|col, r| if r == 1 && col < 2 { None } else { Some(lining) });
    c.back.emit_inside(&mut k, &|col, r| if r == 1 && col < 2 { None } else { Some(lining) });
    let back = cab_back(def, BELT);
    // floor and the insides of the doors down to it
    let fl = 1.0;
    k.quad([v(0.0, fl, COWL), v(0.93, fl, COWL), v(0.93, fl, back), v(0.0, fl, back)], Vec3::Y, (M_CABIN, [0.02, 0.02, 0.021]));
    k.quad([v(0.93, fl, COWL), v(0.93, fl, back), v(0.93, BELT, back), v(0.93, BELT, COWL)], -Vec3::X, lining);
    // dashboard: a deep shelf under the screen
    k.hexa(
        [v(0.0, 1.10, COWL), v(0.93, 1.10, COWL), v(0.93, 1.28, COWL + 0.42), v(0.0, 1.28, COWL + 0.42)],
        [v(0.0, 1.40, COWL), v(0.93, 1.40, COWL), v(0.93, 1.46, COWL + 0.36), v(0.0, 1.46, COWL + 0.36)],
        dash,
    );
    // seats: two buckets in front, a bench behind (the raid truck carries a cargo floor instead)
    let seat = |k: &mut Kit, x: f32, z: f32, m: Mat| {
        k.hexa(
            [v(x - 0.24, 1.04, z - 0.26), v(x + 0.24, 1.04, z - 0.26), v(x + 0.24, 1.04, z + 0.22), v(x - 0.24, 1.04, z + 0.22)],
            [v(x - 0.24, 1.18, z - 0.28), v(x + 0.24, 1.18, z - 0.28), v(x + 0.24, 1.15, z + 0.22), v(x - 0.24, 1.15, z + 0.22)],
            m,
        );
        k.hexa(
            [v(x - 0.24, 1.15, z + 0.16), v(x + 0.24, 1.15, z + 0.16), v(x + 0.24, 1.15, z + 0.27), v(x - 0.24, 1.15, z + 0.27)],
            [v(x - 0.21, 1.78, z + 0.32), v(x + 0.21, 1.78, z + 0.32), v(x + 0.21, 1.78, z + 0.42), v(x - 0.21, 1.78, z + 0.42)],
            m,
        );
    };
    seat(&mut k, 0.45, 1.85, cloth);
    if !raid(def) {
        k.hexa(
            [v(0.0, 1.04, 2.22), v(0.88, 1.04, 2.22), v(0.88, 1.04, 2.52), v(0.0, 1.04, 2.52)],
            [v(0.0, 1.18, 2.20), v(0.88, 1.18, 2.20), v(0.88, 1.16, 2.52), v(0.0, 1.16, 2.52)],
            cloth,
        );
    } else {
        k.quad([v(0.0, 1.06, 2.4), v(0.92, 1.06, 2.4), v(0.92, 1.06, RAID_BACK), v(0.0, 1.06, RAID_BACK)], Vec3::Y, (M_CABIN, [0.02, 0.02, 0.022]));
    }
    if lite {
        return k.finish(&warp(def), 30.0);
    }
    let alu = (M_RIM, [0.30, 0.30, 0.31]);
    let orange = (M_CABIN, [0.45, 0.09, 0.008]);
    // door cards with pulls and pockets
    for (z0, z1) in [(1.05f32, 1.90f32), (1.98, 2.55)] {
        if raid(def) && z0 > 1.5 {
            continue;
        }
        k.hexa(
            [v(0.92, 1.24, z0), v(0.92, 1.24, z1), v(0.92, 1.28, z1), v(0.92, 1.28, z0)],
            [v(0.84, 1.24, z0), v(0.84, 1.24, z1), v(0.84, 1.28, z1), v(0.84, 1.28, z0)],
            dash,
        );
        k.bx(v(0.90, 1.12, 0.5 * (z0 + z1)), v(0.02, 0.06, (z1 - z0) * 0.35), Quat::IDENTITY, dash);
        k.bx(v(0.915, 1.34, z0 + 0.15), v(0.008, 0.02, 0.06), Quat::IDENTITY, alu);
    }
    // grab handles on the A-pillars, sun visors
    k.tube(&[v(0.82, 1.62, cab_front(1.62) + 0.06), v(0.80, 1.78, cab_front(1.78) + 0.06)], 0.014, dash);
    k.bx(v(0.42, ROOF - 0.02, cab_front(ROOF) + 0.14), v(0.26, 0.008, 0.09), Quat::IDENTITY, (M_CABIN, [0.11, 0.105, 0.10]));
    // roll cage for the raid truck
    if raid(def) {
        let cage = (M_CABIN, [0.20, 0.20, 0.205]);
        let hz = 2.20;
        k.tube(&[v(0.88, fl, hz), v(0.86, 1.72, hz), v(0.68, 1.90, hz), v(0.0, 1.91, hz)], 0.025, cage);
        k.tube(&[v(0.88, fl + 0.1, COWL + 0.15), v(0.86, 1.30, COWL + 0.2), v(0.70, 1.88, cab_front(1.88) + 0.06), v(0.68, 1.90, hz)], 0.022, cage);
        k.tube(&[v(0.68, 1.90, hz), v(0.62, 1.40, RAID_BACK - 0.3)], 0.022, cage);
        k.tube(&[v(0.88, 1.35, hz), v(0.88, 1.35, COWL + 0.25)], 0.02, cage);
    }
    // ---- one-sided: the driver sits on the left
    k.mirror = false;
    seat(&mut k, -0.45, 1.85, cloth);
    if raid(def) {
        // harness on the driver's seat
        for x in [-0.52f32, -0.38] {
            k.tube(&[v(x, 1.16, 1.70), v(x, 1.76, 2.18)], 0.018, orange);
        }
    }
    let dx = -0.45;
    // instrument binnacle with two dials and a warning strip
    k.hexa(
        [v(dx - 0.20, 1.40, COWL + 0.30), v(dx + 0.20, 1.40, COWL + 0.30), v(dx + 0.20, 1.40, COWL + 0.46), v(dx - 0.20, 1.40, COWL + 0.46)],
        [v(dx - 0.18, 1.52, COWL + 0.28), v(dx + 0.18, 1.52, COWL + 0.28), v(dx + 0.18, 1.50, COWL + 0.42), v(dx - 0.18, 1.50, COWL + 0.42)],
        dash,
    );
    for x in [-0.085f32, 0.085] {
        let c = v(dx + x, 1.445, COWL + 0.445);
        k.cyl(c, c + v(0.0, 0.01, 0.006), [0.062, 0.058], 18, 2, false, (M_CABIN, [0.006, 0.006, 0.007]));
        k.cyl(c + v(0.0, 0.004, 0.003), c + v(0.0, 0.012, 0.007), [0.064, 0.064], 18, 0, true, alu);
        k.bx(c + v(0.02, 0.018, 0.009), v(0.035, 0.002, 0.001), Quat::from_rotation_z(0.5), (M_CABIN, [0.8, 0.18, 0.02]));
    }
    for i in 0..6 {
        let c = [[0.1, 0.6, 0.2], [0.8, 0.5, 0.05], [0.8, 0.06, 0.03], [0.05, 0.3, 0.6], [0.5, 0.5, 0.5], [0.1, 0.6, 0.2]][i];
        k.bx(v(dx - 0.075 + i as f32 * 0.03, 1.505, COWL + 0.43), v(0.009, 0.005, 0.002), Quat::IDENTITY, (M_CABIN, c));
    }
    k.cyl(v(dx, 1.30, COWL + 0.40), v(dx, 1.42, COWL + 0.55), [0.04, 0.034], 8, 0, false, dash);
    // centre console: screen, transfer-case lever, gear lever, a GPS for the raid
    k.hexa(
        [v(-0.15, fl, COWL + 0.35), v(0.15, fl, COWL + 0.35), v(0.15, fl, 2.05), v(-0.15, fl, 2.05)],
        [v(-0.13, 1.40, COWL + 0.40), v(0.13, 1.40, COWL + 0.40), v(0.12, 1.22, 2.05), v(-0.12, 1.22, 2.05)],
        dash,
    );
    k.bx(v(0.0, 1.44, COWL + 0.40), v(0.12, 0.07, 0.008), Quat::from_rotation_x(-0.3), (M_CABIN, [0.01, 0.03, 0.05]));
    k.tube(&[v(-0.04, 1.26, 1.70), v(-0.05, 1.42, 1.64)], 0.012, alu);
    k.cyl(v(-0.05, 1.42, 1.64), v(-0.05, 1.47, 1.63), [0.026, 0.022], 10, 2, false, dash);
    k.tube(&[v(0.05, 1.25, 1.78), v(0.06, 1.36, 1.74)], 0.01, alu);
    k.cyl(v(0.06, 1.36, 1.74), v(0.06, 1.40, 1.73), [0.02, 0.018], 8, 2, false, orange);
    if raid(def) {
        k.bx(v(0.30, 1.58, COWL + 0.40), v(0.11, 0.08, 0.012), Quat::from_rotation_x(-0.35), (M_CABIN, [0.01, 0.05, 0.03]));
        k.bx(v(0.30, 1.58, COWL + 0.385), v(0.125, 0.095, 0.01), Quat::from_rotation_x(-0.35), dash);
    }
    // rear-view mirror, pedals
    k.tube(&[v(0.0, ROOF - 0.01, cab_front(1.9) + 0.06), v(0.0, 1.84, cab_front(1.84) + 0.10)], 0.008, dash);
    k.bx(v(0.0, 1.82, cab_front(1.82) + 0.11), v(0.13, 0.035, 0.012), Quat::IDENTITY, dash);
    for (x, w) in [(-0.56f32, 0.03f32), (-0.45, 0.045), (-0.33, 0.06)] {
        k.bx(v(x, 1.10, COWL + 0.15), v(w, 0.05, 0.006), Quat::from_rotation_x(0.45), alu);
    }
    k.finish(&warp(def), 30.0)
}

pub fn steering_wheel_mount(def: &CarDef) -> (Vec3, f32) {
    (warp(def)(vec3(-0.45, 1.42, COWL + 0.62)), 0.55)
}

pub fn driver_eye(def: &CarDef) -> Vec3 {
    warp(def)(vec3(-0.45, 1.70, 2.0))
}

pub fn hood_eye(def: &CarDef) -> Vec3 {
    warp(def)(vec3(0.0, 1.52, 0.55))
}

pub fn flap_hinges(def: &CarDef) -> Vec<super::car::Flap> {
    let wp = warp(def);
    let w = 0.34 * def.body.size[0] / TRUCK.width;
    [(-1.0f32, 0.0f32), (1.0, 0.0), (-1.0, WB), (1.0, WB)]
        .iter()
        .map(|&(sx, z0)| {
            let top = wp(vec3(0.80 * sx, 0.92, z0 + ARCH + 0.06));
            let bot = wp(vec3(0.80 * sx, 0.20, z0 + ARCH + 0.06));
            super::car::Flap { hinge: top, len: top.y - bot.y, width: w }
        })
        .collect()
}
