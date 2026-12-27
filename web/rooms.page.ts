// Four play in one room through its link, from two browsers, and a fifth is told that it is full.
// Everything is real but Kota, which only this test has, and nothing leaves this computer:
//   just test-rooms
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type BrowserContext, type Page } from "playwright-core";
import { RoomAuth } from "./room-auth";
import { serveRooms } from "./rooms";

let failed = 0;
const began = performance.now();
const check = (ok: boolean, what: string, more = "") => {
  console.log(`${ok ? "ok    " : "FAILED"} ${((performance.now() - began) / 1000).toFixed(1).padStart(5)} s  ${what}${ok ? "" : ` ${more}`}`);
  if (!ok) failed++;
};
const folder = mkdtempSync(join(tmpdir(), "lohko-rooms-"));
const shots = process.env.SHOTS;
const [key, cert] = ["key.pem", "cert.pem"].map((name) => join(folder, name));
await Bun.$`openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 1 -subj /CN=127.0.0.1 -addext subjectAltName=IP:127.0.0.1 -addext basicConstraints=critical,CA:FALSE -keyout ${key} -out ${cert}`.quiet();
const spare = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => new Response() });
const port = spare.port!;
await spare.stop(true);
const origin = `https://127.0.0.1:${port}`, kota = "https://kota.test";

// What Kota does, for one person.
const auth = new RoomAuth({ origin, kota, async request(url) {
  if (url.endsWith("/token")) return Response.json({ token_type: "Bearer", access_token: "test", expires_in: 3600 });
  if (url.endsWith("/me")) return Response.json({ key: "a".repeat(64), name: "Aino Test", picture: "" });
  return new Response(null, { status: 204 });
} });
const rooms = serveRooms({
  origin, port, kota, auth, owners: "any", idleMs: 60_000,
  tls: { key: await Bun.file(key).text(), cert: await Bun.file(cert).text() },
  binary: process.env.LOHKO_APP ?? join(import.meta.dir, "../target/release/lohko-app"),
  games: [{ id: "plaza", name: "Plaza", folder: join(import.meta.dir, "../app/tests/apps/plaza"), requiresLogin: false }],
});
const launch = () => chromium.launch({
  executablePath: process.env.CHROMIUM ?? Bun.which("chromium") ?? undefined,
  args: process.env.SOFTWARE_GL
    ? ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"]
    : ["--use-angle=gl-egl", "--ignore-gpu-blocklist", "--enable-gpu"],
});
const browsers = await Promise.all([launch(), launch()]);
const errors: string[] = [];
async function context(at: number) {
  const context = await browsers[at].newContext({ ignoreHTTPSErrors: true, viewport: { width: 480, height: 360 } });
  context.setDefaultTimeout(30_000);
  context.on("page", (page) => {
    page.on("pageerror", (e) => errors.push(e.message));
    page.on("console", (m) => { if (/Content Security Policy/.test(m.text())) errors.push(m.text()); });
  });
  await context.route(`${kota}/**`, (route) => {
    const asked = new URL(route.request().url()).searchParams;
    const back = new URL(asked.get("redirect_uri")!);
    back.search = String(new URLSearchParams({ code: "test", state: asked.get("state")!, iss: kota }));
    return route.fulfill({ status: 302, headers: { location: back.href } });
  });
  return context;
}
/** Drawing by the processor takes all of its time, so then only the owner's page has a picture. */
const blind = () => {
  const get = HTMLCanvasElement.prototype.getContext as any;
  HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, kind: string, ...more: any[]) {
    return kind === "webgl2" ? null : get.call(this, kind, ...more);
  } as any;
};
const about = (page: Page) => page.locator("#about");
async function come(context: BrowserContext, link: string, name: string) {
  const page = await context.newPage();
  await page.goto(link);
  await page.locator("html[data-ready]").waitFor({ state: "attached" });
  await page.getByPlaceholder("Your name").fill(name);
  await page.getByRole("button", { name: /^(Play|Wait for a place)$/ }).click();
  return page;
}
const inside = (page: Page) => page.waitForFunction(() => !document.getElementById("running")!.hidden && document.getElementById("join")!.hidden);
const shot = async (page: Page, name: string) => { if (shots) await page.screenshot({ path: join(shots, `${name}.png`) }); };

try {
  const [first, second] = [await context(0), await context(1)];
  if (process.env.SOFTWARE_GL) await second.addInitScript(blind);
  const start = await first.newPage();
  await start.goto(origin);
  await start.locator("html[data-ready]").waitFor({ state: "attached" });
  check(await start.locator("#free").innerText() === "12 of 12 places are free now.", "the start page tells what is free");
  await start.getByLabel("Players, you too").fill("4");
  await shot(start, "start");
  await start.getByRole("button", { name: "Reserve and get a link" }).click();
  await start.getByText("Your room: Plaza").waitFor();
  check(await start.locator("#who").innerText().then((t) => t.includes("Aino Test")), "signed in with Kota on the way");
  const link = await start.getByLabel("Link for others").inputValue();
  check(link.startsWith(`${origin}/play#`), "the room has a link", link);
  await start.getByText("The places are given back in 15 minutes").waitFor();
  await shot(start, "reserved");

  const aino = await come(first, link, "Aino");
  await inside(aino);
  // In the other browser nobody has an account.
  const visit = await second.newPage();
  await visit.goto(link);
  await about(visit).getByText("Aino Test invites you to play Plaza. 3 places are free of 4.").waitFor();
  check(true, "the link tells who invites, to what, and how many places are left");
  await shot(visit, "invited");
  const others = await Promise.all(["Eero", "Iida", "Onni"].map((name) => come(second, link, name)));
  await Promise.all(others.map(inside));
  check(true, "four are in the same room, from two browsers");

  // What one does, another sees.
  const seen = (page: Page) => page.evaluate(async () => (await import(new URL("app.js", location.href).href)).running().tree());
  const before = await seen(others[0]);
  await aino.locator("#picture").focus();
  await aino.keyboard.down("KeyW");
  await aino.waitForTimeout(700);
  await aino.keyboard.up("KeyW");
  await others[0].waitForTimeout(300);
  check(await seen(others[0]) !== before, "one walks, and the others see it");
  await shot(aino, "playing");

  const fifth = await come(second, link, "Veera");
  await about(fifth).getByText("Plaza is full.").waitFor();
  check(true, "a fifth is told that it is full");
  await shot(fifth, "full");
  await others[2].close();
  await inside(fifth);
  check(true, "and comes in when somebody has left");

  await aino.getByRole("button", { name: "Your account and room" }).click();
  const menu = aino.locator("#lohko-account aside");
  await menu.getByText("4 of 4 places are taken.").waitFor();
  check((await menu.locator("li").allInnerTexts()).join() === "Aino,Eero,Iida,Veera" || (await menu.locator("li").count()) === 4, "the owner sees who is there", (await menu.locator("li").allInnerTexts()).join());
  await shot(aino, "owner");
  aino.on("dialog", (d) => d.accept());
  await menu.getByRole("button", { name: "Make a new link" }).click();
  await menu.getByText("This is the new link.").waitFor();
  const next = await menu.getByLabel("Link for others").inputValue();
  check(next !== link && aino.url() === next, "the owner makes a new link, and goes on with it");
  const old = await second.newPage();
  await old.goto(link);
  await about(old).getByText("This room is closed, or its link was changed.").waitFor();
  check(true, "the old link says that it is of no use");
  await inside(aino);
  check(await others[0].evaluate(() => !document.getElementById("running")!.hidden), "who was playing goes on");

  await menu.getByRole("button", { name: "Close the room" }).click();
  await Promise.all([aino, others[0], others[1], fifth].map((page) => about(page).getByText("This room is closed").waitFor()));
  check(true, "the owner closes the room, and all are told");
  await start.bringToFront();
  await start.reload();
  await start.locator("#reserve:not([hidden])").waitFor();
  check(await start.locator("#free").innerText() === "12 of 12 places are free now.", "the places are free again");
  // A game outside of a browser is opened to others through the server. It has no picture here.
  const game = Bun.spawn(["cargo", "test", "-q", "--profile", "quick", "-p", "lohko-app", "--test", "all", "--", "--ignored", "--nocapture", "a_game_is_open_to_others_through_a_server"], {
    cwd: join(import.meta.dir, ".."), env: { ...process.env, LOHKO_TEST_ROOMS: origin, SSL_CERT_FILE: cert }, stdout: "pipe", stderr: "inherit",
  });
  let told = "", page = Promise.withResolvers<string>();
  const read = (async () => {
    for await (const part of game.stdout.pipeThrough(new TextDecoderStream())) {
      told += part;
      const at = /open (https:\S+)\n/.exec(told)?.[1];
      if (at) page.resolve(at);
    }
    page.reject(new Error("the game ended"));
  })();
  const says = async (words: RegExp) => {
    for (const end = Date.now() + 20_000; Date.now() < end; await Bun.sleep(50)) if (words.test(told)) return;
    throw new Error(`the game didn't say ${words}: ${told.slice(-600)}`);
  };
  await start.goto(origin);
  await start.locator("html[data-ready]").waitFor({ state: "attached" });
  await start.getByRole("button", { name: "Log out" }).click();
  await start.getByRole("button", { name: "Sign in with Kota" }).waitFor();
  await start.goto(await page.promise);
  const code = new URL(await page.promise).searchParams.get("for")!.slice(0, 4);
  await start.getByText(`it shows the code ${code}`).waitFor();
  if (shots) await start.screenshot({ path: join(shots, "waits.png") });
  // Not without a look at the code.
  const go = start.getByRole("button", { name: "Sign in with Kota and open it" });
  await go.click();
  if (await start.locator("#own section").count() || told.includes("link ")) throw new Error("it went on without the code");
  await start.getByLabel("It is mine, and shows that code").check();
  await go.click();
  await start.getByText("Your game is open.").waitFor();
  await says(/^link /m);
  check(true, "whoever opens their own game signs in with Kota first");
  if (shots) await start.screenshot({ path: join(shots, "opened.png") });
  const open = await start.getByLabel("Link for others").inputValue();
  check(told.includes(`link ${open}\n`), "the page and the game have the same link", open);
  const friend = await second.newPage();
  await friend.goto(open);
  await about(friend).getByText("Aino Test invites you to play Plaza, which runs on their own computer.").waitFor();
  await friend.getByPlaceholder("Your name").fill("Eero");
  await friend.getByRole("button", { name: "Play" }).click();
  await inside(friend);
  await says(/^guests 1$/m);
  check(true, "a friend without an account is in the world on that computer");
  await shot(friend, "friend");
  const steps = await seen(friend);
  await friend.locator("#picture").focus();
  await friend.keyboard.down("KeyW");
  await friend.waitForTimeout(700);
  await friend.keyboard.up("KeyW");
  await friend.waitForTimeout(300);
  check(await seen(friend) !== steps, "and walks there");
  await start.getByText("2 of 4 places are taken.").waitFor();
  check((await start.locator("#own li").allInnerTexts()).includes("Eero"), "the owner sees them on the page");
  start.on("dialog", (d) => d.accept());
  await start.getByRole("button", { name: "Make a new link" }).click();
  for (const end = Date.now() + 10_000; Date.now() < end && told.match(/^link /gm)!.length < 2; await Bun.sleep(50));
  const newer = await start.getByLabel("Link for others").inputValue();
  check(newer !== open && told.includes(`link ${newer}\n`), "a new link comes to the game, too");
  check(await friend.evaluate(() => !document.getElementById("running")!.hidden), "and the friend plays on");
  // A page can't go to a computer at home, and says so instead of breaking.
  const lan = await second.newPage();
  await lan.goto(newer);
  await lan.locator("html[data-ready]").waitFor({ state: "attached" });
  await lan.evaluate(async () => (await import(new URL("app.js", location.href).href)).join("ws://192.168.8.102:7777/#abc", "Eero"));
  await lan.getByText("A page in a browser can't go to that computer.").waitFor();
  check(true, "an address at home is refused with words");
  await start.getByRole("button", { name: "Close the room" }).click();
  await about(friend).getByText("This room is closed").waitFor();
  await read;
  check(await game.exited === 0, "the owner closes it, and all are told", told.slice(-600));
  check(!errors.length, "no page had an error", errors.join("\n"));
} catch (error) {
  check(false, "the test came to its end", String(error));
  if (shots) for (const [i, page] of browsers.flatMap((b) => b.contexts()).flatMap((c) => c.pages()).entries()) await page.screenshot({ path: join(shots, `failed-${i}.png`) }).catch(() => {});
  console.log(errors.join("\n"));
} finally {
  await Promise.all(browsers.map((b) => b.close()));
  await rooms.stop();
  rmSync(folder, { recursive: true });
}
process.exit(failed ? 1 : 0);
