# Recorded sound effects

Drop 16-bit PCM WAV files here (any sample rate, mono or stereo) named `<kind>_<n>.wav`, n = 1..24.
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
| `gravel` | loop: tyres rolling on gravel, under the synthesised stones |
| `hit_rock` | on top of the crash when the car strikes a boulder |
| `grind` | metal screech: hitting a guardrail, and as the body starts to drag on the ground |
| `debris` | bits clattering down a moment after a big crash |
| `thunder` | thunder close by (falls back to the synth) |
| `thunder_far` | distant thunder, for late claps and rumbles with no bolt in sight |
| `rain` | loop: rain all around, outside (the synthesised hiss drops to a third under it) |
| `rain_roof` | loop: rain on the roof, heard only from the cockpit view |
| `snow` | one crunch of snow packing: played over and over under each wheel on snow, faster with speed |
| `snow_bed` | loop: tyres hissing on snow, under the crunches |

Loops pick a random take each time they start from silence. `cargo test shipped_recordings` and `cargo test recorded_weather` check every kind loads and plays at about
the level of the synth it replaces, and writes what it heard to `target/audio/rec_*.wav`.

Only use recordings you may redistribute (CC0 / public domain preferred) and list each one in
`../CREDITS.md` with its source and licence.
