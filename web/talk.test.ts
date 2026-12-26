// Talks to the guide robot in a browser, and lets two people hear each other. The microphone is a
// file, and what costs money or needs a key is stood in for. With LOHKO_LIVEKIT, the voices go
// through that server of LiveKit, and `just voice` has built the host.
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Page } from "playwright-core";

const release = join(import.meta.dir, "../target/release");
const guide = join(import.meta.dir, "../app/tests/apps/guide");
const folder = mkdtempSync(join(tmpdir(), "lohko-talk-"));
let failed = 0;
const check = (ok: boolean, what: string, more = "") => {
  console.log(`${ok ? "ok    " : "FAILED"} ${what}${ok ? "" : ` ${more}`}`);
  if (!ok) failed++;
};

/** A WAV file with one tone after another: seconds and how loud. */
function wav(name: string, parts: [number, number][]) {
  const rate = 48000, samples = parts.flatMap(([s, l]) => Array.from({ length: s * rate }, (_, i) => Math.sin(i * 0.05) * l * 32767));
  const bytes = Buffer.alloc(44 + samples.length * 2);
  bytes.write("RIFF"); bytes.writeUInt32LE(36 + samples.length * 2, 4); bytes.write("WAVEfmt ", 8);
  [16, 0x10001, rate, rate * 2].forEach((v, i) => bytes.writeUInt32LE(v, 16 + i * 4));
  bytes.writeUInt32LE(0x100002, 32); bytes.write("data", 36); bytes.writeUInt32LE(samples.length * 2, 40);
  samples.forEach((v, i) => bytes.writeInt16LE(Math.round(v), 44 + i * 2));
  writeFileSync(join(folder, name), bytes);
  return join(folder, name);
}
const spoken = wav("microphone.wav", [[2, 0.4], [2, 0]]), answer = wav("answer.wav", [[1.5, 0.3]]);

// Claude, as far as this needs it.
const asked: any[] = [];
const claude = Bun.serve({
  port: 0, hostname: "127.0.0.1",
  async fetch(request) {
    const body = await request.json();
    asked.push(body);
    const first = asked.length === 1;
    return Response.json({
      id: "msg_1", type: "message", role: "assistant", model: body.model, stop_sequence: null, usage: { input_tokens: 9, output_tokens: 9 },
      stop_reason: first ? "tool_use" : "end_turn",
      content: first ? [{ type: "tool_use", id: "toolu_1", name: "point_to", input: { name: "pier" } }] : [{ type: "text", text: "The pier is on the left." }],
    });
  },
});
const settings = join(folder, "host.toml");
const livekit = process.env.LOHKO_LIVEKIT;
writeFileSync(settings, `
[say]
with = "command"
run = ["cat", "${answer}"]
[hear]
with = "command"
run = ["echo", "Where is the pier?"]
[ask]
key = "only-for-tests"
address = "${claude.url.origin}"
${livekit ? `[voice]\naddress = "${livekit}"\nkey = "testkey"\nsecret = "a-secret-only-for-tests-0123456789abcdef"` : ""}
`);
process.env.LOHKO_HOST = settings;
const { serve } = await import("./serve");
const server = serve(0);
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM ?? Bun.which("chromium") ?? undefined,
  args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream", `--use-file-for-fake-audio-capture=${spoken}`, "--autoplay-policy=no-user-gesture-required"],
});
const errors: string[] = [];
async function open(size = { width: 1280, height: 800 }) {
  const page = await (await browser.newContext({ viewport: size })).newPage();
  page.on("pageerror", (e) => errors.push(e.message));
  await page.addInitScript(() => {
    // A real gamepad on the desk must not play along.
    navigator.getGamepads = () => [];
    // Which microphones are on, and one that waits for the person's answer.
    const all = [] as MediaStream[], devices = navigator.mediaDevices, open = devices.getUserMedia.bind(devices);
    (window as any).microphones = () => all.filter((s) => s.getTracks().some((t) => t.readyState === "live")).length;
    devices.getUserMedia = async (what) => {
      await (window as any).question;
      const stream = await open(what);
      all.push(stream);
      return stream;
    };
    // All that was shown, as a slow page can be looked at too late.
    const seen = (window as any).seen = new Set<string>();
    new MutationObserver(() => document.querySelectorAll("body *").forEach((e) => {
      if (!e.children.length && e.textContent!.startsWith("words: ")) seen.add(e.textContent!);
    })).observe(document, { subtree: true, childList: true, characterData: true });
    // Listens beside the speakers, in the thread of the sound: without a graphics card, pictures
    // can block the page for seconds, and then the sound is only there for a moment.
    const peaks = (window as any).peaks = [] as [number, number][];
    const code = URL.createObjectURL(new Blob([`registerProcessor("peak", class extends AudioWorkletProcessor {
      process([input]) {
        const most = input[0]?.reduce((most, v) => Math.max(most, Math.abs(v)), 0) ?? 0;
        if (most > 0.02) this.port.postMessage([currentTime, most]);
        return true;
      }
    });`], { type: "text/javascript" }));
    const connect = AudioWorkletNode.prototype.connect as any;
    AudioWorkletNode.prototype.connect = function (this: AudioWorkletNode, to: any) {
      const context = (window as any).sound = this.context;
      context.audioWorklet.addModule(code).then(() => {
        const peak = new AudioWorkletNode(context, "peak", { numberOfOutputs: 0 });
        peak.port.onmessage = ({ data }) => peaks.push(data);
        connect.call(this, peak);
      });
      return connect.call(this, to);
    } as any;
  });
  await page.goto(`${server.url}app.html`);
  await page.waitForSelector("html[data-ready]");
  return page;
}
/** Is anything heard from now on? */
const hears = async (page: Page, seconds: number, before = 0) => {
  const from = await page.evaluate(() => (window as any).sound?.currentTime ?? 0) - before;
  return page.waitForFunction((from) => (window as any).peaks.some(([time]: [number, number]) => time > from), from, { timeout: seconds * 1000, polling: 50 }).then(() => true, () => false);
};
const words = (page: Page, text: string, seconds = 8) => page.waitForFunction((t) => [...(window as any).seen].some((s: string) => s.startsWith(t)), `words: "${text}`, { timeout: seconds * 1000 }).then(() => true, () => false);
const log = async (page: Page) => `${await page.locator("#log").textContent()} ${await page.getByText(/^words:/).textContent().catch(() => "")}`;

try {
  const page = await open();
  await page.setInputFiles("#folder", guide);
  const talk = page.getByRole("button", { name: "Talk to the robot" });
  await talk.waitFor();
  check((await page.locator("#why").textContent())!.includes("The robot hears you when you talk to it"), "the page tells why an app asks for something");
  await talk.click();
  check(await words(page, "Good day."), "the robot answers in writing when nothing is allowed", await log(page));

  await page.getByRole("button", { name: "Allow speech" }).click();
  await page.getByRole("button", { name: "Allow mind" }).click();
  await talk.click();
  check(await words(page, "I am listening"), "it listens when it may", await log(page));
  check(await words(page, "The pier is on the left.", 15), "it hears, thinks and answers", await log(page));
  check(await hears(page, 15, 3), "and is heard", await log(page));
  // The recording of the microphone starts anew, so it can be asked again.
  check(asked.length >= 2 && asked[0].system.includes("guide robot") && asked[0].messages.at(-1).content.includes?.("pier") !== false, "the model got what was said", JSON.stringify(asked));
  await page.locator("#picture").screenshot({ path: join(import.meta.dir, "../output/app-guide.png") });

  const microphones = (many: number) => page.waitForFunction((many) => (window as any).microphones() === many, many, { timeout: 8000 }).then(() => true, () => false);
  const speech = page.getByRole("button", { name: "Allow speech" });
  check(await microphones(0), "the microphone is off when the person has stopped");
  await talk.click();
  check(await microphones(1), "it is on while the app listens", await log(page));
  await speech.click();
  check(await microphones(0), "it goes off when the person takes it back", await log(page));
  await speech.click();
  await page.evaluate(() => { (window as any).question = new Promise((f) => { (window as any).agree = f; }); });
  await talk.click();
  await page.waitForTimeout(500);
  await speech.click();
  await page.evaluate(() => (window as any).agree());
  await page.waitForTimeout(1000);
  check(await microphones(0), "it stays off when the browser's question is answered too late", await log(page));

  for (const headers of [{}, { origin: "https://example.com", "sec-fetch-site": "cross-site" }, { origin: "null", "sec-fetch-site": "same-origin" }]) {
    const reply = await fetch(`${server.url}services`, { headers: headers as Record<string, string> });
    check(reply.status === 403, "nobody else gets to the services", String(reply.status));
  }
  await page.close();

  if (livekit) {
    const start = (port: string) => Bun.spawn([join(release, "lohko-host"), guide, `127.0.0.1:${port}`, "--invitation", "come-in", "--allow", "voice", "--services", settings], { stdout: "pipe", stderr: "inherit" });
    let host = start("0");
    try {
      const { value } = await host.stdout.getReader().read();
      const link = /ws:\S+/.exec(new TextDecoder().decode(value))![0];
      const small = { width: 360, height: 360 };
      const [ann, ben] = [await open(small), await open(small)];
      for (const [page, name] of [[ann, "Ann"], [ben, "Ben"]] as const) {
        await page.locator("#link").fill(link);
        await page.locator("#name").fill(name);
        await page.getByRole("button", { name: "Join" }).click();
        await page.getByRole("button", { name: "Allow voice" }).waitFor({ timeout: 40000 })
          .catch(async () => { throw new Error(`${name} is not in: ${await page.locator("main").innerText()}`); });
      }
      await ann.getByRole("button", { name: "Allow voice" }).click();
      check(await ben.getByText("voice.loudness: ").first().waitFor({ timeout: 40000 }).then(() => true, () => false), "Ben sees that Ann speaks", await log(ann));
      check(!await hears(ben, 2), "but doesn't hear it before allowing voices");
      await ben.getByRole("button", { name: "Allow voice" }).click();
      check(await hears(ben, 60), "then Ben hears Ann", await log(ben));
      check(await hears(ann, 60), "and Ann hears Ben", await log(ann));
      host.kill();
      await host.exited;
      await ann.waitForTimeout(3000);
      check(!await hears(ann, 2), "nobody is heard when the host is gone");
      host = start(new URL(link).port);
      check(await hears(ben, 60), "Ben hears Ann again when it is back", await log(ben));
      check(await hears(ann, 60), "and Ann hears Ben", await log(ann));
      await ben.getByRole("button", { name: "Allow voice" }).click();
      await ann.waitForTimeout(2500);
      check(!await hears(ann, 5), "and no longer when Ben takes it back");
    } finally {
      host.kill();
      await host.exited;
    }
  } else console.log("LOHKO_LIVEKIT is not set: voices are not tested");
  check(!errors.length, "no errors in the pages", errors.join("\n"));
} catch (error) {
  console.log(error);
  failed++;
} finally {
  await browser.close();
  server.stop(true);
  claude.stop(true);
  rmSync(folder, { recursive: true });
}
process.exit(failed ? 1 : 0);
