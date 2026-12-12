# Recorded sound effects

Drop 16-bit PCM WAV files here (any sample rate, mono or stereo) named `<kind>_<n>.wav`, n = 1..9.
Each kind with at least one file plays the recordings (a random take each time) instead of the
synthesised version:

| kind | when |
|---|---|
| `hit_light` | knocks and light crashes |
| `hit_heavy` | hard crashes (falls back to `hit_light`) |
| `glass` | glass breaking on a hard crash |
| `land` | landing a jump |
| `bottom` | suspension hitting the bump stop |
| `scrape` | loop: the body dragging on the ground |
| `gravel` | loop: tyres rolling on gravel, under the synthesised stones (only `gravel_1` is used) |

Loops use only take 1. `cargo test shipped_recordings` checks every kind loads and plays at about
the level of the synth it replaces, and writes what it heard to `target/audio/rec_*.wav`.

Only use recordings you may redistribute (CC0 / public domain preferred) and list each one in
`../CREDITS.md` with its source and licence.
