# Apex Rally

A rally driving game for Windows written in Rust with wgpu. The physics, graphics, sound, car and map are all made in code.

![Apex Rally](docs/preview.jpg)

## Features

- Title screen, main menu, pause and settings menus in a Forza Horizon style, with animated icons,
  gradients and full mouse support
- Eleven stages to pick from (pine forest, ridge, sunset tarmac, midnight woods, storm, frozen pass,
  ocean road, rock garden, and three point-to-point coast roads: clifftop sprint, sunset bay and
  headland run), plus the open world
- **Coast stages**: one road from a start gate to a finish gate along the coast, the sea always on
  one side, mostly tarmac with gravel stretches, and gravel side roads down to the beaches
- **Rock Garden**: a suspension test, moguls, whoops, washboard, potholes and loose rocks all the
  way round
- Garage: five cars to choose from, each with its own paint: the RS Rally hatch, a road coupe, a
  front-drive hot hatch, a V8 4x4 pickup truck and a desert raid truck
- Stages that look and drive differently: rolling hills, sharp mountain ridges with big drops,
  runs of hairpins, rivers crossed on bridges, and tunnels through the hills on Ridge Sprint,
  Midnight Woods and Frozen Pass
- Not all one shape: round loops, a coast road along the sea past beaches, surf and cliffs, and
  point-to-point coast stages from one headland to another (drive into the sea and you are fished
  out and put back on the road)
- Garage: tune the car (suspension, gearing, differentials) with a
  line from each setting to its part on the car
- Two modes: **Time Attack** (timer, pace notes, best-lap ghost) and **Free Roam** (just drive)
- Graphics presets: Potato, Performance, Balanced (default), Quality, Ultra. All but Ultra lower the 3D
  resolution automatically when the frame rate drops below about 40, and the HUD always stays sharp
- HUD styles: Minimal (speed, revs, minimap, timer), Full (adds tyres, G-force, pedals) and Off
- Gravel, tarmac, mud and snow. Mud is slippery and bogs the car down: it ploughs at every wheel in
  it, so one side in a bog pulls the car round, and a rear-drive car can barely crawl through. It
  cakes onto the car the longer you drive through it
- The car gets wet in rain, from spray off a wet road and in mud: the paint darkens and beads with
  water drops that run down the doors. Rubber mud flaps swing with every bump, brake and slide
- The full cabin (dials, switches, seats, cage) is only drawn from the cockpit view
- Updates itself: the game checks for a new build, shows *Update needed*, and U downloads and installs it
- **Multiplayer rooms**: create a room and share its 5-letter code, or join a friend's, then drive
  the stage together and see each other's cars and lap times live (server setup: [docs/multiplayer.md](docs/multiplayer.md))
- **Phone control panel**: the host opens `/panel` on the server from their phone to see rooms,
  change the map, give money, message or kick drivers. Password-protected ([setup](docs/multiplayer.md#control-panel-on-your-phone))

- Car physics at 1000 steps per second: tyre slip, suspension, turbo, differentials, gearbox, driving assists
- Tyres dig real ruts, which stay there and affect the car. Gravel only marks lightly, mud ruts
  deeply, and snow the deepest of all
- 2.6 km stages with jumps, solid trees and boulders. Clip a boulder at speed and the car can roll.
  Small stones are driven over: the wheel rides up them on its suspension instead of stopping the car
- Mid-air adjusting: after take-off, a fresh press of W / S tips the nose down / up, A / D turn the
  car and Space + A / D roll it (a pedal already held at take-off does nothing)
- Rain with puddles and lightning; morning, midday, sunset and night
- Lap timer, splits, saved best lap with a ghost car, and spoken pace notes
- Stage map (M): painted terrain, rivers, bridges, the road coloured by surface, jumps and corners,
  your trail and the ghost. Pan, zoom, and click the road to set a waypoint: a route to it shows on
  the map and the minimap, and in Free Roam you can fast travel there
- Engine, tyre and weather sounds generated live

## Planned

- Better car physics and more tarmac sounds

## Install

Download the latest build from the repository's **Releases** page.

**Windows:** extract `apex-windows.zip` to a folder you can write to (for example `C:\Games\Apex`)
and run `apex.exe`.

**Linux (Mint 20 or newer, Ubuntu 20.04 or newer):** this build starts on the **Potato** preset
for old PCs. In a terminal:

```
tar -xzf ~/Downloads/apex-linux.tar.gz -C /tmp
sh /tmp/apex/install.sh
```

Then start **Apex Rally** from the menu (under Games), or run `apex-rally`. The game is installed in
`~/.local/share/apex-rally`, with no sudo needed. `apex-rally --update` updates it from a terminal,
and `sh ~/.local/share/apex-rally/install.sh --uninstall` removes it.
It uses Vulkan if the graphics card supports it and OpenGL 3.3 otherwise; `WGPU_BACKEND=gl apex-rally`
forces OpenGL.

Both builds check for updates at start-up and offer them in the game.

## Build from source

Install [Rust](https://rustup.rs), then:

```
cargo run --release
```

To drive a different car: `cargo run --release -- assets/cars/coupe.toml`

| Key | Action |
|---|---|
| W / S | Accelerate / brake, then reverse |
| A / D | Steer |
| Space | Handbrake |
| Hold a mouse button and drag | Look around |
| C | Change camera |
| R | Back onto the road |
| Enter | Restart the stage |
| T / P | Time of day / rain |
| L / H | Headlights / horn |
| M | Stage map: drag to pan, scroll to zoom, click the road for a waypoint, right click clears it, C follows the car, F shows the whole stage, Enter drives there (Free Roam) |
| N | Sound on / off |
| E / Q | Shift up / down |
| F1 | Show controls |
| F2 / F4 | HUD style / graphics preset |
| U | Install an update, when one is offered |
| F11 | Full screen |
| Esc | Pause menu (A / D change a setting) |

Gamepads work too, but have not been tested much.

**Steering wheels** (Logitech G920, also G29/G923): the rim steers linearly over its whole turn, the pedals are throttle/brake (clutch is read but the cars have no clutch yet), the paddles shift, A is the handbrake, Menu pauses and the d-pad works as on a gamepad. Force feedback comes from the front tyres. Tweak it under `[wheel]` in settings.toml (it is written there after the first run): `steer_range = 0.5` gives full lock at half the rim's rotation, `invert_steer`, `invert_pedals`, `combined_pedals`, `ffb = 0.7` (0 = off), `invert_ffb`. On Linux the evdev axis/button codes can be changed there too; run with `APEX_WHEEL_DEBUG=1` to print what the wheel reports.

## Cars

Each car is a text file in `assets/cars`. Copy one and change the numbers to make your own.

## Tests

```
cargo test --release
```

Asset credits are in `assets/CREDITS.md` and `assets/audio/CREDITS.md`.

Water: the sea, rivers and lakes use an FFT ocean on Balanced and above (Potato and Performance keep the simple water).
