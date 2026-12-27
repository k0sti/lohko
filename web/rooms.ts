// From the repo root, bun web/rooms.ts /private/rooms.json. Example configuration:
// {
//   "origin":"https://play.example.org","port":8044,
//   "kota":"https://kota.atlantislabs.space","clientId":"lohko",
//   "profile":"small","maxPeople":4,"places":12,
//   "owners":["<Kota key in hex>"],
//   "binary":"/srv/lohko/target/release/lohko-app",
//   "games":[{"id":"plaza","name":"Plaza","folder":"/srv/lohko/app/tests/apps/plaza","requiresLogin":false}]
// }
// `owners` tells who may reserve places: the keys of their Kota accounts, or "any" for everybody
// with an account. Without it nobody can. `places` is for all rooms together. The `id` of a game
// should be the one in its app.toml, so that the game itself can ask for a room.
// Supply the existing web/pkg artifacts. Register origin + /auth/callback with Kota.
// Terminate TLS at a proxy on origin, forwarding all paths to 127.0.0.1:8044.
// Use absolute paths to a trusted lohko-app and operator-installed games. The proxy must
// preserve Origin, cookies, Authorization and socket upgrades. Disable caching and
// credential/query logging. Run the server plus its children as a single service group.
// Two-home check: owner signs in at /, reserves places for Plaza and copies the link.
// A signed-out visitor on a second home network opens it. Check WSS and movement in
// both directions, reconnect, roster, visitor denied admin, owner stop disconnects both.
// Repeat with requiresLogin=true and check the visitor needs a separate Kota login.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { randomBytes } from "node:crypto";
import type { ServerWebSocket } from "bun";

// Both profiles require a host supporting --max-people. The matching Host
// enforces eight seats per link and the game's own lower limit.
const WORLD_FRAME = 300_000, WORLD_RATE = 1_500_000;
const QUEUE_LIMIT = 4 * 1024 * 1024;
const BYTES = 250_000, FRAMES = 1024;

// One rolling second across all rooms, separately for uploads and downloads.
// Stop a link on overflow: dropping an arbitrary game message corrupts the stream.
export class PayloadBudget {
  private sent: { at: number; size: number }[] = [];
  private total = 0;
  constructor(private limit = BYTES) {}

  admit(size: number, now = performance.now()) {
    if (!Number.isSafeInteger(size) || size <= 0 || size > this.limit) return false;
    while (this.sent.length && this.sent[0].at <= now - 1000)
      this.total -= this.sent.shift()!.size;
    if (this.total + size > this.limit || this.sent.length >= FRAMES) return false;
    this.sent.push({ at: now, size });
    this.total += size;
    return true;
  }
}

type Game = { id: string; name: string; folder: string; requiresLogin: boolean };
type Player = { id: number; name: string; away?: boolean };
type Door = { address: string; invitation: string };
type Host = {
  ready: Promise<Door>;
  players(): Player[] | undefined;
  exited: Promise<unknown>;
  stop(): void;
};
type Config = {
  profile?: "small" | "world64";
  maxPeople?: number;
  origin: string;
  port: number;
  /** An empty room gives its places back after this, and one where nobody ever came after that. */
  idleMs?: number;
  unclaimedMs?: number;
  /** Who may reserve places. Without it, nobody. */
  owners?: "any" | string[];
  /** Of all rooms together. */
  places?: number;
  /** Rooms that one account can have at once. */
  roomsEach?: number;
  /** Where Kota is, for the pictures of people. */
  kota?: string;
  tls?: { cert: string; key: string };
  games: Game[];
  binary: string;
  auth: {
    account(req: Request): Promise<string | null>;
    sessionId(req: Request): string | undefined;
    /** What the person of a session is called. */
    name?(req: Request): string | undefined;
    onLogout(callback: (session: string) => void): void;
    handle(req: Request): Promise<Response | null>;
  };
  launch?: (game: Game, maxPeople: number) => Host;
};

/** The fewest and most players of a game here, or nothing if it can't be played here. */
function seats(game: Game, maxPeople: number): [number, number] | undefined {
  // One machine can seat several players. The Host enforces the limit at every
  // admission, including extra gamepads.
  const manifest = Bun.TOML.parse(readFileSync(join(game.folder, "app.toml"), "utf8")) as any;
  const all = manifest.people ?? [1, 1];
  if (manifest.shared !== true || !Array.isArray(all) || all.length !== 2 ||
      !all.every(Number.isSafeInteger) || all[0] < 1 || all[0] > all[1] || all[0] > maxPeople) return;
  return [all[0], Math.min(all[1], maxPeople)];
}

// --host emits its usual invite. With LOHKO_ROOM=1 it also exits on stdin EOF and
// prints {"players":[{"id":1,"name":"A","away":false}]} at the start and whenever
// that changes. From a host that doesn't, the roster is explicitly unavailable.
// Only the Host knows who completed Hello and which players are reconnecting.
function launch(binary: string, game: Game, maxPeople: number): Host {
  const args = [binary, game.folder, "--host", "127.0.0.1:0", "--max-people", String(maxPeople)];
  const child = Bun.spawn(args, {
    env: { LOHKO_ROOM: "1" }, stdin: "pipe", stdout: "pipe", stderr: "ignore",
  });
  const door = Promise.withResolvers<Door>();
  let players: Player[] | undefined, ended = false;
  function stop() {
    if (ended) return;
    ended = true;
    child.stdin.end();
    if (child.exitCode === null) child.kill();
  }
  async function read() {
    let tail = "", first = true;
    try {
      for await (const part of child.stdout.pipeThrough(new TextDecoderStream())) {
        const lines = (tail + part).split("\n");
        tail = lines.pop()!;
        if (tail.length > 1 << 20) break;
        for (const line of lines) {
          if (first) {
            const match = / is open\. The invitation is (ws:\/\/127\.0\.0\.1:\d+\/)#([a-z0-9-]+)$/.exec(line);
            if (!match) throw Error("No host invitation");
            door.resolve({ address: match[1], invitation: match[2] });
            first = false;
          } else {
            players = JSON.parse(line).players.map(({ id, name, away }: Player) => {
              if (!Number.isSafeInteger(id) || typeof name !== "string") throw Error();
              return { id, name, away: away === true };
            });
          }
        }
      }
    } finally {
      door.reject(Error("Host stopped"));
      stop();
    }
  }
  void read().catch(() => {});
  return { ready: door.promise, exited: child.exited, players: () => players, stop };
}

type Ticket = { session: string; request: Request; account: string; until: number };
type Room = {
  /** Part of the link, so it changes with that. */
  id: string; invitation: string;
  game: Game; owner: string; by: string; places: number; host: Host; address: string;
  /** Has anybody been there yet? When does it end if nobody comes? */
  came: boolean; ends?: number;
  idle?: Timer; admitting: number;
  tickets: Map<string, Ticket>; guests: Set<Link>;
};
type Link = {
  room: Room; session?: string; socket?: ServerWebSocket<Link>;
  host?: WebSocket; waiting: Uint8Array[]; queue: ArrayBuffer[]; queued: number;
};
const key = () => randomBytes(18).toString("base64url");
const pages = new Map([["/", "/rooms.html"], ["/play", "/app.html"]]);
const files = new Set(["/app.js", "/room-ui.js", "/room-page.js", "/rooms.js",
  "/loading.js", "/loading.css", "/speaker.js",
  "/pkg/voice.js", "/pkg/lohko_app.js", "/pkg/lohko_app_bg.wasm"]);
const reply = (value: object, status = 200) =>
  Response.json(value, { status, headers: { "Cache-Control": "no-store" } });
const fail = (status: number, why?: string, more: object = {}) => reply({ error: status, why, ...more }, status);
const seconds = (until?: number) => until && Math.max(0, Math.ceil((until - Date.now()) / 1000));

export function serveRooms({ profile = "small", maxPeople = profile === "world64" ? 64 : 4, origin, port, tls, idleMs = 300_000, unclaimedMs = 900_000, owners = [], places, roomsEach = 1, kota, games, binary, auth, launch: start }: Config) {
  if (profile !== "small" && profile !== "world64") throw Error("Unknown room profile");
  const world = profile === "world64";
  const ceiling = world ? 64 : 4;
  if (!Number.isSafeInteger(maxPeople) || maxPeople < 1 || maxPeople > ceiling)
    throw Error(`maxPeople must be an integer from 1 to ${ceiling}`);
  const maxRooms = world ? 1 : 3, computers = world ? 8 : 4;
  places ??= maxRooms * maxPeople;
  if (!Number.isSafeInteger(places) || places < 1 || !Number.isSafeInteger(roomsEach) || roomsEach < 1)
    throw Error("places and roomsEach must be whole numbers from 1");
  if (owners !== "any" && !(Array.isArray(owners) && owners.every(k => /^[0-9a-f]{64}$/.test(k))))
    throw Error("owners must be \"any\" or keys of Kota accounts");
  const maxFrame = world ? WORLD_FRAME : BYTES;
  const base = new URL(origin);
  if (origin !== base.origin || !(base.protocol === "https:" ||
      (base.protocol === "http:" && base.hostname === "127.0.0.1"))) throw Error("Use an HTTPS origin");
  const sockets = origin.replace(/^http/, "ws");
  const catalog = new Map<string, Game>();
  const ranges = new Map<string, [number, number] | undefined>();
  for (const game of games) {
    if (!game.id || !game.folder || !game.name || typeof game.requiresLogin !== "boolean" ||
        catalog.has(game.id)) throw Error("Invalid game configuration");
    catalog.set(game.id, game);
    ranges.set(game.id, seats(game, maxPeople));
  }
  const pageHeaders = {
    "Cache-Control": "no-store", "Referrer-Policy": "no-referrer", "X-Frame-Options": "DENY", "X-Content-Type-Options": "nosniff",
    "Content-Security-Policy": "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; " +
      `connect-src 'self' ${sockets}; img-src data: blob: ${kota ? new URL(kota).origin : ""}; media-src blob:; ` +
      "base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
  };
  const rooms = new Map<string, Room>();
  // Places of a room are taken until its process has ended. An account has its room until that
  // is closed, or while one is being made for it.
  let taken = 0;
  const making = new Map<string, number>();
  const total = places;
  const linksOf = (room: Room) => Math.min(room.places, computers);
  /** Those who come back within seconds still have their place, so it isn't free. */
  function left(room: Room) {
    const links = room.guests.size + room.admitting;
    return Math.max(0, Math.min(room.places - Math.max(room.host.players()?.length ?? 0, links), linksOf(room) - links));
  }
  /** For all who have the link. */
  const shown = (room: Room) => ({
    game: room.game.id, name: room.game.name, by: room.by, requiresLogin: room.game.requiresLogin,
    places: room.places, left: left(room), computers: linksOf(room),
  });
  /** For its owner. */
  function described(room: Room) {
    const players = room.host.players();
    return {
      id: room.id, ...shown(room), invite: `${origin}/play#${room.id}.${room.invitation}`,
      players: players ?? [], rosterAvailable: players !== undefined, came: room.came, ends: seconds(room.ends),
    };
  }
  const starting = new Set<Host>();
  const uploads = new PayloadBudget(world ? 500_000 : BYTES), downloads = new PayloadBudget();
  const scheduled = new Set<Link>();
  let credit = WORLD_FRAME, updated = performance.now(), timer: Timer | undefined;

  // One shared bucket permits one full message of burst. Round-robin across
  // guests, FIFO within each guest. A slow reader cannot stall other guests.
  function flush() {
    timer = undefined;
    while (scheduled.size) {
      const link = scheduled.values().next().value!;
      const packet = link.queue[0];
      const now = performance.now();
      credit = Math.min(WORLD_FRAME, credit + (now - updated) * WORLD_RATE / 1000);
      updated = now;
      // Charge tiny messages at least one frame's share to bound send calls.
      const cost = Math.max(packet.byteLength, Math.ceil(WORLD_RATE / FRAMES));
      if (credit < cost) {
        timer = setTimeout(flush, Math.ceil((cost - credit) * 1000 / WORLD_RATE));
        return;
      }
      scheduled.delete(link);
      const socket = link.socket!;
      if (socket.getBufferedAmount() + packet.byteLength > 2 * WORLD_FRAME) {
        disconnect(link, "Slow reader");
        continue;
      }
      credit -= cost;
      link.queue.shift();
      link.queued -= packet.byteLength;
      if (link.queue.length) scheduled.add(link);
      if (socket.sendBinary(packet) === 0) disconnect(link, "Download failed");
    }
  }

  function enqueue(link: Link, packet: ArrayBuffer) {
    if (!packet.byteLength || packet.byteLength > WORLD_FRAME || link.queue.length >= FRAMES ||
        link.queued + packet.byteLength > QUEUE_LIMIT) return disconnect(link, "Download queue full");
    link.queued += packet.byteLength;
    link.queue.push(packet);
    scheduled.add(link);
    if (!timer) flush();
  }
  let stopped = false, launching = 0, processes = 0;
  function end(room: Room) {
    if (!rooms.delete(room.id)) return;
    clearTimeout(room.idle);
    room.tickets.clear();
    for (const link of room.guests) disconnect(link, "Room closed");
    room.host.stop();
    room.ends = undefined;
  }

  // An owner can leave while the create response is in flight. Bound the life of
  // an unclaimed room too, which is longer, as friends have to be told first.
  function empty(room: Room) {
    if (!room.guests.size && rooms.has(room.id)) {
      clearTimeout(room.idle);
      const patience = room.came ? idleMs : unclaimedMs;
      room.ends = Date.now() + patience;
      room.idle = setTimeout(() => end(room), patience);
    }
  }

  function disconnect(link: Link, why?: string) {
    if (!link.room.guests.delete(link)) return;
    scheduled.delete(link);
    if (!scheduled.size) {
      clearTimeout(timer);
      timer = undefined;
    }
    link.queue.length = 0;
    link.queued = 0;
    link.waiting.length = 0;
    link.host?.close();
    if (why) link.socket?.close(1001, why);
    empty(link.room);
  }

  auth.onLogout(session => {
    for (const room of rooms.values()) {
      for (const [k, t] of room.tickets) if (t.session === session) room.tickets.delete(k);
      for (const link of room.guests) if (link.session === session) disconnect(link, "Signed out");
    }
  });

  const mine = (owner: string) => [...rooms.values()].filter(r => r.owner === owner);

  async function create(req: Request) {
    const body = await req.json().catch(() => null);
    const game = catalog.get(body?.game);
    if (!game) return fail(400);
    const range = ranges.get(game.id);
    if (!range) return fail(422);
    // Reserve before identity verification and retain the slot until the OS
    // reports child exit, even if stop or a failed startup removed its room.
    if (stopped || launching + processes >= maxRooms) return fail(503, "rooms");
    launching++;
    let owner;
    try {
      owner = await auth.account(req);
    } finally {
      launching--;
    }
    if (!owner) return fail(401);
    if (owners !== "any" && !owners.includes(owner)) return fail(403, "owners");
    if (stopped || req.signal.aborted) return fail(503);
    // From here to `processes++` nothing waits, so two at once can't both have the last ones.
    if (mine(owner).length + (making.get(owner) ?? 0) >= roomsEach) return fail(409, "yours");
    if (launching + processes >= maxRooms) return fail(503, "rooms");
    const free = total - taken;
    const wanted = body.places ?? Math.max(range[0], Math.min(range[1], free));
    if (!Number.isSafeInteger(wanted) || wanted < range[0] || wanted > range[1])
      return fail(400, "places", { people: range });
    if (wanted > free) return fail(409, "places", { free });
    const host = start ? start(game, wanted) : launch(binary, game, wanted);
    processes++;
    taken += wanted;
    making.set(owner, (making.get(owner) ?? 0) + 1);
    starting.add(host);
    const by = (auth.name?.(req) ?? "").slice(0, 60);
    let room: Room | undefined, alive = true;
    const exited = () => {
      alive = false;
      processes--;
      taken -= wanted;
      if (room) end(room);
    };
    void host.exited.then(exited, exited);
    let timer: Timer | undefined;
    try {
      const door = await Promise.race([
        host.ready,
        new Promise<never>((_, reject) => { timer = setTimeout(reject, 10000); }),
      ]);
      if (!/^ws:\/\/127\.0\.0\.1:[1-9]\d{0,4}\/?$/.test(door.address) ||
          !/^[a-z0-9-]{20}$/.test(door.invitation)) return fail(502);
      if (await auth.account(req) !== owner) return fail(403);
      if (!alive || stopped || req.signal.aborted) return fail(503);
      room = {
        id: key(), invitation: door.invitation, game, owner, by, places: wanted, host,
        address: new URL(door.address).href, came: false, admitting: 0, guests: new Set(), tickets: new Map(),
      };
      rooms.set(room.id, room);
      empty(room);
      return reply(described(room));
    } finally {
      clearTimeout(timer);
      starting.delete(host);
      const others = making.get(owner)! - 1;
      if (others) making.set(owner, others);
      else making.delete(owner);
      if (!room) host.stop();
    }
  }

  /** The old link stops. Those who are playing stay, and need the new one only if they lose their connection. */
  function relink(room: Room) {
    rooms.delete(room.id);
    room.id = key();
    room.tickets.clear();
    rooms.set(room.id, room);
  }

  function forward(link: Link, bytes: Uint8Array) {
    const host = link.host;
    if (!host || host.readyState !== WebSocket.OPEN ||
        host.bufferedAmount + bytes.byteLength > maxFrame || !uploads.admit(bytes.byteLength)) {
      disconnect(link, "Upload limit");
      return false;
    }
    host.send(bytes);
    return true;
  }

  const server = Bun.serve<Link>({
    hostname: "127.0.0.1", port, tls, maxRequestBodySize: 16384,
    async fetch(req, server) {
      const path = new URL(req.url).pathname;
      if (path.startsWith("/auth/")) return (await auth.handle(req)) ?? fail(404);
      const page = pages.get(path);
      if (req.method === "GET" && (page || files.has(path))) {
        const file = Bun.file(import.meta.dir + (page ?? path));
        if (!await file.exists()) return fail(404);
        if (path !== "/play") return new Response(file, { headers: pageHeaders });
        // The page of a link is the same one, with a script around it that knows about rooms.
        const text = (await file.text()).replace('src="app.js"', 'src="room-page.js"');
        return new Response(text, { headers: { ...pageHeaders, "Content-Type": "text/html; charset=utf-8" } });
      }
      const from = req.headers.get("origin");
      const bearer = /^Bearer (\S+)$/.exec(req.headers.get("authorization") ?? "")?.[1];
      if (from !== null && from !== origin) return fail(403);
      if (req.method === "POST") {
        if (!from && !bearer && (!path.endsWith("/join") || req.headers.has("cookie"))) return fail(403);
        if (req.headers.get("content-type")?.split(";")[0] !== "application/json") return fail(415);
        if (path === "/rooms") return create(req);
      }
      if (req.method === "GET" && path === "/games")
        return reply(games.flatMap(game => {
          const people = ranges.get(game.id);
          return people ? [{ id: game.id, name: game.name, requiresLogin: game.requiresLogin, people }] : [];
        }));
      if (req.method === "GET" && path === "/places") {
        const ends = [...rooms.values()].flatMap(r => r.ends ?? []);
        const free = launching + processes >= maxRooms ? 0 : Math.max(0, total - taken);
        // `more`: in how many seconds at the latest an empty room gives its places back.
        return reply({ all: total, free, computers, more: ends.length ? seconds(Math.min(...ends)) : undefined });
      }
      if (req.method === "GET" && path === "/rooms") {
        const account = await auth.account(req);
        return account ? reply(mine(account).map(described)) : fail(401);
      }

      const match = /^\/rooms\/([\w-]+)(?:\/(stop|socket|join|link|about))?$/.exec(path);
      const room = match && rooms.get(match[1]);
      if (!room) return fail(404);
      const action = match![2];
      if (req.method === "GET" && action === "about") return reply(shown(room));
      if (req.method === "GET" && action === "socket") {
        if (room.admitting + room.guests.size >= linksOf(room)) return fail(503, "full");
        room.admitting++;
        try {
          let session: string | undefined;
          if (room.game.requiresLogin) {
            if (from) {
              if (bearer || !(await auth.account(req))) return fail(401);
              session = auth.sessionId(req);
            } else {
              const ticket = bearer && room.tickets.get(bearer);
              if (!ticket || ticket.until <= Date.now()) return fail(401);
              room.tickets.delete(bearer);
              if (await auth.account(ticket.request) !== ticket.account) return fail(401);
              session = auth.sessionId(ticket.request);
              if (session !== ticket.session || Date.now() >= ticket.until) return fail(401);
            }
            if (!session) return fail(401);
          }
          if (rooms.get(match![1]) !== room) return fail(404);
          // Register before upgrade so logout/stop can also revoke a pending open.
          const link: Link = { room, session, waiting: [], queue: [], queued: 0 };
          room.guests.add(link);
          let upgraded = false;
          try {
            upgraded = server.upgrade(req, { data: link });
            if (!upgraded) return fail(400);
            return;
          } finally {
            if (!upgraded) room.guests.delete(link);
          }
        } finally {
          room.admitting--;
        }
      }
      if (req.method === "POST" && action === "join") {
        if (!room.game.requiresLogin) return reply({ requiresLogin: false });
        const account = await auth.account(req);
        const session = auth.sessionId(req);
        if (!account || !session) return fail(401);
        if (rooms.get(match![1]) !== room) return fail(404);
        if (from) return reply({ requiresLogin: true });
        for (const [k, t] of room.tickets) if (t.until <= Date.now()) room.tickets.delete(k);
        if (room.tickets.size >= 256) return fail(429);
        const ticket = key();
        const request = new Request(req.url, { headers: { authorization: "Bearer " + bearer } });
        room.tickets.set(ticket, { session, request, account, until: Date.now() + 30000 });
        return reply({ requiresLogin: true, ticket });
      }
      if (!(req.method === "GET" && !action || req.method === "POST" && (action === "stop" || action === "link"))) return fail(405);
      const account = await auth.account(req);
      if (!account) return fail(401);
      if (account !== room.owner) return fail(403);
      if (!rooms.has(room.id)) return fail(404);
      if (action === "link") relink(room);
      if (action !== "stop") return reply(described(room));
      end(room);
      return reply({ stopped: true });
    },
    error: () => fail(503),
    websocket: {
      maxPayloadLength: maxFrame, backpressureLimit: world ? 2 * WORLD_FRAME : BYTES, closeOnBackpressureLimit: true,
      open(guest) {
        const { room, waiting } = guest.data;
        if (!room.guests.has(guest.data)) return guest.close();
        clearTimeout(room.idle);
        room.ends = undefined;
        room.came = true;
        guest.data.socket = guest;
        const host = guest.data.host = new WebSocket(room.address);
        host.binaryType = "arraybuffer";
        host.onopen = () => {
          for (const bytes of waiting.splice(0)) if (!forward(guest.data, bytes)) break;
        };
        host.onmessage = ({ data }) => {
          if (!room.guests.has(guest.data)) return;
          if (!(data instanceof ArrayBuffer)) return disconnect(guest.data, "Invalid frame");
          if (world) return enqueue(guest.data, data);
          if (guest.getBufferedAmount() + data.byteLength > BYTES ||
              !downloads.admit(data.byteLength) || guest.sendBinary(data) === 0)
            disconnect(guest.data, "Download limit");
        };
        host.onerror = host.onclose = () => guest.close();
      },
      message(guest, bytes) {
        const { room, host, waiting } = guest.data;
        if (!room.guests.has(guest.data) || !host || typeof bytes === "string") return guest.close();
        if (host.readyState !== WebSocket.CONNECTING) forward(guest.data, bytes);
        else if (waiting.length < 4 && waiting.reduce((n, b) => n + b.byteLength, bytes.byteLength) <= maxFrame)
          waiting.push(Uint8Array.from(bytes));
        else disconnect(guest.data, "Handshake buffer full");
      },
      close(guest) {
        disconnect(guest.data);
      },
    },
  });
  return { server, stop() {
    stopped = true;
    for (const room of rooms.values()) end(room);
    for (const host of starting) host.stop();
    return server.stop(true);
  } };
}

if (import.meta.main) {
  const options = await Bun.file(process.argv[2]).json();
  const { RoomAuth } = await import("./room-auth");
  const { server, stop } = serveRooms({ ...options, auth: new RoomAuth(options) });
  process.once("SIGTERM", stop);
  process.once("SIGINT", stop);
  console.log("Lohko rooms listening on", server.url.href);
}
