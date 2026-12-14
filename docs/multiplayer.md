# Multiplayer

Create a room, share its 5-letter code, and everyone who types the code drives the same stage
together, live. In the game: **Main menu > Multiplayer**.

- **Driving as** (top right): your name, shown over your car to the others. Click it to change it,
  Enter to save.
- **Create room**: opens a room on the stage you have picked and shows its code.
- **Join room**: just start typing a friend's code (no need to click a box first); it joins as soon
  as the 5th letter is in. Or press **Ctrl+V** / **Paste code** to paste it from a chat message.
  You switch to the room's stage.
- In a room: the code is shown big with a **Copy** button (or **Ctrl+C**) so you can paste it to
  friends, and the **Drivers** list shows who is in, with their car, paint and best lap. Then
  **Drive**, switch **Mode** (Free Roam or Time Attack), or **Leave room**. Picking a
  stage in the Stages tab changes it for everyone in the room. Lap times and people joining and
  leaving pop up while you drive.

Up to 16 cars per room. Cars crash into each other: shunt someone and they get shoved, and both
cars take damage. Cars that start on the same line, or are put back on the road on top of each
other, pass through each other until they are apart. Other cars are drawn with your car's body in
their own paint.

## Putting the server online (one time, about 10 minutes)

The rooms run on **Cloudflare Workers** with **Durable Objects** (one per room). The free plan is
enough for playing with friends: each driver costs about one request a second, and the free
plan allows 100,000 a day, so roughly 25 driver-hours a day.

You only need to do this once. Nobody else needs an account: players just get the game.

Everything happens in the browser: Cloudflare builds and deploys the server straight from this
GitHub repository, so nothing needs installing on your PC.

### 1. Make a Cloudflare account

Sign up at <https://dash.cloudflare.com/sign-up> (free). The first time you open
**Workers & Pages** it asks you to pick a `workers.dev` subdomain, for example `merik`. Pick one.

### 2. Import the repository

1. In the Cloudflare dashboard open **Workers & Pages** and choose **Create application**.
2. Choose **Import a repository** (GitHub). Sign in to GitHub when asked and let the Cloudflare
   app see `plasmix2/rust_car_engine` (you can give it this one repository only).
3. Pick `rust_car_engine` and fill in:
   - **Project name**: `apex-rally-rooms` (it must match `name` in `server/wrangler.toml`,
     or the build fails)
   - **Branch**: `main`. Before the multiplayer pull request is merged, use
     `claude/multiplayer-rooms` instead, and switch it to `main` afterwards under the Worker's
     **Settings > Build**.
   - **Build command**: leave empty
   - **Deploy command**: `npx wrangler deploy` (the default)
   - **Root directory** (under Advanced settings): `server`
4. **Save and Deploy**. The first build takes a minute or two.

The Durable Objects the rooms need are on the free plan (`server/wrangler.toml` already asks for
the free, SQLite kind). No API keys or secrets are needed.

### 3. Check it is up

When the build is green, the Worker's page shows its address, like
`https://apex-rally-rooms.merik.workers.dev`. Open it: it should say
`Apex Rally rooms: up (protocol 2)`.

From now on, every push to that branch that changes the server redeploys it by itself.

### 4. Point the game at the server

So every released build knows the address:

1. On GitHub, open the repository's **Settings > Secrets and variables > Actions**.
2. Choose the **Variables** tab (not Secrets) and **New repository variable**.
3. Name: `APEX_SERVER`. Value: the address from step 3, e.g.
   `https://apex-rally-rooms.merik.workers.dev`.

The next release (the next merge to `main`, or **Actions > Release > Run workflow**) has it built in,
and everyone's game picks it up through the auto-update.

To try it before a release, either start the game with the `APEX_SERVER` environment variable set
to the address, or add this line to `settings.toml` next to the game:

```toml
server = "https://apex-rally-rooms.merik.workers.dev"
```

### 5. Play

Open **Multiplayer**, **Create room**, press **Copy** and send the code to a friend. They open
**Multiplayer** and type or paste the code; it joins by itself.

### Updating the server later

Cloudflare redeploys it on every push to the branch it watches. If `PROTOCOL` changed, the
server and the game release go out together when the change is merged, and older games are
turned away with "update the game" until they auto-update.

### Deploying from a terminal instead

If you ever prefer it: install Node.js, then in `server/` run `npm install`,
`npx wrangler login` (signs in through the browser) and `npx wrangler deploy`.

### Testing on your own computer (needs Node.js)

```bash
cd server
npx wrangler dev          # runs the rooms on http://localhost:8787
```

Then run the game with `server = "http://localhost:8787"` in `settings.toml`. Two copies of the
game on one computer can join the same room.

## Control panel on your phone

The server has a web page for the host: open
`https://apex-rally-rooms.<your-subdomain>.workers.dev/panel` on your phone. From it you can:

- see every open room and who is driving in it (car, speed, best lap)
- open a new room on any map and copy its code to send to friends
- change the map for everyone in a room
- give money to one driver or everyone in a room (straight into their bank, up to $10,000,000 at a time)
- put a message on everyone's screen
- kick a driver, or close a room

Tip: in your phone's browser choose **Share > Add to Home Screen** (iPhone) or **Add to Home
screen** (Android), and it opens like an app.

### Setting the password (one time, about 2 minutes)

The panel is locked until you give it a password, and only someone with that password can use it.
The password lives in Cloudflare as a *secret*: it is never in the game, on GitHub, or in this
repository.

1. In the Cloudflare dashboard open **Workers & Pages** and pick **apex-rally-rooms**.
2. Open **Settings**, then **Variables and Secrets**, and choose **Add**.
3. Type: **Secret**. Variable name: `ADMIN_KEY`. Value: your password. Use a long one nobody
   could guess, like four random words (`purple-tractor-oven-glacier`). At least 8 characters,
   or the panel stays off.
4. **Deploy**. Open `/panel` on your phone and type the password once. With
   "Remember on this phone" ticked you stay signed in; **Lock** signs you out.

To change the password, edit `ADMIN_KEY` the same way. Phones that had the old one are asked again.

### How it is kept safe

- Every panel action checks the password on the server. The page itself holds no power: without
  the password the server answers "Wrong password" and does nothing.
- After 8 wrong passwords from one internet address, that address is locked out for 15 minutes.
- Players' games can't send money or change other people's rooms: money only comes from the
  panel, and the server caps each gift.
- The page only talks to your own server, over HTTPS.

### How the panel works

- `GET /panel` serves `server/src/panel.html`; `/panel/map/<id>.jpg` are the game's stage pictures.
- `/admin/...` calls go to the `Lobby` Durable Object, which checks `Authorization: Bearer
  <ADMIN_KEY>` (timing-safe), counts wrong guesses, and keeps the list of open rooms (each room
  tells it when players join or leave or the map changes).
- Room actions reach the room's own Durable Object, which sends the game `stage` (from id 0, "the
  host"), `gift` and `notice` messages, or `refused` to kick. Older games ignore `gift` and
  `notice`, so no `PROTOCOL` bump was needed.
- The map list is `server/src/stages.ts`. A new stage must be added there too (the game test
  `panel_knows_every_stage` checks).
- Testing on your own computer: put `ADMIN_KEY="something-long"` in `server/.dev.vars` (ignored by
  git), run `npx wrangler dev`, and open <http://localhost:8787/panel>.

## How it works

- Every game simulates **its own car** and sends a small snapshot of it (position, rotation,
  speed, steering, revs, lights) 20 times a second.
- A **Cloudflare Worker** (`server/`) gives each room its own **Durable Object**. It relays the
  snapshots over WebSockets to everyone else in the room. It never runs the car physics.
- Other cars are drawn 0.12 s in the past, blended smoothly between the snapshots either side of
  that moment, so network jitter doesn't show. Cars close to yours are drawn where they are now
  instead (carried on from their last snapshot), so a crash looks like the cars touched.
- **Crashes**: each game moves only its own car. The car you hit is a box where it is now; the
  game that sees the two touch first works out the bounce for both cars (`Vehicle::collide_car`),
  takes its own share and sends the other car its share in a `bump` message. For 0.3 s after a
  crash the two only keep apart without bouncing again, so one crash counts once even though each
  side hears about the other a little late.

### The server (`server/src/index.ts`)

| Address | What it does |
|---|---|
| `GET /` | says it is up, and its protocol version |
| `WS /create` | makes a new room with a fresh code (no 0/O or 1/I/L) and joins it |
| `WS /room/<CODE>` | joins an open room; unknown codes are refused with a message |
| `GET /panel` | the host's control panel (see above) |
| `/admin/...` | what the panel calls; needs the `ADMIN_KEY` password |

The room:
- stamps each message with the sender's real id
- remembers the stage (set by whoever opens the room, changed by anyone with a `stage` message)
- turns away wrong protocol versions and full rooms (16)
- drops impossible lap times
- passes a `bump` only to the car that was hit
- forgets itself 10 minutes after the last player leaves, so the code can be used again

### In the game

| File | What it is |
|---|---|
| `src/net.rs` | messages (`hello`, `welcome`, `refused`, `joined`, `left`, `snap`, `lap`, `stage`, `bump`), `Session` (who is in the room, sending our car, collecting theirs) and `RemoteCar` (drawing a car between snapshots) |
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

1. Draw each car with its own body shape (today everyone is drawn with your car's body).
2. Leaderboards and downloadable ghosts: a plain Worker with D1. Each lap's `InputFrame`s are
   uploaded so a lap can be replayed and checked.
