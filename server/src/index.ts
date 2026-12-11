// Apex Rally rooms: a Worker that hands each room to its own Durable Object, which relays car
// snapshots between the players in it. The server never runs the car physics: each game simulates
// its own car and the server only passes the results on (and sanity-checks lap times).
//
// Messages are JSON with a "type" tag, exactly as src/net.rs in the game defines them.
// Bump PROTOCOL here and in net.rs together.

const PROTOCOL = 1;
const MAX_PLAYERS = 16;
/// a 2.6 km stage cannot be driven faster than this
const FASTEST_LAP = 60;

interface Env {
  ROOMS: DurableObjectNamespace;
}

type PlayerInfo = { name: string; car: string; paint: number };
type Msg =
  | { type: "hello"; protocol: number; room: string; stage: string; player: PlayerInfo }
  | { type: "welcome"; protocol: number; id: number }
  | { type: "refused"; reason: string }
  | { type: "joined"; id: number; player: PlayerInfo }
  | { type: "left"; id: number }
  | { type: "snap"; id: number; snap: unknown }
  | { type: "lap"; id: number; time: number };

export default {
  // wss://<worker>/room/<name> joins (or opens) that room
  async fetch(req: Request, env: Env): Promise<Response> {
    const url = new URL(req.url);
    const m = url.pathname.match(/^\/room\/([A-Za-z0-9_-]{1,32})$/);
    if (!m) return new Response("Apex Rally rooms", { status: 404 });
    if (req.headers.get("Upgrade") !== "websocket") return new Response("expected a websocket", { status: 426 });
    return env.ROOMS.get(env.ROOMS.idFromName(m[1])).fetch(req);
  },
};

/// Who a socket belongs to, kept on the socket so it survives the object hibernating.
type Tag = { id: number; player?: PlayerInfo; stage?: string };

export class Room implements DurableObject {
  constructor(private state: DurableObjectState, private env: Env) {}

  async fetch(_req: Request): Promise<Response> {
    const [client, server] = Object.values(new WebSocketPair());
    const ids = this.state.getWebSockets().map((ws) => (ws.deserializeAttachment() as Tag).id);
    const id = ids.length ? Math.max(...ids) + 1 : 1;
    this.state.acceptWebSocket(server);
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
        if (msg.protocol !== PROTOCOL) return this.refuse(ws, `server speaks protocol ${PROTOCOL}, game ${msg.protocol}: update needed`);
        const others = this.players().filter((p) => p.ws !== ws);
        if (others.length >= MAX_PLAYERS) return this.refuse(ws, "room is full");
        if (others.length && others[0].tag.stage !== msg.stage) return this.refuse(ws, `this room is driving ${others[0].tag.stage}`);
        const player = { name: String(msg.player.name).slice(0, 24), car: String(msg.player.car).slice(0, 32), paint: Number(msg.player.paint) | 0 };
        ws.serializeAttachment({ ...tag, player, stage: msg.stage } satisfies Tag);
        this.send(ws, { type: "welcome", protocol: PROTOCOL, id: tag.id });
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
    }
  }

  async webSocketClose(ws: WebSocket) {
    this.leave(ws);
  }

  async webSocketError(ws: WebSocket) {
    this.leave(ws);
  }

  private leave(ws: WebSocket) {
    const tag = ws.deserializeAttachment() as Tag;
    if (tag.player) this.broadcast(ws, { type: "left", id: tag.id });
  }

  private players() {
    return this.state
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
