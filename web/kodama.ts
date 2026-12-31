import { Database } from "bun:sqlite";
import { mkdtempSync, rmSync, readFileSync } from "node:fs";

export type Grant = { address: string; token: string };
export type Voices = { address?: string; keyFile: string; voices: string[]; ledger: string; dailyCents: number; style?: string };

// Reserve a cent per request before network I/O, including failed attempts.
// SQLite shares the allowance across processes, worlds and restarts.
export function budget(file: string, cents: number, period?: string) {
  if (!Number.isSafeInteger(cents) || cents < 1) throw Error("Invalid voice budget");
  const db = new Database(file);
  db.run("CREATE TABLE IF NOT EXISTS speech(day TEXT PRIMARY KEY, spent INTEGER NOT NULL)");
  const take = db.query(`INSERT INTO speech VALUES(coalesce(?,date('now')),1)
    ON CONFLICT(day) DO UPDATE SET spent=spent+1 WHERE spent < ?`);
  return () => take.run(period ?? null, cents).changes === 1;
}

export const shorten = (text: string) => Array.from(text).slice(0, 200).join("");

// Soniox reads words in brackets as how to speak: "[softly] [whispering]". Only the settings may say
// that, so brackets in what an AI wrote are taken out.
export const styled = (style: string | undefined, text: string) =>
  (style ? style + " " : "") + text.replace(/[\[\]]/g, "");

/** A tenth of a second at 48 kHz. Less at a time only makes work. */
const PIECE = 9600;

/** The pieces of a sound as they come, each of whole samples. */
export async function* pieces(body: AsyncIterable<Uint8Array>) {
  let rest = Buffer.alloc(0), all = 0;
  for await (const part of body) {
    all += part.length;
    if (all > 96000 * 30) throw Error("audio");
    rest = Buffer.concat([rest, part]);
    if (rest.length < PIECE) continue;
    const whole = rest.length & ~1;
    yield rest.subarray(0, whole);
    rest = rest.subarray(whole);
  }
  if (!all || rest.length % 2) throw Error("audio");
  if (rest.length) yield rest;
}

/** The whole sound at once. */
export function synthesis(settings: Voices, reserve?: () => boolean) {
  const say = streaming(settings, reserve);
  return async (index: number, language: string, text: string) => {
    const all: Buffer[] = [];
    for await (const piece of say(index, language, text)) all.push(piece);
    return Buffer.concat(all);
  };
}

export function streaming(settings: Voices, reserve = budget(settings.ledger, settings.dailyCents)) {
  const endpoint = settings.address ?? process.env.SONIOX_TTS_URL ?? "https://tts-rt.eu.soniox.com/tts";
  if (!/^https:\/\/tts-rt(\.eu)?\.soniox\.com\/tts$/.test(endpoint) &&
      !/^http:\/\/127\.0\.0\.1:\d+\/tts$/.test(endpoint)) throw Error("Invalid speech endpoint");
  const key = readFileSync(settings.keyFile, "utf8").trim();
  if (!key || !settings.voices.length || settings.voices.some(v => !v)) throw Error("Missing speech configuration");
  return async function* (index: number, language: string, text: string) {
    if (!reserve()) throw Error("budget");
    const result = await fetch(endpoint, {
      method: "POST", headers: { Authorization: "Bearer " + key, "Content-Type": "application/json" },
      body: JSON.stringify({ model: "tts-rt-v2", language, voice: settings.voices[index % settings.voices.length],
        text: styled(settings.style, shorten(text)), audio_format: "pcm_s16le", sample_rate: 48000 }),
      signal: AbortSignal.timeout(30000), redirect: "error",
    });
    if (!result.ok || !result.body) throw Error("TTS");
    yield* pieces(result.body as any);
  };
}

export async function bundle(name: string) {
  const result = await Bun.build({ entrypoints: [import.meta.dir + "/" + name], target: "browser" });
  if (!result.success) throw Error("Install web dependencies first");
  return result.outputs[0].text();
}

export async function stage(callbacks: Record<string, Function> = {}) {
  const { chromium } = await import("playwright-core");
  const script = await bundle("kodama-media.js"), worklet = await bundle("whisper.js");
  const profile = mkdtempSync("/tmp/lohko-voices-");
  const browser = await chromium.launch({ env: { PATH: process.env.PATH, HOME: profile, XDG_CONFIG_HOME: profile }, executablePath: Bun.which("chromium") ?? undefined,
    args: ["--autoplay-policy=no-user-gesture-required", "--disable-background-timer-throttling"] }).catch(e => { rmSync(profile, { recursive: true, force: true }); throw e; });
  browser.on("disconnected", () => rmSync(profile, { recursive: true, force: true }));
  try {
    const page = await browser.newPage();
    if (process.argv.includes("--smoke")) page.on("pageerror", e => console.error("browser", e.name));
    const origin = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Response("<!doctype html>", { headers: { "Content-Type": "text/html" } }) });
    try { await page.goto(origin.url.href); } finally { origin.stop(true); }
    for (const [name, fn] of Object.entries(callbacks)) await page.exposeFunction(name, fn as any);
    await page.evaluate(async ({ code, worklet }) => {
      (window as any).bots = await import(URL.createObjectURL(new Blob([code], { type: "text/javascript" })));
      (window as any).bots.prepare(worklet);
    }, { code: script, worklet });
    return {
      leave: (id: number) => page.evaluate(id => (window as any).bots.leave(id), id),
      join: (id: number, grant: Grant, listen: boolean | "world" = false) => page.evaluate(args => (window as any).bots.join(args), { id, ...grant, listen }),
      hush: (id: number) => page.evaluate(id => (window as any).bots.hush(id), id),
      play: (id: number, pcm: Buffer, whisper = 0) => page.evaluate(args => (window as any).bots.play(args), { id, data: pcm.toString("base64"), whisper }),
      close: () => browser.close(),
    };
  } catch (error) { await browser.close(); throw error; }
}
