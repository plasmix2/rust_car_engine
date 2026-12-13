// Apex Rally rooms: a Worker that hands each room to its own Durable Object, which relays car
// snapshots between the players in it. The server never runs the car physics: each game simulates
// its own car and the server only passes the results on (and sanity-checks lap times).
//
//   GET  /             "up" check, handy after a deploy
//   WS   /create       opens a new room with a fresh 5-letter code and joins it
//   WS   /room/<CODE>  joins an open room
//
// Messages are JSON with a "type" tag, exactly as src/net.rs in the game defines them.
// Bump PROTOCOL here and in net.rs together.

import { DurableObject } from "cloudflare:workers";

const PROTOCOL = 2;
const MAX_PLAYERS = 16;
/// a 2.6 km stage cannot be driven faster than this
const FASTEST_LAP = 60;
/// an empty room is forgotten after this long
const EMPTY_ROOM_MS = 10 * 60 * 1000;
/// no 0/O, 1/I/L: codes get read out loud and typed
const CODE_LETTERS = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LEN = 5;

interface Env {
  ROOMS: DurableObjectNamespace;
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
  | { type: "nuke"; id: number; pos: [number, number, number]; fwd: [number, number, number] };

function newCode(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(CODE_LEN));
  return Array.from(bytes, (b) => CODE_LETTERS[b % CODE_LETTERS.length]).join("");
}

function cleanCode(s: string): string | null {
  const c = s.toUpperCase();
  return c.length === CODE_LEN && [...c].every((ch) => CODE_LETTERS.includes(ch)) ? c : null;
}

export default {
  async fetch(req: Request, env: Env): Promise<Response> {
    const url = new URL(req.url);
    if (url.pathname === "/") return new Response(`Apex Rally rooms: up (protocol ${PROTOCOL})\n`);
    const ws = req.headers.get("Upgrade")?.toLowerCase() === "websocket";

    if (url.pathname === "/create") {
      if (!ws) return new Response("expected a websocket", { status: 426 });
      // a fresh code; try again on the rare clash with a room that is already open
      for (let i = 0; i < 8; i++) {
        const code = newCode();
        const room = env.ROOMS.get(env.ROOMS.idFromName(code));
        const claim = await room.fetch(`https://room/claim?code=${code}`, { method: "POST" });
        if (claim.ok) return room.fetch(new Request(`https://room/connect?code=${code}`, req));
      }
      return new Response("could not find a free room code", { status: 503 });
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

/// A socket that says why and closes: a plain HTTP error would reach the game as "handshake failed".
function refusedSocket(reason: string): Response {
  const [client, server] = Object.values(new WebSocketPair());
  server.accept();
  server.send(JSON.stringify({ type: "refused", reason } satisfies Msg));
  server.close(1008, reason.slice(0, 120));
  return new Response(null, { status: 101, webSocket: client });
}

/// Who a socket belongs to, kept on the socket so it survives the object hibernating.
type Tag = { id: number; player?: PlayerInfo };

export class Room extends DurableObject<Env> {

  async fetch(req: Request): Promise<Response> {
    const url = new URL(req.url);
    const code = url.searchParams.get("code") ?? "";
    if (url.pathname === "/claim") {
      if (await this.ctx.storage.get("open")) return new Response("taken", { status: 409 });
      await this.ctx.storage.put({ open: true, code, stage: "" });
      // forgotten again if nobody ever arrives
      await this.ctx.storage.setAlarm(Date.now() + EMPTY_ROOM_MS);
      return new Response("ok");
    }
    if (!(await this.ctx.storage.get("open"))) return refusedSocket(`No room with code ${code}. Check the code, or create a new room.`);
    const [client, server] = Object.values(new WebSocketPair());
    const ids = this.ctx.getWebSockets().map((ws) => (ws.deserializeAttachment() as Tag).id);
    const id = ids.length ? Math.max(...ids) + 1 : 1;
    this.ctx.acceptWebSocket(server);
    server.serializeAttachment({ id } satisfies Tag);
    return new Response(null, { status: 101, webSocket: client });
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
        return;
      }
      case "snap":
        if (!tag.player) return;
        // the server says who sent it, never the client
        return this.broadcast(ws, { type: "snap", id: tag.id, snap: msg.snap });
      case "lap":
        if (!tag.player || !(msg.time >= FASTEST_LAP)) return;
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
        return this.broadcast(null, { type: "stage", id: tag.id, stage });
      }
    }
  }

  async webSocketClose(ws: WebSocket, code: number, reason: string) {
    this.leave(ws);
    try {
      ws.close(code === 1005 ? 1000 : code, reason);
    } catch {}
  }

  async webSocketError(ws: WebSocket) {
    this.leave(ws);
  }

  async alarm() {
    // still empty: forget the room so its code can be used again
    if (this.players().length === 0) await this.ctx.storage.deleteAll();
  }

  private leave(ws: WebSocket) {
    const tag = ws.deserializeAttachment() as Tag;
    // so a second close or error does not say it twice
    ws.serializeAttachment({ id: tag.id } satisfies Tag);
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
    ws.close(1008, reason.slice(0, 120));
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
