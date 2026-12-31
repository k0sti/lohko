import { afterEach, expect, test } from "bun:test";
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PayloadBudget, lastingHash, serveRooms } from "./rooms";

const origin = "https://play.example";
const invitation = "abcdefghjkmnpqrstuvw";
const games = [false, true].map(requiresLogin => ({
  id: requiresLogin ? "members" : "plaza", name: "Plaza", folder: import.meta.dir + "/../app/tests/apps/plaza", requiresLogin,
}));
const auth = {
  async handle() { return null; },
  name(req: Request) { return "Name of " + (req.headers.get("cookie") ?? "somebody"); },
  sessionId(req: Request) {
    return req.headers.get("authorization")?.slice(7) || req.headers.get("cookie") || undefined;
  },
  holder(req: Request): string | undefined {
    return req.headers.get("authorization")?.slice(7) || req.headers.get("cookie") || undefined;
  },
  onLogout(_callback: (session: string) => void) {},
  async account(req: Request) {
    return req.headers.get("authorization")?.slice(7) || req.headers.get("cookie");
  },
};
const cleanup: Array<() => unknown> = [];
afterEach(async () => { while (cleanup.length) await cleanup.pop()!(); });

function fixture(idleMs?: number, responseSize?: number, burst?: number, more: object = {}) {
  const links: string[] = [];
  const echo = Bun.serve({
    hostname: "127.0.0.1", port: 0,
    fetch(req, server) {
      links.push(req.headers.get("lohko-link") ?? "");
      if (!server.upgrade(req)) return new Response("No");
    },
    // The real host keeps all that waits.
    websocket: { backpressureLimit: 1 << 30, message(socket, message) {
      for (let i = 0; i < (burst ?? 1); i++)
        socket.send(responseSize ? new Uint8Array(responseSize).fill(i) : message);
    } },
  });
  cleanup.push(() => echo.stop(true));
  const door = { address: "ws://127.0.0.1:" + echo.port, invitation };
  const host = {
    ready: Promise.resolve(door), players: () => [{ id: 1, name: "Visitor" }],
    gone: Promise.withResolvers<void>(), get exited() { return this.gone.promise; },
    launches: 0, places: [] as number[], stopped: false, stop() { this.stopped = true; this.gone.resolve(); },
  };
  let logout!: (session: string) => void;
  const accounts = { ...auth, onLogout(callback: (session: string) => void) { logout = callback; } };
  const rooms = serveRooms({ origin, port: 0, idleMs, unclaimedMs: idleMs, owners: "any", roomsEach: 4, games, profile: burst ? "world64" : "small", binary: "", auth: accounts,
    launch(_game, places) { host.launches++; host.places.push(places); return host; }, ...more,
  });
  cleanup.push(rooms.stop);
  const base = rooms.server.url.origin;
  const call = (path: string, cookie = "", body?: object, from = origin) => fetch(base + path, {
    headers: { origin: from, cookie, "content-type": "application/json" },
    method: body ? "POST" : "GET", body: JSON.stringify(body),
  });
  const start = (game = "plaza") => call("/rooms", "owner", { game });
  return { base, call, start, accounts, host, door, logout, links, stop: rooms.stop };
}

/** A game for as many as can be. */
async function large() {
  const folder = mkdtempSync(tmpdir() + "/lohko-many-");
  cleanup.push(() => rmSync(folder, { recursive: true }));
  await Bun.write(folder + "/app.toml", "shared = true\npeople = [1, 64]\n");
  return { games: [{ ...games[0], folder }] };
}

test("world64 admits one host and eight links, then frees a disconnected slot", async () => {
  const { base, start } = fixture(undefined, undefined, 1, await large());
  const { id, places, computers } = await (await start()).json();
  expect([places, computers]).toEqual([64, 8]);
  expect((await start()).status).toBe(503);
  const join = () => echo(base.replace("http", "ws") + "/rooms/" + id + "/socket");
  const guests = Array.from({ length: 8 }, join);
  await Promise.all(guests.map(g => g.result));
  await expect(join().result).rejects.toThrow("refused");
  guests[0].close();
  await guests[0].closed;
  expect(await join().result).toEqual([0, 255, 7]);
});

test("nobody uses up what others have to send", async () => {
  const { base, start } = fixture(undefined, 1, 1);
  const { id } = await (await start()).json();
  function upload(size: number) {
    const socket = new WebSocket(base.replace("http", "ws") + "/rooms/" + id + "/socket");
    return new Promise<string>(resolve => {
      socket.onopen = () => socket.send(new Uint8Array(size));
      socket.onmessage = () => resolve("delivered");
      socket.onclose = e => resolve(e.reason);
      socket.onerror = () => resolve("failed");
    });
  }
  expect(await upload(300000)).toBe("delivered");
  expect(await upload(300001)).not.toBe("delivered");
  expect(await upload(300000)).toBe("delivered");
  const socket = echo(base.replace("http", "ws") + "/rooms/" + id + "/socket", {}, new Uint8Array(300000));
  await socket.result;
  socket.send(new Uint8Array(100000));
  await socket.closed;
  expect(await upload(100)).toBe("delivered");
});

test("world64 clears a queued download on logout", async () => {
  const { base, start, logout } = fixture(undefined, 300000, 6);
  const { id } = await (await start("members")).json();
  const socket = new WebSocket(base.replace("http", "ws") + "/rooms/" + id + "/socket",
    { headers: { origin, cookie: "visitor" } });
  let received = 0;
  socket.onopen = () => socket.send(Uint8Array.of(1));
  socket.onmessage = () => { received++; logout("visitor"); };
  const closed = await new Promise<string>(resolve => { socket.onclose = e => resolve(e.reason); });
  expect(closed).toBe("Signed out");
  expect(received).toBe(1);
});

test("sessions that play are checked now and then, and only those", async () => {
  const asked: string[][] = [];
  const more: any = { checkMs: 20 }, over = new Set<string>();
  let end!: (session: string) => void;
  more.auth = { ...auth, onLogout(callback: typeof end) { end = callback; }, async check(all: Set<string>) { asked.push([...all]); for (const one of over) if (all.has(one)) end(one); } };
  const { base, start } = fixture(undefined, undefined, undefined, more);
  const { id } = await (await start("members")).json();
  await Bun.sleep(60);
  expect(asked).toEqual([]);
  const socket = new WebSocket(base.replace("http", "ws") + "/rooms/" + id + "/socket", { headers: { origin, cookie: "visitor" } } as any);
  const closed = new Promise<string>(resolve => { socket.onclose = e => resolve(e.reason); });
  await new Promise<void>(resolve => { socket.onopen = () => socket.send(Uint8Array.of(1)); socket.onmessage = () => resolve(); });
  await Bun.sleep(60);
  expect(asked.length).toBeGreaterThan(0);
  expect(new Set(asked.flat())).toEqual(new Set(["visitor"]));
  expect(socket.readyState).toBe(WebSocket.OPEN);
  over.add("visitor");
  expect(await closed).toBe("Signed out");
});

async function pacedJoin(count: number, size: number, packets: number) {
  const { base, start } = fixture(undefined, size, packets, await large());
  const { id } = await (await start()).json();
  const begin = performance.now();
  const first: number[] = [];
  const guests = Array.from({ length: count }, () => new Promise<number[]>((resolve, reject) => {
    const socket = new WebSocket(base.replace("http", "ws") + "/rooms/" + id + "/socket");
    const received: number[] = [];
    socket.binaryType = "arraybuffer";
    socket.onopen = () => socket.send(Uint8Array.of(1));
    socket.onmessage = ({ data }) => {
      if (!received.length) first.push(performance.now() - begin);
      if (data.byteLength !== size) return reject(Error("Frame changed"));
      received.push(new Uint8Array(data)[0]);
      if (received.length === packets) resolve(received);
    };
    socket.onclose = e => reject(Error(e.reason || "Disconnected"));
    socket.onerror = () => reject(Error("Socket failed"));
  }));
  const results = await Promise.all(guests);
  const duration = performance.now() - begin;
  for (const result of results) expect(result).toEqual(Array.from({ length: packets }, (_, i) => i));
  expect(duration).toBeGreaterThanOrEqual((count * size * packets - 300000) / 1500 - 1);
  expect(Math.max(...first)).toBeLessThan(duration * 0.8);
}

test("world64 paces join parts in order across guests", () => pacedJoin(2, 300000, 3));
test.skipIf(!process.env.LOHKO_ROOM_TEST_BURST)("eight concurrent 2.6 MB cold joins",
  () => pacedJoin(8, 260000, 10), 25000);

test("who comes in gets a world of many megabytes, as one with a map of its land", () => pacedJoin(1, 262145, 24), 15000);

test("world64 rejects an oversized host frame and bounds queued joins", async () => {
  for (const [size, packets] of [[300001, 1], [300000, 120]]) {
    await expect(pacedJoin(1, size, packets)).rejects.toThrow("Download queue full");
  }
});

test("pilot counts launches and live rooms before admitting a fourth", async () => {
  const { host, start, door } = fixture();
  const gate = Promise.withResolvers<typeof door>();
  host.ready = gate.promise;
  const requests = [start(), start(), start()];
  while (host.launches < 3) await Bun.sleep(1);
  try {
    expect((await start()).status).toBe(503);
  } finally { gate.resolve(door); }
  expect((await Promise.all(requests)).every(r => r.ok)).toBe(true);
  expect((await start()).status).toBe(503);
  expect(host.launches).toBe(3);
});

for (const profile of ["small", "world64"] as const) {
  const ceiling = profile === "world64" ? 64 : 4;
  test(profile + " rejects operator limits outside the profile", () => {
    for (const maxPeople of [0, -1, 1.5, ceiling + 1, NaN, null, "4"]) {
      expect(() => serveRooms({ origin, port: 0, auth, binary: "", games, profile,
        maxPeople: maxPeople as number })).toThrow("maxPeople");
    }
  });

  test(profile + " passes the operator cap to the host even for a 64-person game", async () => {
    const folder = mkdtempSync(tmpdir() + "/lohko-limit-");
    cleanup.push(() => rmSync(folder, { recursive: true }));
    await Bun.write(folder + "/app.toml", "shared = true\npeople = [2, 64]\n");
    const binary = folder + "/host";
    await Bun.write(binary, `#!${process.execPath}
      const args = process.argv.slice(3);
      await Bun.write(import.meta.dir + "/args", JSON.stringify(args));
      if (args.at(-1) === "3") process.exit(1); // Simulate a host rejecting the flag.
      console.log("Game is open. The invitation is ws://127.0.0.1:3000/#${invitation}");
      setInterval(() => {}, 1000);
    `);
    chmodSync(binary, 0o700);
    for (const maxPeople of [1, 2, 3, undefined]) {
      const rooms = serveRooms({ origin, port: 0, auth, binary, owners: "any", games: [{ ...games[0], folder }], profile, maxPeople });
      cleanup.push(rooms.stop);
      const response = await fetch(new URL("/rooms", rooms.server.url), {
        method: "POST", headers: { origin, cookie: "owner", "content-type": "application/json" },
        body: JSON.stringify({ game: "plaza" }),
      });
      const args = Bun.file(folder + "/args");
      if (maxPeople === 1) {
        expect(response.status).toBe(422);
        expect(await args.exists()).toBe(false);
      } else {
        expect(response.status).toBe(maxPeople === 3 ? 503 : 200);
        expect(await args.json()).toEqual(["--host", "127.0.0.1:0", "--max-people", String(maxPeople ?? ceiling)]);
      }
    }
  }, 30_000); // It starts several programs, which takes long on a busy computer.
}

test("four pending player checks occupy all four admission slots", async () => {
  const { base, start, accounts } = fixture();
  const { id } = await (await start("members")).json();
  const gate = Promise.withResolvers<string>();
  let waiting = 0;
  accounts.account = async () => { waiting++; return gate.promise; };
  const join = () => echo(base.replace("http", "ws") + "/rooms/" + id + "/socket",
    { origin, cookie: "visitor" });
  const four = Array.from({ length: 4 }, join);
  while (waiting < 4) await Bun.sleep(1);
  try {
    await expect(join().result).rejects.toThrow("refused");
  } finally { gate.resolve("visitor"); }
  await Promise.all(four.map(link => link.result));
  await expect(join().result).rejects.toThrow("refused");
  expect(waiting).toBe(4);
});

test("no double burst on second boundary or unlimited tiny frames", () => {
  const budget = new PayloadBudget();
  expect(budget.admit(300001, 0)).toBe(false);
  expect(budget.admit(300000, 0)).toBe(true);
  expect(budget.admit(1, 0)).toBe(false);
  expect(budget.admit(62501, 1000)).toBe(false);
  expect(budget.admit(62500, 1000)).toBe(true);
  expect(Array.from({ length: 1024 }, () => budget.admit(1, 9000)).every(Boolean)).toBe(true);
  expect(budget.admit(1, 9000)).toBe(false);
  expect(budget.admit(1, 9002)).toBe(true);
});

test("all share the way down, and one waits for another", async () => {
  const { base, start } = fixture(undefined, 300000, 2);
  const { id } = await (await start()).json();
  const begin = performance.now();
  const address = base.replace("http", "ws") + "/rooms/" + id + "/socket";
  const both = [echo(address), echo(address)];
  await Promise.all(both.map(g => g.result));
  // The second has to wait for what the first took.
  expect(performance.now() - begin).toBeGreaterThan(150);
  expect(both.every(g => g.open())).toBe(true);
});

test("large messages of some don't hold up the small ones of another", async () => {
  // Each asks for many large ones, or gets back what it says.
  const large = new Uint8Array(260000);
  const host = Bun.serve({
    hostname: "127.0.0.1", port: 0,
    fetch(req, server) { if (!server.upgrade(req)) return new Response("No"); },
    websocket: { message(socket, message) {
      if (message.length !== 1) return void socket.send(message);
      for (let i = 0; i < 12; i++) socket.send(large);
    } },
  });
  cleanup.push(() => host.stop(true));
  const { base, start } = fixture(undefined, undefined, undefined, { launch: () => ({
    ready: Promise.resolve({ address: "ws://127.0.0.1:" + host.port, invitation }),
    players: () => [], exited: new Promise(() => {}), stop() {},
  }) });
  const { id } = await (await start()).json();
  const open = async (hear: (bytes: number) => void) => {
    const socket = new WebSocket(base.replace("http", "ws") + "/rooms/" + id + "/socket");
    socket.binaryType = "arraybuffer";
    socket.onmessage = ({ data }) => hear(data.byteLength);
    await new Promise(done => { socket.onopen = done; });
    return socket;
  };
  let bytes = 0, back = 0, longest = 0;
  for (let i = 0; i < 3; i++) (await open(n => { bytes += n; })).send(new Uint8Array(1));
  const sent: number[] = [];
  const small = await open(() => { back++; longest = Math.max(longest, performance.now() - sent.shift()!); });
  await Bun.sleep(100);
  const begun = performance.now();
  bytes = 0;
  for (let i = 0; i < 60; i++) { sent.push(performance.now()); small.send(new Uint8Array(500)); await Bun.sleep(33); }
  const all = bytes / (performance.now() - begun) * 1000;
  await Bun.sleep(100);
  expect(back).toBe(60);
  expect(longest).toBeLessThan(150);
  // The others get the rest, and not more than there is.
  expect(all).toBeGreaterThan(300_000);
  expect(all).toBeLessThan(1_000_000);
});

test("a room that is closed while its owner asks for a new link stays closed", async () => {
  const { base, call, start } = fixture(undefined, undefined, undefined, { roomsEach: 1 });
  const { id } = await (await start()).json();
  let body!: ReadableStreamDefaultController;
  const asked = fetch(base + "/rooms/" + id + "/link", {
    method: "POST", headers: { origin, cookie: "owner", "content-type": "application/json" },
    body: new ReadableStream({ start(c) { body = c; c.enqueue(new TextEncoder().encode("{")); } }),
  });
  await Bun.sleep(20);
  expect((await call("/rooms/" + id + "/stop", "owner", {})).ok).toBe(true);
  body.enqueue(new TextEncoder().encode("}"));
  body.close();
  expect((await asked).status).toBe(404);
  expect(await (await call("/rooms", "owner")).json()).toEqual([]);
});

test("one client can't take all places for games that wait", async () => {
  const { base, accounts } = fixture();
  (accounts as any).client = (req: Request) => req.headers.get("x-real-ip") ?? "";
  const ask = (ip: string) => new Promise<boolean>(done => {
    const socket = new WebSocket(base.replace("http", "ws") + "/pair", { headers: { "x-real-ip": ip } } as any);
    cleanup.push(() => socket.close());
    socket.onmessage = () => done(true);
    socket.onerror = () => done(false);
  });
  for (let i = 0; i < 4; i++) expect(await ask("one")).toBe(true);
  expect(await ask("one")).toBe(false);
  expect(await ask("another")).toBe(true);
});

test("only catalog games, a current owner for every action, no host paths in public metadata", async () => {
  const { call, host, start } = fixture();
  expect(await (await call("/games")).json()).toEqual(games.map(({ folder, ...g }) => ({ ...g, people: [1, 4] })));
  expect((await call("/rooms", "", { game: "plaza" })).status).toBe(401);
  expect((await call("/rooms", "owner", { game: "plaza" }, "https://other.example")).status).toBe(403);
  expect((await start("../../secret")).status).toBe(400);
  expect(host.launches).toBe(0);
  const info = await (await start()).json();
  const path = "/rooms/" + info.id;
  expect(info.invite).toBe("https://play.example/play#" + info.id + "." + invitation);
  expect((await call(path)).status).toBe(401);
  expect((await call(path, "visitor")).status).toBe(403);
  expect((await call(path + "/stop", "visitor", { owner: "owner" })).status).toBe(403);
  expect((await (await call(path, "owner")).json()).players).toEqual(host.players());
  expect(host.stopped).toBe(false);
  expect((await call(path + "/stop", "owner", {})).ok).toBe(true);
  expect(host.stopped).toBe(true);
  expect((await call(path, "owner")).status).toBe(404);
});

test("places are held for a room, within what the game and the server have", async () => {
  const { call, host, start } = fixture(undefined, undefined, undefined, { places: 6, unclaimedMs: 60000 });
  const reserve = (places: unknown) => call("/rooms", "owner", { game: "plaza", places });
  const free = async () => (await (await call("/places")).json()).free;
  for (const wrong of [0, 5, 1.5, "2", -1]) expect((await reserve(wrong)).status).toBe(400);
  expect(host.launches).toBe(0);
  const room = await (await reserve(4)).json();
  expect(room).toMatchObject({ places: 4, left: 3, by: "Name of owner", came: false, ends: 60 });
  expect(await (await call("/places")).json()).toMatchObject({ all: 6, free: 2, more: 60 });
  const refused = await reserve(3);
  expect(refused.status).toBe(409);
  expect(await refused.json()).toMatchObject({ why: "places", free: 2 });
  // Without a number it gets what is left.
  expect((await (await start()).json()).places).toBe(2);
  expect(host.places).toEqual([4, 2]);
  expect(await free()).toBe(0);
  await call("/rooms/" + room.id + "/stop", "owner", {});
  // All rooms of this test share one process, which has ended.
  await Bun.sleep(1);
  expect(await free()).toBe(6);
});

test("an account has one room, also when it asks twice at once", async () => {
  const { call, host, start } = fixture(undefined, undefined, undefined, { roomsEach: 1 });
  const both = await Promise.all([start(), start()]);
  expect(both.map(r => r.status).sort()).toEqual([200, 409]);
  expect(await both.find(r => !r.ok)!.json()).toMatchObject({ why: "yours" });
  expect(host.launches).toBe(1);
  expect((await call("/rooms", "another", { game: "plaza" })).ok).toBe(true);
  expect((await call("/rooms")).status).toBe(401);
  const own = await (await call("/rooms", "owner")).json();
  expect(own.length).toBe(1);
  expect(own[0].by).toBe("Name of owner");
});

test("nobody reserves places unless the operator says who may", async () => {
  const key = "a".repeat(64);
  for (const [owners, status] of [[undefined, 403], [[], 403], [["b".repeat(64)], 403], [[key], 200], ["any", 200]] as const) {
    const { call, host } = fixture(undefined, undefined, undefined, { owners });
    expect((await call("/rooms", key, { game: "plaza" })).status).toBe(status);
    expect(host.launches).toBe(status === 200 ? 1 : 0);
  }
  expect(() => fixture(undefined, undefined, undefined, { owners: ["owner"] })).toThrow("owners");
});

test("whoever has the link sees who invites and what is left, and no more", async () => {
  const { base, call, host, start } = fixture();
  const { id } = await (await start()).json();
  const about = async () => (await call("/rooms/" + id + "/about")).json();
  expect(await about()).toEqual({ game: "plaza", name: "Plaza", by: "Name of owner", requiresLogin: false, places: 4, left: 3, computers: 4 });
  // Those who are away for a moment keep their places.
  host.players = () => [1, 2, 3, 4].map(id => ({ id, name: "", away: id > 1 }));
  expect((await about()).left).toBe(0);
  host.players = () => [];
  const guests = [1, 2].map(() => echo(base.replace("http", "ws") + "/rooms/" + id + "/socket"));
  await Promise.all(guests.map(g => g.result));
  expect((await about()).left).toBe(2);
});

test("a new link stops the old one, and those who play stay", async () => {
  const { base, call, start } = fixture();
  const { id, invite } = await (await start()).json();
  const address = (id: string) => base.replace("http", "ws") + "/rooms/" + id + "/socket";
  const guest = echo(address(id));
  await guest.result;
  expect((await call("/rooms/" + id + "/link", "visitor", {})).status).toBe(403);
  const next = await (await call("/rooms/" + id + "/link", "owner", {})).json();
  expect(next.id).not.toBe(id);
  expect(next.invite).not.toBe(invite);
  expect((await call("/rooms/" + id + "/about")).status).toBe(404);
  await expect(echo(address(id)).result).rejects.toThrow("refused");
  await echo(address(next.id)).result;
  expect(guest.open()).toBe(true);
  expect((await call("/rooms/" + next.id + "/stop", "owner", {})).ok).toBe(true);
  await guest.closed;
});

test("the owner can send everyone out with a new link", async () => {
  const { base, call, start } = fixture();
  const { id } = await (await start()).json();
  const guest = echo(base.replace("http", "ws") + "/rooms/" + id + "/socket");
  await guest.result;
  expect((await call("/rooms/" + id + "/link", "owner", { out: true })).ok).toBe(true);
  await guest.closed;
});

test("who can't have a room holds nothing while Kota is asked", async () => {
  const owner = "a".repeat(64);
  const { accounts, call } = fixture(undefined, undefined, undefined, { owners: [owner], roomsEach: 1 });
  const gate = Promise.withResolvers<void>();
  let asked = 0;
  accounts.account = async (req: Request) => { asked++; await gate.promise; return req.headers.get("cookie"); };
  for (let i = 0; i < 3; i++) expect((await call("/rooms", "stranger", { game: "plaza" })).status).toBe(403);
  expect(asked).toBe(0);
  const first = call("/rooms", owner, { game: "plaza" });
  while (!asked) await Bun.sleep(1);
  expect((await call("/rooms", owner, { game: "plaza" })).status).toBe(409);
  expect((await (await call("/places")).json()).free).toBeGreaterThan(0);
  gate.resolve();
  expect((await first).ok).toBe(true);
});

test("a game outside of a browser gets the link of the room that was made for it", async () => {
  const { base, call } = fixture();
  await expect(echo(base.replace("http", "ws") + "/pair?game=plaza", { origin }).result).rejects.toThrow("refused");
  const said: any[] = [];
  const socket = new WebSocket(base.replace("http", "ws") + "/pair?game=plaza");
  const closed = new Promise(done => { socket.onclose = done; });
  await new Promise<void>(done => { socket.onmessage = ({ data }) => { said.push(JSON.parse(data)); done(); }; });
  const page = new URL(said[0].open);
  expect(page.origin + page.pathname).toBe(origin + "/");
  expect(page.searchParams.get("game")).toBe("plaza");
  const make = async () => (await call("/rooms", "owner", { game: "plaza", waits: page.searchParams.get("for") })).json();
  const room = await make();
  expect(room.told).toBe(true);
  await closed;
  expect(said[1]).toEqual({ invite: room.invite });
  expect((await make()).told).toBeUndefined();
});

/** A game on the computer of someone, that is opened to others. It echoes what guests say. */
async function ownGame(base: string, asked = "game=garden&name=My%20garden&least=1&most=9") {
  const ws = base.replace("http", "ws"), said: any[] = [], brought: WebSocket[] = [];
  const connect = (path: string) => {
    const socket = new WebSocket(ws + path);
    socket.onmessage = ({ data }) => {
      const line = JSON.parse(data);
      said.push(line);
      if (!line.guest) return;
      const guest = new WebSocket(ws + "/pair/" + line.guest);
      guest.binaryType = "arraybuffer";
      guest.onmessage = ({ data }) => guest.send(data);
      brought.push(guest);
    };
    cleanup.push(() => socket.close());
    return socket;
  };
  const until = async (ready: () => boolean) => { for (let i = 0; i < 400 && !ready(); i++) await Bun.sleep(5); expect(ready()).toBe(true); };
  const socket = connect("/pair?own=1&" + asked);
  await until(() => said.length > 0);
  return { socket, said, brought, connect, until, waits: new URL(said[0].open).searchParams.get("for")! };
}

test("a game on one's own computer is open to others for as long as it runs", async () => {
  const { base, call, host } = fixture(20);
  const game = await ownGame(base);
  expect(new URL(game.said[0].open).searchParams.get("own")).toBe("1");
  expect(await (await call("/own?for=" + game.waits)).json()).toEqual({ id: "garden", name: "My garden", people: [1, 4] });
  const open = (cookie: string, waits = game.waits) => call("/rooms", cookie, { game: "garden", waits, own: true, places: 3 });
  // Nobody opens it without an account, and it isn't one of the server's own.
  expect((await open("")).status).toBe(401);
  expect((await open("owner", "0000-nothing")).status).toBe(404);
  expect((await call("/rooms", "owner", { game: "garden" })).status).toBe(400);
  const room = await (await open("owner")).json();
  expect(host.launches).toBe(0);
  expect(room).toMatchObject({ name: "My garden", places: 3, own: true, told: true, by: "Name of owner" });
  await game.until(() => game.said.length > 1);
  expect(game.said[1]).toEqual({ invite: room.invite, places: 3, own: true });
  expect((await open("owner")).status).toBe(404);
  expect((await call("/own?for=" + game.waits)).status).toBe(404);
  // An empty room stays, as the owner plays in it.
  await Bun.sleep(60);
  game.socket.send(JSON.stringify({ players: [{ id: 1, name: "Owner" }] }));
  const about = async () => (await call(`/rooms/${room.id}/about`)).json();
  for (let i = 0; i < 400 && (await about()).left !== 2; i++) await Bun.sleep(5);
  expect(await about()).toMatchObject({ left: 2, own: true });
  const guest = echo(base.replace("http", "ws") + `/rooms/${room.id}/socket`);
  await guest.result;
  expect(game.brought.length).toBe(1);
  // A new link comes to the game, and whoever plays goes on.
  const now = await (await call(`/rooms/${room.id}/link`, "owner", {})).json();
  await game.until(() => game.said.at(-1).invite === now.invite);
  // The end of the game is the end of the room, and its places are free.
  game.socket.close(1000);
  await guest.closed;
  expect((await call(`/rooms/${now.id}/about`)).status).toBe(404);
  expect(await (await call("/places")).json()).toMatchObject({ free: 12 });
});

test("a game that lost its connection comes back to its room", async () => {
  const { base, call } = fixture();
  const game = await ownGame(base);
  const room = await (await call("/rooms", "owner", { waits: game.waits, own: true })).json();
  await game.until(() => game.said.length > 1);
  const again = game.connect("/pair?again=" + game.waits);
  await game.until(() => game.said.length > 2);
  expect(game.said.at(-1).invite).toBe(room.invite);
  await Bun.sleep(20);
  const guest = echo(base.replace("http", "ws") + `/rooms/${room.id}/socket`);
  await guest.result;
  // The owner closes it on the page.
  const closed = new Promise(done => { again.onclose = done; });
  expect((await call(`/rooms/${room.id}/stop`, "owner", {})).ok).toBe(true);
  await closed;
  await expect(echo(base.replace("http", "ws") + "/pair?again=" + game.waits).result).rejects.toThrow("refused");
});

test("what a game of someone says is not trusted", async () => {
  const { base, call } = fixture();
  const ws = base.replace("http", "ws");
  for (const wrong of ["game=../x&name=A&least=1&most=4", "game=a&name=&least=1&most=4", "game=a&name=A&least=0&most=4", "game=a&name=A&least=9&most=9", "game=a&name=A"])
    await expect(echo(ws + "/pair?own=1&" + wrong).result).rejects.toThrow("refused");
  await expect(echo(ws + "/pair/nobody").result).rejects.toThrow("refused");
  await expect(echo(ws + "/pair?own=1&game=a&name=A&least=1&most=4", { origin }).result).rejects.toThrow("refused");
  for (const wrong of ["no", "{}", JSON.stringify({ players: [{ id: "1", name: "A" }] }),
    JSON.stringify({ players: [{ id: 1, name: "A", at: [0, "0", 0] }] }), JSON.stringify({ players: Array(65).fill({ id: 1, name: "A" }) })]) {
    const game = await ownGame(base);
    const room = await (await call("/rooms", "owner", { waits: game.waits, own: true })).json();
    const closed = new Promise(done => { game.socket.onclose = done; });
    game.socket.send(wrong);
    await closed;
    const status = async () => (await call(`/rooms/${room.id}/about`)).status;
    for (let i = 0; i < 400 && await status() !== 404; i++) await Bun.sleep(5);
    expect(await status()).toBe(404);
  }
});

test("a room that was used waits less for others than a new one", async () => {
  const { base, call, start } = fixture(undefined, undefined, undefined, { idleMs: 30000, unclaimedMs: 90000 });
  const { id, ends } = await (await start()).json();
  expect(ends).toBe(90);
  const guest = echo(base.replace("http", "ws") + "/rooms/" + id + "/socket");
  await guest.result;
  const now = async () => (await call("/rooms/" + id, "owner")).json();
  expect(await now()).toMatchObject({ came: true });
  expect((await now()).ends).toBeUndefined();
  guest.close();
  await guest.closed;
  await Bun.sleep(5);
  expect((await now()).ends).toBe(30);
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

function echo(address: string, headers = {}, first = Uint8Array.of(0, 255, 7)) {
  const socket = new WebSocket(address, { headers });
  socket.binaryType = "arraybuffer";
  const result = Promise.withResolvers<number[]>();
  socket.onopen = () => socket.send(first);
  socket.onmessage = event => result.resolve([...new Uint8Array(event.data)]);
  socket.onerror = () => result.reject(Error("refused"));
  const closed = new Promise<void>(resolve => { socket.onclose = () => resolve(); });
  return { result: result.promise, closed, open: () => socket.readyState === WebSocket.OPEN, close: () => socket.close(), send: (bytes: Uint8Array) => socket.send(bytes) };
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
test.skipIf(!root)("real Plaza pilot admits 3 rooms × 4 WebApp guests over WSS", async () => {
  const pkg = root + "/web/pkg/lohko_app";
  const { default: init, WebApp } = await import(pkg + ".js");
  await init({ module_or_path: await Bun.file(pkg + "_bg.wasm").arrayBuffer() });
  const tls = {
    key: await Bun.file(process.env.LOHKO_ROOM_TEST_KEY!).text(),
    cert: await Bun.file(process.env.NODE_EXTRA_CA_CERTS!).text(),
  };
  const rooms = serveRooms({
    origin: "https://127.0.0.1", owners: "any", roomsEach: 4, port: 0, tls, auth, games, binary: process.env.LOHKO_HOST ?? root + "/target/release/lohko-app",
  });
  cleanup.push(rooms.stop);
  const create = () => fetch(new URL("/rooms", rooms.server.url), {
    method: "POST", headers: { authorization: "Bearer owner", "content-type": "application/json" },
    body: JSON.stringify({ game: "plaza" }),
  });
  const starts = await Promise.all([create(), create(), create()]);
  expect((await create()).status).toBe(503);

  async function guest(invite: string) {
    const [id, code] = new URL(invite).hash.slice(1).split(".");
    const link = new URL("wss://127.0.0.1/rooms/" + id + "/socket#" + code);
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
    return socket;
  }

  for (const response of starts) {
    const { invite } = await response.json();
    const four = await Promise.all(Array.from({ length: 4 }, () => guest(invite)));
    const full = new URL(four[0].url);
    await expect(echo(full.href).result).rejects.toThrow("refused");
    expect(four.every(socket => socket.readyState === WebSocket.OPEN)).toBe(true);
  }
});

test("the chat of a room is for those with its link, and ends with it", async () => {
  const { start, base, call, door } = fixture();
  const { id } = await (await start()).json();
  const at = base.replace("http", "ws") + "/rooms/" + id + "/chat";
  function talk(code: string, headers: object = { origin }) {
    const socket = new WebSocket(at, { headers } as any), got: any[] = [];
    socket.onopen = () => socket.send(JSON.stringify({ hello: "Aino", code }));
    const first = new Promise<any>((done, fail) => { socket.onmessage = ({ data }) => { got.push(JSON.parse(data)); done(got[0]); }; socket.onerror = () => fail(Error("refused")); });
    const closed = new Promise<number>(done => { socket.onclose = ({ code }) => done(code); });
    return { socket, got, first, closed };
  }
  await expect(talk(door.invitation, { origin: "https://elsewhere.example" }).first).rejects.toThrow("refused");
  expect(await talk("wrong").closed).toBe(1008);
  // A program that isn't a page, as an AI that plays: with the code only.
  expect(await talk("wrong", {}).closed).toBe(1008);
  const program = talk(door.invitation, {});
  expect((await program.first).hears).toBe(false);
  program.socket.close();
  const [one, two] = [talk(door.invitation), talk(door.invitation)];
  expect((await one.first).hears).toBe(false);
  await two.first;
  one.socket.send(JSON.stringify({ say: "hello" }));
  while (!two.got.some(g => g.said)) await Bun.sleep(5);
  expect((await call("/rooms/" + id + "/link", "owner", { out: true })).ok).toBe(true);
  expect(await one.closed).toBe(1001);
  expect(await talk(door.invitation).first.catch(e => e.message)).toBe("refused");
});

for (const own of [false, true]) test(`only the game connection that has the seat can hear there (own host: ${own})`, async () => {
  const { base, call, host, start, links } = fixture();
  const pair = own ? await ownGame(base) : undefined;
  const room = await (await (pair ? call("/rooms", "owner", { waits: pair.waits, own: true }) : start())).json();
  const path = "/rooms/" + room.id, at = base.replace("http", "ws") + path;
  const code = room.invite.split(".").at(-1);
  async function seat() {
    const game = crypto.randomUUID(), socket = new WebSocket(at + "/socket");
    socket.onopen = () => { socket.send("chat " + game); socket.send(Uint8Array.of(7)); };
    await new Promise<void>((done, fail) => { socket.onmessage = () => done(); socket.onerror = fail; });
    const link = pair ? pair.said.at(-1).guest : links.at(-1);
    expect(link).toBeTruthy();
    return { game, link, socket };
  }
  const a = await seat(), b = await seat(), c = await seat();
  const players = [a, b, c].map(({ link }, i) => ({ id: i + 1, name: "Same", away: false, link, at: [i * 20, 0, 0] }));
  if (pair) pair.socket.send(JSON.stringify({ players }));
  else host.players = () => players;
  const roster = async () => (await (await call(path, "owner")).json()).players;
  for (let i = 0; i < 100 && (await roster()).length !== 3; i++) await Bun.sleep(5);
  expect(await roster()).toEqual(players.map(({ id, name, away }) => ({ id, name, away })));
  expect(JSON.stringify(await (await call("/rooms", "owner")).json())).not.toContain(a.link);

  async function talk(game: string, player: number, cookie = "") {
    const socket = new WebSocket(at + "/chat", { headers: { origin, cookie } } as any);
    const got: any[] = [], send = (what: object) => socket.send(JSON.stringify(what));
    socket.onopen = () => { send({ hello: "Same", code, game }); send({ state: { player } }); };
    socket.onmessage = ({ data }) => got.push(JSON.parse(data));
    const until = async (ready: () => boolean) => {
      for (let i = 0; i < 200 && !ready(); i++) await Bun.sleep(5);
      expect(ready()).toBe(true);
    };
    await until(() => got.length > 0);
    const lines = () => got.filter(g => g.said).map(g => g.said.text);
    return { got, socket, send, lines, until };
  }
  const one = await talk(a.game, 1), two = await talk(b.game, 2, "ann"), three = await talk(c.game, 2);
  one.send({ say: "near" });
  await two.until(() => two.lines().includes("near"));
  three.send({ say: "false claim" });
  await three.until(() => three.lines().includes("false claim"));
  expect(three.lines()).toEqual(["false claim"]);
  three.send({ state: { player: 3 } });
  three.send({ say: "far" });
  await two.until(() => two.lines().includes("far"));
  expect(one.lines()).toEqual(["near"]);
  expect(two.lines()).toEqual(["near", "far"]);
  expect(JSON.stringify(two.got)).not.toContain(a.game);
  expect(JSON.stringify(two.got)).not.toContain(a.link);
  two.socket.close();
  await one.until(() => one.got.some(g => g.left === two.got[0].you));
  expect((await talk(b.game, 2, "ann")).got[0].past.map((s: any) => s.text)).toEqual(["near", "far"]);
  const old = await talk("", 2, "new");
  expect(old.got[0].past).toEqual([]);
  await old.until(() => old.lines().length > 0);
  expect(old.lines()).toEqual([expect.stringMatching(/reload this page/i)]);
  expect(one.lines()).toEqual(["near"]);
});

for (const edits of [undefined, false, true]) test(`a host hears who is an admin, and who may edit: who made a room, and an owner in the world for everyone if edits is ${edits}`, async () => {
  const asked: string[] = [], word = "a-word-that-only-they-know";
  const host = Bun.serve({ hostname: "127.0.0.1", port: 0,
    fetch(req, server) { asked.push(new URL(req.url).pathname); if (!server.upgrade(req)) return new Response("No"); },
    websocket: { message(socket, message) { socket.send(message); } } });
  cleanup.push(() => host.stop(true));
  const key = "a".repeat(64), other = "b".repeat(64);
  const rooms = serveRooms({ origin, port: 0, owners: [key], games, binary: "", auth, world: { game: "plaza", places: 3, save: "/save", edits },
    launch() {
      const gone = Promise.withResolvers<void>();
      return { ready: Promise.resolve({ address: `ws://127.0.0.1:${host.port}`, invitation, admins: word }), players: () => [], exited: gone.promise, stop: () => gone.resolve() };
    } });
  cleanup.push(rooms.stop);
  const base = rooms.server.url.origin;
  await Bun.sleep(60);
  const come = (id: string, cookie?: string) => echo(base.replace("http", "ws") + `/rooms/${id}/socket`, { origin, ...cookie && { cookie } });
  const { invite } = await (await fetch(base + "/world")).json(), world = /#([\w-]+)\./.exec(invite)![1];
  for (const cookie of [undefined, other, key]) await come(world, cookie).result;
  expect(asked.splice(0)).toEqual(["/visitor", "/", `/${edits ? "editor" : "admin"}/${word}/${key}`]);
  const made = await fetch(base + "/rooms", { method: "POST", body: JSON.stringify({ game: "plaza" }), headers: { origin, cookie: key, "content-type": "application/json" } });
  const { id } = await made.json();
  for (const cookie of [undefined, other, key]) await come(id, cookie).result;
  expect(asked).toEqual(["/", "/", `/editor/${word}/${key}`]);
});

test("one world is always open, to everybody, and knows who is signed in", async () => {
  const asked: string[] = [];
  const echo = Bun.serve({ hostname: "127.0.0.1", port: 0,
    fetch(req, server) { asked.push(new URL(req.url).pathname); if (!server.upgrade(req)) return new Response("No"); },
    websocket: { message(socket, message) { socket.send(message); } } });
  cleanup.push(() => echo.stop(true));
  const opened: { save?: string; places: number; gone: PromiseWithResolvers<void> }[] = [];
  const folder = mkdtempSync(join(tmpdir(), "camera-test-"));
  cleanup.push(() => rmSync(folder, { recursive: true, force: true }));
  const savePath = join(folder, "save"), camera = "c".repeat(64);
  const rooms = serveRooms({ origin, port: 0, owners: "any", cameraAccount: camera, talkers: [new Bun.CryptoHasher("sha256").update("a-key").digest("hex")], games, binary: "", auth, idleMs: 20, unclaimedMs: 20, world: { game: "plaza", places: 3, save: savePath },
    launch(_game, places, save) {
      const gone = Promise.withResolvers<void>();
      opened.push({ save, places, gone });
      return { ready: Promise.resolve({ address: `ws://127.0.0.1:${echo.port}`, invitation }), players: () => [], exited: gone.promise, stop: () => gone.resolve() };
    } });
  cleanup.push(rooms.stop);
  const base = rooms.server.url.origin, get = (path: string) => fetch(base + path, { headers: { origin } });
  await Bun.sleep(60);
  const { invite, ...world } = await (await get("/world")).json();
  expect(world).toEqual({ game: "plaza", name: "Plaza", places: 3, left: 3, here: 0, requiresLogin: false });
  expect(opened.map(({ save, places }) => [save, places])).toEqual([[savePath, 3]]);
  const id = /#([\w-]+)\./.exec(invite)![1], way = base.replace("http", "ws") + `/rooms/${id}`;
  // It takes nothing from the rooms, and nobody can close it.
  expect(await (await get("/places")).json()).toMatchObject({ all: 12, free: 12 });
  expect((await fetch(`${base}/rooms/${id}/stop`, { method: "POST", body: "{}", headers: { origin, cookie: "owner", "content-type": "application/json" } })).status).toBe(403);
  let first: any, ann: WebSocket;
  const come = (path: string, cookie?: string, key?: string) => new Promise<string | number>((done) => {
    const socket = new WebSocket(way + path, { headers: { origin, ...cookie && { cookie } } } as any);
    if (cookie === "ann" && path === "/chat") ann = socket;
    socket.onopen = () => socket.send(path.startsWith("/chat") ? JSON.stringify({ hello: "Ann", code: "everyone-may-come-in", key }) : Uint8Array.of(1));
    socket.onmessage = ({ data }) => { if (typeof data === "string") first = JSON.parse(data); if (cookie === camera) socket.close(); done("in"); };
    socket.onclose = ({ code }) => done(code);
  });
  expect(await come("/socket")).toBe("in");
  expect(await come("/socket", "ann")).toBe("in");
  expect(asked).toEqual(["/visitor", "/"]);
  expect(await come("/socket", camera)).toBe("in");
  expect(asked.pop()).toBe("/visitor");
  expect(await come("/chat", camera)).toBe("in");
  expect(first.quiet).toBe(true);
  expect(first.past).toEqual([]);
  // Where anybody may have a room, nobody looks after the world.

  // Visitors are seen there, and have no part in what is said.
  expect(await come("/chat", undefined, "a wrong key")).toBe("in");
  expect(first.quiet).toBe(true);
  // An AI with a key talks too, and is a visitor in the game all the same.
  expect(await come("/chat", undefined, "a-key")).toBe("in");
  expect(first.quiet).toBe(false);
  expect(await come("/chat", "ann")).toBe("in");
  expect(first.quiet).toBe(false);
  // The host can restart while the rooms service and this world's privacy store stay up.
  expect(first.refusesFilm).toBe(false);
  ann!.send(JSON.stringify({ refuseFilm: true }));
  for (let i=0; i<100 && !first.refusesFilm; i++) await Bun.sleep(5);
  expect(first.refusesFilm).toBe(true);
  // Who watches the live stream must be signed in, and is in the list of people. Three windows are enough for one.
  const live = (await get("/live")).headers;
  expect(live.get("content-type")).toContain("text/html");
  expect([live.get("x-frame-options"), live.get("content-security-policy")!.includes("frame-ancestors 'self' https://lohko.app")]).toEqual([null, true]);
  expect((await get("/play")).headers.get("x-frame-options")).toBe("DENY");
  const may = async (cookie?: string) => (await fetch(base + "/live/may", { headers: cookie ? { cookie } : {} })).status;
  expect([await may(), await may("ann"), await may("ann")]).toEqual([401, 204, 204]);
  expect(await come("/chat?watch")).toBe(1006);
  expect(await come("/chat?watch", undefined, "a-key")).toBe(1006);
  const seen: any[] = [];
  ann!.addEventListener("message", ({ data }) => { if (typeof data === "string") seen.push(JSON.parse(data)); });
  for (let i = 0; i < 3; i++) expect(await come("/chat?watch", "ann")).toBe("in");
  expect(first.quiet).toBe(true);
  expect(first.past).toEqual([]);
  expect(await come("/chat?watch", "ann")).toBe(1006);
  expect(seen.filter(s => s.person?.watches).length).toBe(3);
  // After a fault it opens again under the same address, and meanwhile nobody is told that it is gone.
  opened[0].gone.resolve();
  await Bun.sleep(20);
  expect((await get(`/rooms/${id}/about`)).status).toBe(503);
  for (let i = 0; i < 100 && opened.length < 2; i++) await Bun.sleep(50);
  await Bun.sleep(20);
  expect((await (await get("/world")).json()).invite).toBe(invite);
  expect(await come("/chat", camera)).toBe("in");
  expect(first.lens.hidden).toBe(true);
  // For new files of its game it is opened again on purpose: who is there loses the connection, and may come back.
  const there = new WebSocket(way + "/socket", { headers: { origin, cookie: "ann" } } as any), lost = Promise.withResolvers<void>();
  there.onmessage = () => { expect(rooms.reopen()).toBe(true); };
  there.onclose = () => lost.resolve();
  there.onopen = () => there.send(Uint8Array.of(1));
  await lost.promise;
  for (let i = 0; i < 200 && opened.length < 3; i++) await Bun.sleep(50);
  await Bun.sleep(20);
  expect(opened.length).toBe(3);
  expect(await come("/socket", "ann")).toBe("in");
}, 15_000);

test("a world that requires a login is only for those who are signed in, and an AI with a key", async () => {
  const asked: string[] = [];
  const echo = Bun.serve({ hostname: "127.0.0.1", port: 0,
    fetch(req, server) { asked.push(new URL(req.url).pathname); if (!server.upgrade(req)) return new Response("No"); },
    websocket: { message(socket, message) { socket.send(message); } } });
  cleanup.push(() => echo.stop(true));
  const rooms = serveRooms({ origin, port: 0, owners: "any", talkers: [new Bun.CryptoHasher("sha256").update("a-key").digest("hex")], games, binary: "", world: { game: "members", places: 3 },
    // A key of an AI is no login.
    auth: { ...auth, sessionId: (req: Request) => req.headers.get("cookie") ?? undefined, account: async (req: Request) => req.headers.get("cookie") },
    launch() {
      const gone = Promise.withResolvers<void>();
      return { ready: Promise.resolve({ address: `ws://127.0.0.1:${echo.port}`, invitation }), players: () => [], exited: gone.promise, stop: () => gone.resolve() };
    } });
  cleanup.push(rooms.stop);
  await Bun.sleep(60);
  const base = rooms.server.url.origin, world = await (await fetch(base + "/world", { headers: { origin } })).json();
  expect(world.requiresLogin).toBe(true);
  const id = /#([\w-]+)\./.exec(world.invite)![1];
  const come = (headers: Record<string, string>) => new Promise<string>((done) => {
    const socket = new WebSocket(base.replace("http", "ws") + `/rooms/${id}/socket`, { headers } as any);
    socket.onopen = () => socket.send(Uint8Array.of(1));
    socket.onmessage = () => done("in");
    socket.onclose = () => done("refused");
  });
  expect(await come({ origin })).toBe("refused");
  expect(await come({ authorization: "Bearer another-key" })).toBe("refused");
  expect(asked).toEqual([]);
  expect(await come({ origin, cookie: "ann" })).toBe("in");
  expect(await come({ authorization: "Bearer a-key" })).toBe("in");
  expect(asked).toEqual(["/", "/visitor"]);
});

test("from its own pages elsewhere one can only visit the world, and never as who is signed in", async () => {
  const asked: string[] = [];
  const echo = Bun.serve({ hostname: "127.0.0.1", port: 0,
    fetch(req, server) { asked.push(new URL(req.url).pathname); if (!server.upgrade(req)) return new Response("No"); },
    websocket: { message(socket, message) { socket.send(message); } } });
  cleanup.push(() => echo.stop(true));
  const page = mkdtempSync(join(tmpdir(), "lohko-page-")), friend = "https://plaza.example";
  cleanup.push(() => rmSync(page, { recursive: true }));
  writeFileSync(join(page, "index.html"), "");
  const settings = (pages: unknown[]) => {
    writeFileSync(join(page, "game.json"), JSON.stringify({ pages }));
    return { origin, port: 0, owners: "any" as const, games: games.map((g) => g.id === "plaza" ? { ...g, page } : g), binary: "", auth, world: { game: "plaza", places: 3 },
      launch() {
        const gone = Promise.withResolvers<void>();
        return { ready: Promise.resolve({ address: `ws://127.0.0.1:${echo.port}`, invitation }), players: () => [], exited: gone.promise, stop: () => gone.resolve() };
      } };
  };
  for (const wrong of ["*", "http://plaza.example", "https://plaza.example/", 7]) expect(() => serveRooms(settings([wrong]))).toThrow("HTTPS origins");
  const rooms = serveRooms(settings([friend]));
  cleanup.push(rooms.stop);
  await Bun.sleep(60);
  const base = rooms.server.url.origin, get = (path: string, from: string) => fetch(base + path, { headers: { origin: from, cookie: "owner" } });
  const world = await get("/world", friend);
  expect(world.headers.get("access-control-allow-origin")).toBe(friend);
  expect(world.headers.get("access-control-allow-credentials")).toBeNull();
  const id = /#([\w-]+)\./.exec((await world.json()).invite)![1];
  expect((await get("/world", origin)).headers.get("access-control-allow-origin")).toBeNull();
  for (const from of ["https://else.example", "null", "https://plaza.example.else.example"]) expect((await get("/world", from)).status).toBe(403);
  for (const path of ["/rooms", "/places", "/games", `/rooms/${id}/about`, `/rooms/${id}`]) expect((await get(path, friend)).status).toBe(403);
  for (const path of ["/rooms", "/world", `/rooms/${id}/stop`, `/rooms/${id}/join`])
    expect((await fetch(base + path, { method: "POST", body: "{}", headers: { origin: friend, cookie: "owner", "content-type": "application/json" } })).status).toBe(403);
  const come = (path: string, from: string) => new Promise<string>((done) => {
    const socket = new WebSocket(base.replace("http", "ws") + `/rooms/${id}${path}`, { headers: { origin: from, cookie: "ann" } } as any);
    socket.onopen = () => socket.send(Uint8Array.of(1));
    socket.onmessage = () => done("in");
    socket.onclose = () => done("refused");
  });
  expect(await come("/socket", friend)).toBe("in");
  expect(asked).toEqual(["/visitor"]);
  expect(await come("/socket", "https://else.example")).toBe("refused");
  expect(await come("/chat", friend)).toBe("refused");
});

test("the large files of a page have an address that browsers and proxies may keep", async () => {
  const page = mkdtempSync(tmpdir() + "/lohko-page-"), engine = new Uint8Array(100_000).fill(7);
  cleanup.push(() => rmSync(page, { recursive: true }));
  writeFileSync(join(page, "index.html"), "");
  await Bun.write(join(page, "pkg/lohko_app_bg.wasm"), engine);
  await Bun.write(join(page, "app/files.txt"), "all files");
  const { base } = fixture(undefined, undefined, undefined, { games: [{ ...games[0], page }] });
  const at = (bytes: Uint8Array) => `${base}/plaza/kept/${lastingHash(bytes)}.bin`;
  const first = await fetch(at(engine), { headers: { "accept-encoding": "identity" } });
  expect(first.headers.get("cache-control")).toContain("immutable");
  expect(first.headers.get("content-type")).toBe("application/wasm");
  expect(first.headers.get("content-encoding")).toBeNull();
  expect(new Uint8Array(await first.arrayBuffer())).toEqual(engine);
  // It is packed a moment later.
  let packed = first;
  for (let i = 0; i < 100 && packed.headers.get("content-encoding") !== "br"; i++) {
    await Bun.sleep(50);
    packed = await fetch(at(engine), { headers: { "accept-encoding": "gzip, br" } });
  }
  expect(packed.headers.get("content-encoding")).toBe("br");
  expect(new Uint8Array(await packed.arrayBuffer())).toEqual(engine);
  expect(await (await fetch(at(new TextEncoder().encode("all files")))).text()).toBe("all files");
  expect((await fetch(at(new TextEncoder().encode("others")))).status).toBe(404);
  // At its usual address it is asked for each time.
  expect((await fetch(`${base}/plaza/pkg/lohko_app_bg.wasm`)).headers.get("cache-control")).toContain("no-cache");
});

const voiceBuilt = existsSync(join(import.meta.dir, "pkg/voice.js"));
test.skipIf(!voiceBuilt)("a game's own page finds beside itself what it takes to talk", async () => {
  const page = mkdtempSync(tmpdir() + "/lohko-page-");
  cleanup.push(() => rmSync(page, { recursive: true }));
  writeFileSync(join(page, "index.html"), "");
  writeFileSync(join(page, "secret"), "fake");
  const livekit = { address: "wss://voice.example", keyFile: join(page, "secret"), secretFile: join(page, "secret") };
  const { base } = fixture(undefined, undefined, undefined, { livekit, games: [{ ...games[0], page }] });
  // As chat.js at /plaza/chat.js asks for it.
  const asked = /import\("(\.\/pkg\/voice\.js)"\)/.exec(readFileSync(join(import.meta.dir, "chat.js"), "utf8"))![1];
  const given = await fetch(new URL(asked, `${base}/plaza/chat.js`));
  expect(given.status).toBe(200);
  expect(given.headers.get("content-type")).toContain("javascript");
});

test("a game invitation alone cannot get a LiveKit token", async () => {
  const dir = mkdtempSync(join(tmpdir(), "rooms-live-"));
  cleanup.push(() => rmSync(dir, { recursive: true }));
  const livekit = { address: "wss://voice.example", keyFile: join(dir, "id"), secretFile: join(dir, "secret") };
  writeFileSync(livekit.keyFile, "fixture");
  writeFileSync(livekit.secretFile, "fake");
  const { start, base, door } = fixture(undefined, undefined, undefined, { livekit });
  const { id } = await (await start()).json();
  for (const cookie of ["", "member"]) {
    const socket = new WebSocket(base.replace("http", "ws") + "/rooms/" + id + "/chat", { headers: { origin, cookie } } as any);
    const got: any[] = [];
    await new Promise<void>((resolve, reject) => {
      socket.onerror = reject;
      socket.onopen = () => socket.send(JSON.stringify({ hello: "Ann", code: door.invitation }));
      socket.onmessage = ({ data }) => {
        const message = JSON.parse(data);
        got.push(message);
        if (message.you) {
          socket.send(JSON.stringify({ state: { call: true } }));
          socket.send(JSON.stringify({ say: "done" }));
        }
        if (message.said) resolve();
      };
    });
    socket.close();
    expect(got[0].livekit).toBe(cookie ? "ready" : "login");
    expect(got.filter(m => m.live)).toHaveLength(cookie ? 1 : 0);
  }
});

test("only a native AI with a verified account can publish its own voice", async () => {
  const dir = mkdtempSync(join(tmpdir(), "chat-grant-"));
  cleanup.push(() => rmSync(dir, { recursive: true, force: true }));
  const livekit = { address: "wss://voice.example", keyFile: join(dir, "id"), secretFile: join(dir, "secret") };
  writeFileSync(livekit.keyFile, "fixture");
  writeFileSync(livekit.secretFile, "fake");
  const lines: any[] = [];
  const { base } = fixture(undefined, undefined, undefined, { livekit, world: { game: "plaza", places: 3, save: "/save" },
    speaker: (line: any) => { if (line.text) lines.push(line); } });
  const { invite } = await (await fetch(base + "/world")).json();
  const [room, code] = invite.split("#")[1].split(".");
  async function send(headers: Record<string, string>, name: string) {
    await new Promise<void>((resolve, reject) => {
      const sock = new WebSocket(base.replace("http", "ws") + "/rooms/" + room + "/chat", { headers });
      sock.onerror = reject;
      sock.onopen = () => {
        sock.send(JSON.stringify({ hello: name, code }));
        sock.send(JSON.stringify({ state: { status: "🤖", player: 3 } }));
        sock.send(JSON.stringify({ say: "Hei", account: "forged" }));
      };
      sock.onmessage = event => {
        if (JSON.parse(event.data).said) { sock.close(); resolve(); }
      };
    });
  }
  await send({ origin, cookie: "visitor" }, "Visitor (AI)");
  await send({ authorization: "Bearer person" }, "Person");
  await send({ authorization: "Bearer kuusi" }, "Kuusi (AI)");
  expect(lines.length).toBe(1);
  expect(lines[0].account).toBe("kuusi");
  const claims = JSON.parse(Buffer.from(lines[0].grant.token.split(".")[1], "base64url").toString());
  expect(claims.sub).toBe(String(lines[0].id));
  expect(claims.video.canSubscribe).toBe(false);
});

test("only the configured account is overseer, outside the game's places", async () => {
  const overseer = "a".repeat(64), world = { game: "plaza", places: 2, overseer };
  expect(() => serveRooms({ origin, port: 0, auth, binary: "", games, world: { ...world, overseer: "a" } })).toThrow("overseer");
  const { base } = fixture(undefined, undefined, undefined, { world });
  const { invite } = await (await fetch(base + "/world")).json();
  const [id, code] = invite.split("#")[1].split("."), at = base.replace("http", "ws") + "/rooms/" + id;
  const headers = { authorization: "Bearer " + overseer };
  await expect(echo(at + "/socket", headers).result).rejects.toThrow("refused");

  async function come(headers: object, hello: string) {
    const socket = new WebSocket(at + "/chat", { headers } as any), got: any[] = [];
    const send = (what: object) => socket.send(JSON.stringify(what));
    const closed = new Promise<string>(resolve => { socket.onclose = e => resolve(e.reason); });
    socket.onopen = () => send({ hello, code, overseer: true, account: overseer });
    socket.onmessage = ({ data }) => got.push(JSON.parse(data));
    const until = async (ready: () => boolean) => {
      for (let i = 0; i < 200 && !ready(); i++) await Bun.sleep(5);
      expect(ready()).toBe(true);
    };
    await until(() => !!got[0]?.you);
    return { send, got, closed, until };
  }
  const a = await come({ origin, cookie: "ann" }, "Ann"), b = await come({ origin, cookie: "bob" }, "Oak (AI)");
  b.send({ state: { status: "🤖", overseer: true, player: 1 } });
  b.send({ say: "before" });
  await a.until(() => a.got.some(g => g.said));
  const o = await come(headers, "Oak");
  expect(o.got[0]).toMatchObject({ overseer: true, past: [] });
  expect(o.got[0].people.map((p: any) => !!p.overseer)).toEqual([false, false]);
  await a.until(() => a.got.some(g => g.person?.overseer));
  expect(a.got.at(-1).person).toMatchObject({ status: "🤖", player: 0, overseer: true });
  expect(JSON.stringify(a.got)).not.toContain(overseer);
  b.send({ say: "unticked" });
  await a.until(() => a.got.some(g => g.said?.text === "unticked"));
  a.send({ open: { to: o.got[0].you, on: true } });
  a.send({ say: "ticked" });
  await o.until(() => o.got.some(g => g.said?.text === "ticked"));
  expect(o.got.filter(g => g.said).map(g => g.said.text)).toEqual(["ticked"]);
  const back = await come(headers, "Oak");
  expect(await o.closed).toBe("Replaced");
  expect(back.got[0].past.map((s: any) => s.text)).toEqual(["ticked"]);
  expect(back.got[0].people[0].receiving).toBe(true);
  back.send({ say: "reply" });
  await a.until(() => a.got.some(g => g.said?.text === "reply"));
  a.send({ say: "after" });
  await b.until(() => b.got.some(g => g.said?.text === "after"));
  expect(b.got.some(g => g.said?.text === "reply")).toBe(false);
});

/** What a program needs, after joining the chat in the usual way. */
async function inChat(room: string, headers = {}, key?: string, code = invitation) {
  const socket = new WebSocket(room.replace("http", "ws") + "/chat", { headers });
  const got: any[] = [], send = (what: object) => socket.send(JSON.stringify(what));
  const closed = new Promise<void>(done => { socket.onclose = () => done(); });
  socket.onopen = () => send({ hello: "Ann", code, key });
  socket.onmessage = ({ data }) => got.push(JSON.parse(data));
  async function until(ready: () => boolean) {
    for (let i = 0; i < 400 && !ready(); i++) await Bun.sleep(5);
    expect(ready()).toBe(true);
  }
  await until(() => !!got[0]?.you);
  const authorization = "Bearer " + got[0].pictureToken;
  const get = (id: string) => fetch(room + "/pictures/" + id, { headers: { authorization } });
  const post = (body: Uint8Array, type = "image/png", extra = {}) => fetch(room + "/pictures", {
    method: "POST", headers: { authorization, "content-type": type, ...extra }, body,
  });
  return { socket, send, got, until, closed, get, post, authorization };
}

const png = Uint8Array.of(137, 80, 78, 71, 13, 10, 26, 10);

test("picture uploads need a live chat, the right origin, file mark and size, at most six a minute", async () => {
  const { base, start, call } = fixture();
  const room = base + "/rooms/" + (await (await start()).json()).id;
  const a = await inChat(room, { origin, cookie: "ann" });
  expect((await a.post(png, "image/png", { origin: "https://other.example" })).status).toBe(403);
  expect((await a.post(png, "image/png", { origin, cookie: "ann", authorization: "" })).status).toBe(403);
  expect((await a.post(png, "image/png", { authorization: "Bearer ann" })).status).toBe(403);
  for (const type of ["image/gif", "image/svg+xml", "image/jpeg", "image/webp", "application/json"])
    expect((await a.post(png, type)).status).toBe(415);
  expect((await a.post(png.slice(0, 7))).status).toBe(415);
  expect((await a.post(new TextEncoder().encode("RIFF1234WAVE"), "image/webp")).status).toBe(415);
  const big = new Uint8Array(500_001);
  big.set(png);
  expect((await a.post(big)).status).toBe(413);
  expect((await call("/rooms", "owner", { game: "plaza", large: "x".repeat(17_000) })).status).toBe(413);
  const files = [
    ["image/png", big.subarray(0, 500_000)], ["image/jpeg", Uint8Array.of(255, 216, 255, 224)],
    ["image/webp", new TextEncoder().encode("RIFF1234WEBPVP8 ")],
  ] as const;
  const ids = new Set<string>();
  for (const [type, bytes] of [...files, ...files]) {
    const { id } = await (await a.post(bytes, type, { origin })).json();
    expect(id).toHaveLength(36);
    ids.add(id);
    a.send({ say: "look", picture: id });
    await a.until(() => a.got.some(g => g.said?.picture === id));
    const reply = await a.get(id);
    expect(reply.headers.get("content-type")).toBe(type);
    expect(reply.headers.get("x-content-type-options")).toBe("nosniff");
    expect(reply.headers.get("cache-control")).toContain("private");
    expect(reply.headers.get("content-security-policy")).toContain("default-src 'none'");
    expect(await reply.bytes()).toEqual(bytes);
  }
  expect(ids.size).toBe(6);
  expect((await a.post(png)).status).toBe(429);
  a.socket.close();
  await a.closed;
  expect((await a.post(png)).status).toBe(403);
  const back = await inChat(room, { authorization: "Bearer ann" });
  expect((await back.post(png)).status).toBe(429);
  expect((await back.get([...ids][0])).ok).toBe(true);
  const b = await inChat(room);
  expect((await b.post(png)).ok).toBe(true);
  expect((await b.get([...ids][0])).status).toBe(404);
});

test("a key or account lets a program get only pictures it heard, never by id alone", async () => {
  const { base, start, host } = fixture(undefined, undefined, undefined, {
    world: { game: "plaza", places: 4 }, talkers: [new Bun.CryptoHasher("sha256").update("ai-key").digest("hex")],
  });
  const [room, code] = (await (await fetch(base + "/world")).json()).invite.split("#")[1].split(".");
  const at = base + "/rooms/" + room;
  host.players = () => [{ id: 1, name: "Ann", at: [0, 0, 0] }];
  const a = await inChat(at, { origin, cookie: "ann" }, undefined, code);
  const b = await inChat(at, {}, "ai-key", code);
  const c = await inChat(at, { authorization: "Bearer cara" }, undefined, code);
  const quiet = await inChat(at, {}, "wrong", code);
  expect(quiet.got[0].quiet).toBe(true);
  expect((await quiet.post(png)).status).toBe(403);
  const { id } = await (await a.post(png)).json();
  expect((await a.get(id)).status).toBe(404);
  b.send({ say: "stolen", picture: id });
  b.send({ say: "done" });
  await b.until(() => b.got.some(g => g.said?.text === "done"));
  a.send({ open: { to: b.got[0].you, on: true } });
  a.send({ say: "", picture: id });
  a.send({ say: "again", picture: id });
  a.send({ say: "end" });
  await b.until(() => b.got.some(g => g.said?.text === "end"));
  expect(b.got.filter(g => g.said).map(g => g.said.text)).toEqual(["done", "", "end"]);
  expect(await (await b.get(id)).bytes()).toEqual(png);
  expect((await c.get(id)).status).toBe(404);
  expect((await quiet.get(id)).status).toBe(403);
  expect((await fetch(at + "/pictures/" + id)).status).toBe(403);
  const other = await inChat(base + "/rooms/" + (await (await start()).json()).id, { origin, cookie: "ann" });
  expect((await other.get(id)).status).toBe(404);
  b.socket.close();
  await b.closed;
  expect((await b.get(id)).status).toBe(403);
  const again = await inChat(at, {}, "ai-key", code);
  expect((await again.get(id)).status).toBe(404);
  a.send({ open: { to: c.got[0].you, on: true } });
  const next = await (await a.post(png)).json();
  a.send({ say: "next", picture: next.id });
  await c.until(() => c.got.some(g => g.said?.picture === next.id));
  expect((await c.get(next.id)).ok).toBe(true);
  for (let i = 0; i < 50; i++) a.send({ say: String(i) });
  await c.until(() => c.got.some(g => g.said?.text === "49"));
  expect((await c.get(next.id)).status).toBe(404);
});

test("only verified circle members can list and read a saved file and its pictures", async () => {
  const folder = mkdtempSync(join(tmpdir(), "saved-chat-"));
  cleanup.push(() => rmSync(folder, { recursive: true }));
  const savedChat = { folder, name: "HappyPlanet", timeZone: "Pacific/Auckland" };
  const world = { game: "plaza", places: 4, savedChat };
  for (const wrong of [{ name: "../elsewhere" }, { timeZone: "Else/Where" }])
    expect(() => serveRooms({ origin, port: 0, auth, binary: "", games, world: { ...world, savedChat: { ...savedChat, ...wrong } } })).toThrow();
  const running = fixture(undefined, undefined, undefined, { world });
  const [room, code] = (await (await running.call("/world")).json()).invite.split("#")[1].split(".");
  const at = "/rooms/" + room, saved = at + "/saved";
  const [ann, pine, other] = [..."abc"].map(k => k.repeat(64));
  const bearer = { authorization: "Bearer " + pine };
  const a = await inChat(running.base + at, { origin, cookie: ann }, undefined, code);
  const b = await inChat(running.base + at, bearer, undefined, code);
  expect(a.got[0].saved).toBe(true);
  const elsewhere = await inChat(running.base + "/rooms/" + (await (await running.start()).json()).id, { origin, cookie: ann });
  expect(elsewhere.got[0].saved).toBeUndefined();
  b.send({ called: { name: "Pine (AI)" } });
  b.send({ state: { status: "🤖" } });
  await a.until(() => a.got.some(g => g.person?.status === "🤖"));
  const { id } = await (await a.post(png)).json();
  const path = "pictures/" + id + ".png";
  a.send({ say: "[words](../../circle.json) <img> ![picture](pictures/" + crypto.randomUUID() + ".png)" });
  a.send({ say: "look", picture: id });
  await b.until(() => b.got.some(g => g.said?.picture === id));
  const live = await b.get(id);
  // Even after the live copy is gone.
  for (let i = 0; i < 50; i++) a.send({ say: String(i) });
  await b.until(() => b.got.some(g => g.said?.text === "49"));
  expect((await b.get(id)).status).toBe(404);
  // Shutdown drains pending writes. The next server has only the folder to go by.
  await running.stop();
  const { base, call } = fixture(undefined, undefined, undefined, { world });
  const files = await (await call(saved, ann)).json();
  expect(files).toHaveLength(1);
  const [{ id: circle, day }] = files;
  expect(files).toEqual([{ id: circle, day, names: ["Ann", "Pine (AI)"] }]);
  expect(await (await fetch(base + saved, { headers: bearer })).json()).toEqual(files);
  expect(await (await call(saved, other)).json()).toEqual([]);
  const dir = saved + "/" + circle + "/", file = dir + day + ".md", picture = dir + path;
  const read = await fetch(base + file, { headers: bearer });
  expect(read.headers.get("content-type")).toContain("text/plain");
  expect(read.headers.get("x-content-type-options")).toBe("nosniff");
  expect(read.headers.get("cache-control")).toBe("no-store");
  const text = await read.text();
  expect(text.trimEnd().split("\n").slice(-50).map(line => line.slice(6))).toEqual(Array.from({ length: 50 }, (_, i) => "Ann: " + i));
  expect(await (await call(file, ann)).text()).toBe(text);
  expect(text).toContain("\\[words\\]\\(../../circle.json\\) \\<img\\> \\!\\[picture\\]");
  expect(text.match(/!\[picture\]\(.*\)/g)).toEqual(["![picture](" + path + ")"]);
  for (const headers of [bearer, { cookie: ann }]) {
    const response = await fetch(base + picture, { headers });
    expect(await response.bytes()).toEqual(png);
    for (const key of ["content-type", "cache-control", "x-content-type-options", "content-security-policy"])
      expect(response.headers.get(key)).toBe(live.headers.get(key));
  }
  const missing = await (await call(dir + "missing", ann)).text();
  async function denied(path: string, who = "") {
    const r = await call(path, who);
    expect(r.status).toBe(404);
    expect(await r.text()).toBe(missing);
  }
  await denied(saved);
  for (const path of [file, picture]) {
    await denied(path);
    await denied(path, other);
    expect((await fetch(base + path, { headers: { authorization: a.authorization } })).status).toBe(404);
  }
  for (const odd of ["circle.json", "../circle.json", "%2e%2e%2fother.md", day + ".md/", day + ".md%00",
    "pictures/%2fetc%2fpasswd", "pictures/" + id + ".svg", path + "/extra", "pictures/..%5c" + path])
    await denied(dir + odd, ann);
  const chat = join(folder, "circle", circle, savedChat.name, "Chat");
  writeFileSync(join(chat, path), "wrong type");
  await denied(picture, ann);
  expect(await (await call(saved + "?before=" + day + circle, ann)).json()).toEqual([]);
  const metadata = join(folder, "circle", circle, "circle.json");
  const original = JSON.parse(readFileSync(metadata, "utf8"));
  writeFileSync(metadata, JSON.stringify({ ...original, keys: [ann, other] }));
  for (const who of [ann, pine, other]) {
    expect(await (await call(saved, who)).json()).toEqual([]);
    await denied(file, who);
    await denied(picture, who);
  }
}, 15_000);

test("the camera blanks on an unpaired game, an old page, an opt-out or a chat dropout", async () => {
  const folder = mkdtempSync(join(tmpdir(), "camera-controls-"));
  cleanup.push(() => rmSync(folder, {recursive:true, force:true}));
  const camera = "c".repeat(64), account = "a".repeat(64);
  const { base, call } = fixture(undefined, undefined, undefined, {
    talkers: [new Bun.CryptoHasher("sha256").update("guide-key").digest("hex")],
    cameraAccount: camera, world: {game:"plaza", places:4, save:join(folder, "world")},
  });
  const world = await (await call("/world", camera)).json();
  expect(world.camera).toBe(true);
  expect((await (await call("/world", account)).json()).camera).toBeUndefined();
  const url = base.replace("http", "ws") + "/rooms/the-shared-world/";
  const game = crypto.randomUUID();
  const until = async (ready: () => boolean) => {
    for (let i=0; i<200 && !ready(); i++) await Bun.sleep(5);
    expect(ready()).toBe(true);
  };
  async function talk(cookie: string, controls: boolean) {
    const socket = new WebSocket(url+"chat", {headers:{origin,cookie}} as any);
    const got: any[] = [];
    socket.onopen = () => socket.send(JSON.stringify({hello:"Someone", code:"everyone-may-come-in",
      game: cookie === camera ? crypto.randomUUID() : game, filmControl: controls}));
    socket.onmessage = ({data}) => got.push(JSON.parse(data));
    await until(() => got.length > 0);
    return {socket, got};
  }
  const viewer = await talk(camera,true);
  const blocked = () => viewer.got.findLast(m => m.lens)?.lens.hidden;
  expect(blocked()).toBe(false);
  const seat = new WebSocket(url+"socket", {headers:{origin,cookie:account}} as any);
  seat.onopen = () => { seat.send("chat "+game); seat.send(Uint8Array.of(7)); };
  await until(() => blocked() === true);
  const old = await talk(account,false);
  expect(blocked()).toBe(true);
  old.socket.close();
  const user = await talk(account,true);
  await until(() => blocked() === false);
  // A native guide has a voice for players, but a chat key is no filming identity.
  const guide = new WebSocket(url+"chat");
  guide.onopen = () => {
    guide.send(JSON.stringify({hello:"Guide (AI)", key:"guide-key", code:"everyone-may-come-in"}));
    guide.send(JSON.stringify({state:{player:3, status:"🤖"}}));
    guide.send(JSON.stringify({say:"/status fi route"}));
    guide.send(JSON.stringify({say:"Moi!"}));
  };
  await until(() => user.got.some(m => m.localVoice && m.said.text === "Moi!"));
  expect(user.got.some(m => m.activity === "🗺️ Etsin reittiä")).toBe(true);
  await until(() => blocked() === true);
  guide.close();
  await until(() => blocked() === false);
  expect(viewer.got.some(m => m.localVoice || m.said || m.activity)).toBe(false);
  user.socket.send(JSON.stringify({refuseFilm:true}));
  await until(() => blocked() === true);
  user.socket.send(JSON.stringify({refuseFilm:false}));
  await until(() => blocked() === false);
  user.socket.close();
  await until(() => blocked() === true);
  viewer.socket.close();
  seat.close();
}, 15_000);

test("only the camera account gets video bubbles and a native login alone cannot claim a Kodama", async () => {
  const folder = mkdtempSync(join(tmpdir(), "camera-roles-"));
  cleanup.push(() => rmSync(folder, { recursive: true, force: true }));
  const camera = "c".repeat(64), pine = "b".repeat(64), ann = "a".repeat(64);
  const { base, host, links } = fixture(undefined, undefined, undefined, { cameraAccount: camera, filmsAll: true,
    world: { game: "plaza", places: 4, save: join(folder, "world"), kodamas: [pine] } });
  const url = base.replace("http", "ws") + "/rooms/the-shared-world/";
  async function connect(account: string, player: number) {
    const headers = account ? { authorization: "Bearer " + account } : {};
    const game = crypto.randomUUID();
    if (player) {
      const seat = new WebSocket(url + "socket", { headers });
      await new Promise<void>((done, fail) => {
        seat.onerror = fail;
        seat.onopen = () => { seat.send("chat " + game); seat.send(Uint8Array.of(7)); };
        seat.onmessage = () => done();
      });
    }
    const socket = new WebSocket(url + "chat", { headers });
    const got: any[] = [], send = (what: object) => socket.send(JSON.stringify(what));
    const until = async (ready: () => boolean) => {
      for (let i = 0; i < 200 && !ready(); i++) await Bun.sleep(5);
      expect(ready()).toBe(true);
    };
    socket.onopen = () => {
      send({ hello: "Pine (AI)", code: "everyone-may-come-in", game, camera: true, account: pine, keyed: true, videoWords: true });
      send({ state: { player, status: "🤖" } });
    };
    socket.onmessage = ({ data }) => got.push(JSON.parse(data));
    await until(() => !!got.length);
    return { got, send, until };
  }
  const viewer = await connect(camera, 0), user = await connect(ann, 1), guest = await connect("", 0), tree = await connect(pine, 2);
  host.players = () => links.map((link, i) => ({ id: i + 1, name: "Pine", at: [i, 0, 0], link }));
  expect(viewer.got[0].lens.hidden).toBe(false);
  expect(guest.got[0].quiet).toBe(true);
  expect(user.got[0].videoWords).toBe(false);
  guest.send({ videoWords: true });
  user.send({ say: "impersonation" });
  await user.until(() => user.got.some(m => m.said?.text === "impersonation"));
  tree.send({ say: "open" });
  await viewer.until(() => viewer.got.some(m => m.bubble));
  expect(viewer.got.filter(m => m.bubble)).toEqual([{ bubble: { from: tree.got[0].you, player: 2, kodama: true, text: "open" } }]);
  for (const p of [guest, user, tree]) expect(p.got.some(m => m.lens || m.bubble)).toBe(false);
});
