// Apex Rally rooms: a Worker that hands each room to its own Durable Object, which relays car
// snapshots between the players in it. The server never runs the car physics: each game simulates
// its own car and the server only passes the results on (and sanity-checks lap times).
//
//   GET  /             "up" check, handy after a deploy
//   WS   /create       opens a new room with a fresh 5-letter code and joins it
//   WS   /room/<CODE>  joins an open room
//   GET  /panel        the host's control panel, a web page made for a phone (src/panel.html)
//   *    /admin/...    what the panel calls; every call needs the ADMIN_KEY secret (see Lobby)
//
// Messages are JSON with a "type" tag, exactly as src/net.rs in the game defines them.
// Bump PROTOCOL here and in net.rs together.

import { DurableObject } from "cloudflare:workers";
import PANEL from "./panel.html";
import { PICTURES, STAGES } from "./stages";

const PROTOCOL = 2;
const MAX_PLAYERS = 16;
/// a 2.6 km stage cannot be driven faster than this
const FASTEST_LAP = 60;
/// an empty room is forgotten after this long
const EMPTY_ROOM_MS = 10 * 60 * 1000;
/// no 0/O, 1/I/L: codes get read out loud and typed
const CODE_LETTERS = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LEN = 5;
/// the most money the panel can send in one go
const MAX_GIFT = 10_000_000;
/// a panel password shorter than this is refused (the panel stays off)
const MIN_KEY_LEN = 8;
/// wrong passwords from one address before it is locked out, and for how long
const MAX_FAILS = 8;
const LOCKOUT_MS = 15 * 60 * 1000;

interface Env {
  ROOMS: DurableObjectNamespace;
  LOBBY: DurableObjectNamespace;
  /// the control panel's password: a secret set in the Cloudflare dashboard, never in the repo
  ADMIN_KEY?: string;
}

type PlayerInfo = { name: string; car: string; paint: number };
type Msg =
  | { type: "hello"; protocol: number; room: string; stage: string; player: PlayerInfo }
  | { type: "welcome"; protocol: number; id: number; room: string; stage: string }
  | { type: "refused"; reason: string }
  | { type: "joined"; id: number; player: PlayerInfo }
  | { type: "left"; id: number }
  | { type: "snap"; id: number; snap: unknown }
  | { type: "lap"; id: number; time: number }
  | { type: "stage"; id: number; stage: string }
  | { type: "bump"; id: number; to: number; dv: [number, number, number] }
  | { type: "nuke"; id: number; pos: [number, number, number]; fwd: [number, number, number] }
  // from the host's control panel (id 0 means the host); older games just ignore these
  | { type: "gift"; amount: number }
  | { type: "notice"; text: string };

/// What the lobby keeps about each open room, for the panel's list.
type RoomSummary = { code: string; stage: string; players: { id: number; name: string; car: string }[]; updated: number };

function newCode(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(CODE_LEN));
  return Array.from(bytes, (b) => CODE_LETTERS[b % CODE_LETTERS.length]).join("");
}

function cleanCode(s: string): string | null {
  const c = s.toUpperCase();
  return c.length === CODE_LEN && [...c].every((ch) => CODE_LETTERS.includes(ch)) ? c : null;
}

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", "cache-control": "no-store" } });
}

function lobby(env: Env): DurableObjectStub {
  return env.LOBBY.get(env.LOBBY.idFromName("lobby"));
}

export default {
  async fetch(req: Request, env: Env): Promise<Response> {
    const url = new URL(req.url);
    if (url.pathname === "/") return new Response(`Apex Rally rooms: up (protocol ${PROTOCOL})\n`);
    if (url.pathname === "/panel" || url.pathname === "/panel/") {
      return new Response(PANEL, {
        headers: {
          "content-type": "text/html; charset=utf-8",
          "cache-control": "no-store",
          // the page only ever talks to this server, and nobody can frame it
          "content-security-policy": "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
          "x-frame-options": "DENY",
          "referrer-policy": "no-referrer",
        },
      });
    }
    const pic = url.pathname.match(/^\/panel\/map\/([a-z0-9]+)\.jpg$/);
    if (pic && Object.hasOwn(PICTURES, pic[1])) {
      return new Response(PICTURES[pic[1]], { headers: { "content-type": "image/jpeg", "cache-control": "public, max-age=86400" } });
    }
    // every admin call goes through the lobby, which checks the password and counts wrong ones
    if (url.pathname.startsWith("/admin/")) {
      const ip = req.headers.get("CF-Connecting-IP") ?? "local";
      const headers = new Headers(req.headers);
      headers.set("x-apex-ip", ip);
      return lobby(env).fetch(new Request(`https://lobby${url.pathname}`, { method: req.method, headers, body: req.method === "POST" ? await req.text() : undefined }));
    }
    const ws = req.headers.get("Upgrade")?.toLowerCase() === "websocket";

    if (url.pathname === "/create") {
      if (!ws) return new Response("expected a websocket", { status: 426 });
      const code = await claimRoom(env, "");
      if (!code) return new Response("could not find a free room code", { status: 503 });
      return env.ROOMS.get(env.ROOMS.idFromName(code)).fetch(new Request(`https://room/connect?code=${code}`, req));
    }

    const m = url.pathname.match(/^\/room\/([A-Za-z0-9]{1,16})$/);
    if (m) {
      if (!ws) return new Response("expected a websocket", { status: 426 });
      const code = cleanCode(m[1]);
      // a code that can never exist still gets a socket, so the game can show why
      if (!code) return refusedSocket(`"${m[1].slice(0, 16)}" is not a room code`);
      return env.ROOMS.get(env.ROOMS.idFromName(code)).fetch(new Request(`https://room/connect?code=${code}`, req));
    }
    return new Response("Apex Rally rooms", { status: 404 });
  },
};

/// Open a room with a fresh code (on `stage`, or whatever the first player brings if empty).
async function claimRoom(env: Env, stage: string): Promise<string | null> {
  // try again on the rare clash with a room that is already open
  for (let i = 0; i < 8; i++) {
    const code = newCode();
    const room = env.ROOMS.get(env.ROOMS.idFromName(code));
    const claim = await room.fetch(`https://room/claim?code=${code}&stage=${encodeURIComponent(stage)}`, { method: "POST" });
    if (claim.ok) return code;
  }
  return null;
}

/// A socket that says why and closes: a plain HTTP error would reach the game as "handshake failed".
function refusedSocket(reason: string): Response {
  const [client, server] = Object.values(new WebSocketPair());
  server.accept();
  server.send(JSON.stringify({ type: "refused", reason } satisfies Msg));
  server.close(1008, reason.slice(0, 120));
  return new Response(null, { status: 101, webSocket: client });
}

/// Compare without giving away, by timing, how much of a guess was right.
async function sameKey(a: string, b: string): Promise<boolean> {
  const enc = new TextEncoder();
  const [ha, hb] = await Promise.all([crypto.subtle.digest("SHA-256", enc.encode(a)), crypto.subtle.digest("SHA-256", enc.encode(b))]);
  return crypto.subtle.timingSafeEqual(ha, hb);
}

/// The one Durable Object that knows every open room (rooms tell it when they change), and that
/// answers the control panel. Every panel call must carry `Authorization: Bearer <ADMIN_KEY>`.
/// With no ADMIN_KEY set (or a short one) the panel is off. An address that gets the password
/// wrong MAX_FAILS times is locked out for LOCKOUT_MS.
export class Lobby extends DurableObject<Env> {
  async fetch(req: Request): Promise<Response> {
    const url = new URL(req.url);
    // rooms reporting in (only reachable from inside this Worker, never from the internet)
    if (url.pathname === "/report") {
      const r = (await req.json()) as RoomSummary & { gone?: boolean };
      if (r.gone) await this.ctx.storage.delete(`room:${r.code}`);
      else await this.ctx.storage.put(`room:${r.code}`, { ...r, updated: Date.now() } satisfies RoomSummary);
      return new Response("ok");
    }
    if (!url.pathname.startsWith("/admin/")) return new Response("not found", { status: 404 });

    const key = this.env.ADMIN_KEY ?? "";
    if (key.length < MIN_KEY_LEN) return json({ error: "The control panel is switched off. Set the ADMIN_KEY secret on the Worker in Cloudflare (at least 8 characters)." }, 503);
    const ip = req.headers.get("x-apex-ip") ?? "?";
    const fails = ((await this.ctx.storage.get(`fail:${ip}`)) as { n: number; until: number } | undefined) ?? { n: 0, until: 0 };
    if (fails.n >= MAX_FAILS && Date.now() < fails.until) return json({ error: "Too many wrong passwords. Try again in 15 minutes." }, 429);
    const given = (req.headers.get("Authorization") ?? "").replace(/^Bearer\s+/i, "");
    if (!(await sameKey(given, key))) {
      const n = Date.now() < fails.until ? fails.n + 1 : 1;
      await this.ctx.storage.put(`fail:${ip}`, { n, until: Date.now() + LOCKOUT_MS });
      return json({ error: "Wrong password." }, 401);
    }
    if (fails.n) await this.ctx.storage.delete(`fail:${ip}`);

    return this.admin(req, url.pathname.slice("/admin".length));
  }

  private async admin(req: Request, path: string): Promise<Response> {
    const body = req.method === "POST" ? ((await req.json().catch(() => ({}))) as Record<string, unknown>) : {};
    if (path === "/check") return json({ ok: true });
    if (path === "/rooms" && req.method === "GET") {
      const all = await this.ctx.storage.list<RoomSummary>({ prefix: "room:" });
      const rooms = [...all.values()]
        // a room that has said nothing for a day is long gone (its own alarm missed telling us)
        .filter((r) => Date.now() - r.updated < 24 * 3600 * 1000)
        .sort((a, b) => b.players.length - a.players.length || b.updated - a.updated);
      return json({ rooms, stages: STAGES });
    }
    if (path === "/create" && req.method === "POST") {
      const stage = String(body.stage ?? "");
      if (!STAGES.some((s) => s.id === stage)) return json({ error: "Unknown map." }, 400);
      const code = await claimRoom(this.env, stage);
      return code ? json({ code }) : json({ error: "Could not find a free room code." }, 503);
    }
    const m = path.match(/^\/room\/([A-Za-z0-9]{5})(\/[a-z]+)?$/);
    const code = m && cleanCode(m[1]);
    if (!code) return json({ error: "Not found." }, 404);
    const action = m[2] ?? "";
    if (action === "/stage" && !STAGES.some((s) => s.id === body.stage)) return json({ error: "Unknown map." }, 400);
    const room = this.env.ROOMS.get(this.env.ROOMS.idFromName(code));
    const res = await room.fetch(`https://room/admin${action}?code=${code}`, { method: req.method, body: req.method === "POST" ? JSON.stringify(body) : undefined });
    // a room that is gone takes itself off the list
    if (res.status === 404) await this.ctx.storage.delete(`room:${code}`);
    return new Response(res.body, { status: res.status, headers: { "content-type": "application/json", "cache-control": "no-store" } });
  }
}

/// Who a socket belongs to, kept on the socket so it survives the object hibernating.
type Tag = { id: number; player?: PlayerInfo; best?: number };

export class Room extends DurableObject<Env> {
  /// each player's latest speed in km/h, for the panel (lost if the room hibernates; that's fine)
  private speeds = new Map<number, number>();

  async fetch(req: Request): Promise<Response> {
    const url = new URL(req.url);
    const code = url.searchParams.get("code") ?? "";
    if (url.pathname === "/claim") {
      if (await this.ctx.storage.get("open")) return new Response("taken", { status: 409 });
      const stage = (url.searchParams.get("stage") ?? "").slice(0, 32);
      await this.ctx.storage.put({ open: true, code, stage });
      // forgotten again if nobody ever arrives
      await this.ctx.storage.setAlarm(Date.now() + EMPTY_ROOM_MS);
      await this.report();
      return new Response("ok");
    }
    if (url.pathname.startsWith("/admin")) return this.admin(req, url.pathname.slice("/admin".length));
    if (!(await this.ctx.storage.get("open"))) return refusedSocket(`No room with code ${code}. Check the code, or create a new room.`);
    const [client, server] = Object.values(new WebSocketPair());
    const ids = this.ctx.getWebSockets().map((ws) => (ws.deserializeAttachment() as Tag).id);
    const id = ids.length ? Math.max(...ids) + 1 : 1;
    this.ctx.acceptWebSocket(server);
    server.serializeAttachment({ id } satisfies Tag);
    return new Response(null, { status: 101, webSocket: client });
  }

  /// The control panel, already let in by the lobby.
  private async admin(req: Request, action: string): Promise<Response> {
    if (!(await this.ctx.storage.get("open"))) return json({ error: "That room is closed." }, 404);
    const body = req.method === "POST" ? ((await req.json().catch(() => ({}))) as Record<string, unknown>) : {};
    const target = (id: unknown) => this.players().filter((p) => !id || p.tag.id === Number(id));
    switch (action) {
      case "":
        return json(await this.info());
      case "/stage": {
        const stage = String(body.stage).slice(0, 32);
        await this.ctx.storage.put("stage", stage);
        this.broadcast(null, { type: "stage", id: 0, stage });
        await this.report();
        return json(await this.info());
      }
      case "/gift": {
        const amount = Math.floor(Number(body.amount));
        if (!(amount >= 1 && amount <= MAX_GIFT)) return json({ error: `Money must be between 1 and ${MAX_GIFT.toLocaleString("en-US")}.` }, 400);
        const to = target(body.to);
        if (!to.length) return json({ error: "Nobody to send it to." }, 400);
        for (const p of to) this.send(p.ws, { type: "gift", amount });
        return json({ ok: true, sent: to.length });
      }
      case "/say": {
        const text = String(body.text ?? "").trim().slice(0, 60);
        if (!text) return json({ error: "Type a message first." }, 400);
        this.broadcast(null, { type: "notice", text });
        return json({ ok: true });
      }
      case "/kick": {
        const to = this.players().filter((p) => p.tag.id === Number(body.id));
        for (const p of to) {
          this.refuse(p.ws, "The host removed you from the room.");
          this.leave(p.ws);
        }
        await this.report();
        return json(await this.info());
      }
      case "/close": {
        for (const p of this.ctx.getWebSockets()) this.refuse(p, "The host closed the room.");
        await this.tellLobby({ gone: true });
        await this.ctx.storage.deleteAlarm();
        await this.ctx.storage.deleteAll();
        return json({ ok: true });
      }
    }
    return json({ error: "Not found." }, 404);
  }

  private async info() {
    const stage = String((await this.ctx.storage.get("stage")) ?? "");
    const code = String((await this.ctx.storage.get("code")) ?? "");
    const players = this.players().map((p) => ({ id: p.tag.id, ...p.tag.player!, best: p.tag.best ?? null, kmh: this.speeds.get(p.tag.id) ?? null }));
    return { code, stage, players };
  }

  /// Tell the lobby who is in here now, for the panel's list of rooms.
  private async report() {
    const code = String((await this.ctx.storage.get("code")) ?? "");
    if (!code) return;
    const stage = String((await this.ctx.storage.get("stage")) ?? "");
    const players = this.players().map((p) => ({ id: p.tag.id, name: p.tag.player!.name, car: p.tag.player!.car }));
    await this.tellLobby({ code, stage, players });
  }

  private async tellLobby(r: Partial<RoomSummary> & { gone?: boolean }) {
    if (!r.code) r.code = String((await this.ctx.storage.get("code")) ?? "");
    if (!r.code) return;
    try {
      await this.env.LOBBY.get(this.env.LOBBY.idFromName("lobby")).fetch("https://lobby/report", { method: "POST", body: JSON.stringify(r) });
    } catch {
      // the list is only for the panel; driving carries on without it
    }
  }

  async webSocketMessage(ws: WebSocket, data: string | ArrayBuffer) {
    if (typeof data !== "string" || data.length > 4096) return;
    let msg: Msg;
    try {
      msg = JSON.parse(data);
    } catch {
      return;
    }
    const tag = ws.deserializeAttachment() as Tag;
    switch (msg.type) {
      case "hello": {
        if (msg.protocol !== PROTOCOL) return this.refuse(ws, `The server is on a different version of the game (${PROTOCOL}, yours ${msg.protocol}). Update the game.`);
        const others = this.players().filter((p) => p.ws !== ws);
        if (others.length >= MAX_PLAYERS) return this.refuse(ws, "That room is full.");
        // whoever opens the room picks the stage; everyone who joins drives it too
        let stage = String((await this.ctx.storage.get("stage")) ?? "");
        if (!stage) {
          stage = String(msg.stage).slice(0, 32);
          await this.ctx.storage.put("stage", stage);
        }
        const room = String((await this.ctx.storage.get("code")) ?? "");
        const player = { name: String(msg.player?.name ?? "Driver").slice(0, 24) || "Driver", car: String(msg.player?.car ?? "").slice(0, 32), paint: Number(msg.player?.paint) | 0 };
        ws.serializeAttachment({ ...tag, player } satisfies Tag);
        await this.ctx.storage.deleteAlarm();
        this.send(ws, { type: "welcome", protocol: PROTOCOL, id: tag.id, room, stage });
        for (const o of others) this.send(ws, { type: "joined", id: o.tag.id, player: o.tag.player! });
        this.broadcast(ws, { type: "joined", id: tag.id, player });
        await this.report();
        return;
      }
      case "snap": {
        if (!tag.player) return;
        const vel = (msg.snap as { vel?: unknown })?.vel;
        if (Array.isArray(vel) && vel.length === 3) {
          const kmh = Math.hypot(...vel.map(Number)) * 3.6;
          if (Number.isFinite(kmh)) this.speeds.set(tag.id, Math.round(kmh));
        }
        // the server says who sent it, never the client
        return this.broadcast(ws, { type: "snap", id: tag.id, snap: msg.snap });
      }
      case "lap":
        if (!tag.player || !(msg.time >= FASTEST_LAP)) return;
        if (!(tag.best! <= msg.time)) ws.serializeAttachment({ ...tag, best: msg.time } satisfies Tag);
        return this.broadcast(null, { type: "lap", id: tag.id, time: msg.time });
      case "bump": {
        // a crash, worked out by the game that saw it first: only the car that was hit hears it
        if (!tag.player || !Array.isArray(msg.dv) || msg.dv.length !== 3) return;
        const dv = msg.dv.map(Number) as [number, number, number];
        if (!dv.every(Number.isFinite) || Math.hypot(...dv) > 40) return;
        const target = this.players().find((p) => p.tag.id === msg.to);
        if (target && target.ws !== ws) this.send(target.ws, { type: "bump", id: tag.id, to: msg.to, dv });
        return;
      }
      case "nuke": {
        // the Doomsday went off: everyone else in the room sees it (games that predate it ignore it)
        if (!tag.player || !Array.isArray(msg.pos) || msg.pos.length !== 3 || !Array.isArray(msg.fwd) || msg.fwd.length !== 3) return;
        const pos = msg.pos.map(Number) as [number, number, number];
        const fwd = msg.fwd.map(Number) as [number, number, number];
        if (![...pos, ...fwd].every(Number.isFinite) || Math.hypot(...pos) > 1e5) return;
        return this.broadcast(ws, { type: "nuke", id: tag.id, pos, fwd });
      }
      case "stage": {
        if (!tag.player) return;
        const stage = String(msg.stage).slice(0, 32);
        await this.ctx.storage.put("stage", stage);
        this.broadcast(null, { type: "stage", id: tag.id, stage });
        await this.report();
        return;
      }
      // gift and notice only ever come from the panel, never from a game
    }
  }

  async webSocketClose(ws: WebSocket, code: number, reason: string) {
    this.leave(ws);
    await this.report();
    try {
      ws.close(code === 1005 ? 1000 : code, reason);
    } catch {}
  }

  async webSocketError(ws: WebSocket) {
    this.leave(ws);
    await this.report();
  }

  async alarm() {
    // still empty: forget the room so its code can be used again
    if (this.players().length === 0) {
      await this.tellLobby({ gone: true });
      await this.ctx.storage.deleteAll();
    }
  }

  private leave(ws: WebSocket) {
    const tag = ws.deserializeAttachment() as Tag;
    // so a second close or error does not say it twice
    ws.serializeAttachment({ id: tag.id } satisfies Tag);
    this.speeds.delete(tag.id);
    if (tag.player) this.broadcast(ws, { type: "left", id: tag.id });
    if (this.players().filter((p) => p.ws !== ws).length === 0) this.ctx.storage.setAlarm(Date.now() + EMPTY_ROOM_MS);
  }

  private players() {
    return this.ctx
      .getWebSockets()
      .map((ws) => ({ ws, tag: ws.deserializeAttachment() as Tag }))
      .filter((p) => p.tag.player);
  }

  private refuse(ws: WebSocket, reason: string) {
    this.send(ws, { type: "refused", reason });
    try {
      ws.close(1008, reason.slice(0, 120));
    } catch {}
  }

  private send(ws: WebSocket, msg: Msg) {
    try {
      ws.send(JSON.stringify(msg));
    } catch {
      // gone already; webSocketClose tidies up
    }
  }

  private broadcast(except: WebSocket | null, msg: Msg) {
    const text = JSON.stringify(msg);
    for (const p of this.players()) {
      if (p.ws === except) continue;
      try {
        p.ws.send(text);
      } catch {}
    }
  }
}
