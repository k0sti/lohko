// Opens the test apps in a browser and compares with the native command.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright-core";
import { serve } from "./serve";

const apps = join(import.meta.dir, "../app/tests/apps");
const native = join(import.meta.dir, `../target/${process.env.PROFILE ?? "release"}/lohko-app`);
let failed = 0;
const check = (ok: boolean, what: string, more = "") => {
  console.log(`${ok ? "ok    " : "FAILED"} ${what}${ok ? "" : ` ${more}`}`);
  if (!ok) failed++;
};
const same = (got: unknown, expected: unknown, what: string) =>
  check(Bun.deepEquals(got, expected), what, `\n  got ${JSON.stringify(got)}\n  not ${JSON.stringify(expected)}`);

function folder(name: string) {
  const root = join(apps, name);
  const files = (readdirSync(root, { recursive: true }) as string[]).filter((p) => statSync(join(root, p)).isFile());
  const [sounds, texts] = [true, false].map((s) => files.filter((p) => /\.(ogg|wav|png|figure|land)$/.test(p) === s));
  return {
    folder: name, texts: Object.fromEntries(texts.map((p) => [p, readFileSync(join(root, p), "utf8")])),
    sounds: sounds.map((p) => [p, readFileSync(join(root, p)).toString("base64")]),
  };
}

// A real gamepad on the desk must not play along.
const alone = () => { navigator.getGamepads = () => []; };

const server = serve(0);
// With the graphics card, as drawing by the processor takes minutes. SOFTWARE_GL=1 where there is none.
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM ?? Bun.which("chromium") ?? undefined,
  args: process.env.SOFTWARE_GL
    ? ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"]
    : ["--use-angle=gl-egl", "--ignore-gpu-blocklist", "--enable-gpu"],
});
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  // Long, as nothing but a busy processor may be there to draw.
  page.setDefaultTimeout(60000);
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.addInitScript(alone);
  await page.addInitScript(() => {
    const connect = AudioWorkletNode.prototype.connect as any;
    AudioWorkletNode.prototype.connect = function (this: AudioWorkletNode, to: any) {
      const ears = (window as any).ears = this.context.createAnalyser();
      // It must remember for longer than a slow picture blocks the page.
      ears.fftSize = 32768;
      connect.call(this, ears);
      return connect.call(this, to);
    } as any;
  });
  await page.goto(`${server.url}app.html`);
  await page.waitForSelector("html[data-ready]");

  // A tab of an app that answers late, as from a server, stays as it was put.
  const bare = await browser.newPage();
  await bare.goto(`${server.url}tabs.js`);
  same(await bare.evaluate(async () => {
    const { tabs } = await import(location.href), asked: boolean[] = [];
    const all = tabs({ free: () => false, back() {}, moved() {}, turned: (_: number, open: boolean) => asked.push(open) });
    const says = (shown: boolean) => all.app([{ node: 7, title: "Map", shown }]), seen: unknown[] = [];
    const now = () => seen.push([all.shown, asked.join(" ")]);
    says(false), all.show(true), now();
    all.show(false), now();                       // closed before the app has said that it is open
    says(true), now();
    says(false), now();
    says(true), now();                            // the app opens it by itself
    all.show(false), now();
    says(false), all.show(true), says(true), says(false), now();
    return seen;
  }), [[true, "true"], [false, "true false"], [false, "true false"], [false, "true false"], [true, "true false"], [false, "true false false"], [true, "true false false true"]], "a tab stays as it was put until the app has answered");
  await bare.reload();
  // An app that goes takes its open panels along, also where the page has one of its own.
  await bare.goto(`${server.url}tabs.js`);
  same(await bare.evaluate(async () => {
    const { tabs } = await import(location.href), seen: unknown[] = [];
    const all = tabs({ free: () => false, back() {}, moved() {}, turned() {} });
    const menu = (node: number, shown: boolean) => all.app([{ node, title: "Menu", shown }]);
    all.add({ id: "you", title: "You", element: document.createElement("p") });
    menu(1, false); menu(1, true); seen.push(all.shown, all.is_on("app:Menu"));
    all.app([]); seen.push(all.shown);
    menu(2, false); seen.push(all.shown, all.is_on("app:Menu"));
    return seen;
  }), [true, true, false, false, false], "the next app doesn't begin with the panels of the last one");
  // In the game what is open stays, but no row of tabs without an open one, and not the menu.
  same(await bare.evaluate(async () => {
    localStorage.clear();
    const { tabs } = await import(location.href), said: string[] = [];
    let had = true;
    const all = tabs({ free: () => had, back: (yes: boolean) => said.push(`back ${yes}`), moved() {}, turned: (node: number, open: boolean) => said.push(`${node} ${open}`), plays: (yes: boolean) => said.push(`plays ${yes}`) });
    const panel = (node: number, title: string, more = {}) => ({ node, title, shown: false, ...more });
    all.app([panel(1, "Menu", { leaves: true, key: "menu" })]);
    all.add({ id: "people", title: "People", side: "right", element: document.createElement("p") });
    const seen: unknown[] = [];
    const now = () => seen.push([all.shown, all.playing, [...document.querySelectorAll("#tabs:not([hidden]) [role=tab]")].map((t) => t.textContent).join(" "), said.splice(0).join(", ")]);
    all.show(true), now();
    all.play(), now();
    all.use(true), now();
    all.play(), all.turn("people", false), now();   // the last one is gone, and all with it
    all.turn("people", true), now();
    seen.push(all.of_key("menu"));
    return seen;
  }), [[true, false, "Menu People", "1 true"], [true, true, "People", "1 false, plays true, back true"], [true, false, "Menu People", "1 true, plays false"], [false, false, "", "1 false, plays true, back true, plays false, back false"], [true, false, "People", ""], "app:Menu"], "panels that are open stay in the game");
  await bare.reload();
  // The first nine tabs have a number, from the left, unless the app has its own use of Alt.
  same(await bare.evaluate(async () => {
    localStorage.clear();
    const { tabs } = await import(location.href);
    let counts = true;
    const all = tabs({ free: () => false, back() {}, moved() {}, turned() {}, counts: () => counts });
    for (const [i, side] of ["left", "right", "left"].entries()) all.add({ id: `p${i}`, title: `P${i}`, side, number: i + 6, element: document.createElement("p") });
    all.show(true);
    const labels = () => [...document.querySelectorAll("#tabs [role=tab]")].map((t) => `${(t as HTMLElement).dataset.id} ${(t as HTMLElement).dataset.f} ${t.getAttribute("aria-keyshortcuts")}`);
    const seen: unknown[] = [labels(), all.of_place(2), all.of_place(4) ?? null];
    counts = false;
    all.show(false), all.show(true);
    return [...seen, labels()];
  }), [["p0 Alt 1 Alt+1 F6", "p2 Alt 2 Alt+2 F8", "p1 Alt 3 Alt+3 F7"], "p2", null, ["p0 F6 F6", "p2 F8 F8", "p1 F7 F7"]], "tabs have numbers");
  await bare.reload();
  // One that is beside the game leaves the mouse alone, and comes back when others close.
  same(await bare.evaluate(async () => {
    localStorage.clear();
    const { tabs } = await import(location.href), said: string[] = [];
    const all = tabs({ free: () => (said.push("free"), true), back: () => said.push("back"), moved() {}, turned: (node: number, open: boolean) => said.push(`${node} ${open}`), plays: (yes: boolean) => said.push(`plays ${yes}`) });
    const shown = { 1: false, 2: false, 3: false } as Record<number, boolean>;
    const says = (more: Record<number, boolean>) => { Object.assign(shown, more); all.app([{ node: 1, title: "Map" }, { node: 2, title: "Plans", mouse: "held", side: "right", high: 200 }, { node: 3, title: "Decorate", mouse: "free" }].map((p) => ({ ...p, shown: shown[p.node] }))); };
    const seen: unknown[] = [];
    const now = () => seen.push([all.shown, all.playing, all.points, all.mere, ["Map", "Plans", "Decorate"].filter((t) => all.is_on(`app:${t}`)).join(" "), said.splice(0).join(", ")]);
    says({}), says({ 2: true }), now();
    all.turn("app:Map", true), says({ 1: true }), now();
    all.turn("app:Map", false), says({ 1: false }), now();
    says({ 3: true }), now();
    all.use(true), all.show(false), says({ 3: false }), now();
    all.use(true), now();                         // not into the world's own again
    // What is taken away may ask for that again when it hears of it.
    all.add({ id: "chat", title: "Chat", element: document.createElement("p"), changed(on: boolean) { if (!on) all.remove("chat"); } });
    all.turn("chat", true), all.remove("chat");
    return seen;
  }), [
    [true, true, false, true, "Plans", "plays true"],
    [true, false, false, false, "Map Plans", "free, plays false, 1 true"],
    [true, true, false, true, "Plans", "1 false, plays true, back"],
    [true, true, true, true, "Plans Decorate", ""],
    [true, true, false, true, "Plans", "free, plays false, 3 false, plays true, back"],
    [true, false, false, true, "Plans", "free, plays false"],
  ], "panels beside the game leave it the mouse");
  await bare.reload();
  // A tab is dragged beside a panel, into the middle of one, and to a side of the screen.
  await bare.setViewportSize({ width: 1400, height: 800 });
  await bare.evaluate(async () => {
    localStorage.clear();
    const { tabs } = await import(location.href);
    const all = tabs({ free: () => false, back() {}, moved() {}, turned() {} });
    for (const [id, side] of [["Map", "left"], ["Bag", "left"], ["Chat", "right"]]) all.add({ id, title: id, side, element: document.createElement("p") });
    all.show(true);
  });
  const columns = () => bare.evaluate(() => [...document.querySelectorAll("#tabs .column")].map((c) => [...c.querySelectorAll(".group")].map((g) => [...g.querySelectorAll("[role=tab]")].map((t) => (t as HTMLElement).dataset.id).join(" ")).join(" / ")).join(" | "));
  const drag = async (id: string, to: (box: { x: number; y: number; width: number; height: number }) => [number, number], over: string) => {
    const at = (await bare.locator(`#tabs [data-id=${id}]`).boundingBox())!, box = (await bare.locator(over).last().boundingBox())!;
    await bare.mouse.move(at.x + 9, at.y + 9);
    await bare.mouse.down();
    await bare.mouse.move(...to(box), { steps: 4 });
    const marks = await bare.evaluate(() => [document.querySelectorAll("#tabs .goal").length, !(document.querySelector("#tabs .mark") as HTMLElement).hidden]);
    await bare.mouse.up();
    return [...marks, await columns(), await bare.evaluate(() => document.querySelectorAll("#tabs .goal, #tabs .ghost").length)];
  };
  same([
    await columns(),
    await drag("Bag", (b) => [b.x + b.width - 20, b.y + 300], "#tabs .left .group"),
    await drag("Chat", (b) => [b.x + b.width / 2, b.y + 380], "#tabs .left .group"),
    await drag("Map", () => [1370, 400], "#tabs"),
    await drag("Bag", (b) => [b.x + b.width / 2, b.y + b.height - 20], "#tabs .right .group"),
    await drag("Chat", () => [4, 400], "#tabs"),
  ], [
    "Map Bag | Chat",
    [4, true, "Map | Bag | Chat", 0],
    [4, true, "Map | Bag Chat", 0],
    [3, true, "Bag Chat | Map", 0],
    [4, true, "Chat | Map / Bag", 0],
    [4, true, "Chat | Map / Bag", 0],
  ], "tabs are dragged to all sides of others");
  await bare.close();

  const kits = JSON.stringify([folder("kit")]);
  for (const [name, actions] of [["lamp", ["toggle"]], ["turret", ["aim", "fire", "power"]], ["checklist", ["new"]], ["garden", ["sand", "stone", "wire", "gate"]], ["yard", ["drop", "aim", "lift", "kick", "hole"]], ["road", ["go"]], ["quarry", ["dig", "pave", "heap", "build", "drop"]], ["masonry", ["hole", "base", "brick", "hole"]], ["needs", []]] as const) {
    const file = join(tmpdir(), `lohko-app-${process.pid}.json`);
    const orders = ["--chance", "5", "--join", "1", ...actions.flatMap((a) => ["--press", a]), "--steps", "200", "--save", file];
    const run = Bun.spawnSync([native, join(apps, name), ...orders]);
    if (run.exitCode) throw new Error(run.stderr.toString());
    const expected = await Bun.file(file).text();
    await Bun.file(file).delete();
    const got = await page.evaluate(async ([app, kits, actions]) => {
      const { WebApp, WebSounds } = await import("./pkg/lohko_app.js?0" as string);
      const { folder, sounds } = JSON.parse(app);
      const all = new WebSounds();
      for (const [path, bytes] of sounds) all.add(folder, path, Uint8Array.from(atob(bytes), (c) => c.charCodeAt(0)));
      const a = new WebApp(app, kits, 5, all);
      a.join(1); a.step();
      for (const action of actions) for (const down of [true, false]) { a.press(action, down); a.step(); }
      for (let i = 0; i < 200; i++) a.step();
      return a.save();
    }, [JSON.stringify(folder(name)), kits, actions as readonly string[]] as const);
    check(got === expected, `${name}: the same save in the browser as native`, `\n  ${got}\n  ${expected}`);
  }

  const broken = Bun.spawnSync([native, join(apps, "broken")]).stderr.toString().trim().split("\n");
  const got = await page.evaluate(async (app) => {
    const { WebApp } = await import("./pkg/lohko_app.js?0" as string);
    try { new WebApp(app, "[]", 1); } catch (e) { return (e as Error).message.split("\n"); }
  }, JSON.stringify(folder("broken")));
  same(got, broken, "broken: the same faults in the browser as native");

  // As a script without end would stop the page.
  const endless = await page.evaluate(async () => {
    const { WebApp } = await import("./pkg/lohko_app.js?0" as string);
    const texts = {
      "app.toml": 'api = 1\nid = "a"\nname = "A"\nversion = "1"',
      "nodes/app.toml": 'script.file = "scripts/app.koto"',
      "scripts/app.koto": "f = |x| (1,).each(|y| f y).consume()\ng = |x| 1 + g x\nexport on_start = |me, msg| f 1\nexport on_join = |me, msg| g 1\nexport on_leave = |me, msg|\n  loop\n    x = 1",
    };
    const a = new WebApp(JSON.stringify({ folder: "a", texts }), "[]", 1);
    a.join(1); a.leave(1); a.step();
    return a.log();
  });
  check(endless.length === 3 && /calls.*\n.*calls.*\n.*steps/.test(endless.join("\n")), "endless scripts stop in the browser", endless.join("\n"));

  // The browser has a small stack. Each of these is a fault or nothing, and the engine goes on.
  const deep = await page.evaluate(async () => {
    const { WebApp } = await import("./pkg/lohko_app.js?0" as string);
    const run = (lines: string[]) => {
      const script = `export on_start = |me, msg|\n  me.set 'script.limit', 1000000\n  me.send 'go'\nexport on_go = |me, msg|\n  ${lines.join("\n  ")}\nexport on_join = |me, msg| me.set 'alive', true`;
      const texts = { "app.toml": 'api = 1\nid = "a"\nname = "A"\nversion = "1"', "nodes/app.toml": 'script.file = "scripts/app.koto"', "nodes/part.toml": "", "scripts/app.koto": script };
      const a = new WebApp(JSON.stringify({ folder: "a", texts }), "[]", 1);
      a.step(); a.step(); a.join(1); a.step(); a.step();
      return JSON.parse(a.tree()).properties.alive === true;
    };
    const failed: string[] = [];
    const makes = [["x = []", "[x]"], ["x = ()", "(x,)"], ["x = {}", "{x}"], ["x = {}", "{@base: x}"], ["x = (1, 2).iter()", "x.skip 0"]];
    const cases = makes.flatMap(([first, more]) => ["1", "log '{x}'", "koto.deep_copy x", "x == koto.copy x", "{}.insert x", "x.to_list()"]
      .map((then) => [first, "for i in 0..150000", `  x = ${more}`, then]));
    cases.push(["at = me", "loop", "  at = at.make 'part'"], ["at = me", "for i in 0..64", "  at = at.make 'part'"], ["x = [1]", "x.extend x"], ["iterator.repeat(1).consume()"]);
    for (const lines of cases) try { if (!run(lines)) failed.push(lines.join("; ")); } catch (e) { failed.push(`${lines.join("; ")}: ${e}`); }
    const texts = (script: string) => ({ "app.toml": 'api = 1\nid = "a"\nname = "A"\nversion = "1"', "nodes/app.toml": 'script.file = "scripts/app.koto"', "scripts/app.koto": script });
    for (const script of ["(".repeat(50) + "1" + ")".repeat(50), "not ".repeat(390) + "true", "(".repeat(20000), Array.from({ length: 100 }, (_, i) => " ".repeat(i * 2) + "if true").join("\n") + "\n" + " ".repeat(200) + "1"]) {
      try { new WebApp(JSON.stringify({ folder: "a", texts: texts(`x = 1\n${script}`) }), "[]", 1); } catch (e) { if (e instanceof WebAssembly.RuntimeError) failed.push(`${script.slice(0, 20)}…: ${e}`); }
    }
    return failed;
  });
  same(deep, [], "very deep and endless things end nothing in the browser");

  const bad = JSON.stringify([folder("kit"), { folder: "bad", texts: { "share.toml": 'id = "bad"' } }]);
  check(await page.evaluate(async ([app, kits]) => {
    const { WebApp } = await import("./pkg/lohko_app.js?0" as string);
    return !!new WebApp(app, kits, 1);
  }, [JSON.stringify(folder("needs")), bad] as const), "a broken kit that is not used does not matter");

  // As a person does it.
  await page.setInputFiles("#folder", join(apps, "lamp"));
  await page.getByRole("button", { name: "Lamp on or off" }).waitFor();
  const lamp = page.locator("#tree li", { hasText: "app/lamp" }).last();
  const on = (value: boolean) => lamp.getByText(`on: ${value}`, { exact: true }).waitFor({ timeout: 60000 });
  await on(false);
  await page.getByRole("button", { name: "Lamp on or off" }).click();
  await on(true);
  await page.locator("h1").click();
  await page.keyboard.press("Space");
  await on(false);
  await page.getByRole("button", { name: "Lamp on or off" }).focus();
  await page.keyboard.press("Enter");
  await on(true);
  await page.keyboard.press("Space");
  await on(false);
  check(true, "the lamp changes by pointer, by its key, and by Enter and Space on the button");
  await page.getByText("Asleep").waitFor({ timeout: 60000 });
  check(true, "and then the page rests");
  await page.screenshot({ path: join(import.meta.dir, "../output/app.png") });

  check(await page.locator("#picture").isHidden(), "an app without models has no picture");

  // The turret, seen. A picture is compared with another one of the same size.
  const canvas = page.locator("#picture");
  const picture = async () => {
    await page.evaluate(() => new Promise((f) => requestAnimationFrame(() => requestAnimationFrame(f))));
    return (await canvas.screenshot()).toString("base64");
  };
  const wait = async (name: string, timeout = 15000) => {
    await page.getByRole("button", { name }).click();
    // It was asleep before this, too.
    await page.waitForTimeout(100);
    await page.getByText("Asleep").waitFor({ timeout });
    return picture();
  };
  await page.setInputFiles("#folder", join(apps, "turret"));
  await canvas.waitFor({ timeout: 60000 });
  await page.getByText("Asleep").waitFor({ timeout: 60000 });
  const first = await picture();
  await canvas.screenshot({ path: join(import.meta.dir, "../output/app-turret.png") });
  const aimed = await wait("Aim at the battery");
  check(aimed !== first, "the turret turns in the picture");
  await canvas.screenshot({ path: join(import.meta.dir, "../output/app-turret-aimed.png") });
  check(await wait("Fire") === aimed, "and is as it was after the recoil");
  const dark = await wait("Power on or off");
  check(dark !== aimed && await wait("Power on or off") === aimed, "its lights go off and on");
  await canvas.hover();
  await page.mouse.down();
  await page.mouse.move(400, 500, { steps: 4 });
  await page.mouse.up();
  const dragged = await picture();
  await canvas.press("ArrowUp");
  const lifted = await picture();
  check(dragged !== aimed && lifted !== dragged, "one can look around by pointer and by keys");
  await page.screenshot({ path: join(import.meta.dir, "../output/app-models.png") });

  // One app after the other in the same page, a large one and then a small one.
  for (const [name, seen] of [["masonry", "stone"], ["garden", "256 grass"]] as const) {
    await page.setInputFiles("#folder", join(apps, name));
    await page.getByText(seen).first().waitFor({ timeout: 60000 });
    await picture();
    check(await page.locator("#running").isVisible(), `${name} is drawn after another app`);
  }

  // The garden, which was opened last. Its rules change what is seen.
  await page.getByText("256 grass").waitFor({ timeout: 60000 });
  const green = await wait("Pour sand");
  await page.getByText("8 sand").waitFor({ timeout: 60000 });
  await canvas.screenshot({ path: join(import.meta.dir, "../output/app-garden.png") });
  check(await wait("Put a stone on the grass") !== green, "a stone is seen on the grass");
  await page.getByText("255 grass").waitFor({ timeout: 60000 });
  const shut = await wait("Wire on or off");
  await page.getByText("lamps: 1").waitFor({ timeout: 60000 });
  const open = await wait("Open or close the gate");
  await canvas.screenshot({ path: join(import.meta.dir, "../output/app-garden-open.png") });
  check(open !== shut && await wait("Open or close the gate") === shut, "the gate opens and closes in the picture");

  // Someone in a house. The camera leaves out what is before them: the colour of the middle tells.
  await page.setInputFiles("#folder", join(apps, "house"));
  await page.getByText("Asleep").waitFor({ timeout: 60000 });
  const colour = (shot: string) => page.evaluate(async (shot) => {
    const image = await createImageBitmap(await (await fetch(`data:image/png;base64,${shot}`)).blob());
    const paint = new OffscreenCanvas(1, 1).getContext("2d")!;
    paint.drawImage(image, image.width / 2, image.height / 2, 1, 1, 0, 0, 1, 1);
    const [r, g, b] = paint.getImageData(0, 0, 1, 1).data as any;
    return r > g && r > b ? "wall" : g > r && g > b ? "someone" : "roof";
  }, shot);
  // The house is there a moment after the words.
  let seen = await colour(await picture());
  for (let i = 0; i < 50 && seen !== "wall"; i++) { await Bun.sleep(100); seen = await colour(await picture()); }
  same(seen, "wall", "a wall hides someone");
  same(await colour(await wait("See through the wall")), "someone", "`camera.clear` leaves out what is before them");
  await canvas.screenshot({ path: join(import.meta.dir, "../output/app-house.png") });
  same(await colour(await wait("Look from above, or from behind")), "someone", "also a roof");
  await page.setInputFiles("#folder", join(apps, "house"));
  await page.getByText("Asleep").waitFor({ timeout: 60000 });
  same(await colour(await wait("Look from above, or from behind")), "roof", "a roof hides them from above");
  same(await colour(await wait("Take the roof off")), "someone", "`camera.roof` takes it off");
  await canvas.screenshot({ path: join(import.meta.dir, "../output/app-house-open.png") });

  // The yard. Things fall, float and hang on joints.
  await page.setInputFiles("#folder", join(apps, "yard"));
  await page.getByText("wet: 2").waitFor({ timeout: 60000 });
  await page.getByText("Asleep").waitFor({ timeout: 60000 });
  const calm = await picture();
  await canvas.screenshot({ path: join(import.meta.dir, "../output/app-yard.png") });
  check(await wait("Drop a crate and a ball", 60000) !== calm, "a crate and a ball lie in the yard");
  const up = await wait("Lift up or down", 60000);
  await canvas.screenshot({ path: join(import.meta.dir, "../output/app-yard-up.png") });
  check(await wait("Lift up or down", 60000) !== up, "the lift goes up and down");
  const day = await picture();
  const night = await wait("Day or night");
  await canvas.screenshot({ path: join(import.meta.dir, "../output/app-yard-night.png") });
  check(night !== day && await wait("Day or night") === day, "it gets dark, and light again");

  // What the page plays is heard by a listener beside the speakers. Ends when it is loud enough.
  const loudness = (enough: number, time: number) => page.evaluate(async ([enough, time]) => {
    const ears = (window as any).ears as AnalyserNode;
    let most = 0;
    for (const until = performance.now() + time; most <= enough && performance.now() < until;) {
      const all = new Float32Array(ears.fftSize);
      // The page stops its sound when all is quiet, and then the listener stays as it was.
      if (ears.context.state === "running") ears.getFloatTimeDomainData(all);
      most = all.reduce((most, v) => Math.max(most, Math.abs(v)), most);
      await new Promise((f) => setTimeout(f, 10));
    }
    return most;
  }, [enough, time] as const);
  // The crickets fade for three seconds, and longer where pictures are slow.
  let left = 1;
  for (let i = 0; left > 0 && i < 20; i++) left = await loudness(0, 1500), await page.waitForTimeout(500);
  check(left === 0, "the yard gets quiet");
  await page.getByRole("button", { name: "Ring the bell" }).click();
  check(await loudness(0.001, 15000) > 0.001, "and one hears its bell");
  await page.getByRole("button", { name: "Day or night" }).click();
  await page.waitForTimeout(3500);
  check(await loudness(0.05, 15000) > 0.05, "crickets sing at night, also when nothing else goes on");
  await page.getByRole("button", { name: "Sound" }).click();
  await page.waitForTimeout(3000);
  check(await loudness(0, 1500) === 0, "and the sound can be turned off");

  // A huge land. It comes in while one looks, and is small here, as nothing but the processor
  // may be there to draw it.
  const wide = page.viewportSize()!;
  await page.setViewportSize({ width: 560, height: 420 });
  page.setDefaultTimeout(180000);
  await page.setInputFiles("#folder", join(apps, "quarry"));
  await page.getByText("digger1").first().waitFor({ timeout: 60000 });
  const whole = async () => {
    let old = "";
    for (let now = await picture(), i = 0; now !== old && i < 60; i++) old = now, await page.waitForTimeout(3000), now = await picture();
    return old;
  };
  const meadow = await whole();
  await canvas.screenshot({ path: join(import.meta.dir, "../output/app-quarry.png") });
  await page.getByRole("button", { name: "Dig a hole ahead" }).click();
  await page.getByText("grass").first().waitFor({ timeout: 60000 });
  check(await whole() !== meadow, "a hole is seen in the land");
  await canvas.screenshot({ path: join(import.meta.dir, "../output/app-quarry-dug.png") });

  await page.setInputFiles("#folder", join(apps, "lamp"));
  await page.getByRole("button", { name: "Lamp on or off" }).waitFor();
  await canvas.waitFor({ state: "hidden", timeout: 60000 });
  await page.setViewportSize(wide);
  page.setDefaultTimeout(60000);

  // Two pages and a native host in one world. Without a graphics card, both draw on the same
  // processor, and it can take ten seconds until one is seen by the other.
  const host = Bun.spawn([native, join(apps, "plaza"), "--host", "127.0.0.1:0", "--invitation", "come-in"], { stdout: "pipe", stderr: "inherit" });
  try {
    const { value } = await host.stdout.getReader().read();
    const link = /ws:\S+/.exec(new TextDecoder().decode(value))![0];
    const other = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    await other.addInitScript(alone);
    other.on("pageerror", (e) => errors.push(e.message));
    const ways: { close(): unknown }[] = [];
    await other.routeWebSocket(/^ws:/, (way) => { way.connectToServer(); ways.push(way); });
    await other.goto(`${server.url}app.html#join=${encodeURIComponent(link)}`);
    await other.waitForSelector("html[data-ready]");
    const enter = async (page: typeof other, name: string, link: string) => {
      await page.locator("#link").fill(link);
      await page.locator("#name").fill(name);
      await page.getByRole("button", { name: "Join" }).click();
    };
    await enter(page, "Eve", link.replace("come-in", "wrong"));
    await page.getByText("The invitation is not right.").waitFor({ timeout: 60000 });
    check(true, "a page doesn't get in without the right invitation");
    await enter(page, "Ann", link);
    await page.getByText('called: "Ann"').waitFor({ timeout: 60000 });
    await enter(other, "Ben", link);
    await other.getByText('called: "Ben"').waitFor({ timeout: 60000 });
    await page.getByText('called: "Ben"').waitFor({ timeout: 60000 });
    const card = (page: typeof other) => page.getByText(/^node.for: /).allTextContents();
    same([await card(page), await card(other)], [["node.for: 1"], ["node.for: 2"]], "two pages are in one world, and each has only its own card");
    await page.locator("h1").click();
    await page.keyboard.press("Space");
    await other.getByText("1 crate").waitFor({ timeout: 60000 });
    check(true, "what one does is seen by the other");
    const place = (page: typeof other) => page.locator("#tree li", { hasText: 'called: "Ann"' }).last().getByText("node.place").first().textContent();
    const before = await place(other);
    await page.keyboard.down("KeyD");
    await page.waitForTimeout(600);
    await page.keyboard.up("KeyD");
    // Without a graphics card, a picture can take a quarter of a second.
    let [there, here] = [before, ""] as (string | null)[];
    for (let i = 0; i < 20 && (there === before || there !== here); i++) {
      await page.waitForTimeout(250);
      [there, here] = [await place(other), await place(page)];
    }
    check(there !== before && there === here, "and when one walks, both have the same place", `${before} ${there} ${here}`);
    await other.locator("#picture").screenshot({ path: join(import.meta.dir, "../output/app-plaza.png") });

    ways.at(-1)!.close();
    await other.getByText("Trying again").waitFor({ timeout: 60000 });
    await page.keyboard.press("Space");
    await other.getByText("You are in the world").waitFor({ timeout: 60000 });
    await page.waitForTimeout(300);
    const tree = (page: typeof other) => page.locator("#tree").evaluate((e) => [...e.querySelectorAll("li")].filter((l) => !/card/.test(l.querySelector("b")!.textContent!)).map((l) => [...l.children].filter((c) => c.tagName === "CODE").map((c) => c.textContent).join()).filter((t) => !/ball/.test(t)));
    same(await tree(other), await tree(page), "one that lost its connection comes back to the same tree");
    same(await card(other), ["node.for: 2"], "as the same person");
    await other.close();
  } finally {
    host.kill();
    await host.exited;
  }
  await page.getByText("Trying again").waitFor({ timeout: 60000 });
  check(true, "a page says so when the host is gone");
  await page.setInputFiles("#folder", join(apps, "lamp"));
  await page.getByRole("button", { name: "Lamp on or off" }).waitFor();

  // The 2D tree: a menu and a field, with keys, mouse, touch and a gamepad.
  await page.setInputFiles("#folder", join(apps, "menu"));
  await canvas.waitFor({ timeout: 60000 });
  await page.getByText("Asleep").waitFor({ timeout: 60000 });
  const things = (...all: string[]) => page.waitForFunction((all) => {
    const text = [...document.querySelectorAll("#tree code")].map((e) => e.textContent!).find((t) => t.startsWith("things: "));
    const got = JSON.parse(text!.slice(8)).map((t: { title: string; done: boolean }) => `${t.title}${t.done ? " x" : ""}`);
    return JSON.stringify(got) === JSON.stringify(all);
  }, all, { timeout: 60000 }).catch(async () => { throw new Error(`not ${all}: ${await page.locator("#tree").textContent()}`); });
  const said = (text: string) => page.waitForFunction((text) => document.querySelector("#said")!.textContent === text, text, { timeout: 60000 });
  await canvas.focus();
  await page.keyboard.press("Tab");
  await said("Something to do");
  await page.keyboard.type("Leipää 🍞");
  await page.keyboard.press("Enter");
  await things("Leipää 🍞");
  await page.keyboard.type("one two");
  await page.keyboard.press("Control+Shift+ArrowLeft");
  await page.keyboard.press("Control+KeyX");
  await page.keyboard.press("Home");
  await page.keyboard.press("Control+KeyV");
  await page.keyboard.press("Tab");
  await said("Add");
  await page.keyboard.press("Space");
  await things("Leipää 🍞", "twoone ");
  await page.keyboard.press("ArrowDown");
  await said("Leipää 🍞");
  await page.keyboard.press("Enter");
  await things("Leipää 🍞 x", "twoone ");
  check(true, "a menu and a field work with keys, also to cut and paste");
  await page.waitForTimeout(100);
  await canvas.screenshot({ path: join(import.meta.dir, "../output/app-menu.png") });
  const spot = async (words: string) => {
    // Once it has been drawn.
    const found = await page.waitForFunction((words) => (window as any).places().find(([w]: [string]) => w === words)?.[1], words, { timeout: 60000 });
    const [x, y] = await found.jsonValue();
    const box = (await canvas.boundingBox())!;
    return [box.x + x, box.y + y] as const;
  };
  await page.mouse.click(...await spot("twoone "));
  await things("Leipää 🍞 x", "twoone  x");
  await page.mouse.click(...await spot("Clear all"));
  await things();
  await page.mouse.click(...await spot("Something to do"));
  await page.keyboard.type("abc def");
  await page.mouse.dblclick(...await spot("abc def"));
  await page.keyboard.press("Control+KeyA");
  await page.keyboard.type("x");
  await page.keyboard.press("Enter");
  await things("x");
  check(true, "and with the mouse");
  const touches = await page.context().newCDPSession(page);
  const tap = async (words: string) => {
    const [x, y] = await spot(words);
    await touches.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
    await touches.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  };
  await tap("Clear all");
  await things();
  await tap("Something to do");
  await page.waitForFunction(() => document.activeElement?.id === "writing", undefined, { timeout: 60000 });
  await page.keyboard.insertText("Maito");
  await tap("Add");
  await things("Maito");
  check(true, "and by touch, with the letters of the phone");
  await page.evaluate(() => {
    const pad = { index: 0, id: "Pad", connected: true, mapping: "standard", axes: [0, 0, 0, 0], buttons: Array.from({ length: 17 }, () => ({ value: 0, pressed: false })) };
    navigator.getGamepads = () => [pad] as any;
    (window as any).press = async (button: number) => {
      for (const value of [1, 0]) {
        pad.buttons[button].value = value;
        await new Promise((f) => setTimeout(f, 80));
      }
    };
    dispatchEvent(new Event("gamepadconnected"));
  });
  const press = async (...all: number[]) => { for (const b of all) await page.evaluate((b) => (window as any).press(b), b); };
  await page.locator("h1").click();
  await press(1, 13);
  await said("Something to do");
  await press(0, 15, 0);
  await canvas.screenshot({ path: join(import.meta.dir, "../output/app-letters.png") });
  await press(9);
  await things("Maito", "w");
  await press(13, 0);
  await things("Maito x", "w");
  check(true, "and with a gamepad alone, which writes with letters on the screen");
  await page.evaluate(() => { navigator.getGamepads = () => []; });

  // The mouse that an app holds, and one keyboard as two gamepads.
  await page.setInputFiles("#folder", join(apps, "couch"));
  await canvas.waitFor({ timeout: 60000 });
  const tree = (text: string, count = 1) => page.waitForFunction(([text, count]) => document.querySelector("#tree")!.textContent!.split(text as string).length - 1 === count, [text, count] as const, { timeout: 60000 })
    .catch(async () => { throw new Error(`not ${count} times ${text}: ${await page.locator("#tree").textContent()}`); });
  const holds = (yes: boolean) => page.waitForFunction((yes) => (document.pointerLockElement?.id === "picture") === yes, yes, { timeout: 60000 });
  await tree("person: 1", 1);
  const middle = (await canvas.boundingBox())!;
  const [x, y] = [middle.x + middle.width / 2, middle.y + middle.height / 2];
  await page.mouse.click(x, y);
  await holds(true);
  await tree("digs: 0");
  await page.mouse.click(x, y);
  await tree("digs: 1");
  await page.mouse.wheel(0, 100);
  await tree("nexts: 1");
  await page.mouse.move(x + 50, y);
  await tree("yaw: -5");
  check(true, "an app holds the mouse, and hears its buttons, its wheel and how far it goes");
  await page.keyboard.press("Escape");
  await holds(false);
  await page.keyboard.press("Escape");
  await holds(true);
  check(true, "and gives it back for a menu");
  await page.keyboard.press("Tab");
  await tree("Person 2");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Space");
  await tree("digs: 2");
  await tree("digs: 1");
  await page.waitForTimeout(200);
  await canvas.screenshot({ path: join(import.meta.dir, "../output/app-couch.png") });
  check(true, "one keyboard is two gamepads, and two people");
  await tree('got: "here alone null"');
  await page.keyboard.press("F2");
  await tree('got: "here alone 5"');
  check(true, "an app keeps choices on the computer of a person");

  // The person's own files. The browser's private folder stands for one that they choose.
  await page.evaluate(async () => {
    const root = await navigator.storage.getDirectory();
    const lists = await root.getDirectoryHandle("mine", { create: true });
    const out = await (await lists.getFileHandle("checklist.md", { create: true })).createWritable();
    await out.write("# Shop\n- [ ] Bread\n");
    await out.close();
    (window as any).showDirectoryPicker = async () => lists;
    (window as any).read = async () => (await (await lists.getFileHandle("checklist.md")).getFile()).text().catch(() => ""); // It may be written just now.
  });
  await page.setInputFiles("#folder", join(apps, "checklist"));
  await page.getByText('note: "Not kept in a file"').waitFor();
  await page.getByRole("button", { name: "Let it read and write Lists" }).click();
  await page.getByText('note: "Kept in Lists/checklist.md"').waitFor({ timeout: 60000 });
  const stage = (await page.locator("#picture").boundingBox())!;
  const bread = await (await page.waitForFunction(() => (window as any).places().find(([w]: [string]) => w === "Bread")?.[1])).jsonValue();
  await page.screenshot({ path: join(import.meta.dir, "../output/app-checklist.png") });
  await page.mouse.click(stage.x + bread[0], stage.y + bread[1]);
  await page.waitForFunction(async () => (await (window as any).read()).includes("[x] Bread"));
  await page.waitForTimeout(100);
  same(await page.evaluate(() => (window as any).read()), "# Shop\n- [x] Bread\n", "the checklist changes a file that the person chose");
  await page.getByRole("button", { name: "Stop using Lists" }).click();
  await page.getByText('note: "Not kept in a file"').waitFor({ timeout: 60000 });
  check(true, "and it can be taken back");

  // An app of a space, in a frame of another page, as Kota would have it.
  for (const name of ["checklist", "needs", "broken"]) {
    const got = await page.evaluate(async ([app, kit]) => {
      const { openSpace } = await import("./space.js" as string);
      const files = ({ texts, sounds }: any) => ({
        list: () => [...Object.keys(texts), ...sounds.map(([p]: any) => p), "Notes/not of the app.md"],
        read: async (path: string) => path in texts ? new TextEncoder().encode(texts[path]).buffer
          : Uint8Array.from(atob(sounds.find(([p]: any) => p === path)[1]), (c) => c.charCodeAt(0)).buffer,
      });
      const frame = document.createElement("iframe");
      Object.assign(frame.style, { position: "fixed", inset: 0, width: "100%", height: "100%", border: 0, zIndex: 9 });
      document.body.append(frame);
      const all: Record<string, string> = { "Lists/checklist.md": "- [ ] Tea\n" }, asked: string[] = [], reached: string[] = [];
      (window as any).all = all;
      const docs = {
        read: async (path: string) => { reached.push(path); return { text: all[path] ?? null, version: all[path] ?? null }; },
        write: async (path: string, text: string, version: string | null) => {
          if ((all[path] ?? null) !== version) throw new Error("changed");
          all[path] = text;
          return { version: text };
        },
        list: async () => [],
      };
      const allow = (asks: object) => { asked.push(JSON.stringify(asks)); return Object.keys(asks); };
      const running = await openSpace(frame, { engine: "app.html?closed", files: files(app), kits: () => [files(kit)], allow, docs })
        .catch((e: Error) => e.message);
      if (typeof running === "string") { frame.remove(); return { why: running }; }
      (window as any).running = running;
      await new Promise((done) => setTimeout(done, 700));
      let reach = "reached";
      try { frame.contentWindow!.document; } catch { reach = "closed"; }
      return { name: running.about.name, asked, reached, reach, saved: JSON.parse(await running.save()).world !== undefined };
    }, [folder(name), folder("kit")] as const);
    if (name === "broken") same((got as any).why?.split("\n").length, broken.length, "a frame tells the faults of an app");
    else {
      const lists = name === "checklist";
      same(got, { name: lists ? "Checklist" : (got as any).name, asked: lists ? ['{"Lists":true}'] : [], reached: lists ? ["Lists/checklist.md"] : [], reach: "closed", saved: true }, `${name} runs in a frame of another page`);
      if (lists) {
        const inner = page.frames().find((f) => f.url().includes("#inside"))!;
        const [x, y] = await (await inner.waitForFunction(() => (window as any).places().find(([w]: [string]) => w === "Tea")?.[1])).jsonValue();
        await page.mouse.click(x, y);
        await page.waitForFunction(() => (window as any).all["Lists/checklist.md"].includes("[x] Tea"), undefined, { timeout: 60000 });
        check(true, "a press in the frame changes the person's file through the page around it");
        await page.screenshot({ path: join(import.meta.dir, "../output/app-space.png") });
      }
      await page.evaluate(async () => { await (window as any).running.close(); document.querySelector("iframe")!.remove(); });
    }
  }

  // The engine crashes. The page says so, and the next app opens.
  await page.setInputFiles("#folder", join(apps, "lamp"));
  await page.getByRole("button", { name: "Lamp on or off" }).waitFor();
  await page.evaluate(async () => {
    const { WebApp } = await import("./pkg/lohko_app.js?0" as string);
    WebApp.prototype.step = () => { throw new WebAssembly.RuntimeError("unreachable"); };
  });
  await page.getByRole("button", { name: "Lamp on or off" }).click();
  await page.getByText("The engine stopped").waitFor({ timeout: 60000 });
  check(await page.locator("#running").isHidden(), "a crash is told on the page");

  await page.setInputFiles("#folder", apps);
  await page.getByRole("button", { name: "broken" }).waitFor();
  same(await page.locator("#apps button").allTextContents(), ["broken", "checklist", "couch", "garden", "guide", "house", "lamp", "looks", "masonry", "menu", "needs", "plaza", "quarry", "range", "road", "turret", "yard"], "a folder of apps lists them");
  await page.getByRole("button", { name: "needs" }).click();
  await page.getByText('greeting: "from the app"').waitFor({ timeout: 60000 });
  check(true, "an app finds its kit in the same folder");
  await page.getByRole("button", { name: "broken" }).click();
  same(await page.locator("#faults li").count(), broken.length, "faults are listed on the page");
  check(await page.locator("#running").isHidden(), "and the app before it is gone");
  await page.screenshot({ path: join(import.meta.dir, "../output/app-faults.png") });
  same(errors, [], "no page errors");
} finally {
  await browser.close();
  server.stop(true);
}
// The program for speech would keep it open.
process.exit(failed ? 1 : 0);
