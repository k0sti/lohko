// Independent publisher for the standing world. No player sessions, human
// audio or microphone grants from browsers are used here.
import { readFileSync } from "node:fs";
import { budget, stage, streaming } from "./kodama";
import { type Line, socketPath } from "./ai-lines";

export type Settings = { enabled: boolean; accounts: Record<string, string>; eveningCents?: number; style?: string; whisper?: number };
type Media = Pick<Awaited<ReturnType<typeof stage>>, "join" | "play" | "leave"> & { hush?: (id: number) => Promise<unknown> };

/** What has waited longer than this to be said, in milliseconds, answers what nobody asks any more. */
const STALE = 8000;

/** How much of a whisper the AIs speak in, in hundredths, unless the settings say something else. Made here
    by whisper.js of a normal voice: the voices of Soniox hardly change when they are told to whisper. */
export const WHISPER = 70;

export function parts(text: string) {
  const chars = Array.from(text);
  const chunks: string[] = [];
  while (chars.length > 200) {
    let n = 200;
    while (n > 0 && !/\s/u.test(chars[n - 1])) n--;
    chunks.push(chars.splice(0, n || 200).join(""));
  }
  if (chars.length) chunks.push(chars.join(""));
  return chunks;
}

// Short chat lines have no language tag. Prefer English when there are
// explicit English words even if the addressee has a Finnish name.
export function language(text: string) {
  const words = text.toLowerCase().match(/\p{L}+/gu) ?? [];
  const en = words.filter(w => /^(i|hello|hi|please|the|is|it|you|your|yes|no|come|can|let|to|a|what|where|there|how|happy|new|year|thanks|and|we|are|see|at|good|welcome|in|my|here|this|that|great)$/.test(w)).length;
  const fi = words.filter(w => /[äö]|^(hei|moi|terve|kyllä|ei|on|olen|olet|toki|kuka|miten|tule|tori|joo|kiitos|uutta|vuotta|tervetuloa|sinun|me|ja|se|iltaa|huomenta|kuuluu|mitä|nähdään|torilla|hyvin|sinulle|hauskaa|juhlat)$/.test(w)).length;
  return fi > en ? "fi" : "en";
}

export function publisher(media: Media, settings: () => Settings,
  speak: (voice: string, language: string, text: string, limit: number, style: string) => Promise<Buffer> | AsyncIterable<Buffer>) {
  const active = new Map<number, symbol>();
  // The newest line of each. An older one is not said after it, nor said to its end.
  const newest = new Map<number, symbol>();
  const joined = new WeakSet<symbol>();
  let queue = Promise.resolve(), pending = 0, world = "";

  function selected(account: string) {
    const cfg = settings();
    const voice = cfg.enabled === true && Object.hasOwn(cfg.accounts, account) && cfg.accounts[account];
    if (typeof voice !== "string" || !voice) return;
    return { voice, limit: cfg.eveningCents ?? 300, style: cfg.style ?? "",
      whisper: Math.max(0, Math.min(100, Number(cfg.whisper ?? WHISPER) || 0)) / 100 };
  }

  return (line: Line) => {
    const { id, account, text, grant } = line;
    if (world !== line.world) {
      for (const old of active.keys()) void media.leave(old).catch(() => {});
      active.clear();
      world = line.world;
    }
    if (!text || !grant) {
      if (active.delete(id)) void media.leave(id).catch(() => {});
      return queue;
    }
    if (pending >= 32 || !selected(account)) return queue;
    const existing = active.get(id);
    const current = existing ?? Symbol();
    active.set(id, current);
    const turn = Symbol(), asked = performance.now();
    if (newest.has(id)) void media.hush?.(id).catch(() => {});
    newest.set(id, turn);
    const over = () => active.get(id) !== current || newest.get(id) !== turn;
    pending++;
    queue = queue.then(async () => {
      if (active.get(id) !== current) return;
      if (!joined.has(current)) { joined.add(current); await media.join(id, grant, false); }
      if (over() || performance.now() - asked > STALE) return;
      for (const part of parts(text)) {
        const config = selected(account);
        if (!config || over()) return;
        const sound = speak(config.voice, language(text), part, config.limit, config.style);
        // It is heard while the rest is still made.
        const playing: Promise<unknown>[] = [], began = performance.now();
        for await (const pcm of Symbol.asyncIterator in sound ? sound : [await sound]) {
          if (over() || selected(account)?.voice !== config.voice) return;
          // Where the time goes, and nothing of what is said.
          if (!playing.length) console.log(`AI speech: waited ${Math.round(began - asked)} ms, first sound after ${Math.round(performance.now() - began)} ms more`);
          const piece = media.play(id, pcm, config.whisper);
          piece.catch(() => {});
          playing.push(piece);
        }
        await Promise.all(playing);
      }
    }).catch(() => {
      console.error("AI voice unavailable or evening allowance reached");
      if (active.get(id) === current) {
        active.delete(id);
        return media.leave(id).catch(() => {});
      }
    }).finally(() => { pending--; if (newest.get(id) === turn) newest.delete(id); });
    return queue;
  };
}

export function listen(path: string, accept: (line: Line) => unknown) {
  return Bun.serve({ unix: path, development: false, maxRequestBodySize: 16384,
    async fetch(req) {
      try {
        if (req.method !== "POST") return new Response(null, { status: 405 });
        accept(await req.json());
        return new Response(null, { status: 204 });
      } catch { return new Response(null, { status: 503 }); }
    },
  });
}

async function start() {
  // The settings of the rooms, for the key of Soniox, and who speaks with which voice. That one is read before each part.
  const [rooms = "/etc/lohko/rooms.json", voices = "/etc/lohko/ai-voices.json"] = process.argv.slice(2);
  const { hear } = await Bun.file(rooms).json();
  const settings = () => JSON.parse(readFileSync(voices, "utf8")) as Settings;
  const ledger = "/var/lib/lohko-voices/new-year.sqlite";
  const media = await stage();
  let last = 0, take: () => boolean;
  const serve = listen(socketPath, publisher(media, settings, (voice, lang, text, limit, style) => {
    if (!Number.isSafeInteger(limit) || limit <= 0) throw Error("budget");
    if (last !== limit) {
      take = budget(ledger, limit, "2026-12-31");
      last = limit;
    }
    return streaming({ voices: [voice], keyFile: hear.keyFile, ledger, dailyCents: limit, style }, take)(0, lang, text);
  }));
  const stop = async () => {
    await serve.stop(true);
    await media.close();
    process.exit(0);
  };
  process.once("SIGTERM", stop);
  process.once("SIGINT", stop);
}
if (import.meta.main) start().catch(() => { console.error("Cannot start AI voices"); process.exit(1); });
