//! The proximity prompt on screen: an outline round the part of the van in reach, and a small pill
//! floating beside it with the key (or gamepad button) and what it does. All its styling is here.
use super::{Align, HudBuilder};

/// Which control to show on the cap.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cap {
    Key,
    /// an Xbox-style pad: Y
    PadY,
    /// a PlayStation pad: the triangle
    PadTriangle,
}

#[derive(Clone)]
pub struct Prompt {
    /// where on screen the prompt hangs
    pub at: [f32; 2],
    pub cap: Cap,
    pub label: &'static str,
    /// the outline of the part, on screen (empty: none)
    pub outline: Vec<[f32; 2]>,
    /// seconds, for the gentle pulse
    pub time: f32,
}

const GOLD: [f32; 4] = [1.0, 0.82, 0.32, 1.0];

pub fn draw(b: &mut HudBuilder, p: &Prompt, u: f32) {
    let pulse = 0.5 + 0.5 * (p.time * 4.0).sin();
    let n = p.outline.len();
    if n >= 3 {
        let mid = p.outline.iter().fold([0.0, 0.0], |m, q| [m[0] + q[0] / n as f32, m[1] + q[1] / n as f32]);
        let fill = [1.0, 0.82, 0.32, 0.10 + 0.08 * pulse];
        for i in 0..n {
            b.tri([mid, p.outline[i], p.outline[(i + 1) % n]], [fill; 3]);
        }
        // a soft glow under a crisp line
        for (w, a) in [(11.0, 0.16 + 0.10 * pulse), (3.0, 0.95)] {
            for i in 0..n {
                b.stroke(p.outline[i], p.outline[(i + 1) % n], w * u, w * u, [1.0, 0.82, 0.32, a]);
            }
        }
    }
    let px = 24.0 * u;
    let cap = 40.0 * u;
    let (w, h) = (cap + b.text_width_b(p.label, px, false, 0.05) + 36.0 * u, 54.0 * u);
    let [x, y] = [p.at[0] - w * 0.5, p.at[1] - h * 0.5 - 3.0 * u * pulse];
    b.rrect(x, y, w, h, 14.0 * u, [0.05, 0.06, 0.09, 0.86]);
    b.rrect_ring(x, y, w, h, 14.0 * u, 2.0 * u, [1.0, 1.0, 1.0, 0.22]);
    let (cx, cy) = (x + 8.0 * u + cap * 0.5, y + h * 0.5);
    let ink = [0.08, 0.07, 0.05, 1.0];
    match p.cap {
        Cap::Key => {
            b.rrect(cx - cap * 0.5, cy - cap * 0.5, cap, cap, 9.0 * u, GOLD);
            b.text(cx, cy, px, "G", ink, Align::Center, false, 0.06);
        }
        Cap::PadY => {
            b.disc(cx, cy, cap * 0.5, GOLD);
            b.text(cx, cy, px, "Y", ink, Align::Center, false, 0.06);
        }
        Cap::PadTriangle => {
            b.disc(cx, cy, cap * 0.5, GOLD);
            let r = cap * 0.28;
            let t = [[cx, cy - r], [cx + r * 0.95, cy + r * 0.65], [cx - r * 0.95, cy + r * 0.65]];
            for i in 0..3 {
                b.stroke(t[i], t[(i + 1) % 3], 3.0 * u, 3.0 * u, ink);
            }
        }
    }
    b.text(x + cap + 20.0 * u, cy, px, p.label, [1.0, 1.0, 1.0, 1.0], Align::Left, false, 0.05);
}
