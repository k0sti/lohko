// Opens test apps at addresses of their own, from a server that answers as Kota does.
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { chromium, type Page } from "playwright-core";

const apps = join(import.meta.dir, "../app/tests/apps"), build = join(import.meta.dir, "../dist/page");
let failed = 0;
const check = (ok: boolean, what: string, more: unknown = "") => {
  console.log(`${ok ? "ok    " : "FAILED"} ${what}${ok ? "" : ` ${more}`}`);
  if (!ok) failed++;
};

// What a folder has instead of what is on the disk.
const changed = new Map<string, string>();
const faults = new Map<string, string[]>();
function bundle(name: string) {
  const root = join(apps, name), files = readdirSync(root, { recursive: true }) as string[];
  const all = files.filter((p) => statSync(join(root, p)).isFile() && !p.startsWith("tests/"));
  const text = (p: string) => changed.get(`${name}/${p}`) ?? readFileSync(join(root, p), "utf8");
  return {
    folder: name,
    texts: Object.fromEntries(all.filter((p) => /\.(toml|json|koto)$/.test(p)).map((p) => [p, text(p)])),
    sounds: all.filter((p) => /\.(ogg|wav|png|ttf|figure|land)$/.test(p)).map((p) => [p, `/${name}/${p}`]),
  };
}
const server = Bun.serve({
  port: 0,
  hostname: "127.0.0.1",
  fetch(request) {
    const { pathname, searchParams, origin } = new URL(request.url), path = decodeURIComponent(pathname);
    const policy = `default-src 'none'; script-src ${origin}/_lohko/ 'wasm-unsafe-eval'; style-src 'unsafe-inline'; connect-src 'self'; img-src 'self' data: blob:; media-src blob:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`;
    const headers = { "Content-Security-Policy": policy, "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Resource-Policy": "same-origin", "X-Content-Type-Options": "nosniff", "Permissions-Policy": "camera=(), microphone=(), geolocation=()" };
    if (path === "/_lohko/files") {
      const at = searchParams.get("at")!;
      return Response.json({ app: bundle(at), kits: at === "needs" ? [bundle("kit")] : [], faults: faults.get(at) ?? [] }, { headers });
    }
    if (path.startsWith("/_lohko/test/")) return new Response(Bun.file(join(build, path.slice(13))), { headers });
    if (path === "/lamp/evil.js") return new Response("window.evil = true", { headers: { ...headers, "Content-Type": "text/javascript" } });
    if (path.endsWith("/") && existsSync(join(apps, path, "app.toml"))) {
      const page = readFileSync(join(build, "page.html"), "utf8").replaceAll("{{engine}}", "/_lohko/test");
      return new Response(page, { headers: { ...headers, "Content-Type": "text/html; charset=utf-8" } });
    }
    const file = join(apps, path);
    return existsSync(file) && statSync(file).isFile() ? new Response(Bun.file(file), { headers }) : new Response("Not found", { status: 404, headers });
  },
});

const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM ?? Bun.which("chromium") ?? undefined,
  args: process.env.SOFTWARE_GL ? ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] : ["--use-angle=gl-egl", "--ignore-gpu-blocklist", "--enable-gpu"],
});
try {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await context.newPage();
  page.setDefaultTimeout(60000);
  const refused: string[] = [];
  page.on("pageerror", (e) => refused.push(e.message));
  page.on("console", (m) => { if (/Content Security Policy|Refused/.test(m.text())) refused.push(m.text()); });
  await page.addInitScript(() => { navigator.getGamepads = () => []; });
  const open = async (name: string) => {
    await page.goto(`${server.url}${name}/`);
    await page.waitForSelector("html[data-ready]");
  };
  const tree = (page: Page) => page.evaluate(async () => {
    const { running } = await import("/_lohko/test/app.js" as string);
    return running()?.tree() as string | undefined;
  });
  // The engine comes slowly here, so that there is a bar to see.
  let go = () => {};
  const slowly = new Promise<void>((done) => { go = done; });
  await page.route("**/lohko_app_bg.wasm", async (route) => { await slowly; await route.continue(); });
  await page.goto(`${server.url}lamp/`);
  await page.locator(".wait progress").waitFor();
  check(await page.locator(".wait [role=status]").textContent() === "Loading the app", "a bar shows while the engine comes");
  const words = page.evaluate(() => new Promise<string[]>((done) => {
    const all: string[] = [], place = document.querySelector(".wait")!;
    new MutationObserver(() => { all.push(place.querySelector("small")!.textContent!); if (!place.isConnected) done(all); }).observe(document.body, { subtree: true, childList: true, characterData: true });
  }));
  go();
  const heard = await words;
  check(heard.some((w) => /^\d+\.\d of \d+\.\d MB$/.test(w)) && heard.at(-1) === "Starting …", "it tells how much has come", heard);
  await page.waitForSelector("html[data-ready]");
  check(await page.locator(".wait").count() === 0 && !!(await tree(page)), "it goes away when the engine is there");
  await page.unroute("**/lohko_app_bg.wasm");
  const until = async (page: Page, words: string) => {
    for (const end = Date.now() + 20000; Date.now() < end; await page.waitForTimeout(50)) if ((await tree(page))?.includes(words)) return true;
    return false;
  };
  const kept = (path: string) => page.evaluate((path) => new Promise<any>((done, no) => {
    const ask = indexedDB.open("lohko", 1);
    ask.onerror = () => no(ask.error);
    ask.onsuccess = () => {
      const get = ask.result.transaction("saves").objectStore("saves").get(path);
      get.onsuccess = () => { ask.result.close(); done(get.result); };
      get.onerror = () => no(get.error);
    };
  }), path);
  const keep = (path: string, text: string) => page.evaluate(([path, text]) => new Promise<void>((done, no) => {
    const ask = indexedDB.open("lohko", 1);
    ask.onsuccess = () => {
      const put = ask.result.transaction("saves", "readwrite");
      put.objectStore("saves").put({ text, at: 1 }, path);
      put.oncomplete = () => { ask.result.close(); done(); };
      put.onerror = () => no(put.error);
    };
  }), [path, text] as const);

  await open("lamp");
  check(await until(page, '"on":false'), "an app opens at its address");
  check((await page.title()).endsWith(" · Lohko"), "and gives the page its name", await page.title());
  const key = await page.evaluate(async () => {
    const { running } = await import("/_lohko/test/app.js" as string);
    return JSON.parse(running().about()).actions[0].keys[0] as string;
  });
  await page.keyboard.press(key);
  check(await until(page, '"on":true'), "a key works in it");

  await page.reload();
  await page.waitForSelector("html[data-ready]");
  check(await until(page, '"on":true'), "it is as it was after the page is loaded again");
  check((await kept("/lamp/"))?.text.length > 10 && !(await kept("/menu/")), "the save is its own");
  await open("menu");
  check(await until(page, '"things":[]'), "another app on the same host has nothing of it");
  await page.waitForFunction(() => !document.querySelector<HTMLElement>("#picture")!.hidden);
  const box = (await page.locator("#picture").boundingBox())!;
  check(box.width === 1280 && box.height === 800, "its picture fills the window", JSON.stringify(box));

  // A save that can't be opened stays until the person lets go of it.
  await page.goto(`${server.url}nothing`);
  await keep("/lamp/", "x");
  await open("lamp");
  const sorry = page.getByText("Your save is from another version and can't be opened.");
  await sorry.waitFor();
  check((await kept("/lamp/")).text === "x", "a save that can't be opened is told, and kept");
  await page.reload();
  await sorry.waitFor();
  check((await kept("/lamp/")).text === "x", "also when the page is loaded again");
  await page.getByRole("button", { name: "Start from the beginning" }).click();
  check(await until(page, '"on":false') && !(await sorry.isVisible()), "and then it starts from the beginning");

  await open("needs");
  check(!!(await tree(page)), "an app has its kit");
  await open("yard");
  await until(page, "properties");
  await page.keyboard.press("Tab");
  const sound = await page.waitForFunction(async () => performance.getEntriesByType("resource").some((e) => e.name.endsWith("/_lohko/test/speaker.js")), null, { timeout: 20000 }).then(() => true, () => false);
  check(sound && !(await page.locator("#log").textContent())!.includes("No sound"), "an app can sound", await page.locator("#log").textContent());

  // Half of an upload, or a mistake.
  await open("lamp");
  await until(page, '"on":false');
  await page.keyboard.press(key);
  await until(page, '"on":true');
  const script = Object.keys(bundle("lamp").texts).find((p) => p.endsWith(".koto") && p.startsWith("scripts/"))!;
  changed.set(`lamp/${script}`, "x = (");
  await page.reload();
  await page.locator("#faults").waitFor();
  check((await page.locator("#faults").textContent())!.includes(script), "a fault shows its file", await page.locator("#faults").textContent());
  check(!(await sorry.isVisible()), "and is not taken for an old save");
  changed.clear();
  await page.reload();
  check(await until(page, '"on":true'), "the save is there when the fault is gone");
  faults.set("needs", ["No folder beside `needs` is the kit `test-kit`."]);
  await open("needs");
  check((await page.locator("#faults").textContent())!.includes("is the kit `test-kit`"), "what the server found is told");

  check(refused.length === 0, "the policy refuses nothing that the page needs", refused.join("\n"));
  await open("lamp");
  await page.evaluate(() => new Promise((done) => {
    const s = document.createElement("script");
    s.src = "/lamp/evil.js";
    s.onload = s.onerror = done;
    document.head.append(s);
  }));
  check(!(await page.evaluate(() => (window as any).evil)), "a script of the space does not run");

  // The same app in two tabs.
  const tabs = await browser.newContext({ viewport: { width: 800, height: 600 } });
  const [first, second] = [await tabs.newPage(), await tabs.newPage()];
  for (const tab of [first, second]) {
    await tab.goto(`${server.url}lamp/`);
    await tab.waitForSelector("html[data-ready]");
    await until(tab, '"on":false');
  }
  await first.bringToFront();
  await first.keyboard.press(key);
  await until(first, '"on":true');
  await first.goto(`${server.url}nothing`);
  await second.bringToFront();
  const newer = second.getByText("This app was played in another tab");
  check(await newer.waitFor({ timeout: 3000 }).then(() => true, () => false), "a tab tells when another has gone further");
  await second.goto(`${server.url}lamp/`);
  await second.waitForSelector("html[data-ready]");
  check(await until(second, '"on":true'), "and does not write over it");
  await tabs.close();

  // How much has come.
  {
    const context = await browser.newContext(), page = await context.newPage(), slow = await context.newCDPSession(page);
    await slow.send("Network.enable");
    await slow.send("Network.emulateNetworkConditions", { offline: false, latency: 20, downloadThroughput: 8e6, uploadThroughput: 1e6 });
    await page.addInitScript(() => {
      const seen: [number, string][] = (window as any).seen = [];
      setInterval(() => { const bar = document.querySelector(".wait progress") as HTMLProgressElement; if (bar) seen.push([bar.value, document.querySelector(".wait small")!.textContent!]); }, 30);
    });
    await page.goto(`${server.url}lamp/`);
    await page.waitForSelector("html[data-ready]");
    const seen: [number, string][] = await page.evaluate(() => (window as any).seen), values = seen.map(([v]) => v);
    check(new Set(values).size > 5 && values.every((v, i) => !i || v >= values[i - 1]) && values.at(-1)! > 0.999, "a bar shows how much has come", values);
    check(seen.some(([, words]) => /^\d\.\d of \d\.\d MB$/.test(words)), "and tells it", seen.slice(0, 3));
    check(!(await page.$(".wait")), "it is gone when the app is there");
    await context.close();
  }

  // What can be missing.
  const lacking = async (path: string, before: (page: Page) => Promise<unknown>, words: string, what: string) => {
    const context = await browser.newContext(), page = await context.newPage();
    await before(page);
    await page.goto(`${server.url}${path}/`);
    const told = await page.getByText(words).first().waitFor({ timeout: 6000 }).then(() => true, () => false);
    check(told, what, await page.locator("main").innerText());
    await context.close();
  };
  await lacking("lamp", (page) => page.route("**/*.wasm", (route) => route.abort()), "The app can't be loaded", "an engine that doesn't load is told");
  await lacking("menu", (page) => page.addInitScript(() => {
    const get = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, kind: string, ...more: any[]) { return kind.startsWith("webgl") ? null : (get as any).call(this, kind, ...more); } as any;
  }), "This browser can't show the picture", "a browser without WebGL 2 is told");
  await lacking("lamp", (page) => page.addInitScript(() => {
    IDBObjectStore.prototype.get = function () { const ask = this.openCursor(); ask.addEventListener("success", (e) => { e.stopImmediatePropagation(); ask.onerror?.(new Event("error")); }); return ask as any; };
  }), "Your save can't be read", "a save that can't be read is not taken for none");

  // On a phone.
  const phone = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  const small = await phone.newPage();
  await small.goto(`${server.url}lamp/`);
  await small.waitForSelector("html[data-ready]");
  await small.locator("#actions button").first().tap();
  check(await until(small, '"on":true'), "a button on the glass works");
  await small.screenshot({ path: join(import.meta.dir, "../output/page-phone.png") });
  await page.screenshot({ path: join(import.meta.dir, "../output/page.png") });
} finally {
  await browser.close();
  server.stop(true);
}
process.exit(failed ? 1 : 0);
