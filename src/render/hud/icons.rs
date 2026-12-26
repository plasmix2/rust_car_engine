//! Vector icons written as SVG path data (24x24 view box), stroked by the HUD. Each draws itself on
//! when it is picked (`draw` 0..1) and then moves: wheels spin, the flag waves, the clock ticks.
use super::{Col, HudBuilder};

/// How one part of an icon moves. `t` is the icon's clock in seconds.
#[derive(Clone, Copy)]
enum Motion {
    Still,
    /// turns about (cx, cy) at so many radians a second
    Spin(f32, f32, f32),
    /// ripples up and down, further the further it is from x0 (a flag on its pole)
    Wave(f32),
    /// bobs up and down: amplitude, rate, phase
    Bob(f32, f32, f32),
    /// slides left to right over `len` units and repeats (road markings, exit arrow)
    Slide(f32, f32),
}

/// An SVG `d` string (absolute M L H V C Q Z) or a circle.
#[derive(Clone, Copy)]
enum Shape {
    Path(&'static str),
    Circle(f32, f32, f32),
}

type Part = (Shape, Motion, bool);
use Motion::*;
use Shape::*;

const STOPWATCH: &[Part] = &[
    (Circle(12.0, 14.0, 8.0), Still, false),
    (Path("M10 2 H14 M12 2 V6 M19 6 L17.5 7.5"), Still, false),
    (Path("M12 14 L12 9"), Spin(12.0, 14.0, 2.4), true),
];
const ROAM: &[Part] = &[
    (Path("M2 20 L9 8 L13 14 L16 10 L22 20 Z"), Still, false),
    (Circle(17.5, 5.0, 2.2), Bob(0.6, 2.0, 0.0), true),
    (Path("M9 20 L11 18 M12.5 16.8 L13.5 16"), Still, true),
];
const FLAG: &[Part] = &[
    (Path("M5 22 V3"), Still, false),
    (Path("M5 4 C8 2 11 2 13 4 C15 6 18 6 20 4 V14 C18 16 15 16 13 14 C11 12 8 12 5 14"), Wave(5.0), false),
    (Path("M9 3 V12 M13 4 V14 M17 5.5 V15"), Wave(5.0), true),
];
const CAR: &[Part] = &[
    (Path("M2 17 V11 C2 9 3 8 5 8 L8 4 C8.5 3.5 9 3 10 3 H16 C18 3 19 4 20 6 L22 11 V17 H20 M15 17 H9 M4 17 H2"), Bob(0.4, 7.0, 0.0), false),
    (Path("M6 9 H20 M13 3 V9"), Bob(0.4, 7.0, 0.0), true),
    (Circle(6.5, 17.5, 2.5), Still, false),
    (Circle(17.5, 17.5, 2.5), Still, false),
    (Path("M6.5 16 V19"), Spin(6.5, 17.5, 9.0), true),
    (Path("M17.5 16 V19"), Spin(17.5, 17.5, 9.0), true),
];
const GEAR: &[Part] = &[
    (Path("M10.3 2 H13.7 L14.3 4.9 L16.2 5.7 L18.7 4.1 L21.1 6.5 L19.5 9 L20.3 10.9 L22 11.3 V13.7 L19.3 14.3 L18.5 16.2 L20.1 18.7 L17.7 21.1 L15.2 19.5 L14.3 20 L13.7 22 H10.3 L9.7 19.1 L7.8 18.3 L5.3 19.9 L2.9 17.5 L4.5 15 L3.7 13.1 L2 12.7 V10.3 L4.7 9.7 L5.5 7.8 L3.9 5.3 L6.3 2.9 L8.8 4.5 L9.7 4 Z"), Spin(12.0, 12.0, 0.9), false),
    (Circle(12.0, 12.0, 3.5), Still, true),
];
const PEOPLE: &[Part] = &[
    (Circle(8.5, 8.0, 3.5), Bob(0.7, 4.0, 0.0), false),
    (Path("M2 21 C2 16.5 5 14 8.5 14 C12 14 15 16.5 15 21"), Bob(0.7, 4.0, 0.0), false),
    (Circle(17.0, 9.0, 2.6), Bob(0.7, 4.0, 2.2), true),
    (Path("M16.5 14.5 C20 14.5 22 17 22 20.5"), Bob(0.7, 4.0, 2.2), true),
];
const EXIT: &[Part] = &[
    (Path("M11 3 H4 V21 H11"), Still, false),
    (Path("M9 12 H20 M16 7.5 L20.5 12 L16 16.5"), Slide(2.5, 0.9), true),
];
const PARCEL: &[Part] = &[
    (Path("M3 8 L12 3 L21 8 V17 L12 22 L3 17 Z"), Still, false),
    (Path("M3 8 L12 13 L21 8 M12 13 V22"), Still, false),
    (Path("M7.5 5.5 L16.5 10.5 V14"), Still, true),
];
const KEYS: &[Part] = &[(Path("M3 6 H21 V18 H3 Z M7 10 H8 M11.5 10 H12.5 M16 10 H17 M8 14 H16"), Still, false)];

/// Icon ids match `Tile::icon`.
fn parts(icon: u8) -> &'static [Part] {
    match icon {
        0 => STOPWATCH,
        1 => ROAM,
        2 => GEAR,
        3 => KEYS,
        4 => EXIT,
        5 => CAR,
        6 => FLAG,
        8 => PARCEL,
        _ => PEOPLE,
    }
}

/// The path as polylines, one per `M`, with curves cut into short straight pieces.
fn flatten(shape: Shape) -> Vec<Vec<[f32; 2]>> {
    let d = match shape {
        Circle(cx, cy, r) => {
            return vec![(0..=28).map(|i| {
                let a = i as f32 / 28.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                [cx + a.cos() * r, cy + a.sin() * r]
            }).collect()];
        }
        Path(d) => d,
    };
    let mut out: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut cur: Vec<[f32; 2]> = Vec::new();
    let mut pos = [0.0f32; 2];
    let mut cmd = 'M';
    let mut tok = d.split_whitespace().peekable();
    while let Some(t) = tok.peek().copied() {
        let first = t.chars().next().unwrap_or(' ');
        let word = if first.is_ascii_alphabetic() {
            cmd = first;
            tok.next();
            (t.len() > 1).then(|| &t[1..])
        } else {
            None
        };
        if cmd == 'Z' {
            if let Some(&s) = cur.first() {
                cur.push(s);
                pos = s;
            }
            cmd = 'M';
            continue;
        }
        let need = match cmd { 'H' | 'V' => 1, 'Q' => 4, 'C' => 6, _ => 2 };
        let mut n = [0.0f32; 6];
        let mut got = 0;
        if let Some(w) = word {
            n[0] = w.parse().unwrap_or(0.0);
            got = 1;
        }
        while got < need {
            n[got] = tok.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            got += 1;
        }
        match cmd {
            'M' => {
                if cur.len() > 1 {
                    out.push(std::mem::take(&mut cur));
                }
                cur.clear();
                pos = [n[0], n[1]];
                cur.push(pos);
                cmd = 'L';
            }
            'L' | 'H' | 'V' => {
                pos = match cmd { 'H' => [n[0], pos[1]], 'V' => [pos[0], n[0]], _ => [n[0], n[1]] };
                cur.push(pos);
            }
            'Q' | 'C' => {
                let p0 = pos;
                let (c1, c2, p1) = if cmd == 'C' {
                    ([n[0], n[1]], [n[2], n[3]], [n[4], n[5]])
                } else {
                    let (q, p1) = ([n[0], n[1]], [n[2], n[3]]);
                    let third = |a: [f32; 2]| [a[0] + (q[0] - a[0]) * 2.0 / 3.0, a[1] + (q[1] - a[1]) * 2.0 / 3.0];
                    (third(p0), third(p1), p1)
                };
                for i in 1..=12 {
                    let t = i as f32 / 12.0;
                    let m = 1.0 - t;
                    let at = |k: usize| m * m * m * p0[k] + 3.0 * m * m * t * c1[k] + 3.0 * m * t * t * c2[k] + t * t * t * p1[k];
                    cur.push([at(0), at(1)]);
                }
                pos = p1;
            }
            _ => {}
        }
    }
    if cur.len() > 1 {
        out.push(cur);
    }
    out
}

/// Draws icon `id` centred on (cx, cy), `size` pixels across. `draw` 0..1 is how much of the
/// outline has been traced; `time` drives the motion and `live` (0..1) how lively it is.
pub fn draw(b: &mut HudBuilder, id: u8, cx: f32, cy: f32, size: f32, col: Col, accent: Col, draw: f32, time: f32, live: f32) {
    let k = size / 24.0;
    let w = (1.9 * k).max(1.6);
    for &(shape, motion, hot) in parts(id) {
        let lines = flatten(shape);
        let total: f32 = lines.iter().flat_map(|l| l.windows(2)).map(|s| (s[1][0] - s[0][0]).hypot(s[1][1] - s[0][1])).sum();
        let mut left = total * draw.clamp(0.0, 1.0);
        let c = if hot { accent } else { col };
        let place = |p: [f32; 2]| -> [f32; 2] {
            let [mut x, mut y] = p;
            match motion {
                Still => {}
                Spin(ox, oy, rate) => {
                    let (sn, cs) = (time * rate * live).sin_cos();
                    let (dx, dy) = (x - ox, y - oy);
                    x = ox + dx * cs - dy * sn;
                    y = oy + dx * sn + dy * cs;
                }
                Wave(x0) => y += ((x - x0) * 0.45 - time * 7.0).sin() * (x - x0).max(0.0) * 0.09 * live,
                Bob(amp, rate, phase) => y += (time * rate + phase).sin() * amp * live,
                Slide(len, rate) => x += (time * rate).fract() * len * live,
            }
            [cx + (x - 12.0) * k, cy + (y - 12.0) * k]
        };
        for line in &lines {
            if left <= 0.0 {
                break;
            }
            let start = place(line[0]);
            b.disc(start[0], start[1], w * 0.5, c);
            for s in line.windows(2) {
                let len = (s[1][0] - s[0][0]).hypot(s[1][1] - s[0][1]);
                if len <= 0.0 {
                    continue;
                }
                let f = (left / len).min(1.0);
                let end = [s[0][0] + (s[1][0] - s[0][0]) * f, s[0][1] + (s[1][1] - s[0][1]) * f];
                let (p, q) = (place(s[0]), place(end));
                b.stroke(p, q, w, w, c);
                b.disc(q[0], q[1], w * 0.5, c);
                left -= len;
                if left <= 0.0 {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_icon_parses_inside_its_box() {
        for id in 0..9 {
            for &(shape, ..) in super::parts(id) {
                let lines = super::flatten(shape);
                assert!(!lines.is_empty());
                for p in lines.iter().flatten() {
                    assert!((0.0..=24.0).contains(&p[0]) && (0.0..=24.0).contains(&p[1]), "icon {id}: {p:?}");
                }
            }
        }
    }
}
