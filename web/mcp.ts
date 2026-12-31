// The MCP server of Lohko for AI apps elsewhere, such as claude.ai: `bun web/mcp.ts /private/mcp.json`.
// {
//   "origin":"https://play.example.org","port":8045,"kota":"https://kota.example.org",
//   "binary":"/srv/lohko/bin/lohko-mcp","chatKeyFile":"/run/secrets/lohko-mcp-key","most":4
// }
// It is a program of its own beside rooms.ts, so that neither can take the other's memory or time.
// The proxy sends it /mcp and /.well-known/oauth-protected-resource*, and all else to the rooms.
//
// Kota signs people in. An AI app learns from the metadata here to ask Kota for a token for this
// address, and Kota tells whose it is and where it is for. In Kota's settings that is
// `mcp = "https://play.example.org/mcp"` in the entry of Lohko under [login.apps].
//
// Each person has one AI in the world for everyone: a `lohko-mcp --join`, begun with the first tool
// and ended when none was used for a while. `chatKeyFile` has the host of the rooms and a key, as
// `play.example.org KEY`, whose hash is in `talkers` of the rooms. So it may come in, walk and talk,
// and change no more there than a visitor may, whoever the person is.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";

export type Config = {
  origin: string; port: number; kota: string; binary: string; chatKeyFile?: string;
  /** So many AIs at once. Each takes 250 MB and a part of a processor in a big world. */
  most?: number; idleMs?: number; answerMs?: number;
  /** When all are there, one that was not used for so long makes room for somebody else. */
  yieldMs?: number;
  /** For how long Kota's word about a token holds, so that it isn't asked for each step. */
  trustMs?: number;
  /** The address of an invitation, for tests. Otherwise the rooms tell it. */
  link?: string; request?: typeof fetch;
};
type Json = Record<string, any>;
type Who = { key: string; name: string; app: string };

const NEWEST = "2026-07-28", OLDER = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const VERSION = "io.modelcontextprotocol/protocolVersion";
/** Of one person at once, and tokens that are remembered. */
const WAITING = 4, TOKENS = 2000;
/** Tokens about which Kota is asked at the same time. */
const ASKING = 16;
const hash = (text: string) => createHash("sha256").update(text).digest("hex");
const says = (id: unknown, text: string, isError = true) => ({ jsonrpc: "2.0", id, result: { content: [{ type: "text", text }], isError } });
const fault = (id: unknown, code: number, message: string, data?: Json) => ({ jsonrpc: "2.0", id: id ?? null, error: { code, message, ...data && { data } } });

/** Whether it is of the newest version. Then its headers say the same as its body. */
function newest(req: Request, m: Json): boolean | Json {
  const asked = m.params?._meta?.[VERSION], told = req.headers.get("mcp-protocol-version");
  if (asked === undefined && told !== NEWEST) return false;
  const differs = (name: string) => fault(m.id, -32020, `Header mismatch: ${name} is missing or differs from the body`);
  if (asked !== told) return differs("MCP-Protocol-Version");
  if (asked !== NEWEST) return fault(m.id, -32022, "Unsupported protocol version", { supported: [NEWEST], requested: asked });
  if (req.headers.get("mcp-method") !== m.method) return differs("Mcp-Method");
  if (m.method === "tools/call" && req.headers.get("mcp-name") !== m.params?.name) return differs("Mcp-Name");
  return true;
}

/** An AI in the world, over the standard input and output of its program. */
class Player {
  private waits = new Map<number, (answer: Json | undefined) => void>();
  private last = 0;
  private idle?: ReturnType<typeof setTimeout>;
  private late?: ReturnType<typeof setTimeout>;
  used = Date.now();
  private child;
  over = false;

  constructor(command: string[], private idleMs: number, private answerMs: number, private onEnd: () => void) {
    this.child = Bun.spawn(command, { stdin: "pipe", stdout: "pipe", stderr: "ignore" });
    this.child.exited.then(() => this.end());
    this.read().catch(() => this.end());
    this.rest();
  }

  get busy() { return this.waits.size; }

  get gone() { return this.child.exited; }

  /** It does one thing after the other, so only the first of those that wait may take too long. */
  private rest() {
    this.used = Date.now();
    clearTimeout(this.idle);
    clearTimeout(this.late);
    if (this.busy) this.late = setTimeout(() => this.end(), this.answerMs);
    else this.idle = setTimeout(() => this.end(), this.idleMs);
  }

  private async read() {
    const text = new TextDecoder();
    let line = "";
    for await (const part of this.child.stdout) {
      line += text.decode(part, { stream: true });
      for (let end; (end = line.indexOf("\n")) >= 0; line = line.slice(end + 1)) {
        const answer = JSON.parse(line.slice(0, end)), done = this.waits.get(answer.id);
        if (!done) continue;
        this.waits.delete(answer.id);
        this.rest();
        done(answer);
      }
    }
    this.end();
  }

  /** Nothing, if it is over or takes too long. */
  ask(method: string, params: Json): Promise<Json | undefined> {
    if (this.over) return Promise.resolve(undefined);
    const id = ++this.last;
    return new Promise(done => {
      this.waits.set(id, done);
      if (this.busy === 1) this.rest();
      this.child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
      this.child.stdin.flush();
    });
  }

  end() {
    if (this.over) return;
    this.over = true;
    clearTimeout(this.idle);
    clearTimeout(this.late);
    // It says good-bye when nobody writes to it any more.
    try { this.child.stdin.end(); } catch {}
    const late = setTimeout(() => this.child.kill(9), 3000);
    this.child.exited.then(() => clearTimeout(late));
    for (const done of this.waits.values()) done(undefined);
    this.waits.clear();
    this.onEnd();
  }
}

export function serveMcp({ origin, port, kota, binary, chatKeyFile, most = 4, idleMs = 600_000, answerMs = 90_000, yieldMs = 120_000, trustMs = 30_000, link, request = fetch }: Config) {
  for (const address of [origin, kota]) {
    const url = new URL(address);
    if (url.origin !== address || (url.protocol !== "https:" && url.hostname !== "127.0.0.1")) throw Error("Expected an HTTPS origin");
  }
  const resource = origin + "/mcp";
  const about = Bun.spawnSync([binary, "--describe", "--blind", "--name", "NAME OF YOUR PERSON: YOUR APP (AI)"]);
  if (!about.success) throw Error("lohko-mcp doesn't tell what it can do");
  const { instructions, tools } = JSON.parse(about.stdout.toString());
  const names = new Set(tools.map((t: Json) => t.name));
  const players = new Map<string, Player | Promise<Player | string>>();
  const known = new Map<string, { who?: Who; until: number }>();
  const asking = new Map<string, Promise<Who | undefined>>();
  /** Places that are taken: from when somebody may come until their program has ended. */
  let taken = 0;

  const reply = (value: unknown, status = 200, more: Record<string, string> = {}) =>
    Response.json(value, { status, headers: { "Cache-Control": "no-store", ...more } });
  const stranger = () => reply({ error: "sign in with Kota" }, 401,
    { "WWW-Authenticate": `Bearer resource_metadata="${origin}/.well-known/oauth-protected-resource/mcp"` });

  /** Whose token it is, if it is for here. Fails if Kota doesn't answer, as then nobody knows. */
  async function whose(req: Request): Promise<Who | undefined> {
    const token = /^Bearer ([0-9a-f]{64})$/i.exec(req.headers.get("authorization") ?? "")?.[1];
    if (!token) return;
    const id = hash(token), now = Date.now(), before = known.get(id);
    if (before && before.until > now) return before.who;
    // All who ask at once wait for the same answer. Not too many ask Kota at a time.
    const same = asking.get(id);
    if (same) return same;
    // Whose token was good before isn't kept out by those who make some up.
    if (asking.size >= ASKING && !before) throw Error("Too many ask");
    const answer = learn(token, id, now).finally(() => asking.delete(id));
    asking.set(id, answer);
    return answer;
  }

  async function learn(token: string, id: string, now: number): Promise<Who | undefined> {
    const answer = await request(kota + "/oauth/userinfo", {
      headers: { Authorization: "Bearer " + token }, redirect: "error", signal: AbortSignal.timeout(5000),
    });
    if (!answer.ok && ![401, 403].includes(answer.status)) throw Error("Kota doesn't answer");
    const p: Json = answer.ok ? await answer.json() : {};
    const mine = p.aud === resource && typeof p.sub === "string" && /^[0-9a-f]{64}$/.test(p.sub);
    const who = mine ? { key: p.sub, name: String(p.nickname ?? p.name ?? ""), app: String(p.client_name ?? "") } : undefined;
    known.delete(id);
    // Made-up tokens push out no real ones: they are asked about again.
    if (!who) return;
    // The oldest are first.
    for (const [old] of known) { if (known.size < TOKENS) break; known.delete(old); }
    known.set(id, { who, until: Math.min(now + trustMs, typeof p.exp === "number" ? p.exp * 1000 : Infinity) });
    return who;
  }

  /** As others see it: whose it is, and which AI. lohko-mcp adds that it is one, and keeps 25 letters. */
  function called({ name, app }: Who) {
    const own = [...name.trim().split(/\s+/)[0] || "Somebody"].slice(0, 14).join("");
    return `${own}: ${[...app.trim() || "AI"].slice(0, 9).join("")}`;
  }

  async function begin(who: Who): Promise<Player | string> {
    let to = link;
    if (!to) {
      const world = await request(origin + "/world", { signal: AbortSignal.timeout(5000) }).then(r => r.ok ? r.json() : undefined).catch(() => undefined) as Json | undefined;
      if (!world?.invite) return "The world isn't open at the moment. Try again in a minute.";
      if (world.left <= 0) return "The world is full at the moment. Try again later.";
      to = world.invite as string;
    }
    const command = [binary, "--join", to, "--blind", "--name", called(who)];
    if (chatKeyFile) command.push("--chat-key", chatKeyFile);
    const player: Player = new Player(command, idleMs, answerMs, () => { if (players.get(who.key) === player) players.delete(who.key); });
    player.gone.then(() => taken--);
    return player;
  }

  async function act(who: Who, m: Json): Promise<Json> {
    const id = m.id, name = m.params?.name;
    if (!names.has(name)) return fault(id, -32602, "there is no such tool");
    let player = players.get(who.key);
    if (!player) {
      let leaves: Player | undefined;
      if (taken >= most) {
        const rest = [...players.values()].filter((p): p is Player => p instanceof Player && !p.busy && Date.now() - p.used >= yieldMs);
        leaves = rest.sort((a, b) => a.used - b.used)[0];
        if (!leaves) return says(id, `There are ${most} AIs in the world already, and no more fit. Try again in some minutes.`);
        leaves.end();
      }
      taken++;
      // Kept at once, so that two calls together don't begin two.
      const coming = Promise.resolve(leaves?.gone).then(() => begin(who)).catch(() => "The world can't be reached at the moment.")
        .then(came => { if (typeof came === "string") taken--; return came; });
      players.set(who.key, coming);
      const came = await coming;
      if (players.get(who.key) === coming) {
        if (typeof came === "string" || came.over) players.delete(who.key); else players.set(who.key, came);
      }
      player = came as Player;
    }
    const there = await player;
    if (typeof there === "string") return says(id, there);
    if (there.busy >= WAITING) return says(id, "You are still doing other things. Wait until they are done.");
    const answer = await there.ask("tools/call", { name, arguments: m.params?.arguments ?? {} });
    return answer ? { ...answer, id } : says(id, "You are no longer in the world. The next thing you do takes you there again.");
  }

  /** The answer to one message, or nothing if it wants none. */
  async function one(who: Who, m: Json): Promise<Json | undefined> {
    if (typeof m !== "object" || m === null || Array.isArray(m)) return fault(null, -32600, "this is no request");
    if (typeof m.id !== "string" && typeof m.id !== "number") return;
    const can = { tools: {} }, kept = { ttlMs: 3_600_000, cacheScope: "private" };
    const result = (value: Json) => ({ jsonrpc: "2.0", id: m.id, result: value });
    switch (m.method) {
      case "initialize": {
        const asked = m.params?.protocolVersion;
        return result({ protocolVersion: OLDER.includes(asked) ? asked : OLDER[0], capabilities: can, serverInfo, instructions });
      }
      case "server/discover": return result({ supportedVersions: [NEWEST], capabilities: can, instructions, ...kept });
      case "ping": return result({});
      case "tools/list": return result({ tools, ...kept });
      case "tools/call": return act(who, m);
      default: return fault(m.id, -32601, "there is no such method");
    }
  }

  const serverInfo = { name: "lohko", title: "Lohko", version: "0.1.0" };
  const server = Bun.serve({
    hostname: "127.0.0.1", port, maxRequestBodySize: 65_536, idleTimeout: 240,
    async fetch(req) {
      const path = new URL(req.url).pathname;
      if (path === "/.well-known/oauth-protected-resource" || path === "/.well-known/oauth-protected-resource/mcp") {
        if (req.method !== "GET") return reply({ error: "only GET" }, 405, { Allow: "GET" });
        return reply({ resource, authorization_servers: [kota], scopes_supported: ["openid", "profile", "offline_access"],
          bearer_methods_supported: ["header"], resource_name: "Lohko" }, 200, { "Access-Control-Allow-Origin": "*" });
      }
      if (path !== "/mcp") return reply({ error: "not found" }, 404);
      if (req.method !== "POST") return reply({ error: "only POST" }, 405, { Allow: "POST" });
      // No page of another site: AI apps have no origin, or are asked from their servers.
      const from = req.headers.get("origin");
      if (from !== null && from !== origin) return reply({ error: "not from a page" }, 403);
      let who: Who | undefined;
      try { who = await whose(req); } catch { return reply({ error: "Kota doesn't answer" }, 503, { "Retry-After": "10" }); }
      if (!who) return stranger();
      if (req.headers.get("content-type")?.split(";")[0].trim() !== "application/json") return reply({ error: "only JSON" }, 415);
      let m: any;
      try { m = await req.json(); } catch { return reply(fault(null, -32700, "this is no JSON"), 400); }
      if (Array.isArray(m)) {
        // Only the version of 2025-03-26 has several in one.
        if (!m.length || m.length > WAITING || req.headers.get("mcp-protocol-version") === NEWEST) return reply(fault(null, -32600, "too many, or none"), 400);
        const all = (await Promise.all(m.map(x => one(who, x)))).filter(Boolean);
        return all.length ? reply(all) : new Response(null, { status: 202 });
      }
      const now = newest(req, m ?? {});
      if (typeof now === "object") return reply(now, 400);
      const answer = await one(who, m);
      if (!answer) return new Response(null, { status: 202 });
      if (now && answer.result) {
        answer.result.resultType = "complete";
        answer.result._meta = { "io.modelcontextprotocol/serverInfo": serverInfo };
      }
      return reply(answer, now && answer.error?.code === -32601 ? 404 : 200);
    },
  });
  return {
    port: server.port!, players,
    async stop() {
      server.stop(true);
      for (const p of [...players.values()]) { const player = await p; if (typeof player !== "string") player.end(); }
    },
  };
}

if (import.meta.main) {
  const file = process.argv[2];
  if (!file) throw Error("bun web/mcp.ts CONFIG");
  const running = serveMcp(JSON.parse(readFileSync(file, "utf8")));
  for (const signal of ["SIGTERM", "SIGINT"] as const) process.on(signal, () => running.stop().then(() => setTimeout(() => process.exit(0), 500)));
}
