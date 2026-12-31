// From the repo root, bun web/rooms.ts /private/rooms.json. Example configuration:
// {
//   "origin":"https://play.example.org","port":8044,
//   "kota":"https://kota.atlantislabs.space","clientId":"lohko",
//   "profile":"small","maxPeople":4,"places":12,
//   "owners":["<Kota key in hex>"],"clientHeader":"x-real-ip",
//   "binary":"/srv/lohko/target/release/lohko-app",
//   "stun":["stun:stun.example.org:3478"],"hear":{"keyFile":"/private/soniox-key","languages":["en"]},
//   "games":[{"id":"plaza","name":"Plaza","folder":"/srv/lohko/app/tests/apps/plaza","requiresLogin":false}]
// }
// `owners` tells who may reserve places: the keys of their Kota accounts, or "any" for everybody
// with an account. Without it nobody can. `places` is for all rooms together. The `id` of a game
// should be the one in its app.toml, so that the game itself can ask for a room.
// With "world":{"game":"plaza","places":16,"save":"/private/world.json"} one world is always open,
// for everybody and without a link: /world tells of it, and / leads to the page of its game. It goes
// on from its save after a restart, under the same address. Its app hears who is not signed in, as
// `visitor`, and may let them do less. Only those who are signed in write and talk there; the others are seen.
// Its `owners` are admins there. They can change the world itself, past the rules of its game, only with
// "edits":true in "world". Whoever makes a room can do that in it. It lasts as long as the connection.
// If its game has `requiresLogin`, only those who are signed in come in.
// In "world", "overseer":"<Kota key in hex>" reserves that account for chat alone.
// It hears and answers only people who tick it in the list.
// Also in "world", "savedChat":{"folder":"/private/chats","name":"HappyPlanet","timeZone":"Europe/Helsinki"}
// saves lines by circle. Use a private folder outside any game or page, with one server writing to it.
// In "world", "kodamas" lists the Kota keys whose native players may speak in video bubbles.
// Each Kodama and the overseer use their own Kota login (lohko-mcp --session). With the same bearer
// session they can GET /rooms/the-shared-world/saved and, below it, <circle>/<day>.md and its relative pictures.
// The list has up to 100 files, newest first. For older files add ?before=<last day><last circle>.
// An AI may have no account. With "talkers":["<SHA-256 in hex>"] it writes and hears there too if it has the key
// with that hash (`lohko-mcp --chat-key`), comes in where a login is needed, and can do no more than a visitor otherwise.
// People of a room have a chat (chat.ts). Voices and camera feeds go from browser to browser, for which
// `stun` tells them their addresses. With `hear`, Soniox writes down what they say: `keyFile` has the
// key, of a project in the EU unless there is another `address`, and `languages` are those that are
// likely. Without a key in the file nobody's speech is asked for. Both can be left out.
// Supply the existing web/pkg artifacts. Register origin + /auth/callback with Kota.
// `clientHeader` is where the proxy says whose request it is. The proxy must always set it itself.
// Terminate TLS at a proxy on origin, forwarding all paths to 127.0.0.1:8044.
// Use absolute paths to a trusted lohko-app and operator-installed games. The proxy must
// preserve Origin, cookies, Authorization and socket upgrades. Disable caching and
// credential/query logging. Run the server plus its children as a single service group.
// A game with a page of its own in web/games/ID (or `page`) is at /ID/: there one signs in, makes a
// room and looks after it in the menu of the game. For others the start page does it.
// `lohko-player FOLDER --host https://play.example.org` opens a game of one's own through this server:
// its owner signs in here, the game stays on that computer, and friends come by the link of the room.
// Two-home check: owner signs in at /, reserves places for Plaza and copies the link.
// A signed-out visitor on a second home network opens it. Check WSS and movement in
// both directions, reconnect, roster, visitor denied admin, owner stop disconnects both.
// Repeat with requiresLogin=true and check the visitor needs a separate Kota login.
import { liveKit, type LiveKit } from "./livekit";
import { existsSync, readdirSync, readFileSync, renameSync, statSync } from "node:fs";
import { join } from "node:path";
import { createHash, randomBytes, randomInt } from "node:crypto";
import { promisify } from "node:util";
import { brotliCompress, constants } from "node:zlib";
import type { ServerWebSocket } from "bun";
import { forward as forwardLines } from "./ai-lines";
import { SavedChats, type ChatFolder } from "./saved-chats";
import { CameraPrivacy } from "./camera-privacy";
import { Chat, Pictures, PICTURE, matches, soniox, type Hearing, type Soniox } from "./chat";

// Both profiles require a host supporting --max-people. The matching Host
// enforces eight seats per link and the game's own lower limit.
const FRAME = 300_000;
// What may wait for one guest. Whoever comes in gets all files of the game and its world at once, and a land
// by a map has some megabytes.
const QUEUE_LIMIT = 32 * 1024 * 1024;
// Of one guest in a second. A mouse and gamepads give a message for each picture. What a machine
// keeps for a game comes at once, so a whole message may, too.
const BYTES = 62_500, FRAMES = 1024;
// A game that asked for a room waits so long for it, in milliseconds, and so many can.
const WAITS = 600_000, MOST_WAITING = 64, WAITING_EACH = 4;

// The uploads of one guest, so that nobody uses up what others have.
// Stop a link on overflow: dropping an arbitrary game message corrupts the stream.
export class PayloadBudget {
  private bytes = FRAME;
  private messages = FRAMES;
  private at?: number;

  admit(size: number, now = performance.now()) {
    const seconds = (now - (this.at ?? now)) / 1000;
    this.at = now;
    this.bytes = Math.min(FRAME, this.bytes + seconds * BYTES);
    this.messages = Math.min(FRAMES, this.messages + seconds * FRAMES);
    if (!Number.isSafeInteger(size) || size <= 0 || size > this.bytes || this.messages < 1) return false;
    this.bytes -= size;
    this.messages--;
    return true;
  }
}

/** `page` is a folder with a page of the game itself, with the engine and the game in it, which is
    then at /ID/. Without it, that is games/ID beside this file, if there is one. Rooms are made in
    the menu of the game there. */
type Game = { id: string; name: string; folder: string; requiresLogin: boolean; page?: string };
type Player = { id: number; name: string; away?: boolean; at?: number[]; link?: string };
type Door = { address: string; invitation: string; admins?: string };
type Host = {
  ready: Promise<Door>;
  players(): Player[] | undefined;
  exited: Promise<unknown>;
  stop(): void;
};
type Config = {
  cameraAccount?: string;
  /** The camera films everyone, without "Don't film me". What people chose before is kept, for when this is off again. */
  filmsAll?: boolean;
  profile?: "small" | "world64";
  maxPeople?: number;
  /** The world that is always open. Its places are not among those of the rooms. */
  world?: { game: string; places: number; save?: string; edits?: boolean; overseer?: string; kodamas?: string[]; savedChat?: ChatFolder };
  origin: string;
  port: number;
  /** An empty room gives its places back after this, and one where nobody ever came after that. */
  idleMs?: number;
  unclaimedMs?: number;
  /** How often those who play are checked with Kota. */
  checkMs?: number;
  /** Who may reserve places. Without it, nobody. */
  owners?: "any" | string[];
  /** Hashes of the keys with which an AI may talk in the world for everyone. */
  talkers?: string[];
  /** Of all rooms together. */
  places?: number;
  /** Rooms that one account can have at once. */
  roomsEach?: number;
  /** For the chat: servers that tell a browser its address, and what writes down speech, or where that is. */
  stun?: string[];
  livekit?: LiveKit;
  speaker?: ReturnType<typeof forwardLines>;
  hear?: Hearing | Omit<Soniox, "key"> & { keyFile: string };
  /** Where Kota is, for the pictures of people. */
  kota?: string;
  tls?: { cert: string; key: string };
  games: Game[];
  binary: string;
  auth: {
    account(req: Request): Promise<string | null>;
    sessionId(req: Request): string | undefined;
    /** Whose session it was at sign-in, without asking whether it still is. */
    holder(req: Request): string | undefined;
    /** What the person of a session is called. */
    name?(req: Request): string | undefined;
    /** Who asks, as far as the proxy tells. */
    client?(req: Request): string;
    onLogout(callback: (session: string) => void): void;
    /** Asks again whether these sessions still are somebody's. Those that aren't end as by a logout. */
    check?(sessions: Set<string>): Promise<void>;
    handle(req: Request): Promise<Response | null>;
  };
  launch?: (game: Game, maxPeople: number, save?: string) => Host;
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
// that changes. A player with a body also has "at" in metres and the name of the
// connection "link". Both stay between the server and the host.
// Only the Host knows who completed Hello and which players are reconnecting.
function launch(binary: string, game: Game, maxPeople: number, save?: string): Host {
  const args = [binary, game.folder, "--host", "127.0.0.1:0", "--max-people", String(maxPeople)];
  if (save) args.push("--save", save, "--invitation", WELCOME);
  // Only the host and this server know this word. It says of a connection that it is of an admin.
  const admins = key();
  const child = Bun.spawn(args, {
    env: { LOHKO_ROOM: "1", LOHKO_ADMINS: admins }, stdin: "pipe", stdout: "pipe", stderr: save ? "pipe" : "ignore",
  });
  if (save) void unreadable(child.stderr as ReadableStream<Uint8Array>, save).catch(() => {});
  const door = Promise.withResolvers<Door>();
  let players: Player[] | undefined, ended = false;
  function stop() {
    if (ended) return;
    ended = true;
    child.stdin.end();
    if (child.exitCode !== null) return;
    // It writes its save when nobody speaks to it any more, and then ends by itself.
    if (!save) return void child.kill();
    const late = setTimeout(() => child.kill(), SAVES);
    void child.exited.then(() => clearTimeout(late));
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
            door.resolve({ address: match[1], invitation: match[2], admins });
            first = false;
          } else {
            const roster = rosterOf(line, 64);
            if (!roster) throw Error("Invalid roster");
            players = roster;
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

/** A save that the engine can't open is put aside, never deleted, and the world begins anew. */
async function unreadable(said: ReadableStream<Uint8Array>, save: string) {
  let first = "";
  for await (const part of said.pipeThrough(new TextDecoderStream())) {
    if (first.length < 4096) first += part;
  }
  // `Serve::run` in app/src/serve.rs begins with the file, and with this after it.
  if (!first.startsWith(`${save}: the save`) || !existsSync(save)) return;
  const aside = `${save}.${new Date().toISOString().replace(/[:.]/g, "-")}`;
  renameSync(save, aside);
  console.error(`The world can't go on from its save, which is now ${aside}: ${first.trim()}`);
}

/** A game that runs on the computer of its owner, who opens it to others through this server. It
    asks for that at /pair, and brings a connection of its own to each guest, so nobody has to reach
    that computer from outside. See app/src/room.rs. */
type Own = {
  pair: string; game: Game; people: [number, number]; socket?: ServerWebSocket<Pair>;
  /** Is there a room for it, or one being made? */
  used: boolean;
  invitation: string; players: Player[]; words: PayloadBudget;
  /** Guests that it should bring a connection to. */
  calls: Map<string, { link: Link; late: Timer }>;
  gone: PromiseWithResolvers<void>; over: boolean; hold?: Timer;
};
/** The connection of a game to one of its guests. */
type Brought = { brings: Link };
/** The way to the host of a guest, whichever side has begun it. */
type Way = { ready(): boolean; waiting(): number; send(bytes: Uint8Array): void; close(): void };

type Ticket = { session: string; request: Request; account: string; until: number };
type Room = {
  /** Part of the link, so it changes with that. */
  id: string; invitation: string;
  game: Game; owner: string; by: string; places: number; host: Host; address: string; own?: Own;
  /** The word by which its host knows an admin. */
  admins?: string;
  /** Is it the world that is always open? */
  standing?: boolean;
  /** Has anybody been there yet? When does it end if nobody comes? */
  came: boolean; ends?: number;
  idle?: Timer; admitting: number;
  tickets: Map<string, Ticket>; guests: Set<Link>;
  /** What its people say to each other, and those who have a connection for that. */
  chat: Chat; talkers: number;
};
/** Such a connection. It belongs to the room once it has shown the invitation. */
type Talker = { /** Only watches the live stream. */ watches?: boolean; account?: string; page: boolean; native: boolean; talks: Room; session?: string; socket?: ServerWebSocket<Talker>; within?: ReturnType<Chat["enter"]>; late?: Timer };
type Link = {
  camera?: boolean; spectatorId?: string;
  /** The host knows its name. Only the guest and the server know the word shared with chat. */
  name: string; game?: string;
  room: Room; session?: string; /** The account of an admin. */ admin?: string; client?: string; socket?: ServerWebSocket<Link>;
  host?: Way; uploads: PayloadBudget; waiting: Uint8Array[]; queue: ArrayBuffer[]; queued: number;
  /** Bytes that it may get now. */
  credit: number;
};
/** A game outside of a browser that waits for a room. */
type Pair = { pair: string; client: string; game: string; over?: () => void; own?: Own };
// A game that lost its connection has so long to come back, and to bring one to a guest.
const HOLDS = 30_000, BRINGS = 10_000;
// The world that is always open has the same address for ever, so that those in it come back by
// themselves after a restart. Everybody may come, so its invitation is no secret.
const WORLD = "the-shared-world", WELCOME = "everyone-may-come-in", SAVED = `/rooms/${WORLD}/saved`;
/** So long it may take to write its save, and so many connections one address can have there. */
const SAVES = 10_000, WORLD_EACH = 8;
/** How many can watch the live stream at once. */
const WATCHING = 200;
const key = () => randomBytes(18).toString("base64url");
/** As `secret` in app/src/wire.rs. */
const letters = () => Array.from({ length: 20 }, () => "abcdefghjkmnpqrstuvwxyz23456789"[randomInt(31)]).join("");
/** The people of a game as it tells them itself. It isn't trusted. */
function rosterOf(text: string, letters = 60): Player[] | undefined {
  try {
    const all = JSON.parse(text).players;
    if (!Array.isArray(all) || all.length > 64) return;
    const players: Player[] = [];
    for (const { id, name, away, at, link } of all) {
      if (!Number.isSafeInteger(id) || typeof name !== "string") return;
      if (at !== undefined && !(Array.isArray(at) && at.length === 3 && at.every(Number.isSafeInteger))) return;
      if (link !== undefined && (typeof link !== "string" || link.length > 64)) return;
      players.push({ id, name: name.slice(0, letters), away: away === true, at, link });
    }
    return players;
  } catch {}
}

/** No positions means everyone hears. An empty map means nobody has proved their seat yet. */
function positions(room: Room) {
  const players = room.host.players();
  if (!players?.some(p => p.at)) return;
  const games = new Map<string, Link>();
  for (const guest of room.guests) if (guest.game) games.set(guest.name, guest);
  const places = new Map<number, { game: string; at: number[]; spectatorId?: string }>();
  for (const { id, at, link, away } of players) {
    const guest = link && games.get(link);
    if (guest && guest.game && at && !away) places.set(id, { game: guest.game, at, spectatorId: guest.spectatorId });
  }
  return places;
}

const pages = new Map([["/", "/rooms.html"], ["/all", "/rooms.html"], ["/play", "/app.html"], ["/live", "/live.html"]]);
const files = new Set(["/app.js", "/camera-live.js", "/camera-director.js", "/camera-pilot.js", "/grower.js", "/server.js", "/room-ui.js", "/room-page.js", "/rooms.js",
  "/loading.js", "/meter.js", "/tabs.js", "/bubbles.js", "/trip.js", "/chat.js", "/loading.css", "/speaker.js", "/live.js", "/hls.js",
  "/pkg/voice.js", "/pkg/lohko_app.js", "/pkg/lohko_app_bg.wasm"]);
const reply = (value: object, status = 200) =>
  Response.json(value, { status, headers: { "Cache-Control": "no-store" } });
const fail = (status: number, why?: string, more: object = {}) => reply({ error: status, why, ...more }, status);
function pictureResponse(file: { bytes: Uint8Array; type: string }) {
  return new Response(file.bytes, { headers: {
    "Content-Type": file.type, "X-Content-Type-Options": "nosniff", "Cache-Control": "private, no-store",
    "Content-Security-Policy": "default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
  } });
}
const seconds = (until?: number) => until && Math.max(0, Math.ceil((until - Date.now()) / 1000));

/** Soniox with the key in a file, or nothing without one. */
function written({ keyFile, ...how }: Omit<Soniox, "key"> & { keyFile: string }): Hearing | undefined {
  let key = "";
  try { key = readFileSync(keyFile, "utf8").trim(); } catch { /* Said below. */ }
  if (key) return soniox({ ...how, key });
  console.error("There is no key for Soniox, so what people say isn't written down");
}

/** The part of the address of a large file that tells what is in it. The build of a page makes the same. */
export const lastingHash = (bytes: Uint8Array) => new Bun.CryptoHasher("sha256").update(bytes).digest("hex").slice(0, 20);

export function serveRooms({ profile = "small", maxPeople = profile === "world64" ? 64 : 4, origin, port, tls, world: standing, idleMs = 300_000, checkMs = 300_000, unclaimedMs = 900_000, owners = [], cameraAccount, filmsAll, talkers: allowed = [], places, roomsEach = 1, kota, games, binary, auth, launch: start, stun, livekit, hear, speaker }: Config) {
  const hearing = typeof hear === "object" ? written(hear) : hear;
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
  if (standing?.overseer !== undefined && (typeof standing.overseer !== "string" || !/^[0-9a-f]{64}$/.test(standing.overseer)))
    throw Error("world.overseer must be the key of a Kota account");
  const kodamas = standing?.kodamas ?? [];
  if (!Array.isArray(kodamas) || !kodamas.every(k => typeof k === "string" && /^[0-9a-f]{64}$/.test(k) && k !== cameraAccount && k !== standing?.overseer))
    throw Error("world.kodamas must list separate Kota accounts");
  if (!Array.isArray(allowed) || !allowed.every(k => /^[0-9a-f]{64}$/.test(k))) throw Error("talkers must be SHA-256 hashes in hex");
  const mayTalk = (key: unknown) => typeof key === "string" && key.length <= 200 && allowed.includes(createHash("sha256").update(key).digest("hex"));
  // Bytes a second to all guests together.
  const rate = world || standing ? 1_500_000 : 750_000;
  const base = new URL(origin);
  if (origin !== base.origin || !(base.protocol === "https:" ||
      (base.protocol === "http:" && base.hostname === "127.0.0.1"))) throw Error("Use an HTTPS origin");
  const saved = standing?.savedChat && new SavedChats(standing.savedChat);
  const voice = livekit && liveKit(livekit);
  const sockets = origin.replace(/^http/, "ws");
  const catalog = new Map<string, Game>();
  const ranges = new Map<string, [number, number] | undefined>();
  for (const game of games) {
    if (!game.id || !game.folder || !game.name || typeof game.requiresLogin !== "boolean" ||
        catalog.has(game.id)) throw Error("Invalid game configuration");
    catalog.set(game.id, game);
    ranges.set(game.id, seats(game, maxPeople));
  }
  const everyone = standing && catalog.get(standing.game);
  if (standing && (!everyone || !Number.isSafeInteger(standing.places) || standing.places < 1 || standing.places > 64 || !seats(everyone, standing.places)))
    throw Error("world needs a shared game of this server, and 1 to 64 places");
  // All files of the pages of games, by path. Nothing else is ever read for a request.
  const own = new Map<string, string>();
  for (const game of games) {
    const folder = game.page ?? join(import.meta.dir, "games", game.id);
    if (!/^[a-z0-9-]+$/.test(game.id) || pages.has("/" + game.id) || !existsSync(join(folder, "index.html"))) continue;
    for (const path of readdirSync(folder, { recursive: true }) as string[])
      if (statSync(join(folder, path)).isFile()) own.set(`/${game.id}/${path}`, join(folder, path));
    // chat.js asks for this beside itself, and only where voices go through LiveKit. A page doesn't bring it.
    const talks = `/${game.id}/pkg/voice.js`;
    const voice = join(import.meta.dir, "pkg/voice.js");
    if (livekit && !own.has(talks) && existsSync(voice)) own.set(talks, voice);
  }
  // Where else the page of a game is, as its game.json tells in `pages`. From there one can come into the
  // world that is always open, as somebody who isn't signed in, and do nothing else.
  const elsewhere = new Set<string>();
  for (const game of games) {
    const about = own.get(`/${game.id}/game.json`);
    for (const page of about ? JSON.parse(readFileSync(about, "utf8")).pages ?? [] : []) {
      if (typeof page !== "string" || !URL.canParse(page) || new URL(page).origin !== page || !page.startsWith("https:"))
        throw Error(`pages of ${game.id} must be HTTPS origins`);
      elsewhere.add(page);
    }
  }
  // The large ones have an address that follows from what is in them. So browsers and a proxy may
  // keep them, and this computer sends each of them only seldom. A proxy keeps only kinds that it
  // knows by their ending, such as .bin.
  type Lasting = { path: string; type: string; packed?: Uint8Array<ArrayBuffer> };
  const lasting = new Map<string, Lasting>(), engines = new Map<string, Lasting>();
  for (const game of games) for (const name of ["pkg/lohko_app_bg.wasm", "app/files.txt", "app/start.txt"]) {
    const path = own.get(`/${game.id}/${name}`);
    if (!path) continue;
    const hash = lastingHash(readFileSync(path)), wasm = name.endsWith(".wasm");
    // The games have the same engine.
    const one = engines.get(hash) ?? { path, type: wasm ? "application/wasm" : "application/octet-stream" };
    if (wasm) engines.set(hash, one);
    lasting.set(`/${game.id}/kept/${hash}.bin`, one);
  }
  // This takes a while, and makes it a third smaller than a proxy would. Until then it is sent as it is.
  (async () => {
    const { BROTLI_PARAM_QUALITY, BROTLI_PARAM_LGWIN } = constants;
    for (const one of engines.values()) one.packed = new Uint8Array(await promisify(brotliCompress)(readFileSync(one.path), { params: { [BROTLI_PARAM_QUALITY]: 11, [BROTLI_PARAM_LGWIN]: 24 } }));
  })().catch(error => console.error("The engine isn't packed:", error));
  function lasts(req: Request, { path, type, packed }: Lasting) {
    const headers = { ...pageHeaders, "Content-Type": type, "Cache-Control": "public, max-age=31536000, immutable", Vary: "Accept-Encoding" };
    const takes = packed && /\bbr\b/.test(req.headers.get("accept-encoding") ?? "");
    return takes ? new Response(packed, { headers: { ...headers, "Content-Encoding": "br" } }) : new Response(Bun.file(path), { headers });
  }
  /** A file that a browser may keep, if it asks each time whether it is still the same. */
  function kept(req: Request, path: string, headers: Record<string, string>) {
    const { size, mtimeMs } = statSync(path), tag = `"${size.toString(36)}-${Math.round(mtimeMs).toString(36)}"`;
    // Private, as a proxy may else let browsers keep scripts for hours, which then don't fit a new engine.
    const all = { ...headers, "Cache-Control": "private, no-cache", ETag: tag };
    // A proxy that packs a file makes its tag a weak one.
    const same = req.headers.get("if-none-match")?.split(",").some(t => t.trim().replace(/^W\//, "") === tag);
    return same ? new Response(null, { status: 304, headers: all }) : new Response(Bun.file(path), { headers: all });
  }
  // By this a page knows that it is from the server with rooms: see app.js.
  const known = `<meta name="lohko-rooms" content="${origin}">`;
  const pageHeaders = {
    "Cache-Control": "no-store", "Referrer-Policy": "no-referrer", "X-Frame-Options": "DENY", "X-Content-Type-Options": "nosniff",
    "Content-Security-Policy": "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; " +
      `connect-src 'self' ${sockets}${voice ? " " + voice.sources : ""}; img-src data: blob: ${saved ? origin + SAVED + "/" : ""} ${kota ? new URL(kota).origin : ""}; media-src 'self' blob:; ` +
      "base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
  };
  // The live stream is also a panel on the front page of lohko.app. Nothing can be changed by a click there.
  const { "X-Frame-Options": _, ...liveHeaders } = pageHeaders;
  liveHeaders["Content-Security-Policy"] = pageHeaders["Content-Security-Policy"].replace("frame-ancestors 'none'", "frame-ancestors 'self' https://lohko.app");
  if (cameraAccount !== undefined && (!/^[a-f0-9]{64}$/.test(cameraAccount) || !standing?.save || standing.overseer === cameraAccount))
    throw Error("The camera needs a separate account and a persistent world save");
  const cameraPrivacy = cameraAccount ? new CameraPrivacy(standing!.save + ".camera.sqlite") : undefined;
  const rooms = new Map<string, Room>();
  const pictures = new Pictures();
  // Places of a room are taken until its process has ended. An account has its room until that
  // is closed, or while one is being made for it.
  let taken = 0;
  const making = new Map<string, number>();
  const total = places;
  const linksOf = (room: Room) => room.standing ? room.places : Math.min(room.places, computers);
  /** Those who come back within seconds still have their place, so it isn't free. */
  function left(room: Room) {
    const links = room.guests.size + room.admitting;
    return Math.max(0, Math.min(room.places - Math.max(room.host.players()?.length ?? 0, links), linksOf(room) - links));
  }
  /** For all who have the link. */
  const shown = (room: Room) => ({
    game: room.game.id, name: room.game.name, by: room.by, requiresLogin: room.game.requiresLogin,
    places: room.places, left: left(room), computers: linksOf(room), own: room.own ? true : undefined, world: room.standing,
  });
  /** For its owner. */
  function described(room: Room) {
    const players = room.host.players();
    return {
      id: room.id, ...shown(room), invite: `${origin}/play#${room.id}.${room.invitation}`,
      players: players?.map(({ id, name, away }) => ({ id, name, away })) ?? [], rosterAvailable: players !== undefined, came: room.came, ends: seconds(room.ends),
    };
  }
  const starting = new Set<Host>();
  const scheduled = new Set<Link>();
  let spare = FRAME, updated = performance.now(), timer: Timer | undefined;

  // All guests that something waits for get the same share of the way down, by bytes: a large
  // message of one never holds up the small ones of others. What nobody used is there for one
  // full message at once.
  function accrue() {
    const now = performance.now(), gain = (now - updated) * rate / 1000;
    updated = now;
    if (!scheduled.size) spare = Math.min(FRAME, spare + gain);
    for (const link of scheduled) link.credit += gain / scheduled.size;
  }
  function rest(link: Link) {
    if (!scheduled.delete(link)) return;
    spare = Math.min(FRAME, spare + link.credit);
    link.credit = 0;
  }
  function flush() {
    clearTimeout(timer);
    timer = undefined;
    accrue();
    let lacks = Infinity;
    for (const link of [...scheduled]) {
      while (link.queue.length) {
        const packet = link.queue[0], socket = link.socket!;
        // Charge tiny messages at least one frame's share to bound send calls.
        const lack = Math.max(packet.byteLength, Math.ceil(rate / FRAMES)) - link.credit;
        if (lack > spare) {
          lacks = Math.min(lacks, lack - spare);
          break;
        }
        if (socket.getBufferedAmount() + packet.byteLength > 2 * FRAME) {
          disconnect(link, "Slow reader");
          break;
        }
        spare -= Math.max(0, lack);
        link.credit = Math.max(0, -lack);
        link.queue.shift();
        link.queued -= packet.byteLength;
        if (socket.sendBinary(packet) === 0) disconnect(link, "Download failed");
      }
      if (!link.queue.length) rest(link);
    }
    if (scheduled.size) timer = setTimeout(flush, Math.max(1, Math.ceil(lacks * scheduled.size * 1000 / rate)));
  }

  function enqueue(link: Link, packet: ArrayBuffer) {
    if (!packet.byteLength || packet.byteLength > FRAME || link.queue.length >= FRAMES ||
        link.queued + packet.byteLength > QUEUE_LIMIT) return disconnect(link, "Download queue full");
    accrue();
    link.queued += packet.byteLength;
    link.queue.push(packet);
    scheduled.add(link);
    // One that waits already is not sent sooner for this.
    if (link.queue.length === 1) flush();
  }
  let stopped = false, launching = 0, processes = 0;
  function end(room: Room) {
    if (!rooms.delete(room.id)) return;
    clearTimeout(room.idle);
    room.tickets.clear();
    for (const link of room.guests) disconnect(link, "Room closed");
    room.chat.end();
    room.host.stop();
    room.ends = undefined;
  }

  // An owner can leave while the create response is in flight. Bound the life of
  // an unclaimed room too, which is longer, as friends have to be told first.
  function empty(room: Room) {
    // The owner is in a game of their own, and its room ends with it.
    if (room.own || room.standing) return;
    if (!room.guests.size && rooms.has(room.id)) {
      clearTimeout(room.idle);
      const patience = room.came ? idleMs : unclaimedMs;
      room.ends = Date.now() + patience;
      room.idle = setTimeout(() => end(room), patience);
    }
  }

  function disconnect(link: Link, why?: string) {
    if (!link.room.guests.delete(link)) return;
    if (cameraPrivacy && link.room.standing) link.room.chat.refreshCamera();
    rest(link);
    link.queue.length = 0;
    link.queued = 0;
    link.waiting.length = 0;
    link.host?.close();
    if (why) link.socket?.close(1001, why);
    empty(link.room);
  }

  const talkers = new Set<Talker>();
  auth.onLogout(session => {
    for (const talker of [...talkers]) if (talker.session === session) talker.socket?.close(1008, "Signed out");
    for (const room of rooms.values()) {
      for (const [k, t] of room.tickets) if (t.session === session) room.tickets.delete(k);
      for (const link of room.guests) if (link.session === session) disconnect(link, "Signed out");
    }
  });
  // Whoever signs out of Kota, or is no longer let in there, doesn't play on for the hours of a session.
  const checks = setInterval(() => {
    const all = [...talkers, ...[...rooms.values()].flatMap((room) => [...room.guests])].flatMap(({ session }) => session ?? []);
    if (all.length) auth.check?.(new Set(all)).catch(() => {});
  }, checkMs);
  checks.unref();

  // Games on the computers of their owners, by the letters that they and the page have.
  const owns = new Map<string, Own>();
  function finish(own: Own) {
    if (own.over) return;
    own.over = true;
    clearTimeout(own.hold);
    owns.delete(own.pair);
    for (const { link, late } of own.calls.values()) { clearTimeout(late); disconnect(link, "Room closed"); }
    own.calls.clear();
    own.socket?.close(1000, "Room closed");
    own.gone.resolve();
  }
  const relay = (own: Own): Host => ({
    ready: Promise.resolve({ address: "", invitation: own.invitation }),
    players: () => own.players, exited: own.gone.promise, stop: () => finish(own),
  });
  const tells = (own: Own, what: object) => (own.socket?.sendText(JSON.stringify(what)) ?? 0) !== 0;
  const invites = (room: Room) => tells(room.own!, { invite: described(room).invite, places: room.places, own: true });
  /** Asks the game to bring a connection to a guest. */
  function call(own: Own, link: Link) {
    const name = link.name;
    const late = setTimeout(() => { own.calls.delete(name); disconnect(link, "The game doesn't answer"); }, BRINGS);
    own.calls.set(name, { link, late });
    if (!tells(own, { guest: name })) { clearTimeout(late); own.calls.delete(name); disconnect(link, "The game is away"); }
  }
  /** The guest has a way to its host now, and what it has said meanwhile goes there. */
  function reached(link: Link, way: Way) {
    link.host = way;
    for (const bytes of link.waiting.splice(0)) if (!forward(link, bytes)) break;
  }

  // The world that is always open ----------------------------------------------------------------
  let reopens: Timer | undefined, tries = 0, closing: Promise<unknown> = Promise.resolve();
  async function openWorld() {
    if (!standing || !everyone || stopped) return;
    const began = Date.now(), places = seats(everyone, standing.places)![1];
    const host = start ? start(everyone, places, standing.save) : launch(binary, everyone, places, standing.save);
    closing = host.exited.catch(() => {});
    starting.add(host);
    let room: Room | undefined;
    try {
      const door = await host.ready;
      if (stopped) host.stop();
      else {
        room = {
          id: WORLD, invitation: WELCOME, game: everyone, owner: "", by: "", places, host, address: new URL(door.address).href, admins: door.admins,
          standing: true, came: true, admitting: 0, guests: new Set(), tickets: new Map(),
          chat: new Chat({ pictures, saved, cameraPrivacy, filmsAll, kodamas,
            // A game socket is admitted before its chat. Blank until both sides agree
            // on a verified account and the same per-connection game word.
            covered: cameraPrivacy && (has => [...room!.guests].every(link =>
              link.camera || !!link.game && !!link.spectatorId && has(link.game, link.spectatorId))),
            overseer: standing.overseer, positions: () => positions(room!), speaker: speaker ?? forwardLines(), token: voice?.room(), hear: hearing, stun, most: places }), talkers: 0,
        };
        rooms.set(WORLD, room);
      }
    } catch { host.stop(); } finally { starting.delete(host); }
    await closing;
    if (room) end(room);
    if (stopped) return;
    // One that can't stay open is not tried all the time.
    tries = Date.now() - began > 60_000 ? 0 : Math.min(tries + 1, 5);
    reopens = setTimeout(openWorld, 1000 * 2 ** tries);
  }

  const mine = (owner: string) => [...rooms.values()].filter(r => r.owner === owner);

  async function create(req: Request) {
    const body = await req.json().catch(() => null);
    const own = typeof body?.waits === "string" ? owns.get(body.waits) : undefined;
    // A game that waited for this and is gone, or has its room already.
    if (body?.own === true && (!own || own.used)) return fail(404, "gone");
    const game = own?.game ?? catalog.get(body?.game);
    if (!game) return fail(400);
    const range = own ? own.people : ranges.get(game.id);
    if (!range) return fail(422);
    // What the session says is enough to say no. Nobody holds a slot who can't have a room anyway.
    const claimed = auth.holder(req);
    if (!claimed) return fail(401);
    if (owners !== "any" && !owners.includes(claimed)) return fail(403, "owners");
    if (mine(claimed).length + (making.get(claimed) ?? 0) >= roomsEach) return fail(409, "yours");
    // Reserve before identity verification and retain the slot until the OS
    // reports child exit, even if stop or a failed startup removed its room.
    if (stopped || launching + processes >= maxRooms) return fail(503, "rooms");
    launching++;
    if (own) own.used = true;
    making.set(claimed, (making.get(claimed) ?? 0) + 1);
    try {
      return await open(req, body, game, range, claimed, own);
    } finally {
      // Without a room it can be asked again.
      if (own && ![...rooms.values()].some(r => r.own === own)) own.used = false;
      const others = making.get(claimed)! - 1;
      if (others) making.set(claimed, others);
      else making.delete(claimed);
    }
  }

  async function open(req: Request, body: any, game: Game, range: [number, number], claimed: string, own?: Own) {
    let owner: string | null;
    try {
      owner = await auth.account(req);
    } finally {
      launching--;
    }
    if (owner !== claimed) return fail(401);
    if (stopped || req.signal.aborted) return fail(503);
    // From here to `taken` nothing waits, so two at once can't both have the last places.
    const free = total - taken;
    const wanted = body.places ?? Math.max(range[0], Math.min(range[1], free));
    if (!Number.isSafeInteger(wanted) || wanted < range[0] || wanted > range[1])
      return fail(400, "places", { people: range });
    if (wanted > free) return fail(409, "places", { free });
    if (own?.over) return fail(404, "gone");
    const host = own ? relay(own) : start ? start(game, wanted) : launch(binary, game, wanted);
    processes++;
    taken += wanted;
    starting.add(host);
    const by = (auth.name?.(req) ?? "").slice(0, 60);
    let room: Room | undefined, alive = true;
    const exited = () => {
      if (!alive) return;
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
      if (!own && !/^ws:\/\/127\.0\.0\.1:[1-9]\d{0,4}\/?$/.test(door.address) ||
          !/^[a-z0-9-]{20}$/.test(door.invitation)) return fail(502);
      if (await auth.account(req) !== owner) return fail(403);
      if (!alive || stopped || req.signal.aborted) return fail(503);
      room = {
        id: key(), invitation: door.invitation, game, owner: claimed, by, places: wanted, host,
        address: own ? "" : new URL(door.address).href, admins: door.admins, own, came: false, admitting: 0, guests: new Set(), tickets: new Map(),
        chat: new Chat({ pictures, positions: () => positions(room!), token: voice?.room(), hear: hearing, stun, most: wanted }), talkers: 0,
      };
      rooms.set(room.id, room);
      empty(room);
      if (own) {
        // It waits no longer, and its connection stays for as long as the room.
        own.socket?.data.over?.();
        return reply({ ...described(room), told: invites(room) || undefined });
      }
      const told = typeof body.waits === "string" && calling.get(body.waits)?.(described(room).invite);
      return reply({ ...described(room), told: told || undefined });
    } finally {
      clearTimeout(timer);
      starting.delete(host);
      // A game of one's own goes on waiting, and may be asked for again.
      if (!room && own) { if (alive) { processes--; taken -= wanted; alive = false; } }
      else if (!room) host.stop();
    }
  }

  // Games outside of a browser that asked for a room: what gives them its link. See
  // app/src/room.rs. They only ever get an invitation, never an account.
  const calling = new Map<string, (invite: string) => boolean>();
  const pairs = new Set<Pair>();

  /** The old link stops. Those who are playing stay, unless `out`, and need the new one only if
      they lose their connection. */
  function relink(room: Room, out: boolean) {
    if (out) { for (const link of room.guests) disconnect(link, "Everyone was sent out"); room.chat.end(); }
    rooms.delete(room.id);
    room.id = key();
    room.tickets.clear();
    rooms.set(room.id, room);
    if (room.own) invites(room);
  }

  function forward(link: Link, bytes: Uint8Array) {
    const host = link.host;
    if (!host?.ready() ||
        host.waiting() + bytes.byteLength > FRAME || !link.uploads.admit(bytes.byteLength)) {
      disconnect(link, "Upload limit");
      return false;
    }
    host.send(bytes);
    return true;
  }

  /** The account of who looks after this world, or nothing if it isn't theirs to look after. A room is of whoever made it, and the world for everyone of the owners. */
  async function looksAfter(req: Request, room: Room) {
    const may = (who?: string | null) => !!who && (room.standing ? Array.isArray(owners) && owners.includes(who) : who === room.owner);
    // Kota is only asked about those whose session says so.
    if (!may(auth.holder(req))) return;
    try { const who = await auth.account(req); return may(who) ? who! : undefined; } catch { return; }
  }

  /** Can an admin change the world itself there? In the one for everyone only if the config says so. */
  const mayEdit = (room: Room) => !room.standing || standing?.edits === true;

  /** The verified account, or nothing. */
  async function signedIn(req: Request) {
    if (!auth.sessionId(req)) return;
    try { return await auth.account(req) ?? undefined; } catch { return; }
  }

  /** Whether this one may see the live stream. Caddy asks at each piece of it, so Kota isn't asked again
      in five minutes. Who signs out here loses it at once, and nobody does as Kota doesn't answer. */
  const sees = new Map<string, number>();
  async function maySee(req: Request) {
    const session = auth.sessionId(req);
    if (!session) return false;
    if (sees.get(session)! > Date.now()) return true;
    if (!await signedIn(req) && !(sees.has(session) && auth.sessionId(req))) { sees.delete(session); return false; }
    if (sees.size > 2000) for (const [old, until] of sees) if (until < Date.now()) sees.delete(old);
    sees.set(session, Date.now() + 300_000);
    return true;
  }

  /** A game outside of a browser wants others to come to it, or is back after it lost us. */
  function offered(asked: URLSearchParams, pair: string): Own | number {
    const id = asked.get("game") ?? "", name = (asked.get("name") ?? "").trim().slice(0, 60);
    const [least, most] = ["least", "most"].map(n => Number(asked.get(n)));
    if (!/^[a-z0-9-]{1,64}$/.test(id) || !name || ![least, most].every(Number.isSafeInteger) || least < 1 || least > most) return 400;
    if (least > maxPeople) return 422;
    return {
      pair, game: { id, name, folder: "", requiresLogin: false }, people: [least, Math.min(most, maxPeople)], used: false,
      invitation: letters(), players: [], words: new PayloadBudget(), calls: new Map(), gone: Promise.withResolvers(), over: false,
    };
  }

  const server = Bun.serve<Link | Pair | Brought | Talker>({
    hostname: "127.0.0.1", port, tls, maxRequestBodySize: PICTURE,
    async fetch(req, server) {
      const path = new URL(req.url).pathname;
      const picture = /^\/rooms\/([\w-]+)\/pictures(?:\/([\w-]+))?$/.exec(path);
      // Only a picture needs more than the usual 16 KiB, also for a body sent in pieces.
      if (!picture && req.method === "POST") {
        const length = req.headers.get("content-length");
        if ((length === null ? (await req.clone().bytes()).length : Number(length)) > 16384) return fail(413);
      }
      if (path.startsWith("/auth/")) return (await auth.handle(req)) ?? fail(404);
      const page = pages.get(path);
      // Whoever comes without a wish is where one begins. A game that waits for a room asks for more.
      if (req.method === "GET" && path === "/" && everyone && own.has(`/${everyone.id}/index.html`) && !new URL(req.url).search)
        return Response.redirect(`${origin}/${everyone.id}/`, 302);
      if (req.method === "GET" && (page || files.has(path))) {
        const file = Bun.file(import.meta.dir + (page ?? path));
        if (!await file.exists()) return fail(404);
        if (!page) return kept(req, import.meta.dir + path, pageHeaders);
        if (path === "/live") return new Response(file, { headers: liveHeaders });
        if (path !== "/play") return new Response(file, { headers: pageHeaders });
        // The page of a link is the same one, with a script around it that knows about rooms.
        const text = (await file.text()).replace('src="app.js"', 'src="room-page.js"').replace('<meta charset="utf-8">', '<meta charset="utf-8">' + known);
        return new Response(text, { headers: { ...pageHeaders, "Content-Type": "text/html; charset=utf-8" } });
      }
      if (req.method === "GET" && own.has(`${path}/index.html`)) return Response.redirect(`${origin}${path}/`, 302);
      const large = req.method === "GET" && lasting.get(path);
      if (large) return lasts(req, large);
      const asset = req.method === "GET" && own.get(path.endsWith("/") ? path + "index.html" : path);
      if (asset) {
        if (!asset.endsWith("index.html")) return kept(req, asset, pageHeaders);
        const text = readFileSync(asset, "utf8").replace('<meta charset="utf-8">', '<meta charset="utf-8">' + known);
        return new Response(text, { headers: { ...pageHeaders, "Content-Type": "text/html; charset=utf-8" } });
      }
      const from = req.headers.get("origin");
      const bearer = /^Bearer (\S+)$/.exec(req.headers.get("authorization") ?? "")?.[1];
      const visits = from !== null && from !== origin;
      if (path === SAVED || path.startsWith(SAVED + "/")) {
        if (!saved || visits || req.method !== "GET") return fail(404);
        const account = await signedIn(req);
        if (!account) return fail(404);
        if (path === SAVED) {
          const files = await saved.list(account, new URL(req.url).searchParams.get("before"));
          return Response.json(files, { headers: { "Cache-Control": "no-store", "X-Content-Type-Options": "nosniff" } });
        }
        const file = await saved.read(account, path.slice(SAVED.length + 1));
        if (!file) return fail(404);
        if (file.type) return pictureResponse(file);
        return new Response(file.bytes, { headers: {
          "Content-Type": "text/plain; charset=utf-8", "X-Content-Type-Options": "nosniff", "Cache-Control": "no-store",
        } });
      }
      if (visits && !(standing && elsewhere.has(from) && req.method === "GET" && (path === "/world" || path === `/rooms/${WORLD}/socket`))) return fail(403);
      if (picture) {
        const [, room, id] = picture;
        const access = bearer && rooms.get(room)?.chat.pictures(bearer);
        if (!access) return fail(403);
        if (req.method === "POST" && !id) {
          const type = req.headers.get("content-type")?.split(";")[0].trim().toLowerCase() ?? "";
          const bytes = await req.bytes();
          if (bytes.length > PICTURE) return fail(413);
          if (!matches(type, bytes)) return fail(415);
          const id = access.add(type, bytes);
          return id ? reply({ id }) : fail(429);
        }
        if (req.method !== "GET" || !id) return fail(405);
        const file = access.get(id);
        if (!file) return fail(404);
        return pictureResponse(file);
      }
      if (req.method === "POST") {
        if (!from && !bearer && (!path.endsWith("/join") || req.headers.has("cookie"))) return fail(403);
        if (req.headers.get("content-type")?.split(";")[0] !== "application/json") return fail(415);
        if (path === "/rooms") return create(req);
      }
      if (req.method === "GET" && path === "/pair") {
        // Only a game outside of a browser.
        if (from !== null) return fail(403);
        const asked = new URL(req.url).searchParams, client = auth.client?.(req) ?? "";
        const again = asked.get("again");
        if (again !== null) {
          const own = owns.get(again);
          if (!own?.used) return fail(404);
          return server.upgrade(req, { data: { pair: again, client, game: own.game.id, own } }) ? undefined : fail(400);
        }
        if (client && [...pairs].filter(p => p.client === client).length >= WAITING_EACH) return fail(429);
        if (pairs.size >= MOST_WAITING) return fail(503);
        const game = asked.get("game") ?? "";
        // The game and the page both show how it begins, so that people see that it is their own game.
        const code = String(randomInt(10_000)).padStart(4, "0");
        const pair: Pair = { pair: code + "-" + key(), client, game: game.slice(0, 64) };
        if (asked.get("own") !== null) {
          const own = offered(asked, pair.pair);
          if (typeof own === "number") return fail(own);
          pair.own = own;
        }
        pairs.add(pair);
        if (server.upgrade(req, { data: pair })) return;
        pairs.delete(pair);
        return fail(400);
      }
      if (req.method === "GET" && path.startsWith("/pair/")) {
        // The game brings a connection to a guest.
        if (from !== null) return fail(403);
        const name = path.slice(6);
        for (const own of owns.values()) {
          const called = own.calls.get(name);
          if (!called) continue;
          own.calls.delete(name);
          clearTimeout(called.late);
          if (server.upgrade(req, { data: { brings: called.link } })) return;
          disconnect(called.link, "The game doesn't answer");
          return fail(400);
        }
        return fail(404);
      }
      if (req.method === "GET" && path === "/own") {
        // What the start page tells of a game that waits.
        const own = owns.get(new URL(req.url).searchParams.get("for") ?? "");
        return own && !own.used ? reply({ id: own.game.id, name: own.game.name, people: own.people }) : fail(404);
      }
      if (req.method === "GET" && path === "/games")
        return reply(games.flatMap(game => {
          const people = ranges.get(game.id);
          return people ? [{ id: game.id, name: game.name, requiresLogin: game.requiresLogin, people, page: own.has(`/${game.id}/index.html`) ? `/${game.id}/` : undefined }] : [];
        }));
      if (req.method === "GET" && path === "/places") {
        const ends = [...rooms.values()].flatMap(r => r.ends ?? []);
        const free = launching + processes >= maxRooms ? 0 : Math.max(0, total - taken);
        // `more`: in how many seconds at the latest an empty room gives its places back.
        return reply({ all: total, free, computers, more: ends.length ? seconds(Math.min(...ends)) : undefined });
      }
      if (req.method === "GET" && path === "/live/may") return await maySee(req) ? new Response(null, { status: 204, headers: { "Cache-Control": "no-store" } }) : fail(401);
      if (req.method === "GET" && path === "/world") {
        if (!standing) return fail(404);
        const room = rooms.get(WORLD);
        // Without `invite` it is being opened, and is there in a moment.
        const camera = !visits && cameraAccount && await signedIn(req) === cameraAccount;
        const answer = reply({ camera: camera || undefined, game: everyone!.id, name: everyone!.name, places: room?.places ?? standing.places, left: room ? left(room) : 0,
          here: room?.host.players()?.length ?? 0, requiresLogin: everyone!.requiresLogin, invite: room && `${origin}/play#${WORLD}.${WELCOME}` });
        answer.headers.set("Vary", "Origin");
        if (visits) answer.headers.set("Access-Control-Allow-Origin", from);
        return answer;
      }
      if (req.method === "GET" && path === "/rooms") {
        const account = await auth.account(req);
        return account ? reply(mine(account).map(described)) : fail(401);
      }

      const match = /^\/rooms\/([\w-]+)(?:\/(stop|socket|join|link|about|chat))?$/.exec(path);
      const room = match && rooms.get(match[1]);
      // The world that is always open is back in a moment, so nobody should give up.
      if (!room) return fail(standing && match?.[1] === WORLD ? 503 : 404);
      const action = match![2];
      if (req.method === "GET" && action === "about") return reply(shown(room));
      if (req.method === "GET" && action === "socket") {
        if (room.admitting + room.guests.size >= linksOf(room)) return fail(503, "full");
        const client = auth.client?.(req) || undefined;
        if (room.standing && client && [...room.guests].filter(l => l.client === client).length >= WORLD_EACH) return fail(429);
        room.admitting++;
        try {
          let session: string | undefined, spectatorId: string | undefined;
          // Everybody may come here, if its game needs no login. Who is signed in can do more.
          if (room.standing) {
            const account = visits ? undefined : await signedIn(req);
            if (cameraAccount) spectatorId = account;
            if (account && account === standing?.overseer) return fail(403);
            if (account) session = auth.sessionId(req);
            if (!session && room.game.requiresLogin && !mayTalk(bearer)) return fail(401);
          }
          else if (room.game.requiresLogin) {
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
          const camera = !!cameraAccount && spectatorId === cameraAccount;
          const admin = visits || camera ? undefined : await looksAfter(req, room);
          if (rooms.get(match![1]) !== room) return fail(404);
          // Register before upgrade so logout/stop can also revoke a pending open.
          const link: Link = { room, camera, spectatorId, name: key(), session, admin, client, uploads: new PayloadBudget(), waiting: [], queue: [], queued: 0, credit: 0 };
          room.guests.add(link);
          if (cameraPrivacy && room.standing) room.chat.refreshCamera();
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
      if (req.method === "GET" && action === "chat") {
        // Pages of others were refused above. A program that isn't a page has no origin: so an AI that
        // plays (mcp/) can talk. It needs the code all the same, and a login where a game wants one.
        const account = await signedIn(req), session = account ? auth.sessionId(req) : undefined;
        if (!room.standing && room.game.requiresLogin && !account) return fail(401);
        if (rooms.get(match![1]) !== room) return fail(404);
        // Who watches the live stream (live.js) is in the list of people, and takes no place from those who play.
        if (new URL(req.url).searchParams.has("watch")) {
          if (!account || !room.standing) return fail(401);
          const watch = [...talkers].filter(t => t.watches);
          if (watch.length >= WATCHING || watch.filter(t => t.account === account).length >= 3) return fail(503, "full");
          return server.upgrade(req, { data: { talks: room, session, account, native: false, page: true, watches: true } }) ? undefined : fail(400);
        }
        // Only a native AI in the standing world may send lines to the speaker.
        const native = !!room.standing && !from && !!bearer;
        // Some may be on their way out while they come back.
        const extra = room.standing && standing?.overseer ? 1 : 0;
        if (room.talkers >= 2 * (room.places + extra)) return fail(503, "full");
        return server.upgrade(req, { data: { talks: room, session, account, native, page: !!from } }) ? undefined : fail(400);
      }
      if (req.method === "POST" && action === "join") {
        if (!room.game.requiresLogin) return reply({ requiresLogin: false });
        const account = await auth.account(req);
        const session = auth.sessionId(req);
        if (!account || !session) return fail(401);
        if (rooms.get(match![1]) !== room) return fail(404);
        if (from) return reply({ requiresLogin: true });
        for (const [k, t] of room.tickets) if (t.until <= Date.now()) room.tickets.delete(k);
        for (const [k, t] of room.tickets) if (t.session === session) room.tickets.delete(k);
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
      const out = action === "link" && (await req.json().catch(() => null))?.out === true;
      // After all that takes time: it may be closed by now, or have another link.
      if (rooms.get(match![1]) !== room) return fail(404);
      if (action === "link") relink(room, out);
      if (action !== "stop") return reply(described(room));
      end(room);
      return reply({ stopped: true });
    },
    error: () => fail(503),
    websocket: {
      // Some proxies end a connection on which nothing comes for 100 seconds. This asks before.
      idleTimeout: 60, maxPayloadLength: FRAME, backpressureLimit: 2 * FRAME, closeOnBackpressureLimit: true,
      open(socket) {
        if ("talks" in socket.data) {
          const talker = socket.data;
          if (!talker.watches) talker.talks.talkers++;
          talkers.add(talker);
          talker.socket = socket as ServerWebSocket<Talker>;
          talker.late = setTimeout(() => socket.close(1008, "Not understood"), 10_000);
          return;
        }
        if ("brings" in socket.data) {
          const link = socket.data.brings;
          if (!link.room.guests.has(link)) return socket.close();
          return reached(link, {
            ready: () => socket.readyState === WebSocket.OPEN, waiting: () => socket.getBufferedAmount(),
            send: bytes => { socket.sendBinary(bytes); }, close: () => socket.close(),
          });
        }
        if ("pair" in socket.data) {
          const { pair, game, own: opens } = socket.data;
          if (opens?.used) {
            // It is back. The link may be another one by now.
            const old = opens.socket;
            opens.socket = socket as ServerWebSocket<Pair>;
            clearTimeout(opens.hold);
            old?.close();
            for (const room of rooms.values()) if (room.own === opens) invites(room);
            return;
          }
          const over = setTimeout(() => socket.close(1000, "It took too long"), WAITS);
          const own = socket.data;
          own.over = () => { clearTimeout(over); calling.delete(pair); pairs.delete(own); };
          if (opens) {
            opens.socket = socket as ServerWebSocket<Pair>;
            owns.set(pair, opens);
            socket.sendText(JSON.stringify({ open: `${origin}/?${new URLSearchParams({ game, own: "1", for: pair })}`, own: true }));
            return;
          }
          calling.set(pair, invite => {
            calling.delete(pair);
            const sent = socket.sendText(JSON.stringify({ invite })) !== 0;
            socket.close();
            return sent;
          });
          socket.sendText(JSON.stringify({ open: `${origin}/?${new URLSearchParams({ game, for: pair })}` }));
          return;
        }
        const guest = socket as ServerWebSocket<Link>;
        const { room } = guest.data;
        if (!room.guests.has(guest.data)) return guest.close();
        clearTimeout(room.idle);
        room.ends = undefined;
        room.came = true;
        guest.data.socket = guest;
        if (room.own) return call(room.own, guest.data);
        const path = room.standing && (!guest.data.session || guest.data.camera) ? "visitor" : guest.data.admin && room.admins ? `${mayEdit(room) ? "editor" : "admin"}/${room.admins}/${encodeURIComponent(guest.data.admin)}` : "";
        const host = new WebSocket(room.address + path, { headers: { "lohko-link": guest.data.name } });
        host.binaryType = "arraybuffer";
        const way: Way = {
          ready: () => host.readyState === WebSocket.OPEN, waiting: () => host.bufferedAmount,
          send: bytes => host.send(bytes), close: () => host.close(),
        };
        guest.data.host = way;
        host.onopen = () => reached(guest.data, way);
        host.onmessage = ({ data }) => {
          if (!room.guests.has(guest.data)) return;
          if (!(data instanceof ArrayBuffer)) return disconnect(guest.data, "Invalid frame");
          enqueue(guest.data, data);
        };
        host.onerror = host.onclose = () => guest.close();
      },
      message(socket, bytes) {
        if ("talks" in socket.data) {
          const talker = socket.data;
          if (talker.within) return talker.within.hear(bytes);
          clearTimeout(talker.late);
          let first: any;
          try { first = typeof bytes === "string" && JSON.parse(bytes); } catch {}
          if (first?.code !== talker.talks.invitation || rooms.get(talker.talks.id) !== talker.talks) return socket.close(1008, "Not understood");
          const spectatorId = cameraAccount && talker.talks.standing ? talker.account : undefined;
          const camera = !talker.watches && !!spectatorId && spectatorId === cameraAccount;
          const visitor = !!talker.talks.standing && !talker.session;
          const keyed = !camera && visitor && mayTalk(first.key);
          talker.within = talker.talks.chat.enter({
            // One that can't keep up loses its connection, and comes back.
            send: text => { if (socket.sendText(text) === 0) { socket.close(); return false; } }, close: why => socket.close(1001, why),
          }, camera ? "Camera (AI) 🔴" : first.hello, {
            camera, watches: talker.watches, spectatorId, controls: first.filmControl === true || talker.native,
            page: talker.page, game: typeof first.game === "string" && /^[\w-]{20,64}$/.test(first.game) ? first.game : undefined,
            account: talker.native && !camera ? talker.account : undefined, history: camera ? undefined : talker.account, signedIn: !camera && !!talker.session,
            // Visitors in the standing world are only seen, except for an AI with a key.
            quiet: visitor && !keyed, keyed: keyed && !talker.page, face: first.face,
          });
          if (!talker.within) socket.close(1013, "Full");
          return;
        }
        if ("brings" in socket.data) {
          const link = socket.data.brings;
          if (typeof bytes === "string") return disconnect(link, "Invalid frame");
          if (link.room.guests.has(link)) enqueue(link, Uint8Array.from(bytes).buffer);
          return;
        }
        if ("pair" in socket.data) {
          const own = socket.data.own;
          const players = own && typeof bytes === "string" && own.words.admit(bytes.length + 1) ? rosterOf(bytes) : undefined;
          if (!players) return socket.close(1008, "Not understood");
          own!.players = players;
          return;
        }
        const guest = socket as ServerWebSocket<Link>;
        const { room, host, waiting } = guest.data;
        if (!room.guests.has(guest.data)) return guest.close();
        if (typeof bytes === "string") {
          if (guest.data.game || !/^chat [\w-]{20,64}$/.test(bytes)) return guest.close();
          guest.data.game = bytes.slice(5);
          if (cameraPrivacy && room.standing) room.chat.refreshCamera();
          return;
        }
        if (host?.ready()) forward(guest.data, bytes);
        else if (waiting.length < 4 && waiting.reduce((n, b) => n + b.byteLength, bytes.byteLength) <= FRAME)
          waiting.push(Uint8Array.from(bytes));
        else disconnect(guest.data, "Handshake buffer full");
      },
      close(socket, code) {
        if ("talks" in socket.data) {
          clearTimeout(socket.data.late);
          if (!socket.data.watches) socket.data.talks.talkers--;
          talkers.delete(socket.data);
          return socket.data.within?.leave();
        }
        if ("brings" in socket.data) return disconnect(socket.data.brings, "The game is away");
        if ("pair" in socket.data) {
          const { own } = socket.data;
          socket.data.over?.();
          if (!own || own.socket !== socket || own.over) return;
          own.socket = undefined;
          // A game that ends says so. One that is only lost may come back.
          if (!own.used || code !== 1006) return finish(own);
          own.hold = setTimeout(() => finish(own), HOLDS);
          return;
        }
        disconnect(socket.data);
      },
    },
  });
  const pulse = cameraPrivacy && setInterval(() => rooms.get(WORLD)?.chat.refreshCamera(), 1000);
  void openWorld();
  /** The world writes its save, ends and opens again with the files that its game has now. Nobody has to sign in again,
      and their pages come back by themselves. */
  function reopen() {
    const room = rooms.get(WORLD);
    if (room) end(room);
    return !!room;
  }
  return { server, reopen, async stop() {
    stopped = true;
    clearInterval(checks);
    clearInterval(pulse);
    clearTimeout(reopens);
    for (const room of rooms.values()) end(room);
    for (const host of starting) host.stop();
    for (const own of [...owns.values()]) finish(own);
    await server.stop(true);
    // It writes its save.
    await closing;
    cameraPrivacy?.close();
    await saved?.flush();
  } };
}

if (import.meta.main) {
  const options = await Bun.file(process.argv[2]).json();
  if (!options.clientHeader) console.warn("Without clientHeader, one visitor can keep all others from signing in.");
  const { RoomAuth } = await import("./room-auth");
  const { server, stop, reopen } = serveRooms({ ...options, auth: new RoomAuth(options) });
  for (const signal of ["SIGTERM", "SIGINT"] as const) process.once(signal, () => void stop().then(() => process.exit(0)));
  process.on("SIGHUP", () => console.log(reopen() ? "The world opens again with its new files." : "The world isn't open now."));
  console.log("Lohko rooms listening on", server.url.href);
}
