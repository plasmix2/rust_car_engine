# Multiplayer

Create a room, share its 5-letter code, and everyone who types the code drives the same stage
together, live. In the game: **Main menu > Multiplayer**.

- **Your name**: shown over your car to the others. Type to change it.
- **Create room**: opens a room on the stage you have picked and shows its code.
- **Join room**: type a friend's code and press Enter. You switch to the room's stage.
- In a room: **Drive**, choose **Mode** (Free Roam or Time Attack), or **Leave room**. Picking a
  stage in the Stages tab changes it for everyone in the room. Lap times and people joining and
  leaving pop up while you drive.

Up to 16 cars per room. Cars pass through each other (no car-to-car crashes yet), and other cars
are drawn with your car's body in their own paint.

## Putting the server online (one time, about 15 minutes)

The rooms run on **Cloudflare Workers** with **Durable Objects** (one per room). The free plan is
enough for playing with friends: each driver costs about one request a second, and the free
plan allows 100,000 a day, so roughly 25 driver-hours a day.

You only need to do this once. Nobody else needs an account: players just get the game.

### 1. Make a Cloudflare account

Sign up at <https://dash.cloudflare.com/sign-up> (free). The first time you open **Workers & Pages**
in the dashboard it asks you to pick a `workers.dev` subdomain, for example `merik`. Pick one.

### 2. Install Node.js

Get the LTS version from <https://nodejs.org> and install it. Check it in a terminal (PowerShell on
Windows): `node --version` should print v20 or newer.

### 3. Get the code and install the server's tools

```bash
git clone https://github.com/plasmix2/rust_car_engine
cd rust_car_engine/server
npm install
```

(If you already have the repository, `git pull` and go into its `server` folder.)

### 4. Log in to Cloudflare from the terminal

```bash
npx wrangler login
```

A browser window opens: sign in and press **Allow**. This stores a login on your computer only.
You never need to paste a password or API key anywhere.

### 5. Deploy

```bash
npx wrangler deploy
```

At the end it prints the address of your server, like
`https://apex-rally-rooms.merik.workers.dev`. Open it in a browser: it should say
`Apex Rally rooms: up (protocol 2)`.

No secrets or keys are needed: the server only passes car positions between players.

### 6. Point the game at the server

So every released build knows the address:

1. On GitHub, open the repository's **Settings > Secrets and variables > Actions**.
2. Choose the **Variables** tab (not Secrets) and **New repository variable**.
3. Name: `APEX_SERVER`. Value: the address from step 5, e.g.
   `https://apex-rally-rooms.merik.workers.dev`.

The next release (the next merge to `main`, or **Actions > Release > Run workflow**) has it built in,
and everyone's game picks it up through the auto-update.

To try it before a release, either start the game with the `APEX_SERVER` environment variable set
to the address, or add this line to `settings.toml` next to the game:

```toml
server = "https://apex-rally-rooms.merik.workers.dev"
```

### 7. Play

Open **Multiplayer**, **Create room**, and send the code to a friend. They pick **Join room**,
type the code and press Enter.

### Updating the server later

When `server/` changes, run `npx wrangler deploy` in that folder again. If `PROTOCOL` changed, deploy
the server at the same time as the release, because older games are turned away with "update the
game".

### Testing on your own computer

```bash
cd server
npx wrangler dev          # runs the rooms on http://localhost:8787
```

Then run the game with `server = "http://localhost:8787"` in `settings.toml`. Two copies of the
game on one computer can join the same room.

## How it works

- Every game simulates **its own car** and sends a small snapshot of it (position, rotation,
  speed, steering, revs, lights) 20 times a second.
- A **Cloudflare Worker** (`server/`) gives each room its own **Durable Object**. It relays the
  snapshots over WebSockets to everyone else in the room. It never runs the car physics.
- Other cars are drawn 0.12 s in the past, blended smoothly between the snapshots either side of
  that moment, so network jitter doesn't show.

### The server (`server/src/index.ts`)

| Address | What it does |
|---|---|
| `GET /` | says it is up, and its protocol version |
| `WS /create` | makes a new room with a fresh code (no 0/O or 1/I/L) and joins it |
| `WS /room/<CODE>` | joins an open room; unknown codes are refused with a message |

The room:
- stamps each message with the sender's real id
- remembers the stage (set by whoever opens the room, changed by anyone with a `stage` message)
- turns away wrong protocol versions and full rooms (16)
- drops impossible lap times
- forgets itself 10 minutes after the last player leaves, so the code can be used again

### In the game

| File | What it is |
|---|---|
| `src/net.rs` | messages (`hello`, `welcome`, `refused`, `joined`, `left`, `snap`, `lap`, `stage`), `Session` (who is in the room, sending our car, collecting theirs) and `RemoteCar` (drawing a car between snapshots) |
| `src/ws.rs` | the WebSocket link, on its own thread so the game never waits on the network; and where the server address comes from |
| `src/main.rs` | the Multiplayer screen, room events, handing other cars to the renderer |

The server address is taken from, first match wins: `server` in `settings.toml`, the `APEX_SERVER`
environment variable, then `APEX_SERVER` at build time (the release workflow fills it from the
repository variable).

`PROTOCOL` is in both `src/net.rs` and `server/src/index.ts`. Bump both whenever a message
changes. A game on the wrong version is refused and told to update.

Testing without a window: `apex --server http://localhost:8787 --create --secs 30` prints the room
code and drives; `apex --server http://localhost:8787 --join CODE --shot b.png` joins it and saves a
screenshot with the other car in it.

## Still to do

1. Car-to-car collisions.
2. Draw each car with its own body shape (today everyone is drawn with your car's body).
3. Leaderboards and downloadable ghosts: a plain Worker with D1. Each lap's `InputFrame`s are
   uploaded so a lap can be replayed and checked.
