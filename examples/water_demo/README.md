# Water demo

A stand-alone preview of the new water, before it goes into the game. Run it with
`cargo run --release --example water_demo` (or `water_demo.exe` on Windows; it needs no other files).

The valley: a mountain lake spills into a river that runs over rapids and a shallow ford, then
widens into an estuary and the sea. The game's rally car (its real driving physics) drives itself
round a road that goes along the beach shallows, through the ford and along the lake shore.

Keys: WASD / arrows drive (switches the autopilot off), P autopilot, C camera, mouse drag to look
round, 1-4 time of day, Q quality (LOW / HIGH / ULTRA), B / F / L jump to the beach / ford / lake,
R back to the road, K / J drop the car into the deep sea / lake (it floats, floods and sinks), F12 screenshot.

Screenshots without a window: `water_demo --shot out.png --spot beach|ford|lake|sea|deep --view
chase|front|side|wheel|low|aerial|under --t SECONDS [--tod 0-3] [--size WxH] [--still] [--eye x,y,z,tx,ty,tz]`.

## How it fits together

| Part | File | What it does |
|---|---|---|
| Valley + water map | `terrain.rs` | One watercourse (lake, river, estuary) with a level, width and depth along it; the land is built round it, so lake, river and sea are one surface and the river's level falls smoothly to sea level at the mouth. Bakes a water texture: level, flow xz, openness to the swell. |
| Ocean waves | `ocean.rs`, `ocean.wgsl` | FFT ocean (Tessendorf): a JONSWAP wind sea plus a long swell, spread round the wind, in three 256 x 256 cascades (233 m, 37 m, 7 m patches) evolved every frame by inverse FFTs on the GPU. Gives choppy displacement (sharp crests, wide troughs), slopes, and foam where the surface folds (Jacobian), kept and thinned over a few seconds. Mip-mapped and sampled anisotropically so far water filters instead of shimmering. |
| Sky | `ocean.wgsl` `cs_sky`, `scene.wgsl` `sky()` | Single scattering through the atmosphere (Rayleigh, Mie, ozone) worked out once per time of day into a panorama; the sky, the reflections and the haze all read it. Clouds: a domain-warped cloud deck, self-shadowed towards the sun, with bright rims when back-lit. |
| Water surface | `water.wgsl` `vs_water`/`fs_water` | Camera-centred ring mesh displaced by the FFT cascades (how much of each depends on openness and depth, so lakes only get wind chop and swells grow then die over the shallows), flow-mapped detail normals on rivers, the ripple field on top. Drawn over a copy of the opaque scene: refraction, Beer-Lambert absorption along the real path through the water (clear turquoise shallows to deep blue), screen-space reflections with a sky fallback, sun glint, light scattered through the backs of waves, foam (shore line from scene depth, waves breaking where they get too tall for the depth, whitecaps from the simulation, rapids, the car's wake) with a lacy texture. From below: Snell's window and total internal reflection. |
| Caustics, wet ground, wet car | `scene.wgsl` | Anything under the water (sea bed, car) gets the crawling light pattern and dimmed sun. Sand darkens and shines near the waterline. The car is soaked up to the highest line the water reached, with drops beading and runs dripping down after it leaves the water. |
| Under water | `scene.wgsl` `underwater_view` | Decided per pixel at the camera's near plane against the real wavy surface, so a camera half in the water shows a clean waterline. Absorption and scattering towards murky blue-green, and light shafts marched through the water. |
| Floating and sinking | `float.rs` | The body is a grid of 45 boxes; each pushes up with the water it displaces and is held back by the water it moves through, at its own place on the car, so it pitches and rolls on the swell (the CPU sums the strongest few hundred waves of the same spectrum, so it rides the waves that are drawn). Water leaks in through the doors and floor; the engine end goes first and in about a minute it is on the bottom. |
| Ripples and wakes | `sim.wgsl` `cs_ripple` | Wave-equation height field, 512 x 512 texels at 25 cm, following the car (addressed modulo the window, so it never has to be copied). Wheels and hull push it down each step, only while they break the surface; foam builds where it churns. |
| Spray | `sim.wgsl` `cs_spawn`/`cs_update`, `water.wgsl` `vs_part`/`fs_part` | GPU particles (up to 49k): rooster tails off the tyres, torn sheets, mist that hangs and drifts, bubbles, foam patches on the surface. `main.rs` `Fx::from_car` turns the car's speed, wheel slip and how deep each tyre is into spawn rates and velocities, plus a big splash when the body hits the water. |

## Cost (what to watch at 60 fps)

- FFT ocean: 3 cascades x (spectrum, 2 x 6 FFT passes of 256 lines, resolve, mips) per frame, ~0.3 ms on a mid-range GPU.
- Sky: only when the time of day changes.
- Ripples: 2 steps of one 512 x 512 compute dispatch per frame, ~0.1 ms on a mid-range GPU.
- Particles: one dispatch over the whole pool; drawing them is mostly overdraw from mist, so mist is few and faint. LOW keeps 8k, HIGH 24k, ULTRA 49k.
- Water surface: one 68k-vertex mesh; the fragment shader is the big cost (SSR: 0 / 20 / 32 steps on LOW / HIGH / ULTRA).
- Scene copy: one colour and one depth copy per frame.
