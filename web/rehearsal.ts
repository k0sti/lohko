import { answer } from "./answer";
import { fixture } from "./soniox-fixture";
import { mkdtempSync, rmSync, writeFileSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { liveKit } from "./livekit";
import { soniox, type Hearing } from "./chat";
import { stage, synthesis, bundle } from "./kodama";
import { Circle, same, sentences } from "./circle";

const fake = process.argv[2] === "--local";
const one = process.argv.includes("--one");
const measure = process.argv.includes("--measure");
const smoke = process.argv.includes("--smoke");
const lifetime = 1800000;
const directory = mkdtempSync(tmpdir() + "/voices-");
let child: Bun.Subprocess | undefined, bots: Awaited<ReturnType<typeof stage>> | undefined;
let stopping = false;
export async function stop(code = 0) {
  if (stopping) return;
  stopping = true;
  child?.kill("SIGKILL");
  if (child) await Promise.race([child.exited, Bun.sleep(2000)]);
  rmSync(directory, { recursive: true, force: true });
  await Promise.race([bots?.close(), Bun.sleep(2000)]);
  process.exit(code);
}
process.on("SIGINT", () => stop());
process.on("SIGTERM", () => stop());
setTimeout(() => stop(smoke ? 1 : 0), smoke ? 90000 : lifetime);

export async function local(port = 17980) {
  const keyFile = directory + "/id", secretFile = directory + "/fixture";
  const fixture = crypto.randomUUID();
  writeFileSync(keyFile, "fixture");
  writeFileSync(secretFile, fixture);
  const config = directory + "/server.yaml";
  writeFileSync(config, `port: ${port}
bind_addresses: ["127.0.0.1"]
rtc:
  tcp_port: ${port + 1}
  udp_port: ${port + 2}
  use_external_ip: false
  enable_loopback_candidate: true
keys:
  fixture: ${fixture}
`);
  child = Bun.spawn(["livekit-server", "--config", config], { stdout: "ignore", stderr: "ignore" });
  await Bun.sleep(900);
  if (child.exitCode !== null) throw Error("local server");
  return { address: "ws://127.0.0.1:" + port, keyFile, secretFile };
}

async function start() {
  if (one && measure) throw Error("Choose one or measure");
  const config = fake ? { livekit: await local(), ...fixture(directory) } : await Bun.file(process.argv[2]).json();
  // The short check can run with only the existing rooms hearing settings.
  if (measure && !config.speak) config.speak = { keyFile: config.hear.keyFile, voices: ["Adrian"] };
  const grant = liveKit(config.livekit ?? await local()).room();
  let credits = measure ? 80 : 50;
  const reserve = () => credits-- > 0;
  if (!measure && !one && new Set(config.speak.voices.slice(0, 2)).size !== 2) throw Error("voices");
  const say = synthesis(config.speak, reserve);
  const hear = soniox({ address: config.hear.address, key: readFileSync(config.hear.keyFile, "utf8").trim(), languages: ["fi", "en"] });
  const player = () => ({ phase: "Quiet", connection: "Joining", said: "—", heard: "—", stt: "—", delay: "—" });
  const players = [player(), player(), player()];
  const circle = new Circle(), results: string[] = [];
  let status = "Joining", language: "fi" | "en" = process.argv.includes("--en") ? "en" : "fi";
  let queue = Promise.resolve(), replies = 0;
  let received: ((id: number, s: string) => void) | undefined;
  let lastEnd = 0, latency = 0, generated = 0;
  function speak(id: number, text: string, since = 0) {
    queue = queue.then(async () => {
      const p = players[id];
      p.said = text;
      p.phase = "Synthesizing";
      const bytes = await say(id - 1, language, text);
      generated += bytes.length / 96000;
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
      if (measure && from === 2 && lastEnd) latency = Date.now() - lastEnd;
      if (!fake && !reserve()) { status = "Budget reached"; return; }
      p.stt = "Receiving audio";
      const current = { last: Date.now(), length: 0 };
      const finish = (words: string, done: boolean) => {
        if (!done) return;
        p.heard = words || "(nothing)";
        p.stt = words ? Date.now() - current.last + " ms" : "No transcript";
        if (measure) {
          if (from === 1) lastEnd = current.last;
          received?.(from, words);
          return;
        }
        if (human && !fake) language = /[äö]|\b(moi|hei|miten|kiitos|on|terve)\b/i.test(words) ? "fi" : "en";
        if (one && words) {
          const reply = answer(words, "Kajo");
          language = reply.language;
          void speak(id, reply.text, current.last);
          return;
        }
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
      const session = hear(human ? "auto" : language, finish);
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
  await Promise.all((one ? [1] : [1, 2]).map(id => media.join(id, grant(id), true)));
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
      case "state": return Response.json({ one, players, results, status: (fake ? "Mock STT · " : "Soniox · ") + status }, { headers });
      case "join": if (!measure && next < 20) return Response.json(grant(next++), { headers });
    }
    return new Response(null, { status: 404 });
  } });
  if (!measure) console.log(server.url.origin + path);
  status = "Ready";
  await Bun.sleep(1700);
  if (one) { status = "Kajo is listening"; return; }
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
      latency = lastEnd = 0;
      const heard = await leg(1, line);
      const back = await leg(2, heard);
      if (same(line, heard) && same(line, back)) score++;
      results.push(language + " · " + line + " → " + (heard || "timeout") + " → " + (back || "timeout") + " · " + (latency ? latency + " ms" : "no reply"));
      console.log(results.at(-1));
    }
    results.push(language + " exact " + score + "/10" + (fake ? " (mock)" : ""));
    console.log(results.at(-1));
  }
  console.log("Generated speech", Math.round(generated), "s");
  status = "Complete";
  await stop();
}
if (import.meta.main) start().catch(() => { console.error("Could not start. Check LiveKit, voice settings and browser dependencies."); void stop(1); });
