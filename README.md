# Apex Rally

A rally driving game for Windows written in Rust with wgpu. The physics, graphics, sound, car and map are all made in code.

![Apex Rally](docs/preview.jpg)

## Features

- Title screen, main menu, pause and settings menus in a Forza Horizon style
- Two modes: **Time Attack** (timer, pace notes, best-lap ghost) and **Free Roam** (just drive)
- Graphics presets: Performance, Balanced (default), Quality, Ultra. All but Ultra lower the 3D
  resolution automatically when the frame rate drops below about 40, and the HUD always stays sharp
- HUD styles: Minimal (speed, revs, minimap, timer), Full (adds tyres, G-force, pedals) and Off
- Gravel stage with two tarmac stretches that blend into the gravel at each end
- Updates itself: the game checks for a new build, shows *Update needed*, and U downloads and installs it

- Car physics at 1000 steps per second: tyre slip, suspension, turbo, differentials, gearbox, driving assists
- Tyres dig real ruts into the gravel, which stay there and affect the car
- A 2.6 km forest stage with jumps, solid trees and rocks
- Rain with puddles and lightning; morning, midday, sunset and night
- Lap timer, splits, saved best lap with a ghost car, and spoken pace notes
- Engine, tyre and weather sounds generated live

## Play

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
| E / Q | Shift up / down |
| F1 | Show controls |
| F2 / F4 | HUD style / graphics preset |
| U | Install an update, when one is offered |
| F11 | Full screen |
| Esc | Pause menu (A / D change a setting) |

Gamepads work too, but have not been tested much.

## Cars

Each car is a text file in `assets/cars`. Copy one and change the numbers to make your own.

## Tests

```
cargo test --release
```

Asset credits are in `assets/CREDITS.md` and `assets/audio/CREDITS.md`.
