// Collects the page of one app in dist/page. It is app.html with another script and look, so that
// both have the same parts. The loading bar goes into those files, so that a server needs no more.
import { mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";

const web = import.meta.dir, out = join(web, "../dist/page");
rmSync(out, { recursive: true, force: true });
mkdirSync(join(out, "pkg"), { recursive: true });

let page = await Bun.file(join(web, "app.html")).text();
for (const [from, to] of [
  ['<html lang="en">', '<html lang="en" class="visit page">'],
  ["<title>Lohko apps</title>", "<title>Loading</title>"],
  ["</style>", `${await Bun.file(join(web, "loading.css")).text()}</style>`],
  [/<p id="about">.*<\/p>/, '<p id="about" role="status">Loading</p>'],
  ['src="app.js"', 'src="{{engine}}/page.js"'],
] as const) {
  if (page.split(from).length !== 2) throw new Error(`app.html has changed: ${from}`);
  page = page.replace(from, to);
}

const engine = await Bun.file(join(web, "pkg/lohko_app_bg.wasm")).bytes();
const made = await Bun.build({
  entrypoints: [join(web, "page.js")],
  // This one stays a file of its own: there is one app, whoever asks for it.
  plugins: [{ name: "app", setup: (all) => { all.onResolve({ filter: /^\.\/app\.js$/ }, ({ path }) => ({ path, external: true })); } }],
  define: { "globalThis.ENGINE_SIZES": JSON.stringify([Bun.gzipSync(engine).length, engine.length]) },
});
if (!made.success) throw new AggregateError(made.logs, "page.js can't be put together");
const own: Record<string, Uint8Array> = { "page.html": new TextEncoder().encode(page), "page.js": new Uint8Array(await made.outputs[0].arrayBuffer()) };

const files = [];
for (const path of ["page.html", "page.js", "app.js", "speaker.js", "pkg/lohko_app.js", "pkg/lohko_app_bg.wasm"]) {
  const bytes = own[path] ?? await Bun.file(join(web, path)).bytes();
  await Bun.write(join(out, path), bytes);
  files.push({ path, bytes: bytes.length, sha256: new Bun.CryptoHasher("sha256").update(bytes).digest("hex") });
}
await Bun.write(join(out, "BUILD.json"), `${JSON.stringify({ entry: "page.html", files }, null, 2)}\n`);
console.log(`dist/page: ${files.map(({ path, bytes }) => `${path} ${bytes}`).join(", ")}`);
