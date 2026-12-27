// Run via web/rooms-64.sh. One process and one real room per game.
// Synthetic owner only. Count seats assigned by the host, not open sockets.
import { strict as assert } from "node:assert";
import { join } from "node:path";
import { serveRooms } from "./rooms";

const game = process.argv[2];
assert(["palikka", "joulumaa-together"].includes(game));
const games = process.env.LOHKO_GAMES!;
assert(await Bun.file(join(games, "lohko-players/share.toml")).exists());
const pkg = join(process.env.LOHKO_ROOM_TEST_ROOT!, "web/pkg/lohko_app");
const { default: init, WebApp } = await import(pkg + ".js");
await init({ module_or_path: await Bun.file(pkg + "_bg.wasm").arrayBuffer() });
const owner = crypto.randomUUID();
const rooms = serveRooms({
  profile: "world64", owners: "any", origin: "https://127.0.0.1", port: 0,
  binary: process.env.LOHKO_HOST!,
  games: [{ id: game, name: game, folder: join(games, game), requiresLogin: false }],
  tls: {
    key: await Bun.file(process.env.LOHKO_ROOM_TEST_KEY!).text(),
    cert: await Bun.file(process.env.NODE_EXTRA_CA_CERTS!).text(),
  },
  auth: {
    async account(req) { return req.headers.get("authorization") === "Bearer " + owner ? "owner" : null; },
    async handle() { return null; },
    holder(req) { return req.headers.get("authorization") === "Bearer " + owner ? "owner" : undefined; },
    sessionId() { return undefined; },
    onLogout() {},
  },
});

const sockets: WebSocket[] = [];
const seats: number[][] = Array.from({ length: 8 }, () => []);
const move: ((angle: number) => void)[] = [];
const packets = seats.map(() => 0);
const started = performance.now();
let moving: Timer | undefined;
const duration = Number(process.env.LOHKO_MOVE_SECONDS ?? 0);
assert(Number.isInteger(duration) && duration >= 0 && duration <= 30);
let rx = 0, tx = 0, largest = 0, complete = 0, joinedBytes = 0;
const result = Promise.withResolvers<void>();
const deadline = setTimeout(() => result.reject(Error("Admission timeout")), 45000 + duration * 1000);
let settle: Timer | undefined;
function inspect() {
  const people = seats.flat();
  if (new Set(people).size !== 64) return;
  if (!complete) {
    complete = performance.now() - started;
    joinedBytes = rx;
    if (!duration) {
      settle = setTimeout(() => result.resolve(), 1000);
      return;
    }
    const start = performance.now();
    let last = start, before = rx;
    packets.fill(0);
    moving = setInterval(() => {
      try {
        const now = performance.now();
        for (const drive of move) drive((now - start) / 650);
        if (now - last >= 1000 || now - start >= duration * 1000) {
          console.log(JSON.stringify({ game, movementMs: Math.round(now - start),
            intervalMs: Math.round(now - last), received: rx - before, frames: packets }));
          last = now;
          before = rx;
          packets.fill(0);
        }
        if (now - start >= duration * 1000) result.resolve();
      } catch (error) { result.reject(error); }
    }, 100);
  }
}
try {
  const response = await fetch(new URL("/rooms", rooms.server.url), {
    method: "POST", headers: { authorization: "Bearer " + owner, "content-type": "application/json" },
    body: JSON.stringify({ game }), signal: AbortSignal.timeout(13000),
  });
  assert.equal(response.status, 200, "Room creation failed. Check --max-people support and game files.");
  const { invite } = await response.json();
  const [id, code] = new URL(invite).hash.slice(1).split(".");
  const link = new URL(`wss://127.0.0.1/rooms/${id}/socket`);
  assert.equal(link.protocol, "wss:");
  assert.equal(link.hostname, "127.0.0.1");
  link.port = String(rooms.server.port);
  for (let i = 0; i < 8; i++) {
    const app = WebApp.guest(code, "Guest " + i, crypto.randomUUID().replaceAll("-", ""));
    // The first gamepad shares the keyboard player's seat.
    const pads = Array.from({ length: 8 }, (_, j) => app.sit("gamepad", "Pad " + j));
    const socket = new WebSocket(link.href);
    sockets.push(socket);
    socket.binaryType = "arraybuffer";
    function send() {
      for (const packet of app.say()) {
        tx += packet.byteLength;
        socket.send(packet);
      }
    }
    move.push(angle => {
      for (const [j, pad] of pads.entries()) {
        app.feel(pad, "left-stick-x", Math.sin(angle + i + j));
        app.feel(pad, "left-stick-y", Math.cos(angle + i + j));
      }
      send();
    });
    socket.onopen = () => {
      try { app.connected(); send(); } catch (error) { result.reject(error); }
    };
    socket.onmessage = ({ data }) => {
      try {
        packets[i]++;
        rx += data.byteLength;
        largest = Math.max(largest, data.byteLength);
        app.hear(new Uint8Array(data));
        send();
        if (!app.ready()) return;
        seats[i] = pads.map(pad => app.person_of(pad)).filter(Number.isSafeInteger);
        inspect();
      } catch (error) { result.reject(error); }
    };
    socket.onclose = e => result.reject(Error(`Guest ${i} closed: ${e.code} ${e.reason}`));
    socket.onerror = () => result.reject(Error(`Guest ${i} WSS error`));
  }
  await result.promise;
  assert(sockets.every(s => s.readyState === WebSocket.OPEN));
  assert.equal(new Set(seats.flat()).size, 64);
} finally {
  clearInterval(moving);
  clearTimeout(deadline);
  clearTimeout(settle);
  console.log(JSON.stringify({ game, unique: new Set(seats.flat()).size,
    seats: seats.map(row => new Set(row).size), admissionMs: Math.round(complete),
    elapsedMs: Math.round(performance.now() - started), joinedBytes, rx, tx, largest }));
  for (const socket of sockets) socket.close();
  rooms.stop();
}
