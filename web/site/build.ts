// Collects lohko.app in dist/site: the app with the pages, the engine, the examples, and each page
// as plain text at its own address. `bun web/site/build.ts --serve` shows it, at PORT or 8080.
import { cp, mkdir, readdir, rm } from "node:fs/promises";
import { dirname, join, normalize } from "node:path";
import { brotliCompress, constants } from "node:zlib";
import { asked } from "../space.js";

const own = import.meta.dir, web = dirname(own), repo = dirname(web);
const ADDRESS = "https://lohko.app";

type Piece = { kind: string; text?: string; value?: string; label?: string; mark?: string; rows?: string[][]; head?: boolean };
type App = { id: string; name: string; about: string; at: string; facts: [string, string][] };
type Page = { id: string; title: string; short?: string; lead: string; spirit?: string; icon?: string; text: string };

const safe = (text: string) => text.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
const line = (text: string) => safe(text).replace(/`([^`]+)`/g, "<code>$1</code>").replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");

/** The same small part of Markdown that app/scripts/read.koto reads. */
export function pieces(text: string): Piece[] {
  const all: Piece[] = [];
  let code: Piece | undefined, table: Piece | undefined;
  for (const row of text.split("\n")) {
    if (code) {
      if (row.startsWith("```")) code = undefined;
      else code.text += `${row}\n`;
      continue;
    }
    if (!row.startsWith("|")) table = undefined;
    const number = /^(\d+)\. (.*)/.exec(row), mark = /^!(\w+) ([^|]*)(?:\| (.*))?$/.exec(row);
    if (!row.trim()) continue;
    if (row.startsWith("```")) all.push(code = { kind: "code", label: row.slice(3).split(" ").slice(1).join(" "), text: "" });
    else if (row.startsWith("### ")) all.push({ kind: "h3", text: row.slice(4) });
    else if (row.startsWith("## ")) all.push({ kind: "h2", text: row.slice(3) });
    else if (row.startsWith("- ")) all.push({ kind: "item", mark: "ul", text: row.slice(2) });
    else if (row.startsWith("> ")) all.push({ kind: "note", text: row.slice(2) });
    else if (row.startsWith("|---")) table!.head = true;
    else if (row.startsWith("|")) {
      if (!table) all.push(table = { kind: "table", rows: [] });
      table.rows!.push(row.trim().slice(1, -1).split(" | ").map((c) => c.trim()));
    } else if (mark) all.push({ kind: mark[1], value: mark[2].trim(), label: mark[3]?.trim() ?? "" });
    else if (number) all.push({ kind: "item", mark: "ol", text: number[2] });
    else all.push({ kind: "text", text: row });
  }
  return all;
}

const card = (app: App) => `<li><img src="/app/screen/apps/${app.id}.png" width="640" height="360" alt="" loading="lazy"><h3>${safe(app.name)}</h3><p>${line(app.about)}</p><dl>${app.facts.map(([name, value]) => `<dt>${safe(name)}</dt><dd>${safe(value)}</dd>`).join("")}</dl><a class="go" href="${safe(app.at)}">Open ${safe(app.name)}</a></li>`;

function html(all: Piece[], apps: App[]) {
  let out = "", list = "";
  const go = (to: string, label: string) => `<a class="go" href="${safe(to)}">${line(label)}</a>\n`;
  for (const { kind, text = "", value = "", label = "", mark = "", rows = [], head } of all) {
    if (list && (kind !== "item" || mark !== list)) { out += `</${list}>\n`; list = ""; }
    if (kind === "item" && !list) out += `<${list = mark}>\n`;
    if (kind === "item") out += `<li>${line(text)}</li>\n`;
    else if (kind === "h2" || kind === "h3") out += `<${kind}>${line(text)}</${kind}>\n`;
    else if (kind === "text") out += `<p>${line(text)}</p>\n`;
    else if (kind === "note") out += `<aside>${line(text)}</aside>\n`;
    else if (kind === "code") out += `<figure>${label ? `<figcaption>${safe(label)}</figcaption>` : ""}<pre><code>${safe(text)}</code></pre></figure>\n`;
    else if (kind === "table") {
      const cells = (row: string[], tag: string) => `<tr>${row.map((c) => `<${tag}>${line(c)}</${tag}>`).join("")}</tr>`;
      out += `<div class="wide"><table>${head ? cells(rows[0], "th") : ""}${rows.slice(head ? 1 : 0).map((r) => cells(r, "td")).join("\n")}</table></div>\n`;
    } else if (kind === "go") out += go(`/${value}/`, label);
    else if (kind === "open") out += go(value.startsWith("https:") ? value : `/${value}`, label);
    else if (kind === "apps") out += `<ul class="apps">${apps.map(card).join("\n")}</ul>\n`;
    else if (kind === "play") out += "";
    else if (kind === "art") { const [w, h] = label.split("x"); out += `<img loading="lazy" src="/app/screen/${value}" width="${w}" height="${h}" alt="">\n`; }
    else if (kind === "colours") out += `<ul class="swatches">${value.split(", ").map((c) => { const [colour, ...name] = c.split(" "); return `<li><i style="background:${colour}"></i>${name.join(" ")} <code>${colour}</code></li>`; }).join("")}</ul>\n`;
    else if (kind !== "views") throw new Error(`There is no piece \`${kind}\``);
  }
  return list ? `${out}</${list}>\n` : out;
}

const wait = (what: string, more: string, link = "") => `<div class="wait"${more} data-what="${what}"><div><p role="status">${what}</p><small aria-hidden="true"></small><progress aria-label="${what}" value="0"></progress>${link}</div></div>`;

const KEYS: Record<string, string> = { Space: "Space", ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓" };
const key = (name: string) => KEYS[name] ?? name.replace(/^(Key|Digit)/, "").toUpperCase();

/** Bytes of a picture that comes only when it is to be seen. */
const LARGE = 20_000;

/** Writes the packed file beside it, and tells how large that is. */
async function brotli(path: string) {
  const bytes = await Bun.file(path).bytes();
  const packed = await new Promise<Buffer>((done, fail) => brotliCompress(bytes, { params: { [constants.BROTLI_PARAM_SIZE_HINT]: bytes.length } }, (error, all) => error ? fail(error) : done(all)));
  return Bun.write(`${path}.br`, packed);
}

async function list(folder: string) {
  const all = await readdir(folder, { recursive: true, withFileTypes: true });
  const names = all.filter((f) => f.isFile()).map((f) => join(f.parentPath, f.name).slice(folder.length + 1));
  return names.filter((n) => n !== "files.json").sort();
}

export async function build(app = join(own, "app"), out = join(repo, "dist/site"), pkg = join(web, "pkg"), squeeze = false) {
  const toml = async (path: string) => Bun.TOML.parse(await Bun.file(join(app, path)).text()) as any;
  const site = await toml("data/site.toml");
  const { apps } = await toml("data/apps.toml") as { apps: App[] };
  for (const { id, at } of apps) {
    if (!(await Bun.file(join(app, `screen/apps/${id}.png`)).exists())) throw new Error(`The app ${id} has no picture`);
    if (!at.startsWith("https://")) throw new Error(`The app ${id} has no address`);
  }
  const best = site.home.best.map((id: string) => {
    const app = apps.find((a) => a.id === id);
    if (!app) throw new Error(`There is no app \`${id}\` for the front page`);
    return app;
  }) as App[];
  const pages: Page[] = [];
  for (const id of site.groups.flatMap((g: any) => g.pages)) pages.push({ id, ...(await toml(`data/pages/${id}.toml`)) });
  const names = new Set(["home", ...pages.map((p) => p.id)]), examples = new Set(site.plays.map((p: any) => p.id));
  for (const page of pages) for (const { kind, value } of pieces(page.text)) {
    if (kind === "go" && !names.has(value!)) throw new Error(`${page.id}: there is no page \`${value}\``);
    if (kind === "play" && !examples.has(value)) throw new Error(`${page.id}: there is no example \`${value}\``);
  }

  await rm(out, { recursive: true, force: true });
  await mkdir(join(out, "pkg"), { recursive: true });
  for (const file of ["app.html", "app.js", "grower.js", "speaker.js", "space.js", "loading.js", "meter.js", "tabs.js", "bubbles.js", "trip.js", "chat.js", "loading.css"]) await cp(join(web, file), join(out, file));
  for (const file of ["lohko_app.js", "lohko_app_bg.wasm"]) await cp(join(pkg, file), join(out, "pkg", file));
  for (const file of ["page.js", "page.css"]) await cp(join(own, file), join(out, file));
  await cp(app, join(out, "app"), { recursive: true });
  // A page of its own, with a picture of every material. It is no app.
  await cp(join(own, "materials"), join(out, "materials"), { recursive: true });
  // Packed as well as can be, once, for the server to hand out as it is. The engine takes 20 seconds.
  const engine = join(out, "pkg/lohko_app_bg.wasm");
  const small = squeeze ? brotli(engine) : undefined;
  // How many bytes each file is on the way, about, so that the page can tell how much has come. Of
  // a large picture, which comes when it is to be seen, its width and height.
  const packed = async (path: string) => {
    const bytes = await Bun.file(path).bytes();
    if (path.endsWith(".png") && bytes.length > LARGE) {
      const head = new DataView(bytes.buffer, bytes.byteOffset);
      return [head.getUint32(16), head.getUint32(20)];
    }
    return Math.min(bytes.length, Bun.gzipSync(bytes).length);
  };
  const weigh = async (folder: string) => {
    const all = Object.fromEntries(await Promise.all((await list(folder)).map(async (n) => [n, await packed(join(folder, n))] as const)));
    await Bun.write(join(folder, "files.json"), JSON.stringify(all));
    // Those that `space.js` asks for.
    return Object.entries(all).reduce((sum, [n, size]) => sum + (asked(n) && typeof size === "number" ? size : 0), 0);
  };
  const sizes = { engine: (await small) ?? await packed(engine), unpacked: Bun.file(engine).size, app: await weigh(join(out, "app")) };

  const plays: Record<string, object> = {};
  for (const { id, title } of site.plays) {
    const from = join(repo, "app/tests/apps", id), to = join(out, "apps", id);
    await cp(from, to, { recursive: true });
    const actions = Bun.TOML.parse(await Bun.file(join(from, "input/actions.toml")).text()) as Record<string, any>;
    plays[id] = { title, size: await weigh(to), keys: Object.values(actions).map((a) => [a.keys.map(key).join(" "), a.hint]) };
  }

  const titles = Object.fromEntries([["home", "Lohko: build worlds out of blocks of any size"], ...pages.map((p) => [p.id, `${p.title} · Lohko`])]);
  const told = JSON.stringify({ titles, plays, sizes }).replaceAll("<", "\\u003c");
  // Over the front page: the way into the world, and its live stream. page.js shows and hides them.
  const live = `src="https://happyplanet.lohko.app/live"`;
  const panels = (id: string) => `<div id="panels"${id === "home" ? "" : " hidden"}><a href="https://happyplanet.lohko.app/"><strong>Happy Planet</strong><span>Play</span></a>
<iframe ${id === "home" ? live : `data-${live}`} title="Live stream of Happy Planet" allow="autoplay; fullscreen"></iframe></div>`;
  const shell = (id: string, title: string, about: string, body: string, app = true) => `<!doctype html>
<html lang="en"${id === "home" ? ` class="front"` : ""}>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${safe(title)}</title>
<meta name="description" content="${safe(about)}">
<meta name="theme-color" content="#16211e">
<meta property="og:title" content="${safe(title)}">
<meta property="og:description" content="${safe(about)}">
<meta property="og:image" content="${ADDRESS}/app/screen/art/hero.png">
${app ? `<link rel="canonical" href="${ADDRESS}/${id === "home" ? "" : `${id}/`}">` : `<meta name="robots" content="noindex">`}
<link rel="icon" href="/app/screen/art/mark.png">
<link rel="stylesheet" href="/loading.css">
<link rel="stylesheet" href="/page.css">
${app ? `<script>if (!new URLSearchParams(location.search).has("text") && document.createElement("canvas").getContext("webgl2")) document.documentElement.classList.add("app")</script>` : ""}
${app ? panels(id) : ""}
<div id="text">
<header><a href="/"><img src="/app/screen/art/wordmark.png" width="148" height="27" alt="Lohko"></a>${app ? `<a href="./">Open these pages as a Lohko app</a>` : ""}<a href="${site.home.source}">GitHub</a></header>
<nav aria-label="Pages">${site.groups.map((g: any) => `<h2>${safe(g.name)}</h2>${g.pages.map((p: string) => { const page = pages.find((o) => o.id === p)!; return `<a href="/${p}/"${p === id ? ` aria-current="page"` : ""}>${safe(page.short ?? page.title)}</a>`; }).join("")}`).join("")}</nav>
<article>
${body}</article>
</div>
${app ? `<div id="stage">${wait("Opening Lohko", ` id="wait"`, `<a href="?text">Read as plain text</a>`)}<iframe title="Lohko"></iframe></div>
<div id="world"><header><button>Back to the pages</button><h2></h2><p></p></header>${wait("Opening the example", " hidden")}</div>
<script type="application/json" id="pages">${told}</script>
<link rel="modulepreload" href="/space.js">
<link rel="modulepreload" href="/loading.js">
<script type="module" src="/page.js"></script>
` : ""}</html>
`;
  const top = (p: { title: string; lead: string; spirit?: string }) => `${p.spirit ? `<img src="/app/screen/spirits/${p.spirit}.png" width="130" height="130" alt="">\n` : ""}<h1>${line(p.title)}</h1>\n<p class="lead">${line(p.lead)}</p>\n`;
  for (const page of pages) await Bun.write(join(out, page.id, "index.html"), shell(page.id, titles[page.id], page.lead, top(page) + html(pieces(page.text), apps)));
  const home = site.home;
  // The same picture as in app.koto, so that it is on its way before the app asks for it.
  const front = `<picture><source media="(max-width: 699px)" srcset="/app/screen/art/hero-tall.png"><img src="/app/screen/art/hero.png" width="1600" height="720" alt="A mossy boulder by a forest pond. On one side it opens into a grid of light and bright cubes."></picture>
${top(home)}<p>${home.ways.map((w: any) => `<a class="go" href="/${w.to}/">${safe(w.title)}</a>`).join("\n")}</p>
<h2>${safe(home.best_title)}</h2><p>${safe(home.best_about)}</p><ul class="apps best">${best.map(card).join("\n")}</ul>
<h2>${safe(home.what)}</h2>${home.facts.map((f: any) => `<h3>${safe(f.title)}</h3><p>${safe(f.about)}</p>`).join("\n")}
<h2>${safe(home.parts)}</h2><p>${safe(home.parts_about)}</p><ul>${home.nine.map((n: string) => { const p = pages.find((o) => o.id === n)!; return `<li><a href="/${n}/">${safe(p.title)}</a>: ${safe(p.lead)}</li>`; }).join("\n")}</ul>
<img loading="lazy" src="/app/screen/art/materials.png" width="1280" height="486" alt="A hill of blocks in all colours.">
<h2>${safe(home.materials)}</h2><p>${safe(home.materials_about)}</p><p><a class="go" href="/materials/">See all materials</a></p>
<h2>${safe(home.jam)}</h2><p>${safe(home.jam_about)}</p>
<h2>${safe(home.code)}</h2><p>${safe(home.code_about)}</p><p><a class="go" href="${home.source}">Lohko on GitHub</a></p>
<h2>${safe(home.kin)}</h2>${home.kin_list.map((k: any) => `<p>${safe(k.about)}</p><p><a class="go" href="${safe(k.at)}">Open ${safe(k.title)}</a></p>`).join("\n")}
<p>${safe(home.end)}</p>
`;
  await Bun.write(join(out, "index.html"), shell("home", titles.home, home.lead, front));
  await cp(join(own, "front.jpg"), join(out, "front.jpg"));
  await Bun.write(join(out, "404.html"), shell("", "Lost in the mist · Lohko", "There is no page here.", `<img src="/app/screen/spirits/usva.png" width="200" height="200" alt="">\n<h1>Lost in the mist</h1>\n<p class="lead">There is no page at this address. Usva, the spirit of mist, may have it.</p>\n<a class="go" href="/">To the front page</a>\n`, false));
  await Bun.write(join(out, "sitemap.txt"), ["", ...pages.map((p) => `${p.id}/`), "materials/"].map((p) => `${ADDRESS}/${p}\n`).join(""));
  await Bun.write(join(out, "llms.txt"), `# Lohko\n\n${home.lead}\n\n${pages.map((p) => `- [${p.title}](${ADDRESS}/${p.id}/): ${p.lead}`).join("\n")}\n`);
  // For hosts that read this file, such as Cloudflare Pages. The app is in a frame without an
  // origin, so the engine must be allowed to all.
  await Bun.write(join(out, "_headers"), `/*\n${Object.entries(HEADERS).map(([k, v]) => `  ${k}: ${v}\n`).join("")}`);
  return { out, pages, site };
}

const HEADERS = {
  "Access-Control-Allow-Origin": "*",
  "Cross-Origin-Resource-Policy": "cross-origin",
  "X-Content-Type-Options": "nosniff",
  "Referrer-Policy": "no-referrer",
  "Cache-Control": "no-cache",
};

export const serve = (folder: string, port: number) => Bun.serve({
  port,
  hostname: "127.0.0.1",
  async fetch(request) {
    const path = normalize(decodeURIComponent(new URL(request.url).pathname));
    const file = Bun.file(join(folder, path.endsWith("/") ? `${path}index.html` : path));
    if (await file.exists()) return new Response(file, { headers: HEADERS });
    return new Response(Bun.file(join(folder, "404.html")), { status: 404, headers: HEADERS });
  },
});

if (import.meta.main) {
  // `--engine FOLDER` takes the engine from there and packs it, as `just build-site` does.
  const at = process.argv.indexOf("--engine");
  const { out, pages } = await build(undefined, undefined, at < 0 ? undefined : process.argv[at + 1], at >= 0);
  console.log(`${pages.length + 1} pages in ${out}`);
  if (process.argv.includes("--serve")) console.log(`lohko.app: ${serve(out, Number(process.env.PORT ?? 8080)).url}`);
}
