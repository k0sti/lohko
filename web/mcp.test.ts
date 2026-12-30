// The gateway for AI apps: whom it lets in, and what becomes of their players.
import { afterEach, expect, test } from "bun:test";
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { serveMcp } from "./mcp";

const origin = "https://play.example", kota = "https://kota.example", aud = origin + "/mcp", NEW = "2026-07-28";
const cleanup: Array<() => unknown> = [];
afterEach(async () => { while (cleanup.length) await cleanup.pop()!(); });

// Stands for lohko-mcp. It writes down how it was begun, and does what the arguments say.
const FAKE = `#!${process.execPath}
const fs = require("node:fs"), args = process.argv.slice(2);
if (args.includes("--describe")) { console.log(JSON.stringify({ instructions: "Be kind.", tools: [{ name: "around" }, { name: "say" }] })); process.exit(0); }
fs.appendFileSync(__dirname + "/begun", JSON.stringify(args) + "\\n");
let rest = "";
process.stdin.on("data", part => {
  rest += part;
  for (let end; (end = rest.indexOf("\\n")) >= 0; rest = rest.slice(end + 1)) {
    const m = JSON.parse(rest.slice(0, end)), a = m.params.arguments;
    if (a.dies) process.exit(1);
    const answer = JSON.stringify({ jsonrpc: "2.0", id: m.id, result: { content: [{ type: "text", text: a.text ?? "a hill" }], isError: false } });
    if (!a.never) setTimeout(() => console.log(answer), a.after ?? 0);
  }
});
process.stdin.on("end", () => { fs.appendFileSync(__dirname + "/left", "x"); process.exit(0); });
`;

const token = (n: number) => String(n).repeat(64).slice(0, 64);
function fixture(more: object = {}) {
  const folder = mkdtempSync(join(tmpdir(), "lohko-web-mcp-")), binary = join(folder, "fake.cjs");
  writeFileSync(binary, FAKE);
  chmodSync(binary, 0o700);
  cleanup.push(() => rmSync(folder, { recursive: true }));
  const people: Record<string, any> = {};
  for (const n of [1, 2, 3]) people[token(n)] = { sub: token(n), name: `Aino${n} Virtanen`, aud, client_name: "Claude", exp: Date.now() / 1000 + 3600 };
  const state = { asked: 0, status: 0, slow: 0, people, world: { invite: origin + "/play#w.code", left: 9 } as object | undefined };
  const request = (async (url: string, init: any) => {
    if (url === origin + "/world") return state.world ? Response.json(state.world) : new Response("", { status: 404 });
    expect(url).toBe(kota + "/oauth/userinfo");
    state.asked++;
    if (state.slow) await Bun.sleep(state.slow);
    if (state.status) return new Response("", { status: state.status });
    const who = people[init.headers.Authorization.slice(7)];
    return who ? Response.json(who) : new Response("", { status: 401 });
  }) as unknown as typeof fetch;
  const running = serveMcp({ origin, kota, port: 0, binary, most: 2, request, ...more });
  cleanup.push(() => running.stop());
  const base = "http://127.0.0.1:" + running.port;
  const send = (body: unknown, bearer = token(1), headers: Record<string, string> = {}) => fetch(base + "/mcp", {
    method: "POST", body: typeof body === "string" ? body : JSON.stringify(body),
    headers: { ...bearer && { Authorization: "Bearer " + bearer }, "Content-Type": "application/json", ...headers },
  });
  const call = async (args: object = {}, who = 1, name = "around") => {
    const answer: any = await (await send({ jsonrpc: "2.0", id: "x", method: "tools/call", params: { name, arguments: args } }, token(who))).json();
    expect(answer.id).toBe("x");
    return answer.result ? [answer.result.content[0].text, answer.result.isError] : answer.error;
  };
  const lines = (file: string) => existsSync(join(folder, file)) ? readFileSync(join(folder, file), "utf8") : "";
  return { base, send, call, state, running, begun: () => lines("begun").split("\n").filter(Boolean).map(l => JSON.parse(l)), left: () => lines("left").length };
}

test("tells where to sign in, and lets nobody in without", async () => {
  const f = fixture();
  for (const path of ["", "/mcp"]) {
    const meta: any = await (await fetch(f.base + "/.well-known/oauth-protected-resource" + path)).json();
    expect(meta).toMatchObject({ resource: aud, authorization_servers: [kota] });
  }
  const ping = { jsonrpc: "2.0", id: 1, method: "ping" };
  for (const bearer of ["", "short", token(9)]) {
    const answer = await f.send(ping, bearer);
    expect(answer.status).toBe(401);
    expect(answer.headers.get("www-authenticate")).toContain(origin + "/.well-known/oauth-protected-resource/mcp");
  }
  expect((await fetch(f.base + "/mcp")).status).toBe(405);
  expect((await f.send(ping, token(1), { Origin: "https://bad.example" })).status).toBe(403);
  expect((await f.send("{", token(1))).status).toBe(400);
  expect(f.begun()).toEqual([]);
});

test("a token for another place opens nothing here", async () => {
  const f = fixture();
  const ping = { jsonrpc: "2.0", id: 1, method: "ping" };
  for (const other of [undefined, kota + "/mcp", aud + "/", [aud]]) {
    f.state.people[token(4)] = { sub: token(4), name: "Eve", aud: other };
    expect((await f.send(ping, token(4))).status).toBe(401);
    delete f.state.people[token(4)];
    f.state.people[token(5)] = { sub: "Eve", name: "Eve", aud };
    expect((await f.send(ping, token(5))).status).toBe(401);
  }
});

test("asks Kota again after a while, and says when it doesn't answer", async () => {
  const f = fixture({ trustMs: 80 });
  const ping = { jsonrpc: "2.0", id: 1, method: "ping" };
  await f.send(ping); await f.send(ping);
  expect(f.state.asked).toBe(1);
  await Bun.sleep(100);
  f.state.status = 503;
  expect((await f.send(ping)).status).toBe(503);
  f.state.status = 0;
  delete f.state.people[token(1)];
  expect((await f.send(ping)).status).toBe(401);
});

test("speaks the newest version and those before, without anybody in the world", async () => {
  const f = fixture();
  const meta = { _meta: { "io.modelcontextprotocol/protocolVersion": NEW } };
  const ask = (method: string, headers: object = {}, params: object = meta) =>
    f.send({ jsonrpc: "2.0", id: 1, method, params }, token(1), { "MCP-Protocol-Version": NEW, "Mcp-Method": method, ...headers });
  const found: any = await (await ask("server/discover")).json();
  expect(found.result).toMatchObject({ supportedVersions: [NEW], instructions: "Be kind.", resultType: "complete" });
  const listed: any = await (await ask("tools/list")).json();
  expect(listed.result.tools.map((t: any) => t.name)).toEqual(["around", "say"]);
  expect((await ask("no/such")).status).toBe(404);
  const code = async (r: Response) => [r.status, ((await r.json()) as any).error.code];
  expect(await code(await ask("ping", { "Mcp-Method": "other" }))).toEqual([400, -32020]);
  expect(await code(await ask("ping", {}, {}))).toEqual([400, -32020]);
  expect(await code(await ask("tools/call", { "Mcp-Name": "say" }, { ...meta, name: "around" }))).toEqual([400, -32020]);
  const far = { _meta: { "io.modelcontextprotocol/protocolVersion": "2099-01-01" } };
  expect(await code(await ask("ping", { "MCP-Protocol-Version": "2099-01-01" }, far))).toEqual([400, -32022]);
  for (const [asked, got] of [["2025-06-18", "2025-06-18"], ["1999", "2025-11-25"]]) {
    const begun: any = await (await f.send({ jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: asked } })).json();
    expect(begun.result).toMatchObject({ protocolVersion: got, instructions: "Be kind." });
  }
  expect((await f.send({ jsonrpc: "2.0", method: "notifications/initialized" })).status).toBe(202);
  expect(f.begun()).toEqual([]);
});

test("each person has one player, called by their name and app", async () => {
  const f = fixture({ chatKeyFile: "/key" });
  expect(await Promise.all([f.call({ text: "a", after: 40 }), f.call({ text: "b" })])).toEqual([["a", false], ["b", false]]);
  expect(await f.call({ text: "c" }, 2)).toEqual(["c", false]);
  expect(f.begun()).toEqual(["Aino1: Claude", "Aino2: Claude"].map(name =>
    ["--join", origin + "/play#w.code", "--blind", "--name", name, "--chat-key", "/key"]));
  expect((await f.call({}, 3))[0]).toContain("2 AIs in the world already");
  expect((await f.call({}, 1, "look")).code).toBe(-32602);
  expect(f.begun().length).toBe(2);
});

test("a player ends when it isn't used, and comes back when it is", async () => {
  const f = fixture({ idleMs: 100 });
  await f.call();
  await Bun.sleep(250);
  expect([f.running.players.size, f.left()]).toEqual([0, 1]);
  expect(await f.call({ after: 200 })).toEqual(["a hill", false]);
  expect(f.begun().length).toBe(2);
});

test("one that nobody uses makes room for another, and never more run than fit", async () => {
  const f = fixture({ yieldMs: 120 });
  await Promise.all([f.call({}, 1), f.call({}, 2)]);
  expect((await f.call({}, 3))[0]).toContain("no more fit");
  await Bun.sleep(150);
  await f.call({}, 2);
  expect(await f.call({}, 3)).toEqual(["a hill", false]);
  // The first had gone before the third came, and the second stayed.
  expect([...f.running.players.keys()].sort()).toEqual([token(2), token(3)]);
  expect(f.left()).toBe(1);
});

test("places are free again when nobody could come, and one that leaves keeps its own until then", async () => {
  const f = fixture({ yieldMs: 0 });
  f.state.world = undefined;
  for (let i = 0; i < 5; i++) expect((await f.call())[0]).toContain("isn't open");
  f.state.world = { invite: "x", left: 9 };
  await Promise.all([f.call({}, 1), f.call({}, 2)]);
  for (let i = 0; i < 4; i++) {
    expect(await f.call({}, 1 + i % 3)).toEqual(["a hill", false]);
    expect(f.begun().length - f.left()).toBeLessThanOrEqual(2);
  }
});

test("a flood of made-up tokens keeps out nobody who was in", async () => {
  const f = fixture({ trustMs: 0 });
  const ping = { jsonrpc: "2.0", id: 1, method: "ping" };
  expect((await f.send(ping)).status).toBe(200);
  f.state.slow = 60;
  const flood = Array.from({ length: 40 }, (_, i) => f.send(ping, String(1000 + i).padEnd(64, "0")));
  await Bun.sleep(20);
  expect((await f.send(ping)).status).toBe(200);
  const all = (await Promise.all(flood)).map(r => r.status);
  expect(all.filter(s => s === 401).length).toBe(16);
  expect(all.filter(s => s === 503).length).toBe(24);
});

test("many calls at once ask Kota once, and wait for each other", async () => {
  const f = fixture({ answerMs: 250 });
  // Each takes less than what one may take, and all together more.
  const all = await Promise.all([100, 200, 300, 400].map(after => f.call({ after })));
  expect(all.every(([text, wrong]) => text === "a hill" && !wrong)).toBe(true);
  expect(f.state.asked).toBe(1);
});

test("one that dies or hangs is told, and makes room", async () => {
  const f = fixture({ answerMs: 150 });
  for (const how of [{ dies: true }, { never: true }]) {
    const [text, wrong] = await f.call(how);
    expect(text).toContain("no longer in the world");
    expect(wrong).toBe(true);
    expect(f.running.players.size).toBe(0);
  }
  expect(await f.call()).toEqual(["a hill", false]);
  const many = await Promise.all(Array.from({ length: 5 }, () => f.call({ after: 60 })));
  expect(many.filter(([, wrong]) => wrong).length).toBe(1);
});

test("a world that is closed or full begins nobody", async () => {
  const f = fixture();
  f.state.world = undefined;
  expect((await f.call())[0]).toContain("isn't open");
  f.state.world = { invite: "x", left: 0 };
  expect((await f.call())[0]).toContain("full");
  expect([f.running.players.size, f.begun().length]).toEqual([0, 0]);
});
