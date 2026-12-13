//! The road through the void (see `void.rs` in the game): a dark glassy ribbon with glowing edges and
//! arrows, hanging in space, with a thin underside so it reads as solid when you fall past it.
use glam::Vec3;

use super::geom::MeshBuilder;

/// glossy floor (scene shader case 13): catches the car's shadow, mirrors the sky a little
const M_FLOOR: f32 = 13.0;
/// glows
const M_GLOW: f32 = 12.0;
/// lit plainly
const M_PROP: f32 = 7.0;

const EDGE: [f32; 3] = [0.25, 0.85, 1.0];
const ARROW: [f32; 3] = [0.55, 0.30, 1.0];

/// The road along `pts` (heading `dirs` at each), `half` metres either side of the middle.
pub fn build(pts: &[Vec3], dirs: &[Vec3], half: f32) -> MeshBuilder {
    let mut b = MeshBuilder::default();
    let n = pts.len().min(dirs.len());
    let side = |i: usize| dirs[i].cross(Vec3::Y).normalize_or_zero();
    for i in 0..n.saturating_sub(1) {
        let (p0, p1) = (pts[i], pts[i + 1]);
        let (s0, s1) = (side(i), side(i + 1));
        let up = [Vec3::Y; 4];
        // the deck, in tiles that shade a little apart
        let k = if (i / 4) % 2 == 0 { 1.0 } else { 0.82 };
        let c = [0.030 * k, 0.032 * k, 0.050 * k];
        b.quad([p0 - s0 * half, p0 + s0 * half, p1 + s1 * half, p1 - s1 * half], up, c, M_FLOOR);
        // glowing strips along both edges, standing a hair proud
        for sg in [-1.0f32, 1.0] {
            let (a0, a1) = (p0 + s0 * sg * half, p1 + s1 * sg * half);
            let (i0, i1) = (p0 + s0 * sg * (half - 0.35), p1 + s1 * sg * (half - 0.35));
            let lift = Vec3::Y * 0.02;
            b.quad([i0 + lift, a0 + lift, a1 + lift, i1 + lift], up, EDGE, M_GLOW);
            // the edge itself, a low wall of light
            let h = Vec3::Y * 0.35;
            let out = s0 * sg;
            b.quad([a0, a1, a1 + h, a0 + h], [out; 4], EDGE, M_GLOW);
            // under the lip, dark
            let d = Vec3::Y * -0.8;
            b.quad([a1, a0, a0 + d, a1 + d], [out; 4], [0.02, 0.02, 0.03], M_PROP);
        }
        // the underside
        let d = Vec3::Y * -0.8;
        b.quad([p1 - s1 * half + d, p1 + s1 * half + d, p0 + s0 * half + d, p0 - s0 * half + d], [Vec3::NEG_Y; 4], [0.02, 0.02, 0.03], M_PROP);
        // arrows down the middle every 24 m
        if i % 12 == 0 && i + 3 < n {
            let tip = pts[i + 3] + Vec3::Y * 0.03;
            let base = p0 + Vec3::Y * 0.03;
            for sg in [-1.0f32, 1.0] {
                let w = s0 * sg * 2.6;
                b.quad([base + w, base + w * 0.75, tip, tip + w * 0.06], up, ARROW, M_GLOW);
            }
        }
    }
    b
}
