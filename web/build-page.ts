// Collects the page of one app in dist/page. It is app.html with another script and look, so that
// both have the same parts.
import { mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";

const web = import.meta.dir, out = join(web, "../dist/page");
rmSync(out, { recursive: true, force: true });
mkdirSync(join(out, "pkg"), { recursive: true });

let page = await Bun.file(join(web, "app.html")).text();
for (const [from, to] of [
  ['<html lang="en">', '<html lang="en" class="visit page">'],
  ["<title>Lohko apps</title>", "<title>Loading</title>"],
  [/<link rel="stylesheet" href="loading.css">\n/, ""],
  ["</style>", `${await Bun.file(join(web, "loading.css")).text()}</style>`],
  [/<p id="about">.*<\/p>/, '<p id="about" role="status">Loading</p>'],
  ['src="app.js"', 'src="{{engine}}/page.js"'],
] as const) {
  if (page.split(from).length !== 2) throw new Error(`app.html has changed: ${from}`);
  page = page.replace(from, to);
}

// How large the engine is, on the way and unpacked.
const engine = await Bun.file(join(web, "pkg/lohko_app_bg.wasm")).bytes();
const script = (await Bun.file(join(web, "page.js")).text()).replace("globalThis.ENGINE_SIZES", JSON.stringify([Bun.gzipSync(engine).length, engine.length]));
const own: Record<string, Uint8Array> = { "page.html": new TextEncoder().encode(page), "page.js": new TextEncoder().encode(script) };

const files = [];
for (const path of ["page.html", "page.js", "app.js", "grower.js", "loading.js", "meter.js", "tabs.js", "bubbles.js", "trip.js", "chat.js", "speaker.js", "pkg/lohko_app.js", "pkg/lohko_app_bg.wasm"]) {
  const bytes = own[path] ?? await Bun.file(join(web, path)).bytes();
  await Bun.write(join(out, path), bytes);
  files.push({ path, bytes: bytes.length, sha256: new Bun.CryptoHasher("sha256").update(bytes).digest("hex") });
}
await Bun.write(join(out, "BUILD.json"), `${JSON.stringify({ entry: "page.html", files }, null, 2)}\n`);
console.log(`dist/page: ${files.map(({ path, bytes }) => `${path} ${bytes}`).join(", ")}`);
