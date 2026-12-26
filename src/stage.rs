//! Where along the road the van is, for putting it back on the road and for the map.
use glam::Vec3;

use crate::world::World;

pub struct Stage {
    n: usize,
    /// a loop (false: point to point)
    closed: bool,
    /// nearest centreline index
    pub idx: usize,
}

impl Stage {
    pub fn new(w: &World) -> Self {
        let mut s = Stage { n: w.centerline.len(), closed: w.closed, idx: 0 };
        s.restart();
        s
    }

    pub fn restart(&mut self) {
        self.idx = 0;
    }

    /// The car was moved to centreline index `i` (fast travel).
    pub fn warp(&mut self, i: usize) {
        self.idx = i % self.n.max(1);
    }

    pub fn update(&mut self, w: &World, pos: Vec3) {
        let n = self.n as i32;
        if n == 0 {
            return;
        }
        let d2 = |i: i32| {
            let c = w.centerline[i.rem_euclid(n) as usize];
            (c.x - pos.x).powi(2) + (c.z - pos.z).powi(2)
        };
        // only look nearby (a point-to-point road does not join up: look only along it)
        let me = self.idx as i32;
        let span = if self.closed { -25..=25 } else { (-25).max(-me)..=25.min(n - 1 - me) };
        let best = span.min_by(|a, b| d2(me + a).total_cmp(&d2(me + b))).unwrap_or(0);
        if d2(me + best) < 60.0f32.powi(2) {
            self.idx = (me + best).rem_euclid(n) as usize;
        } else if w.open() {
            // in the open world the car can join the highway anywhere
            if let Some(i) = (0..n).filter(|&i| d2(i) < 40.0f32.powi(2)).min_by(|a, b| d2(*a).total_cmp(&d2(*b))) {
                self.idx = i as usize;
            }
        }
    }
}
