// Puts one app in a folder that any web server can serve: bun web/export.ts APP TO
// The page is that of dist/page, so `just build-page` comes first. Kits are looked for beside the app.
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { asked } from "./space.js";

const [from, to] = process.argv.slice(2);
if (!from || !to) { console.error("bun web/export.ts APP TO"); process.exit(1); }
const app = resolve(from), out = resolve(to), beside = dirname(app), page = join(import.meta.dir, "../dist/page");
if (existsSync(out) && readdirSync(out).length && !existsSync(join(out, "app.json"))) throw new Error(`${out} has other files`);

const toml = (path: string) => Bun.TOML.parse(readFileSync(path, "utf8")) as any;
const about = toml(join(app, "app.toml"));

/** All folders of the kits that it uses, and of those that they use. */
const kits = new Map<string, string>();
function find(ids: string[] = []) {
  for (const id of ids) {
    if (kits.has(id)) continue;
    const name = readdirSync(beside).find((n) => existsSync(join(beside, n, "share.toml")) && toml(join(beside, n, "share.toml")).id === id);
    if (!name) throw new Error(`No folder beside ${basename(app)} is the kit ${id}`);
    kits.set(id, join(beside, name));
    find(toml(join(beside, name, "share.toml")).uses);
  }
}
find(about.uses);

mkdirSync(join(out, "pkg"), { recursive: true });
for (const { path } of JSON.parse(readFileSync(join(page, "BUILD.json"), "utf8")).files) if (path !== "page.html") cpSync(join(page, path), join(out, path));

function bundle(root: string) {
  const folder = basename(root), texts: Record<string, string> = {}, sounds: [string, string][] = [];
  for (const path of (readdirSync(root, { recursive: true }) as string[]).sort()) {
    if (!asked(path) || !statSync(join(root, path)).isFile()) continue;
    if (/\.(toml|json|koto)$/.test(path)) { texts[path] = readFileSync(join(root, path), "utf8"); continue; }
    const at = `files/${folder}/${path}`;
    mkdirSync(dirname(join(out, at)), { recursive: true });
    cpSync(join(root, path), join(out, at));
    sounds.push([path, at.split("/").map(encodeURIComponent).join("/")]);
  }
  return { folder, texts, sounds };
}
writeFileSync(join(out, "app.json"), JSON.stringify({ app: bundle(app), kits: [...kits.values()].map(bundle), faults: [] }));

const safe = (text: string) => text.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
writeFileSync(join(out, "index.html"), readFileSync(join(page, "page.html"), "utf8")
  .replace("<html ", '<html data-files="app.json" ')
  .replace("<title>Loading</title>", () => `<title>${safe(about.name)}</title>`)
  .replaceAll("{{engine}}", "."));
console.log(`${about.name} is in ${out}`);
