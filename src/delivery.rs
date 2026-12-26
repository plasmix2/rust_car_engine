//! Deliveries: pick up a parcel, drive it to a drop-off, get paid.
//!
//! Pure rules with no window, world or audio, so they can be tested alone and
//! wired to the map and the story later. Text here is placeholder.

/// A place on the ground (x, z), with a name for the HUD.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub name: String,
    pub at: [f32; 2],
}

/// One delivery job.
#[derive(Clone, Debug)]
pub struct Job {
    pub title: String,
    pub from: Spot,
    pub to: Spot,
    /// the front door to carry the parcel to (x, z); none: driving to `to` is enough
    pub door: Option<[f32; 2]>,
    /// seconds allowed from pickup to drop-off
    pub limit: f32,
    pub pay: u32,
    /// story beat text shown on delivery (placeholder until the story is written)
    pub beat: String,
}

/// Where a run of jobs stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// no job taken: the next one waits at its pickup
    Idle,
    /// parcel on board, clock running
    Carrying { left: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    PickedUp,
    /// delivered, with pay and the beat to show
    Delivered { pay: u32, late: bool, beat: String },
    /// clock ran out: the parcel goes back to the pickup
    Failed,
    /// every job is done
    AllDone,
}

/// How close to a spot counts as being there, in metres.
pub const REACH: f32 = 14.0;
/// How close to the front door a person on foot hands the parcel over.
pub const DOOR_REACH: f32 = 2.5;
/// Late deliveries still pay this share.
pub const LATE_SHARE: f32 = 0.5;

#[derive(Clone, Debug)]
pub struct Route {
    pub jobs: Vec<Job>,
    /// the job in play
    pub next: usize,
    pub phase: Phase,
}

fn near(a: [f32; 2], b: [f32; 2], reach: f32) -> bool {
    let (dx, dz) = (a[0] - b[0], a[1] - b[1]);
    dx * dx + dz * dz <= reach * reach
}

impl Route {
    pub fn new(jobs: Vec<Job>) -> Route {
        Route { jobs, next: 0, phase: Phase::Idle }
    }

    pub fn current(&self) -> Option<&Job> {
        self.jobs.get(self.next)
    }

    pub fn done(&self) -> bool {
        self.next >= self.jobs.len()
    }

    /// Where the marker should point now.
    pub fn target(&self) -> Option<&Spot> {
        let j = self.current()?;
        Some(match self.phase {
            Phase::Idle => &j.from,
            Phase::Carrying { .. } => &j.to,
        })
    }

    /// Advance by dt seconds with the player at `pos` (x, z), in the van or on foot.
    pub fn update(&mut self, pos: [f32; 2], on_foot: bool, dt: f32) -> Option<Event> {
        let job = self.jobs.get(self.next)?.clone();
        match self.phase {
            Phase::Idle => {
                // parcels are loaded into the van, so it takes the van to collect one
                if !on_foot && near(pos, job.from.at, REACH) {
                    self.phase = Phase::Carrying { left: job.limit };
                    return Some(Event::PickedUp);
                }
                None
            }
            Phase::Carrying { left } => {
                let there = match job.door {
                    Some(d) => on_foot && near(pos, d, DOOR_REACH),
                    None => near(pos, job.to.at, REACH),
                };
                if there {
                    let late = left <= 0.0;
                    let pay = if late { (job.pay as f32 * LATE_SHARE) as u32 } else { job.pay };
                    self.next += 1;
                    self.phase = Phase::Idle;
                    return Some(Event::Delivered { pay, late, beat: job.beat });
                }
                let left = left - dt;
                // a bit of grace: past the limit the job turns late, and fails at twice the limit
                if left <= -job.limit {
                    self.phase = Phase::Idle;
                    return Some(Event::Failed);
                }
                self.phase = Phase::Carrying { left };
                None
            }
        }
    }

    /// Placeholder route so the loop can be tried before the story exists.
    pub fn placeholder(spots: &[Spot]) -> Route {
        let mut jobs = Vec::new();
        for (i, w) in spots.windows(2).enumerate() {
            jobs.push(Job {
                title: format!("Delivery {}", i + 1),
                from: w[0].clone(),
                to: w[1].clone(),
                door: None,
                limit: 120.0,
                pay: 300 + 100 * i as u32,
                beat: format!("Placeholder story beat {}", i + 1),
            });
        }
        Route::new(jobs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sp(n: &str, x: f32) -> Spot {
        Spot { name: n.into(), at: [x, 0.0] }
    }

    fn route() -> Route {
        Route::placeholder(&[sp("a", 0.0), sp("b", 100.0), sp("c", 200.0)])
    }

    #[test]
    fn pick_up_then_deliver_pays_in_full() {
        let mut r = route();
        assert_eq!(r.target().unwrap().name, "a");
        assert_eq!(r.update([50.0, 0.0], false, 1.0), None);
        assert_eq!(r.update([1.0, 0.0], false, 1.0), Some(Event::PickedUp));
        assert_eq!(r.target().unwrap().name, "b");
        match r.update([100.0, 0.0], false, 1.0) {
            Some(Event::Delivered { pay, late, .. }) => {
                assert_eq!(pay, 300);
                assert!(!late);
            }
            e => panic!("{e:?}"),
        }
        assert_eq!(r.next, 1);
    }

    #[test]
    fn late_pays_half_and_much_later_fails() {
        let mut r = route();
        r.update([0.0, 0.0], false, 0.0);
        assert_eq!(r.update([50.0, 0.0], false, 130.0), None);
        match r.update([100.0, 0.0], false, 0.0) {
            Some(Event::Delivered { pay, late, .. }) => {
                assert!(late);
                assert_eq!(pay, 150);
            }
            e => panic!("{e:?}"),
        }
        let mut r = route();
        r.update([0.0, 0.0], false, 0.0);
        assert_eq!(r.update([50.0, 0.0], false, 250.0), Some(Event::Failed));
        assert_eq!(r.phase, Phase::Idle);
        assert_eq!(r.next, 0);
    }

    #[test]
    fn route_ends_when_every_job_is_delivered() {
        let mut r = route();
        for x in [0.0, 100.0, 100.0, 200.0] {
            r.update([x, 0.0], false, 1.0);
        }
        assert!(r.done());
        assert!(r.target().is_none());
        assert_eq!(r.update([0.0, 0.0], false, 1.0), None);
    }

    #[test]
    fn a_door_job_is_handed_over_on_foot() {
        let mut r = route();
        r.jobs[0].door = Some([108.0, 0.0]);
        r.update([0.0, 0.0], false, 0.0);
        // parked outside, or driven right up to the door: still in the van
        assert_eq!(r.update([100.0, 0.0], false, 1.0), None);
        assert_eq!(r.update([108.0, 0.0], false, 1.0), None);
        // out of the van but not at the door yet
        assert_eq!(r.update([100.0, 0.0], true, 1.0), None);
        assert!(matches!(r.update([107.0, 0.0], true, 1.0), Some(Event::Delivered { pay: 300, .. })));
    }
}
