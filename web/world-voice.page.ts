// Exercise the full player bridge with a stand-in for the signed-in MCP
// player. This uses a loopback Chat server and real LiveKit and simulated Soniox.
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { Chat } from "./chat";
import { stage } from "./kodama";
import { liveKit } from "./livekit";
import { local, stop } from "./rehearsal";
import { fixture, tone } from "./soniox-fixture";

const language = process.argv[2] ?? "en";
const folder = mkdtempSync("/tmp/world-voice-");
const grant = liveKit(await local(18100)).room();
const chat = new Chat({ most: 2, token: grant });
let complete = false;
let bot: ReturnType<Chat["enter"]>, participant = 0, said = "", received = 0;
const server = Bun.serve({ hostname: "127.0.0.1", port: 0,
  fetch(req, server) {
    if (!server.upgrade(req)) return new Response(null, { status: 403 });
  },
  websocket: {
    message(socket, raw) {
      if (!bot) {
        const first = JSON.parse(String(raw));
        bot = chat.enter({ send: text => socket.send(text), close: () => socket.close() }, first.hello, { signedIn: true });
      } else bot.hear(String(raw));
    },
  },
});
const visitor = chat.enter({ close() {}, send(text) {
  const msg = JSON.parse(text);
  if (msg.you) participant = msg.you;
  if (msg.said && msg.said.from !== participant) said = msg.said.text;
} }, "Visitor", { signedIn: true })!;
const listener = await stage({ report() {}, samples(_id: number, from: number, data: string) {
  if (from !== participant && data && !received) received = Date.now();
  if (from !== participant && !data && received) complete = true;
} });
await listener.join(participant, grant(participant), "world");
writeFileSync(folder + "/fixture", "fixture.invalid made-up");
writeFileSync(folder + "/config", JSON.stringify({ host: "fixture.invalid", players: [folder + "/fixture"],
  kajoBinary: folder + "/player", ...fixture(folder, language) }));
writeFileSync(folder + "/player", `#!/usr/bin/env bun
const s = new WebSocket(process.argv.at(-1));
s.onopen = () => s.send(JSON.stringify({hello:"Kajo (AI)",code:"everyone-may-come-in"}));
s.onmessage = e => { if(JSON.parse(e.data).you) s.send(JSON.stringify({state:{status:"🤖",player:2}})); };
`, { mode: 0o700 });
writeFileSync(folder + "/fixture.ts", `
const Original = WebSocket;
globalThis.WebSocket = class extends Original {
  constructor(url, options) {
    super(url === "wss://fixture.invalid/rooms/the-shared-world/chat" ? "ws://127.0.0.1:${server.port}/" : url, options);
  }
};
`);
const proc = Bun.spawn(["bun", "--preload", folder + "/fixture.ts", "web/world-voice.ts", folder + "/config"],
  { stdout: "pipe", stderr: "inherit" });
let ok = false;
try {
  const ready = await Promise.race([proc.stdout.getReader().read(), Bun.sleep(20000).then(() => null)]);
  if (ready?.value) {
    await listener.play(participant, tone());
    await Bun.sleep(1500);
    if (said || received) throw Error("Speech before opt-in");
    visitor.hear(JSON.stringify({ say: "Kajo on" }));
    await Bun.sleep(1800);
    await listener.play(participant, tone());
    const ended = Date.now();
    for (let i = 0; i < 150 && !complete; i++) await Bun.sleep(100);
    ok = complete && said.includes("Kajo") && received > ended;
    console.log("Player chat:", said, "Audio delay:", received ? received - ended : "missing");
    visitor.hear(JSON.stringify({ say: "Kajo off" }));
    said = ""; received = 0;
    await Bun.sleep(500);
    await listener.play(participant, tone());
    await Bun.sleep(1800);
    if (said || received) throw Error("Speech after opt-out");
  }
} finally {
  proc.kill();
  await proc.exited;
  await listener.close();
  rmSync(folder, { recursive: true, force: true });
  await stop(ok ? 0 : 1);
}
