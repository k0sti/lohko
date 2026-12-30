import { mkdtempSync, rmSync, writeFileSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { liveKit } from "./livekit";
import { soniox, type Hearing } from "./chat";
import { stage, synthesis, bundle } from "./kodama";
import { Circle, same, sentences } from "./circle";

const fake = process.argv[2] === "--local";
const measure = process.argv.includes("--measure");
const smoke = process.argv.includes("--smoke");
const lifetime = 1800000;
const directory = mkdtempSync(tmpdir() + "/voices-");
let child: Bun.Subprocess | undefined, bots: Awaited<ReturnType<typeof stage>> | undefined;
let stopping = false;
async function stop(code = 0) {
  if (stopping) return;
  stopping = true;
  child?.kill();
  if (child) await Promise.race([child.exited, Bun.sleep(2000)]);
  rmSync(directory, { recursive: true, force: true });
  await Promise.race([bots?.close(), Bun.sleep(2000)]);
  process.exit(code);
}
process.on("SIGINT", () => stop());
process.on("SIGTERM", () => stop());
setTimeout(() => stop(smoke ? 1 : 0), smoke ? 90000 : lifetime);

async function local() {
  const keyFile = directory + "/id", secretFile = directory + "/fixture";
  const fixture = crypto.randomUUID();
  writeFileSync(keyFile, "fixture");
  writeFileSync(secretFile, fixture);
  const config = directory + "/server.yaml";
  writeFileSync(config, `port: 17880
bind_addresses: ["127.0.0.1"]
rtc:
  tcp_port: 17881
  udp_port: 17882
  use_external_ip: false
  enable_loopback_candidate: true
keys:
  fixture: ${fixture}
`);
  child = Bun.spawn(["livekit-server", "--config", config], { stdout: "ignore", stderr: "ignore" });
  await Bun.sleep(900);
  if (child.exitCode !== null) throw Error("local server");
  return { address: "ws://127.0.0.1:17880", keyFile, secretFile };
}

async function synthetic(index: number, language: string, text: string) {
  const wav = Bun.spawnSync(["espeak-ng", "--stdout", "-v", language + (index ? "+f3" : "+m2"), text]);
  const raw = Bun.spawnSync(["ffmpeg", "-loglevel", "error", "-i", "-", "-ar", "48000", "-f", "s16le", "-"], { stdin: wav.stdout });
  if (!raw.stdout.length) throw Error("synthetic voice");
  return raw.stdout;
}

async function start() {
  const config = fake ? { livekit: await local() } : await Bun.file(process.argv[2]).json();
  const grant = liveKit(config.livekit).room();
  let credits = measure ? 80 : 50;
  const reserve = () => credits-- > 0;
  if (!fake && new Set(config.speak.voices.slice(0, 2)).size !== 2) throw Error("voices");
  const say = fake ? synthetic : synthesis(config.speak, reserve);
  const hear = !fake && soniox({ key: readFileSync(config.hear.keyFile, "utf8").trim(), languages: ["fi", "en"] });
  const player = () => ({ phase: "Quiet", connection: "Joining", said: "—", heard: "—", stt: "—", delay: "—" });
  const players = [player(), player(), player()];
  const circle = new Circle(), results: string[] = [];
  let status = "Joining", language: "fi" | "en" = process.argv.includes("--en") ? "en" : "fi";
  let queue = Promise.resolve(), replies = 0;
  let received: ((id: number, s: string) => void) | undefined;
  function speak(id: number, text: string, since = 0) {
    queue = queue.then(async () => {
      const p = players[id];
      p.said = text;
      p.phase = "Synthesizing";
      const bytes = await say(id - 1, language, text);
      if (since) p.delay = Date.now() - since + " ms to publish";
      p.phase = "Publishing";
      await bots!.play(id, bytes);
      p.phase = "Quiet";
    }).catch(() => { players[id].phase = credits <= 0 ? "Budget reached" : "TTS or publication failed"; });
    return queue;
  }
  const streams = new Map<number, { session?: ReturnType<Hearing>; last: number; length: number }>();
  function samples(id: number, from: number, data: string) {
    let stream = streams.get(from);
    const p = players[id], human = from > 2;
    if (!stream) {
      if (!data || (human && measure)) return;
      if (!fake && !reserve()) { status = "Budget reached"; return; }
      p.stt = "Receiving audio";
      const current = { last: Date.now(), length: 0 };
      const finish = (words: string, done: boolean) => {
        if (!done) return;
        p.heard = words || "(nothing)";
        p.stt = words ? Date.now() - current.last + " ms" : "No transcript";
        if (measure) { received?.(from, words); return; }
        if (human && !fake) language = /[äö]|\b(moi|hei|miten|kiitos|on|terve)\b/i.test(words) ? "fi" : "en";
        const reply = circle.answer(words, human, language);
        if (reply) {
          status = "Conversation";
          replies++;
          void speak(id, reply, current.last);
        } else if (words && !circle.remaining) {
          status = "Three replies · waiting for a person";
          if (smoke) {
            console.log("Received four LiveKit utterances, replies:", replies, players[1].connection, players[2].connection);
            void stop(replies === 3 ? 0 : 1);
          }
        }
      };
      const session = hear ? hear(human ? "auto" : language, finish) : {
        sound() {}, end() { finish(human ? "Hello (mock)" : players[from].said, true); },
      };
      stream = Object.assign(current, { session });
      streams.set(from, stream);
    }
    if (data) {
      const bytes = Buffer.from(data, "base64");
      stream.length += bytes.length;
      stream.last = Date.now() - 700;
      stream.session?.sound(bytes);
      if (stream.length < 960000) return;
    }
    streams.delete(from);
    stream.session?.end();
  }
  const media = bots = await stage({ samples, report(id: number, state: string, route: string) {
    players[id].connection = state + " · " + route;
  } });
  await Promise.all([1, 2].map(id => media.join(id, grant(id), true)));
  const client = await bundle("rehearsal.js");
  const path = "/" + crypto.randomUUID() + "/";
  let next = 3;
  const server = Bun.serve({ hostname: "127.0.0.1", port: 0, development: false, fetch(request) {
    const url = new URL(request.url);
    if (url.hostname !== "127.0.0.1" || !url.pathname.startsWith(path)) return new Response(null, { status: 404 });
    const headers = { "Cache-Control": "no-store", "Referrer-Policy": "no-referrer" };
    switch (url.pathname.slice(path.length)) {
      case "": return new Response(Bun.file(import.meta.dir + "/rehearsal.html"), { headers });
      case "client.js": return new Response(client, { headers: { ...headers, "Content-Type": "text/javascript" } });
      case "state": return Response.json({ players, results, status: (fake ? "Mock STT · " : "Soniox · ") + status }, { headers });
      case "join": if (next < 20) return Response.json(grant(next++), { headers });
    }
    return new Response(null, { status: 404 });
  } });
  console.log(server.url.origin + path);
  status = "Ready";
  await Bun.sleep(1700);
  if (!measure) return speak(1, sentences[language][0]);
  async function leg(id: number, text: string) {
    if (!text) return "";
    const transcript = new Promise<string>(resolve => {
      received = (from, words) => { if (from === id) resolve(words); };
    });
    await speak(id, text);
    const heard = await Promise.race([transcript, Bun.sleep(12000).then(() => "")]);
    received = undefined;
    return heard;
  }
  for (language of ["fi", "en"] as const) {
    let score = 0;
    for (const line of sentences[language]) {
      const heard = await leg(1, line);
      const back = await leg(2, heard);
      if (same(line, heard) && same(line, back)) score++;
      results.push(language + " · " + line + " → " + (heard || "timeout") + " → " + (back || "timeout"));
      console.log(results.at(-1));
    }
    results.push(language + " exact " + score + "/10" + (fake ? " (mock)" : ""));
    console.log(results.at(-1));
  }
  status = "Complete";
  if (fake) await stop();
}
start().catch(() => { console.error("Could not start. Check LiveKit, voice settings and browser dependencies."); void stop(1); });
