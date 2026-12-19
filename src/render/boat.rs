//! The speedboat ("boat"): an open-top planing hull with a windscreen, two seats, a console and an
//! outboard on the transom. Authored directly in body space (origin at the centre of mass, the bow
//! towards -z), 6 m long, with the keel 0.55 m under the centre of mass.
use super::car::{BLACK, CARBON, DARK, GLASS, Kit, M_CABIN, M_COAT, Mat, STEEL, WHITE};
use super::geom::MeshBuilder;
use crate::car_def::CarDef;
use glam::{Quat, Vec3, vec3};

/// z, half width at the gunwale, half width at the chine, keel y, gunwale y
const SECTIONS: [(f32, f32, f32, f32, f32); 8] = [
    (-3.00, 0.00, 0.00, -0.12, 0.55),
    (-2.60, 0.34, 0.14, -0.34, 0.46),
    (-1.90, 0.78, 0.40, -0.52, 0.38),
    (-0.80, 1.06, 0.66, -0.56, 0.32),
    (0.60, 1.14, 0.78, -0.56, 0.30),
    (1.80, 1.14, 0.80, -0.54, 0.30),
    (2.70, 1.10, 0.80, -0.50, 0.30),
    (3.00, 1.08, 0.80, -0.48, 0.30),
];
const WALL: f32 = 0.07;
const SOLE: f32 = -0.30;

fn hull_mat(def: &CarDef) -> Mat {
    (M_COAT, def.body.color)
}

pub fn build_body(def: &CarDef) -> MeshBuilder {
    let v = vec3;
    let hull = hull_mat(def);
    let mut k = Kit::new(true);
    let at = |i: usize| SECTIONS[i];
    for i in 0..SECTIONS.len() - 1 {
        let (a, b) = (at(i), at(i + 1));
        // outside: keel -> chine -> gunwale
        let rows = |s: (f32, f32, f32, f32, f32)| [v(0.0, s.3, s.0), v(s.2, s.3 + 0.16, s.0), v(s.1, s.4, s.0)];
        let (ra, rb) = (rows(a), rows(b));
        for j in 0..2 {
            let q = [ra[j], rb[j], rb[j + 1], ra[j + 1]];
            let mid = (q[0] + q[1] + q[2] + q[3]) * 0.25;
            k.quad(q, v(mid.x.max(0.05), mid.y - 0.1, 0.0), hull);
        }
        // inside of the gunwale wall, in dark lining; top edge a white rub rail
        let (wa, wb) = ((a.1 - WALL).max(0.0), (b.1 - WALL).max(0.0));
        k.quad([v(wa, SOLE, a.0), v(wb, SOLE, b.0), v(wb, b.4, b.0), v(wa, a.4, a.0)], v(-1.0, 0.0, 0.0), DARK);
        k.quad([v(a.1 - WALL, a.4, a.0), v(b.1 - WALL, b.4, b.0), v(b.1, b.4, b.0), v(a.1, a.4, a.0)], Vec3::Y, WHITE);
        // the floor of the cockpit
        let (fa, fb) = (a.2.min(wa), b.2.min(wb));
        k.quad([v(0.0, SOLE, a.0), v(0.0, SOLE, b.0), v(fb.max(wb), SOLE, b.0), v(fa.max(wa), SOLE, a.0)], Vec3::Y, (M_CABIN, [0.16, 0.16, 0.15]));
    }
    // foredeck over the bow, a hatch, and the transom
    let fd = |z: f32| SECTIONS.iter().find(|s| s.0 >= z).copied().unwrap_or(SECTIONS[7]);
    let (a, b) = (at(0), fd(-1.7));
    k.quad([v(0.0, a.4, a.0), v(0.0, b.4, b.0), v(b.1, b.4, b.0), v(a.1, a.4, a.0)], Vec3::Y, WHITE);
    k.quad([v(0.0, b.4, b.0), v(0.0, b.4, -1.7), v(b.1, b.4, -1.7), v(b.1, b.4, b.0)], Vec3::Y, WHITE);
    k.bx(v(0.0, 0.33, -2.15), v(0.28, 0.02, 0.22), Quat::IDENTITY, STEEL);
    let t = at(7);
    k.quad([v(0.0, t.3, t.0), v(t.2, t.3 + 0.16, t.0), v(t.1, t.4, t.0), v(0.0, t.4, t.0)], v(0.0, 0.0, 1.0), hull);
    // console and bulkhead behind the windscreen
    k.bx(v(0.0, -0.02, -0.55), v(0.55, 0.30, 0.30), Quat::IDENTITY, WHITE);
    k.bx(v(0.0, 0.30, -0.45), v(0.50, 0.02, 0.24), Quat::from_rotation_x(0.35), BLACK);
    // outboard on the transom: cowling, leg and a propeller
    let e = v(0.0, 0.12, 3.18);
    k.bx(e + v(0.0, 0.22, 0.0), v(0.20, 0.30, 0.24), Quat::IDENTITY, CARBON);
    k.bx(e + v(0.0, 0.52, -0.02), v(0.18, 0.06, 0.22), Quat::IDENTITY, hull);
    k.bx(e + v(0.0, -0.25, 0.06), v(0.07, 0.45, 0.14), Quat::IDENTITY, CARBON);
    k.bx(e + v(0.0, -0.74, 0.02), v(0.10, 0.06, 0.26), Quat::IDENTITY, CARBON);
    k.bx(e + v(0.0, -0.74, 0.30), v(0.02, 0.17, 0.02), Quat::IDENTITY, STEEL);
    k.bx(e + v(0.0, -0.74, 0.30), v(0.17, 0.02, 0.02), Quat::IDENTITY, STEEL);
    // seats: two benches behind the console
    for z in [0.55, 1.75] {
        k.bx(v(0.0, -0.12, z), v(0.62, 0.15, 0.24), Quat::IDENTITY, (M_CABIN, [0.55, 0.55, 0.52]));
        k.bx(v(0.0, 0.18, z + 0.22), v(0.62, 0.20, 0.05), Quat::from_rotation_x(-0.12), (M_CABIN, [0.55, 0.55, 0.52]));
    }
    // windscreen frame
    for s in [-1.0f32, 1.0] {
        k.bx(v(s * 0.76, 0.52, -0.52), v(0.016, 0.30, 0.016), Quat::from_rotation_x(0.35), STEEL);
    }
    k.bx(v(0.0, 0.84, -0.30), v(0.77, 0.016, 0.016), Quat::IDENTITY, STEEL);
    k.finish(&|p| p, 40.0)
}

pub fn build_glass(_def: &CarDef) -> MeshBuilder {
    let v = vec3;
    let mut k = Kit::new(true);
    k.quad([v(0.0, 0.22, -0.82), v(0.75, 0.22, -0.82), v(0.75, 0.84, -0.30), v(0.0, 0.84, -0.30)], v(0.0, 0.5, -1.0), GLASS);
    k.finish(&|p| p, 40.0)
}

pub fn build_interior(_def: &CarDef, _lite: bool) -> MeshBuilder {
    // an open boat: everything is in build_body
    let mut k = Kit::new(false);
    k.bx(vec3(0.0, -0.4, 0.0), vec3(0.01, 0.01, 0.01), Quat::IDENTITY, DARK);
    k.finish(&|p| p, 40.0)
}

pub fn steering_wheel_mount(_def: &CarDef) -> (Vec3, f32) {
    (vec3(-0.40, 0.36, -0.40), 0.9)
}

pub fn driver_eye(_def: &CarDef) -> Vec3 {
    vec3(-0.40, 0.78, 0.40)
}

pub fn hood_eye(_def: &CarDef) -> Vec3 {
    vec3(0.0, 0.7, -1.6)
}
