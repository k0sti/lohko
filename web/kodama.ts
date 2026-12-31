import { Database } from "bun:sqlite";
import { mkdtempSync, rmSync, readFileSync } from "node:fs";

export type Grant = { address: string; token: string };
export type Voices = { address?: string; keyFile: string; voices: string[]; ledger: string; dailyCents: number };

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

export function synthesis(settings: Voices, reserve = budget(settings.ledger, settings.dailyCents)) {
  const endpoint = settings.address ?? process.env.SONIOX_TTS_URL ?? "https://tts-rt.eu.soniox.com/tts";
  if (!/^https:\/\/tts-rt(\.eu)?\.soniox\.com\/tts$/.test(endpoint) &&
      !/^http:\/\/127\.0\.0\.1:\d+\/tts$/.test(endpoint)) throw Error("Invalid speech endpoint");
  const key = readFileSync(settings.keyFile, "utf8").trim();
  if (!key || !settings.voices.length || settings.voices.some(v => !v)) throw Error("Missing speech configuration");
  return async (index: number, language: string, text: string) => {
    if (!reserve()) throw Error("budget");
    const result = await fetch(endpoint, {
      method: "POST", headers: { Authorization: "Bearer " + key, "Content-Type": "application/json" },
      body: JSON.stringify({ model: "tts-rt-v2", language, voice: settings.voices[index % settings.voices.length],
        text: shorten(text), audio_format: "pcm_s16le", sample_rate: 48000 }),
      signal: AbortSignal.timeout(12000), redirect: "error",
    });
    if (!result.ok) throw Error("TTS");
    const pcm = Buffer.from(await result.arrayBuffer());
    if (!pcm.length || pcm.length % 2 || pcm.length > 96000 * 30) throw Error("audio");
    return pcm;
  };
}

export async function bundle(name: string) {
  const result = await Bun.build({ entrypoints: [import.meta.dir + "/" + name], target: "browser" });
  if (!result.success) throw Error("Install web dependencies first");
  return result.outputs[0].text();
}

export async function stage(callbacks: Record<string, Function> = {}) {
  const { chromium } = await import("playwright-core");
  const script = await bundle("kodama-media.js");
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
    await page.evaluate(async code => {
      (window as any).bots = await import(URL.createObjectURL(new Blob([code], { type: "text/javascript" })));
    }, script);
    return {
      join: (id: number, grant: Grant, listen: boolean | "world" | "consent" = false) => page.evaluate(args => (window as any).bots.join(args), { id, ...grant, listen }),
      consent: (id: number, from: number, enabled: boolean) =>
        page.evaluate(args => (window as any).bots.consent(args), { id, from, enabled }),
      play: (id: number, pcm: Buffer) => page.evaluate(args => (window as any).bots.play(args), { id, data: pcm.toString("base64") }),
      close: () => browser.close(),
    };
  } catch (error) { await browser.close(); throw error; }
}

// A short lease shared by the two player processes. A crashed speaker
// cannot reserve the microphone beyond the maximum synthesis + audio time.
export function microphone(file: string) {
  const db = new Database(file);
  db.run("CREATE TABLE IF NOT EXISTS microphone(id INTEGER PRIMARY KEY, holder TEXT, until INTEGER)");
  const acquire = db.query(`INSERT INTO microphone VALUES(1, ?, unixepoch()+50)
    ON CONFLICT(id) DO UPDATE SET holder=excluded.holder, until=excluded.until WHERE until<=unixepoch()`);
  const release = db.query("DELETE FROM microphone WHERE holder=?");
  return () => {
    const id = crypto.randomUUID();
    if (!acquire.run(id).changes) return;
    return () => release.run(id);
  };
}
