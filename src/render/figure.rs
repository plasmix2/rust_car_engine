//! The person you play on foot: a small blocky figure built from four meshes (body, leg, arm)
//! and posed with instances, so the walk cycle costs nothing but five matrices.
//! Origin at the feet, facing -z, 1.78 m tall.
use super::geom::{Instance, M_PROP, MeshBuilder};
use glam::{Mat4, Quat, Vec3};

const SKIN: [f32; 3] = [0.72, 0.52, 0.40];
const HAIR: [f32; 3] = [0.10, 0.07, 0.05];
const JACKET: [f32; 3] = [0.78, 0.46, 0.12];
const JEANS: [f32; 3] = [0.14, 0.18, 0.28];
const BOOT: [f32; 3] = [0.07, 0.06, 0.06];

const HIP_Y: f32 = 0.88;
const SHOULDER_Y: f32 = 1.47;
const HIP_X: f32 = 0.11;
const SHOULDER_X: f32 = 0.29;

/// Where the figure stands and how it moves; the renderer turns it into instances.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub pos: Vec3,
    /// facing, radians about +y; 0 faces -z
    pub yaw: f32,
    /// walk cycle phase, radians
    pub stride: f32,
    /// ground speed, m/s (scales the swing)
    pub speed: f32,
}

pub fn build_body() -> MeshBuilder {
    let mut m = MeshBuilder::default();
    let id = Quat::IDENTITY;
    // pelvis and torso
    m.add_box(Vec3::new(0.0, 0.93, 0.0), Vec3::new(0.19, 0.10, 0.11), id, JEANS, M_PROP);
    m.add_box(Vec3::new(0.0, 1.27, 0.0), Vec3::new(0.22, 0.24, 0.125), id, JACKET, M_PROP);
    // collar band, neck, head, hair
    m.add_box(Vec3::new(0.0, 1.52, 0.0), Vec3::new(0.14, 0.03, 0.10), id, JACKET, M_PROP);
    m.add_box(Vec3::new(0.0, 1.57, 0.0), Vec3::new(0.05, 0.05, 0.05), id, SKIN, M_PROP);
    m.add_box(Vec3::new(0.0, 1.69, 0.0), Vec3::new(0.095, 0.115, 0.105), id, SKIN, M_PROP);
    m.add_box(Vec3::new(0.0, 1.76, 0.015), Vec3::new(0.10, 0.045, 0.115), id, HAIR, M_PROP);
    m.add_box(Vec3::new(0.0, 1.69, 0.085), Vec3::new(0.10, 0.12, 0.03), id, HAIR, M_PROP);
    m
}

/// One leg, hanging from the hip (origin at the hip joint).
pub fn build_leg() -> MeshBuilder {
    let mut m = MeshBuilder::default();
    let id = Quat::IDENTITY;
    m.add_box(Vec3::new(0.0, -0.40, 0.0), Vec3::new(0.085, 0.40, 0.095), id, JEANS, M_PROP);
    m.add_box(Vec3::new(0.0, -0.84, -0.04), Vec3::new(0.09, 0.04, 0.15), id, BOOT, M_PROP);
    m
}

/// One arm, hanging from the shoulder (origin at the shoulder joint).
pub fn build_arm() -> MeshBuilder {
    let mut m = MeshBuilder::default();
    let id = Quat::IDENTITY;
    m.add_box(Vec3::new(0.0, -0.22, 0.0), Vec3::new(0.06, 0.24, 0.065), id, JACKET, M_PROP);
    m.add_box(Vec3::new(0.0, -0.53, 0.0), Vec3::new(0.05, 0.065, 0.055), id, SKIN, M_PROP);
    m
}

/// Instances: 0 body, 1-2 legs (left, right), 3-4 arms (left, right).
pub fn instances(p: &Pose) -> [Instance; 5] {
    let base = Mat4::from_translation(p.pos) * Mat4::from_rotation_y(p.yaw);
    let swing = (p.speed * 0.17).min(0.85) * p.stride.sin();
    // a slight bob and lean when moving
    let moving = (p.speed * 0.4).min(1.0);
    let bob = (p.stride * 2.0).cos().abs() * 0.025 * moving;
    let whole = base * Mat4::from_translation(Vec3::new(0.0, bob, 0.0)) * Mat4::from_rotation_x(-0.06 * moving);
    let tint = [1.0, 1.0, 1.0, -1.0];
    let limb = |x: f32, y: f32, a: f32| Instance::new(base * Mat4::from_translation(Vec3::new(x, y + bob, 0.0)) * Mat4::from_rotation_x(a), tint);
    [
        Instance::new(whole, tint),
        limb(-HIP_X, HIP_Y, swing),
        limb(HIP_X, HIP_Y, -swing),
        limb(-SHOULDER_X, SHOULDER_Y, -swing * 0.9),
        limb(SHOULDER_X, SHOULDER_Y, swing * 0.9),
    ]
}
