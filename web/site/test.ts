// Opens the site in Chromium, and does what visitors do. `bun web/site/test.ts [APP]`, in seconds.
// The app must be built: `just build-app`.
import { tmpdir } from "node:os";
import { join } from "node:path";
import { mkdtemp, rm } from "node:fs/promises";
import { chromium, type Page } from "playwright-core";
import { build, pieces, serve } from "./build.ts";

const folder = await mkdtemp(join(tmpdir(), "lohko-site-"));
const { out, pages, site } = await build(process.argv[2], join(folder, "site"));
const server = serve(out, 0), home = server.url.href;
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM ?? Bun.which("chromium") ?? Bun.which("google-chrome") ?? undefined,
  args: ["--use-angle=gl-egl", "--ignore-gpu-blocklist", "--enable-gpu"],
});
const wrong: string[] = [];
const check = (yes: unknown, why: string) => { if (!yes) throw new Error(why); };

async function open(path: string, size = { width: 1280, height: 800 }, more = {}) {
  const context = await browser.newContext({ viewport: size, permissions: ["clipboard-read"], ...more });
  const page = await context.newPage();
  page.on("pageerror", (e) => wrong.push(`${path}: ${e.message}`));
  await page.goto(home + path);
  await page.waitForSelector("html.ready", { timeout: 15_000, state: "attached" });
  return page;
}
/** Where a button with these words is, as the engine tells. */
async function find(page: Page, words: string, frame = "#stage iframe") {
  const inside = await (await page.$(frame))!.contentFrame(), box = (await (await page.$(frame))!.boundingBox())!;
  let all: [string, number[]][] = [];
  for (let i = 0; i < 100; i++) {
    all = await inside!.evaluate(() => (window as any).places?.() ?? []);
    // What is out of sight is at 0, 0.
    const [, at] = all.findLast(([w, [x]]) => w === words && x > 0) ?? [];
    if (at) return [box.x + at[0], box.y + at[1]] as const;
    await page.waitForTimeout(50);
  }
  throw new Error(`there is no \`${words}\`, only ${all.map(([w]) => w).join(", ")}`);
}
const click = async (page: Page, words: string) => page.mouse.click(...(await find(page, words)));

const tests: Record<string, () => Promise<void>> = {
  async "links change the address, and back goes back"() {
    const page = await open("world/");
    await click(page, "Physics");
    await page.waitForURL("**/physics/");
    await page.waitForFunction(() => document.title.startsWith("Physics"));
    await click(page, "Sound");
    await page.waitForURL("**/sound/");
    await page.goBack();
    await page.waitForURL("**/physics/");
    await page.waitForFunction(() => document.title.startsWith("Physics"));
    await page.waitForTimeout(300);
    await click(page, "Copy");
    await find(page, "Copied");
    check((await page.evaluate(() => navigator.clipboard.readText())).includes("joint.form"), "the page of physics is not drawn after going back");
  },
  async "the source is one press away"() {
    const page = await open("world/");
    await page.context().route("https://github.com/**", (r) => r.fulfill({ body: "GitHub" }));
    const [there] = await Promise.all([page.context().waitForEvent("page", { timeout: 8000 }), click(page, "GitHub")]);
    await there.waitForURL(site.home.source);
  },
  async "code is copied as it is"() {
    const page = await open("messages/");
    await click(page, "Copy");
    await find(page, "Copied");
    const code = pieces(pages.find((p) => p.id === "messages")!.text).find((p) => p.kind === "code")!.text!;
    check((await page.evaluate(() => navigator.clipboard.readText())).trim() === code.trim(), "something else was copied");
  },
  async "an example is played, and closed"() {
    const page = await open("blocks/");
    await page.evaluate(() => (document.querySelector("#stage iframe") as HTMLElement).focus());
    for (let i = 0; i < 12; i++) await page.keyboard.press("PageDown");
    await click(page, "See walls break");
    await page.keyboard.press("Space");
    await page.waitForSelector("#world kbd", { timeout: 15_000 });
    check((await page.$$("#world iframe")).length === 1, "it was opened twice");
    check((await page.textContent("#world h2")) === "Masonry", "another example");
    check(await (await (await page.$("#world iframe"))!.contentFrame())!.$("html[data-ready], canvas"), "nothing is drawn");
    await page.click("#world button");
    check(!(await page.$("#world iframe")), "it is still there");
    await find(page, "See walls break");
  },
  async "a bar shows how much has come, and the engine comes once"() {
    const context = await browser.newContext({ viewport: { width: 390, height: 800 } }), page = await context.newPage();
    let engines = 0;
    page.on("request", (r) => { if (r.url().endsWith(".wasm")) engines++; });
    const slow = await context.newCDPSession(page);
    await slow.send("Network.enable");
    // Nothing is packed here, so it is as slow as 1 MB/s with a web server that packs.
    await slow.send("Network.emulateNetworkConditions", { offline: false, latency: 20, downloadThroughput: 3e6, uploadThroughput: 1e6 });
    await page.addInitScript(() => {
      const seen: [number, string][] = (window as any).seen = [];
      setInterval(() => { const bar = document.querySelector("#wait progress") as HTMLProgressElement; if (bar) seen.push([bar.value, document.querySelector("#wait small")!.textContent!]); }, 50);
    });
    await page.goto(home, { waitUntil: "domcontentloaded" });
    await page.waitForFunction(() => (window as any).seen.at(-1)?.[0] > 0.4, undefined, { timeout: 15_000 });
    if (process.env.PICTURES) await page.screenshot({ path: join(process.env.PICTURES, "bar.png") });
    await page.waitForSelector("html.ready", { timeout: 15_000, state: "attached" });
    const seen: [number, string][] = await page.evaluate(() => (window as any).seen), values = seen.map(([v]) => v);
    check(new Set(values).size > 8, `the bar has only ${[...new Set(values)]}`);
    check(values.every((v, i) => !i || v >= values[i - 1]), "the bar goes back");
    check(seen.some(([, words]) => /^\d\.\d of \d\.\d MB$/.test(words)), `it tells ${seen[5]}`);
    check(values.at(-1)! > 0.999, `it ends at ${values.at(-1)}`);
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto(`${home}play/`);
    await page.waitForSelector("html.ready", { timeout: 15_000, state: "attached" });
    engines = 0;
    await click(page, "Play Garden");
    await page.waitForSelector("#world .wait:not([hidden]) progress");
    await page.waitForSelector("#world kbd", { timeout: 15_000 });
    check(!(await page.isVisible("#world .wait")), "the bar of the example is still there");
    check(!engines, "an example gets the engine again");
  },
  async "the window can change, and a small one has a list of pages"() {
    const page = await open("world/", { width: 390, height: 800 });
    await click(page, "Pages");
    await click(page, "Sound");
    await page.waitForURL("**/sound/");
    await page.setViewportSize({ width: 1280, height: 800 });
    await click(page, "Input");
    await page.waitForURL("**/input/");
  },
  async "a finger opens a page"() {
    const page = await open("", { width: 390, height: 800 }, { hasTouch: true, isMobile: true });
    await page.touchscreen.tap(...(await find(page, "Pages")));
    await page.touchscreen.tap(...(await find(page, site.groups[0].pages.map((id: string) => pages.find((p) => p.id === id)!).map((p: any) => p.short ?? p.title)[0])));
    await page.waitForURL(`**/${site.groups[0].pages[0]}/`);
  },
  async "the apps in the guides open, as they are written"() {
    const program = join(import.meta.dir, "../../target/release/lohko-app");
    // Each file of an app has its path above it. The tests of the first one are on a page of their own.
    for (const ids of [["first-app", "testing"], ["a-world"], ["a-screen"]]) {
      const own = join(folder, ids[0]);
      for (const { kind, label = "", text = "" } of ids.flatMap((id) => pieces(pages.find((p) => p.id === id)!.text))) {
        if (kind === "code" && /^(app\.toml|\w+\/\S+)$/.test(label)) await Bun.write(join(own, label), text);
      }
      const run = Bun.spawnSync([program, own, ...(ids.length > 1 ? ["--test"] : ["--join", "1"])]);
      check(run.exitCode === 0, `${ids[0]}: ${run.stdout}${run.stderr}`);
    }
  },
  async "all pages are there as text, and all their links work"() {
    const context = await browser.newContext({ javaScriptEnabled: false });
    const page = await context.newPage(), seen = new Set<string>();
    for (const id of ["", ...pages.map((p) => `${p.id}/`)]) {
      await page.goto(home + id, { waitUntil: "domcontentloaded" });
      check(await page.isVisible("h1"), `${id} has no title`);
      for (const at of await page.$$eval("a[href], img, link[href]", (all) => all.map((a: any) => a.href || a.src))) {
        const url = at.split(/[?#]/)[0];
        if (url.startsWith(home)) seen.add(url);
      }
    }
    const gone = (await Promise.all([...seen].map(async (url) => (await fetch(url)).ok ? "" : url))).filter(Boolean);
    check(!gone.length, `not there: ${gone.join(", ")}`);
    check((await fetch(`${home}not-there`)).status === 404, "a page that isn't there is found");
  },
};
const run = async (name: string) => {
  try { await tests[name](); console.log(`ok    ${name}`); } catch (error) { wrong.push(`${name}: ${(error as Error).message}`); }
};
// The one with a slow network looks at how time passes, so nothing else runs beside it.
const bar = Object.keys(tests).find((name) => name.startsWith("a bar"))!;
await Promise.all(Object.keys(tests).filter((name) => name !== bar).map(run));
await run(bar);
await browser.close();
server.stop(true);
await rm(folder, { recursive: true });
for (const why of wrong) console.log(`WRONG ${why}`);
process.exit(wrong.length ? 1 : 0);
