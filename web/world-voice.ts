// One signed-in protocol-13 player. The loopback bridge adds a LiveKit call
// to the player's own chat identity without changing the player binary.
import { readFileSync } from "node:fs";
import { soniox, type Hearing } from "./chat";
import { stage, synthesis, budget, microphone } from "./kodama";
import { answer } from "./answer";

let player: Bun.Subprocess | undefined, media: Awaited<ReturnType<typeof stage>> | undefined;
let shutdown = () => {};
let closing = false;
async function finish(code = 0) {
  if (closing) return;
  closing = true;
  shutdown();
  if (player) {
    player.stdin.end();
    await Promise.race([player.exited, Bun.sleep(1000)]);
    if (player.exitCode === null) player.kill();
  }
  await Promise.race([media?.close(), Bun.sleep(2000)]);
  process.exit(code);
}
process.on("SIGINT", () => finish());
process.on("SIGTERM", () => finish());
setTimeout(() => finish(), 12 * 3600000);

async function start() {
  const cfg = await Bun.file(process.argv[2]).json();
  const name = "Kajo";
  const sessionFile = cfg.players?.[0] ?? "/etc/lohko/kajo.session";
  const ledger = cfg.speak?.ledger ?? "/var/lib/lohko-kajo/evening.sqlite";
  const voices = cfg.speak?.voices ?? ["Adrian"];
  const expected = cfg.host ?? new URL(cfg.origin).host;
  const [host, token, extra] = readFileSync(sessionFile, "utf8").trim().split(/\s+/);
  if (!token || extra || !/^[a-z0-9.-]+(:\d+)?$/i.test(host) || host !== expected) throw Error();
  const room = "wss://" + host + "/rooms/the-shared-world/";
  const hear = soniox({ address: cfg.hear.address, key: readFileSync(cfg.hear.keyFile, "utf8").trim(), languages: ["fi", "en"] });
  if (!voices[0]) throw Error();
  const take = budget(ledger, Math.min(100, cfg.speak?.dailyCents ?? 50), "new-year-2031");
  const claim = microphone(ledger);
  const say = synthesis({ ...cfg.speak, voices, keyFile: cfg.hear.keyFile }, take);
  const streams = new Map<number, { session: ReturnType<Hearing>; length: number; last: number }>();
  const opted = new Map<number, symbol>();
  let busy = false, connected = false, own = 0;
  let upstream: WebSocket;
  async function respond(from: number, words: string, last: number, consent: symbol, language?: string) {
    if (!words.trim() || opted.get(from) !== consent || busy || !connected) return;
    const release = claim();
    if (!release) return;
    busy = true;
    try {
      const reply = answer(words, name, language);
      const pcm = await say(0, reply.language, reply.text);
      if (closing || opted.get(from) !== consent) return;
      upstream.send(JSON.stringify({ say: reply.text }));
      console.log(name, "reply to publication", Date.now() - last, "ms");
      await media!.play(own, pcm);
    } catch { console.error("Speech unavailable or daily limit reached"); }
    finally { busy = false; release(); }
  }
  media = await stage({
    report(_id: number, state: string) { if (state === "disconnected") void finish(1); },
    samples(_id: number, from: number, data: string) {
      const consent = opted.get(from);
      if (!consent || closing) return;
      let s = streams.get(from);
      if (!s) {
        if (!data || !take()) return;
        const current = { length: 0, last: Date.now() };
        const session = hear("auto", (words, done, language) => {
          if (done) void respond(from, words, current.last, consent, language);
        });
        s = Object.assign(current, { session });
        streams.set(from, s);
      }
      if (data) {
        const bytes = Buffer.from(data, "base64");
        s.session.sound(bytes);
        s.last = Date.now() - 700;
        s.length += bytes.length;
        if (s.length < 960000) return;
      }
      streams.delete(from);
      s.session.end();
    },
  });
  shutdown = () => {
    opted.clear();
    for (const stream of streams.values()) stream.session.end();
    upstream?.close();
  };
  const path = "/" + crypto.randomUUID();
  let joined = false;
  const bridge = Bun.serve({ hostname: "127.0.0.1", port: 0, development: false,
    fetch(req, server) {
      if (!joined && !req.headers.has("origin") && new URL(req.url).pathname === path && server.upgrade(req)) {
        joined = true;
        return;
      }
      return new Response(null, { status: 403 });
    },
    websocket: {
      open(socket) {
        upstream = new WebSocket(room + "chat", { headers: { Authorization: "Bearer " + token } } as any);
        upstream.onclose = upstream.onerror = () => { void finish(1); };
        upstream.onmessage = event => {
          const msg = JSON.parse(event.data);
          if (msg.you) {
            if (msg.livekit !== "ready") return void finish(1);
            own = msg.you;
          }
          if (msg.live) {
            void media!.join(own, msg.live, "consent").then(() => {
              connected = true;
              // The square is centred at world [0, 0]. Stop within four metres.
              player?.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call",
                params: { name: "go", arguments: { to: [0, 0], near: 4, seconds: 10 } } }) + "\n");
              player?.stdin.flush();
              console.log(name, "connected. Type", name, "on in chat to talk.");
            }).catch(() => finish(1));
            return;
          }
          const id = msg.left ?? msg.said?.from;
          if (connected && msg.said?.text === "Kajo on" && id !== own && !opted.has(id)) {
            opted.set(id, Symbol());
            void media!.consent(own, id, true).catch(() => finish(1));
          }
          if ((msg.left || msg.said?.text === "Kajo off") && opted.delete(id)) {
            void media!.consent(own, id, false).catch(() => finish(1));
            streams.get(id)?.session.end();
            streams.delete(id);
          }
          // Do not forward other people's transcripts to the player.
          if (msg.heard || msg.said) return;
          if (msg.you) { msg.past = []; socket.send(JSON.stringify(msg)); return; }
          socket.send(event.data);
        };
      },
      message(_socket, raw) {
        const msg = JSON.parse(String(raw));
        if (msg.state) Object.assign(msg.state, { call: true, voice: true });
        const send = () => upstream.send(JSON.stringify(msg));
        if (upstream.readyState === WebSocket.OPEN) send();
        else upstream.addEventListener("open", send, { once: true });
      },
      close() { void finish(1); },
    },
  });
  player = Bun.spawn([cfg.kajoBinary ?? "target/release/lohko-mcp", "--join", room + "socket#everyone-may-come-in", "--name", name,
    "--session", sessionFile, "--chat", "ws://127.0.0.1:" + bridge.port + path],
    { stdin: "pipe", stdout: "ignore", stderr: "ignore" });
  void player.exited.then(() => finish(1));
  setTimeout(() => { if (!connected) void finish(1); }, 45000);
}
start().catch(() => { console.error("Check player and voice configuration"); void finish(1); });
