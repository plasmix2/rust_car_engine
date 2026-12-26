//! Brush-style tyre: one smooth force curve of the combined slip, shared by both axes, scaled by
//! each axis's peak friction and the load. Cheap, monotone near zero (so it is stable at a 4 ms step)
//! and with a gentle fall-off past the peak. The slip peaks still come from the car's tyre coefficients.
use crate::car_def::Tires;

#[derive(Clone, Copy, Debug, Default)]
pub struct TireModel {
    pub bx: f32, pub cx: f32, pub dx: f32, pub ex: f32,
    pub by: f32, pub cy: f32, pub dy: f32, pub ey: f32,
    pub ls: f32,        // load sensitivity per kN
    pub nominal: f32,   // N
    pub kappa_peak: f32,
    pub alpha_peak: f32, // in tan(alpha) units
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TireOut {
    pub fx: f32,
    pub fy: f32,
    /// dFx/dkappa (upper bound, used for implicit wheel-spin handling)
    pub slope_x: f32,
    /// maximum available friction force magnitude (mu_max * N)
    pub fmax: f32,
}

#[inline]
fn mf(b: f32, c: f32, e: f32, x: f32) -> f32 {
    let bx = b * x;
    (c * (bx - e * (bx - bx.atan())).atan()).sin()
}

fn find_peak(b: f32, c: f32, e: f32) -> f32 {
    let mut best = 0.0f32;
    let mut bx = 0.0f32;
    let mut x = 0.001f32;
    while x < 2.0 {
        let v = mf(b, c, e, x);
        if v > best { best = v; bx = x; }
        x += 0.0005;
    }
    bx.max(0.01)
}

impl TireModel {
    pub fn new(t: &Tires) -> Self {
        TireModel {
            bx: t.long_b, cx: t.long_c, dx: t.long_d, ex: t.long_e,
            by: t.lat_b, cy: t.lat_c, dy: t.lat_d, ey: t.lat_e,
            ls: t.load_sensitivity,
            nominal: t.nominal_load.max(1.0),
            kappa_peak: find_peak(t.long_b, t.long_c, t.long_e),
            alpha_peak: find_peak(t.lat_b, t.lat_c, t.lat_e),
        }
    }

    /// Friction used, 0..1, against slip scaled so that 1 = the peak: rises, peaks near 1, falls to ~0.8.
    #[inline]
    pub fn curve(s: f32) -> f32 {
        let a = 2.0 * s / (1.0 + s * s);
        let b = (2.0 * s).tanh();
        0.5 * (a + b)
    }

    #[inline]
    pub fn load_factor(&self, n: f32) -> f32 {
        (1.0 - self.ls * (n - self.nominal) * 0.001).clamp(0.35, 1.5)
    }

    /// kappa: lagged longitudinal slip, tan_a: lagged tan(slip angle) (+ = moving right relative to wheel).
    /// Returns forces in the wheel frame: fx forward, fy to the right (opposes lateral sliding).
    pub fn eval(&self, kappa: f32, tan_a: f32, n: f32, grip: f32) -> TireOut {
        if n <= 1.0 {
            return TireOut::default();
        }
        let lf = self.load_factor(n) * grip;
        let mux = self.dx * lf;
        let muy = self.dy * lf;
        let alpha = tan_a.atan();
        let sx = kappa / self.kappa_peak;
        let sy = -alpha / self.alpha_peak;
        let s = (sx * sx + sy * sy).sqrt();
        let mut out = TireOut {
            fx: 0.0,
            fy: 0.0,
            slope_x: 2.0 * mux * n / self.kappa_peak,
            fmax: mux.max(muy) * n,
        };
        if s > 1e-6 {
            let g = Self::curve(s);
            out.fx = mux * n * g * sx / s;
            out.fy = muy * n * g * sy / s;
        }
        out
    }
}
