# Multiplayer (groundwork)

Not switched on yet. The game always runs offline; this is the shape it will take.

## How it works

- Every game simulates **its own car** and sends a small snapshot of it (position, rotation,
  speed, steering, revs, lights) 20 times a second.
- A **Cloudflare Worker** (`server/`) gives each room its own **Durable Object**. It relays the
  snapshots over WebSockets to everyone else in the room. It never runs the car physics.
- Other cars are drawn 0.12 s in the past, blended smoothly between the snapshots either side of
  that moment, so network jitter doesn't show. The best-lap ghost is already drawn this way.

## In the game (`src/net.rs`)

| Piece | What it is |
|---|---|
| `CarSnapshot` | one car at one moment |
| `InputFrame` | one tick of driver input, packed into 8 bytes (for replays and checks later) |
| `Msg` | every message, JSON with a `type` tag: `hello`, `welcome`, `refused`, `joined`, `left`, `snap`, `lap` |
| `Transport` | how messages travel. `Offline` today, a WebSocket later |
| `RemoteCar` | someone else's car and how to draw it between snapshots |
| `Session` | the room: who is in it, sending our car, collecting theirs |

`PROTOCOL` is in both `src/net.rs` and `server/src/index.ts`. Bump both whenever a message
changes. A game on the wrong version is refused and told to update.

## The server (`server/`)

```bash
cd server
npm install
npx wrangler dev        # local test on ws://localhost:8787/room/<name>
npx wrangler deploy     # needs a Cloudflare account
```

The room:
- stamps each message with the sender's real id
- turns away wrong protocol versions, full rooms (16) and players on a different stage
- drops impossible lap times

## Still to do

1. A WebSocket `Transport` in the game, plus a "Join room" menu.
2. Draw other players as full cars in their own paint, not see-through ghosts.
3. Leaderboards and downloadable ghosts: a plain Worker with D1. Each lap's `InputFrame`s are
   uploaded so a lap can be replayed and checked.
