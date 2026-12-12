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

Only use recordings you may redistribute (CC0 / public domain preferred) and list each one in
`../CREDITS.md` with its source and licence.
