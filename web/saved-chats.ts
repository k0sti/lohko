// One writer for the standing world, also when the game itself starts again.
import { createHash } from "node:crypto";
import { appendFile, chmod, lstat, mkdir, readdir, readFile, rename, writeFile } from "node:fs/promises";
import type { Stats } from "node:fs";
import { join } from "node:path";
import { matches, PICTURE } from "./chat";

export type ChatFolder = { folder: string; name: string; timeZone: string };
type Member = { key: string; name: string; ai: boolean };
type Picture = { id: string; bytes: Uint8Array; type: string };
const KEY = /^[0-9a-f]{64}$/, CIRCLE = /^[0-9a-f]{16}$/, DAY = /^\d{4}-\d\d-\d\d\.md$/;
const ID = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
const WORLD = /^[\p{L}\p{N}][\p{L}\p{N} _-]{0,59}$/u;
const TYPES = new Map([["png", "image/png"], ["jpg", "image/jpeg"], ["webp", "image/webp"]]);
const DAY_BYTES = 4_000_000, PICTURES = 200_000_000, PAGE = 100;

export function circleId(keys: string[]) {
  const hash = createHash("sha256").update("kota circle");
  for (const key of [...new Set(keys)].sort()) hash.update("\n" + key);
  return hash.digest("hex").slice(0, 16);
}

// In particular neither a name nor the words can supply the picture at the end.
const escape = (text: string) => text.replace(/[\\`*_{}[\]()<>#!|~&]/g, "\\$&");

async function info(path: string) {
  try { return await lstat(path); }
  catch (error: any) { if (error.code !== "ENOENT") throw error; }
}

/** Don't follow links, including in the folders on the way. */
async function directory(path: string, create = false) {
  const was = await info(path);
  if (!was && create) await mkdir(path, { mode: 0o700 });
  else if (!was?.isDirectory()) throw Error("Missing folder");
  else if (create && (was.mode & 0o777) !== 0o700) await chmod(path, 0o700);
  return path;
}

async function small(path: string, limit: number, found?: Stats) {
  const file = found ?? await info(path);
  if (!file?.isFile() || file.nlink !== 1 || file.size > limit) throw Error("Not a saved file");
  return readFile(path);
}

export class SavedChats {
  private root: string;
  private clock: Intl.DateTimeFormat;
  private pending = Promise.resolve();
  private queued = 0;
  private used?: number;
  private warned = false;

  constructor(private how: ChatFolder) {
    const { folder, name, timeZone } = how;
    if (typeof folder !== "string" || !folder.trim() || typeof name !== "string" || !WORLD.test(name) || typeof timeZone !== "string")
      throw Error("world.savedChat needs a folder, a world name and a timeZone");
    this.root = join(folder, "circle");
    this.clock = new Intl.DateTimeFormat("sv-SE", { timeZone, dateStyle: "short", timeStyle: "short" });
  }

  private failed() {
    if (!this.warned) console.error("Could not save all chat lines. Check the chat folder and its limits.");
    this.warned = true;
  }

  flush() { return this.pending; }

  /** The speaker comes first. Only the time and the people at delivery count. */
  append(members: Member[], text: string, picture?: Picture) {
    const byKey = new Map(members.map(({ key, name, ai }) => [key, { name, ai }]));
    const keys = [...byKey.keys()].sort();
    if (keys.length < 2 || keys.length > 65 || !keys.every(key => KEY.test(key))) return;
    if (this.queued >= 256) return this.failed();
    const [day, time] = this.clock.format(new Date()).split(" ");
    const line = time + " " + escape(members[0].name) + ": " + escape(text);
    const people = Object.fromEntries(keys.map(key => [key, byKey.get(key)]));
    this.queued++;
    this.pending = this.pending.then(async () => {
      await mkdir(this.how.folder, { recursive: true, mode: 0o700 });
      await directory(this.root, true);
      const circle = await directory(join(this.root, circleId(keys)), true);
      // Only replace the list when names change, and never expose half of it.
      const pathOfNames = join(circle, "circle.json"), names = JSON.stringify({ keys, people }) + "\n";
      const old = await info(pathOfNames);
      if (!old || (old.mode & 0o777) !== 0o600 || (await small(pathOfNames, 32_768, old)).toString() !== names) {
        const temp = join(circle, crypto.randomUUID());
        await writeFile(temp, names, { mode: 0o600, flag: "wx" });
        await rename(temp, pathOfNames);
      }
      const chat = await this.chat(circle, true), path = join(chat, day + ".md");
      const was = await info(path);
      if (was && (!was.isFile() || was.nlink !== 1)) throw Error("Not a chat file");
      if (was && (was.mode & 0o777) !== 0o600) await chmod(path, 0o600);
      const heading = was?.size ? "" : "# " + escape(this.how.name) + " · " + day + "\n\n";
      if ((was?.size ?? 0) + Buffer.byteLength(heading + line) + 100 > DAY_BYTES) return this.failed();
      let link = "";
      if (picture) {
        const file = await this.keep(chat, picture).catch(() => this.failed());
        link = file ? "![picture](" + file + ")" : "(a picture that wasn't kept)";
      }
      await appendFile(path, heading + line + (text && link ? " " : "") + link + "\n", { mode: 0o600 });
    }).catch(() => this.failed()).finally(() => { this.queued--; });
  }

  private async chat(circle: string, create = false) {
    const world = await directory(join(circle, this.how.name), create);
    return directory(join(world, "Chat"), create);
  }

  /** Count existing copies once, before the first picture, including those of earlier worlds. */
  private async count() {
    let size = 0;
    for (const id of await readdir(this.root)) {
      if (!CIRCLE.test(id)) continue;
      const circle = await directory(join(this.root, id));
      for (const world of await readdir(circle, { withFileTypes: true })) {
        if (!world.isDirectory() || !WORLD.test(world.name)) continue;
        const chat = join(circle, world.name, "Chat");
        if (!(await info(chat))?.isDirectory()) continue;
        const folder = join(chat, "pictures");
        if (!(await info(folder))?.isDirectory()) continue;
        for (const file of await readdir(folder)) {
          const entry = await info(join(folder, file));
          if (entry?.isFile()) size += entry.size;
          if (size >= PICTURES) return size;
        }
      }
    }
    return size;
  }

  private async keep(chat: string, { id, bytes, type }: Picture) {
    const ext = [...TYPES].find(([, mime]) => mime === type)?.[0];
    if (!ext || !ID.test(id) || bytes.length > PICTURE || !matches(type, bytes)) return;
    this.used ??= await this.count();
    if (this.used + bytes.length > PICTURES) return;
    const folder = await directory(join(chat, "pictures"), true), file = id + "." + ext;
    this.used += bytes.length;
    await writeFile(join(folder, file), bytes, { mode: 0o600, flag: "wx" });
    return "pictures/" + file;
  }

  /** Both the listing and each file need fresh proof, including that these keys name this circle. */
  private async member(account: string, id: string) {
    if (!CIRCLE.test(id) || !KEY.test(account)) return;
    const circle = await directory(join(await directory(this.root), id));
    const { keys, people } = JSON.parse((await small(join(circle, "circle.json"), 32_768)).toString());
    if (!Array.isArray(keys) || keys.length < 2 || keys.length > 65 || !keys.includes(account) ||
        !keys.every((k, i) => typeof k === "string" && KEY.test(k) && (!i || keys[i - 1] < k)) || circleId(keys) !== id) return;
    const names = keys.map(key => {
      const who = people?.[key], name = typeof who?.name === "string" && who.name.slice(0, 30) || key.slice(0, 8);
      return who?.ai === true && !name.endsWith(" (AI)") ? name + " (AI)" : name;
    });
    return { names, chat: await this.chat(circle) };
  }

  async list(account: string, before?: string | null) {
    type File = { id: string; names: string[]; day: string };
    const files: File[] = [];
    const newest = (a: File, b: File) => (b.day + b.id).localeCompare(a.day + a.id);
    const ids = await directory(this.root).then(path => readdir(path)).catch(() => []);
    for (const id of ids) {
      const member = await this.member(account, id).catch(() => undefined);
      if (!member) continue;
      for (const file of await readdir(member.chat, { withFileTypes: true }).catch(() => [])) {
        if (!file.isFile() || !DAY.test(file.name)) continue;
        const day = file.name.slice(0, -3);
        if (before && day + id >= before) continue;
        files.push({ id, names: member.names, day });
        if (files.length >= 2 * PAGE) files.sort(newest).length = PAGE;
      }
    }
    return files.sort(newest).slice(0, PAGE);
  }

  async read(account: string, path: string) {
    const [id, file, picture, extra] = path.split("/");
    if (extra !== undefined || !file) return;
    try {
      const member = await this.member(account, id);
      if (!member) return;
      if (DAY.test(file) && picture === undefined)
        return { bytes: await small(join(member.chat, file), DAY_BYTES), type: "" };
      if (file !== "pictures" || !picture) return;
      const [uuid, extension, more] = picture.split(".");
      const type = TYPES.get(extension);
      if (!ID.test(uuid) || !type || more !== undefined) return;
      const folder = await directory(join(member.chat, "pictures"));
      const bytes = await small(join(folder, picture), PICTURE);
      if (matches(type, bytes)) return { bytes, type };
    } catch { /* Missing and private files look alike. */ }
  }
}
