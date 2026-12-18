# Water demo

A stand-alone preview of the new water, before it goes into the game. Run it with
`cargo run --release --example water_demo` (or `water_demo.exe` on Windows; it needs no other files).

The valley: a mountain lake spills into a river that runs over rapids and a shallow ford, then
widens into an estuary and the sea. The game's rally car (its real driving physics) drives itself
round a road that goes along the beach shallows, through the ford and along the lake shore.

Keys: WASD / arrows drive (switches the autopilot off), P autopilot, C camera, mouse drag to look
round, 1-4 time of day, Q quality (LOW / HIGH / ULTRA), B / F / L jump to the beach / ford / lake,
R back to the road, F12 screenshot.

Screenshots without a window: `water_demo --shot out.png --spot beach|ford|lake --view
chase|front|side|wheel|low|aerial --t SECONDS [--tod 0-3] [--size WxH] [--still] [--eye x,y,z,tx,ty,tz]`.

## How it fits together

| Part | File | What it does |
|---|---|---|
| Valley + water map | `terrain.rs` | One watercourse (lake, river, estuary) with a level, width and depth along it; the land is built round it, so lake, river and sea are one surface and the river's level falls smoothly to sea level at the mouth. Bakes a water texture: level, flow xz, openness to the swell. |
| Water surface | `water.wgsl` `vs_water`/`fs_water` | Camera-centred ring mesh. 9 layered Gerstner waves (shallow-water dispersion, shoaling, faded by openness so lakes only get wind chop), flow-mapped detail normals on rivers, the ripple field on top. Drawn over a copy of the opaque scene: refraction, Beer-Lambert absorption along the real path through the water (clear turquoise shallows to deep blue), screen-space reflections with a sky fallback, sun glint, light through wave crests, foam (shore line from scene depth, breakers, whitecaps, rapids, the car's wake). |
| Caustics, wet ground, wet car | `scene.wgsl` | Anything under the water (sea bed, car) gets the crawling light pattern and dimmed sun. Sand darkens and shines near the waterline. The car is soaked up to the highest line the water reached, with drops beading and runs dripping down after it leaves the water. |
| Ripples and wakes | `sim.wgsl` `cs_ripple` | Wave-equation height field, 512 x 512 texels at 25 cm, following the car (addressed modulo the window, so it never has to be copied). Wheels and hull push it down each step; foam builds where it churns. |
| Spray | `sim.wgsl` `cs_spawn`/`cs_update`, `water.wgsl` `vs_part`/`fs_part` | GPU particles (up to 49k): rooster tails off the tyres, torn sheets, mist that hangs and drifts, bubbles, foam patches on the surface. `main.rs` `Fx::from_car` turns the car's speed, wheel slip and how deep each tyre is into spawn rates and velocities, plus a big splash when the body hits the water. |

## Cost (what to watch at 60 fps)

- Ripples: 2 steps of one 512 x 512 compute dispatch per frame, ~0.1 ms on a mid-range GPU.
- Particles: one dispatch over the whole pool; drawing them is mostly overdraw from mist, so mist is few and faint. LOW keeps 8k, HIGH 24k, ULTRA 49k.
- Water surface: one 68k-vertex mesh; the fragment shader is the big cost (SSR: 0 / 20 / 32 steps on LOW / HIGH / ULTRA).
- Scene copy: one colour and one depth copy per frame.
