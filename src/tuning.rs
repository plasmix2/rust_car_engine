//! Car setup: a handful of settings, each a step from -5 to +5 around the car's own setup, and the
//! part of the car each one belongs to (so the garage can point at it).
use glam::Vec3;

use crate::car_def::CarDef;

pub const STEPS: i8 = 5;

pub struct Knob {
    pub name: &'static str,
    /// what turning it down / up does
    pub low: &'static str,
    pub high: &'static str,
    pub help: &'static str,
}

pub const KNOBS: [Knob; 10] = [
    Knob { name: "Front springs", low: "Soft", high: "Stiff", help: "Soft front springs soak up bumps and\ngrip; stiff ones turn in sharper." },
    Knob { name: "Rear springs", low: "Soft", high: "Stiff", help: "Stiffer at the back makes the tail\nlighter and keener to rotate." },
    Knob { name: "Dampers", low: "Soft", high: "Firm", help: "Firm dampers settle the car quickly\nbut skip over rough gravel." },
    Knob { name: "Anti-roll bars", low: "Rear", high: "Front", help: "More front bar: steadier, more\nundersteer. More rear: more oversteer." },
    Knob { name: "Ride height", low: "Low", high: "High", help: "High rides bumps and jumps;\nlow leans less in the corners." },
    Knob { name: "Brake bias", low: "Rear", high: "Front", help: "Rear bias helps the car turn on the\nbrakes; front bias is stable." },
    Knob { name: "Differential", low: "Open", high: "Locked", help: "A locked diff drives out of slides\nbut pushes on in tight bends." },
    Knob { name: "Gearing", low: "Top speed", high: "Acceleration", help: "Short gears pull harder but run out\nof revs sooner." },
    Knob { name: "Steering lock", low: "Less", high: "More", help: "More lock for hairpins; less for\ncalmer steering at speed." },
    Knob { name: "Downforce", low: "Less", high: "More", help: "The rear wing presses the car down at\nspeed, at the cost of top speed." },
];

/// The car with the setup applied.
pub fn apply(base: &CarDef, steps: &[i8]) -> CarDef {
    let mut d = base.clone();
    let k = |i: usize| steps.get(i).copied().unwrap_or(0).clamp(-STEPS, STEPS) as f32 / STEPS as f32;
    let s = &mut d.suspension;
    s.spring_front *= 1.0 + 0.35 * k(0);
    s.damper_bump_front *= 1.0 + 0.17 * k(0);
    s.damper_rebound_front *= 1.0 + 0.17 * k(0);
    s.spring_rear *= 1.0 + 0.35 * k(1);
    s.damper_bump_rear *= 1.0 + 0.17 * k(1);
    s.damper_rebound_rear *= 1.0 + 0.17 * k(1);
    for v in [&mut s.damper_bump_front, &mut s.damper_rebound_front, &mut s.damper_bump_rear, &mut s.damper_rebound_rear] {
        *v *= 1.0 + 0.35 * k(2);
    }
    s.anti_roll_front *= 1.0 + 0.45 * k(3);
    s.anti_roll_rear *= 1.0 - 0.45 * k(3);
    // the body sits up to 4 cm higher or lower on its wheels (the centre of mass goes with it)
    s.ride_height += 0.04 * k(4);
    let b = &mut d.brakes;
    b.max_torque_front *= 1.0 + 0.15 * k(5);
    b.max_torque_rear *= 1.0 - 0.25 * k(5);
    let t = &mut d.drivetrain;
    t.diff_preload = (t.diff_preload * (1.0 + 0.7 * k(6))).max(0.0);
    t.diff_lock_ratio = (t.diff_lock_ratio * (1.0 + 0.6 * k(6))).max(0.0);
    t.final_drive *= 1.0 + 0.09 * k(7);
    d.steering.max_angle_deg *= 1.0 + 0.15 * k(8);
    d.aero.lift_cl -= 0.15 * k(9);
    d.aero.drag_cd += 0.035 * k(9);
    d
}

/// Where on the car (body space: +x right, +y up, -z forward, origin at the centre of gravity)
/// the part each knob changes sits.
pub fn anchor(def: &CarDef, knob: usize) -> Vec3 {
    let b = &def.body;
    let (a, wb, r) = (b.cg_to_front_axle, b.wheelbase, def.tires.radius);
    let (front, rear) = (-a, wb - a);
    let hub = -b.cg_height + r;
    let (tf, tr) = (b.track_front * 0.5, b.track_rear * 0.5);
    let roof = b.size[1] - b.cg_height;
    match knob {
        0 => Vec3::new(-tf, hub + 0.32, front),
        1 => Vec3::new(-tr, hub + 0.32, rear),
        2 => Vec3::new(-tf * 0.85, hub + 0.18, front),
        3 => Vec3::new(0.0, hub - 0.05, front + 0.15),
        4 => Vec3::new(-b.size[0] * 0.5, -b.cg_height + 0.25, (front + rear) * 0.5),
        5 => Vec3::new(-tf, hub, front),
        6 => Vec3::new(0.0, hub, rear),
        7 => Vec3::new(0.0, -b.cg_height + 0.35, front + 0.9),
        8 => Vec3::new(tf, hub, front),
        _ => Vec3::new(0.0, roof + 0.08, rear + 0.35),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_setup_changes_nothing_and_steps_move_the_right_way() {
        let base: CarDef = toml::from_str(include_str!("../assets/cars/silencina.toml")).unwrap();
        let same = apply(&base, &[0; 10]);
        assert_eq!(same.suspension.spring_front, base.suspension.spring_front);
        assert_eq!(same.drivetrain.final_drive, base.drivetrain.final_drive);
        let mut st = [0i8; 10];
        st[0] = 5;
        st[7] = -5;
        st[9] = 5;
        let t = apply(&base, &st);
        assert!(t.suspension.spring_front > base.suspension.spring_front);
        assert!(t.drivetrain.final_drive < base.drivetrain.final_drive);
        assert!(t.aero.lift_cl < base.aero.lift_cl);
        // every part sits on or near the car
        for i in 0..KNOBS.len() {
            let p = anchor(&base, i);
            assert!(p.x.abs() < 1.2 && p.y.abs() < 1.6 && p.z.abs() < 3.0, "{} at {p}", KNOBS[i].name);
        }
    }
}
