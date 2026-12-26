import { afterEach, expect, test } from "bun:test";
import { serveRooms } from "./rooms";

const origin = "https://play.example";
const invitation = "abcdefghjkmnpqrstuvw";
const games = [false, true].map(requiresLogin => ({
  id: requiresLogin ? "members" : "plaza", name: "Plaza", folder: "app/tests/apps/plaza", requiresLogin,
}));
const auth = {
  async handle() { return null; },
  sessionId(req: Request) {
    return req.headers.get("authorization")?.slice(7) || req.headers.get("cookie") || undefined;
  },
  onLogout(_callback: (session: string) => void) {},
  async account(req: Request) {
    return req.headers.get("authorization")?.slice(7) || req.headers.get("cookie");
  },
};
const cleanup: Array<() => unknown> = [];
afterEach(async () => { while (cleanup.length) await cleanup.pop()!(); });

function fixture(idleMs?: number) {
  const echo = Bun.serve({
    hostname: "127.0.0.1", port: 0,
    fetch(req, server) { if (!server.upgrade(req)) return new Response("No"); },
    websocket: { message(socket, message) { socket.send(message); } },
  });
  cleanup.push(() => echo.stop(true));
  const door = { address: "ws://127.0.0.1:" + echo.port, invitation };
  const host = {
    ready: Promise.resolve(door), players: () => [{ id: 1, name: "Visitor" }],
    gone: Promise.withResolvers<void>(), get exited() { return this.gone.promise; },
    launches: 0, stopped: false, stop() { this.stopped = true; this.gone.resolve(); },
  };
  let logout!: (session: string) => void;
  const accounts = { ...auth, onLogout(callback: (session: string) => void) { logout = callback; } };
  const rooms = serveRooms({ origin, port: 0, idleMs, games, binary: "", auth: accounts,
    launch() { host.launches++; return host; },
  });
  cleanup.push(rooms.stop);
  const base = rooms.server.url.origin;
  const call = (path: string, cookie = "", body?: object, from = origin) => fetch(base + path, {
    headers: { origin: from, cookie, "content-type": "application/json" },
    method: body ? "POST" : "GET", body: JSON.stringify(body),
  });
  const start = (game = "plaza") => call("/rooms", "owner", { game });
  return { base, call, start, accounts, host, door, logout };
}

test("only catalog games, a current owner for every action, no host paths in public metadata", async () => {
  const { call, host, start } = fixture();
  expect(await (await call("/games")).json()).toEqual(games.map(({ folder, ...g }) => g));
  expect((await call("/rooms", "", { game: "plaza" })).status).toBe(401);
  expect((await call("/rooms", "owner", { game: "plaza" }, "https://other.example")).status).toBe(403);
  expect((await start("../../secret")).status).toBe(400);
  expect(host.launches).toBe(0);
  const info = await (await start()).json();
  const path = "/rooms/" + info.id;
  const link = new URLSearchParams(new URL(info.invite).hash.slice(1)).get("visit");
  expect(link).toBe("wss://play.example" + path + "/socket#" + invitation);
  expect((await call(path)).status).toBe(401);
  expect((await call(path, "visitor")).status).toBe(403);
  expect((await call(path + "/stop", "visitor", { owner: "owner" })).status).toBe(403);
  expect((await (await call(path, "owner")).json()).players).toEqual(host.players());
  expect(host.stopped).toBe(false);
  expect((await call(path + "/stop", "owner", {})).ok).toBe(true);
  expect(host.stopped).toBe(true);
  expect((await call(path, "owner")).status).toBe(404);
});

test("logout at host readiness discards startup", async () => {
  const { accounts, host, start } = fixture();
  accounts.account = async () => host.launches ? null : "owner";
  expect((await start()).status).toBe(403);
  expect(host.stopped).toBe(true);
});

test("refuse a door outside loopback and stop the process", async () => {
  const { door, host, start } = fixture();
  door.address = "ws://example.org:8080";
  expect((await start()).status).toBe(502);
  expect(host.stopped).toBe(true);
});

test("remove the room on host failure", async () => {
  const { host, start, call } = fixture();
  const { id } = await (await start()).json();
  host.gone.resolve();
  expect((await call("/rooms/" + id, "owner")).status).toBe(404);
});

function echo(address: string, headers = {}) {
  const socket = new WebSocket(address, { headers });
  socket.binaryType = "arraybuffer";
  const result = Promise.withResolvers<number[]>();
  socket.onopen = () => socket.send(Uint8Array.of(0, 255, 7));
  socket.onmessage = event => result.resolve([...new Uint8Array(event.data)]);
  socket.onerror = () => result.reject(Error("refused"));
  const closed = new Promise<void>(resolve => { socket.onclose = () => resolve(); });
  return { result: result.promise, closed, open: () => socket.readyState === WebSocket.OPEN, close: () => socket.close() };
}

test("unclaimed rooms expire even when the owner never receives the invite", async () => {
  const { host, start, call } = fixture(10);
  const { id } = await (await start()).json();
  await host.exited;
  expect((await call("/rooms/" + id, "owner")).status).toBe(404);
});

test("reconnecting cancels empty-room expiry until the last guest leaves", async () => {
  const { host, start, base } = fixture(100);
  const { id } = await (await start()).json();
  const address = base.replace("http", "ws") + "/rooms/" + id + "/socket";
  const first = echo(address);
  await first.result;
  first.close();
  await first.closed;
  const second = echo(address);
  await second.result;
  await Bun.sleep(125);
  expect(host.stopped).toBe(false);
  second.close();
  await host.exited;
  expect(host.stopped).toBe(true);
});

test("link-only binary socket relays Hello even during connect, stop closes both sides", async () => {
  const { base, call, start } = fixture();
  const { id } = await (await start()).json();
  const path = "/rooms/" + id;
  const address = base.replace("http", "ws") + path + "/socket";
  const guest = echo(address);
  expect(await guest.result).toEqual([0, 255, 7]);
  expect((await call(path + "/stop", "owner", {})).ok).toBe(true);
  await guest.closed;
  await expect(echo(address).result).rejects.toThrow("refused");
});

test("logout closes only the affected restricted socket", async () => {
  const { base, start, logout } = fixture();
  const address = async (game: string) => {
    const { id } = await (await start(game)).json();
    return base.replace("http", "ws") + "/rooms/" + id + "/socket";
  };
  const privateRoom = await address("members");
  const guest = echo(privateRoom, { origin, cookie: "visitor" });
  const other = echo(privateRoom, { origin, cookie: "someone-else" });
  const unrestricted = echo(await address("plaza"), { origin, cookie: "visitor" });
  await Promise.all([guest.result, other.result, unrestricted.result]);
  logout("visitor");
  await guest.closed;
  expect(other.open()).toBe(true);
  expect(unrestricted.open()).toBe(true);
});

test("native preflight is anonymous for open rooms and tickets recheck the account", async () => {
  const { base, start, accounts } = fixture();
  const join = (id: string, token?: string) => fetch(base + "/rooms/" + id + "/join", {
    method: "POST", body: "{}", headers: {
      "content-type": "application/json", ...(token && { authorization: "Bearer " + token }),
    },
  });
  const guest = await (await start()).json();
  expect(await (await join(guest.id)).json()).toEqual({ requiresLogin: false });
  const { id } = await (await start("members")).json();
  expect((await join(id)).status).toBe(401);
  const { ticket } = await (await join(id, "visitor")).json();
  expect(ticket).toBeString();
  accounts.account = async () => null;
  const address = base.replace("http", "ws") + "/rooms/" + id + "/socket";
  await expect(echo(address, { authorization: "Bearer " + ticket }).result).rejects.toThrow("refused");
});

test("private rooms require current sign-in or a single-use native ticket", async () => {
  const { base, start } = fixture();
  const { id } = await (await start("members")).json();
  const path = "/rooms/" + id;
  const address = base.replace("http", "ws") + path + "/socket";
  await expect(echo(address).result).rejects.toThrow("refused");
  await expect(echo(address, { origin: "https://else.example", cookie: "visitor" }).result).rejects.toThrow("refused");
  expect(await echo(address, { origin, cookie: "visitor" }).result).toEqual([0, 255, 7]);
  const resp = await fetch(base + path + "/join", { method: "POST",
    headers: { "content-type": "application/json", authorization: "Bearer visitor" }, body: "{}" });
  const { ticket } = await resp.json();
  const headers = { authorization: "Bearer " + ticket };
  expect(await echo(address, headers).result).toEqual([0, 255, 7]);
  await expect(echo(address, headers).result).rejects.toThrow("refused");
});

// Optional loopback WSS proof with a prebuilt host, wasm guest and local test certificate.
// Set LOHKO_ROOM_TEST_ROOT, LOHKO_ROOM_TEST_KEY and NODE_EXTRA_CA_CERTS (PEM for 127.0.0.1).
const root = process.env.LOHKO_ROOM_TEST_ROOT;
test.skipIf(!root)("real Plaza host and WebApp guest exchange the world over WSS", async () => {
  const pkg = root + "/web/pkg/lohko_app";
  const { default: init, WebApp } = await import(pkg + ".js");
  await init({ module_or_path: await Bun.file(pkg + "_bg.wasm").arrayBuffer() });
  const tls = {
    key: await Bun.file(process.env.LOHKO_ROOM_TEST_KEY!).text(),
    cert: await Bun.file(process.env.NODE_EXTRA_CA_CERTS!).text(),
  };
  const rooms = serveRooms({
    origin: "https://127.0.0.1", port: 0, tls, auth, games, binary: root + "/target/release/lohko-app",
  });
  cleanup.push(rooms.stop);
  const response = await fetch(new URL("/rooms", rooms.server.url), {
    method: "POST", headers: { authorization: "Bearer owner", "content-type": "application/json" },
    body: JSON.stringify({ game: "plaza" }),
  });
  const { invite } = await response.json();
  const link = new URL(new URLSearchParams(new URL(invite).hash.slice(1)).get("visit")!);
  expect(link.protocol).toBe("wss:");
  link.port = String(rooms.server.port);
  const app = WebApp.guest(link.hash.slice(1), "Guest", crypto.randomUUID().replaceAll("-", ""));
  app.sit("keys", "Keyboard");
  link.hash = "";
  const connected = Promise.withResolvers<void>();
  const socket = new WebSocket(link.href);
  socket.binaryType = "arraybuffer";
  function send() { for (const packet of app.say()) socket.send(packet); }
  socket.onopen = () => { app.connected(); send(); };
  socket.onmessage = ({ data }) => {
    try {
      app.hear(new Uint8Array(data));
      send();
      if (app.ready()) connected.resolve();
    } catch (e) { connected.reject(e); }
  };
  socket.onerror = socket.onclose = () => connected.reject(Error("No world"));
  await connected.promise;
  expect(app.ready()).toBe(true);
  expect(app.tree().length).toBeGreaterThan(2);
  socket.close();
});
