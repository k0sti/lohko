// Runs the testbed (demo/src/testbed.rs) natively and in the browser at once. Checks
// must pass and report the same in both, and pictures must look alike. Also tries the
// controls of the web page. Everything ends up in output/testbed/index.html, to read.
// With --bench, runs both benchmarks instead, and writes output/benchmark.md.
import { availableParallelism } from "node:os";
import { mkdirSync } from "node:fs";
import { unlink } from "node:fs/promises";
import { join } from "node:path";
import { chromium, type Page } from "playwright-core";
import { serve } from "./serve";

const output = join(import.meta.dir, "../output");
const folder = join(output, "testbed");
const native = join(import.meta.dir, "../target/release/lohko-demo");
// Rasterisers may disagree along edges, so a few pixels can differ.
const TOLERANCE = 0.01;
// Each works on one core and has a world of its own, so a small machine gets fewer.
const PAGES = Math.max(2, Math.min(16, Math.floor(availableParallelism() / 2)));

type Row = { says: string; ok: boolean; said: string; ms: number };
type Screen = { title: string; text: string; views: [string, string][]; checks: string[] };
type Native = { renderer: string; screens: Screen[]; checks: Row[]; pictures: Row[] };
type Case = { name: string; ms: number; items: number; unit: string; checksum: string | null };
type Report = { renderer: string; cases: Case[] };

mkdirSync(folder, { recursive: true });
const start = performance.now();
const rows: Row[] = [];
const check = (ok: boolean, says: string, said = "", ms = 0) => {
  rows.push({ says, ok, said, ms });
  if (!ok) console.log(`FAIL ${says} ${said}`);
};

const errors: string[] = [];
const server = serve(0);
const launch = () => chromium.launch({
  executablePath: process.env.CHROMIUM ?? Bun.which("chromium") ?? undefined,
  args: process.env.SOFTWARE_GL
    ? ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"]
    : ["--use-angle=gl-egl", "--ignore-gpu-blocklist", "--enable-gpu"],
});
let browser: Awaited<ReturnType<typeof launch>>;

/** A page of its own process. An idle one draws only what it is told to. */
async function open(idle: boolean) {
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 720 } })).newPage();
  page.setDefaultTimeout(120_000);
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  await page.goto(server.url.href + (idle ? "#idle" : ""));
  await page.waitForFunction(() => (window as any).lohko);
  return page;
}

/** What the page's own controls do. */
async function controls() {
  const page = await open(false);
  await page.waitForFunction(() => /fps/.test(document.getElementById("status")!.textContent!));
  // Keys must reach the scene: holding W moves the camera of the huge terrain.
  const place = () => page.evaluate(() => (window as any).lohko.demo.status().split(" | ")[1]);
  const before = await place();
  await page.keyboard.down("w");
  await page.waitForTimeout(500);
  await page.keyboard.up("w");
  check((await place()) !== before, "holding W flies");

  // A slider of the debug panel must change the world, and Reset must undo it.
  const slide = (value: number) => page.evaluate((value) => {
    const input = document.getElementById("param-subdivisions") as HTMLInputElement;
    input.value = `${value}`;
    for (const type of ["input", "change"]) input.dispatchEvent(new Event(type));
    const { demo } = (window as any).lohko;
    demo.land();
    demo.pixels(64, 36);
    return demo.status().match(/cells down to ([\d.]+) m/)[1];
  }, value);
  for (const [value, size] of [[0, "1"], [1, "0.5"], [2, "0.25"], [3, "0.125"]] as const) {
    check((await slide(value)) === size, `${value} subdivisions give cells of ${size} m`);
  }
  await page.click("#reset");
  check(await page.evaluate(() => (document.getElementById("param-subdivisions") as HTMLInputElement).value === "2"), "Reset");

  // Bars of the terrain spectrum follow the pointer, and a click on a length has it alone.
  const bar = page.locator('#spectrum [data-wave="512"]');
  await bar.scrollIntoViewIfNeeded();
  const box = (await bar.boundingBox())!;
  const [x, high] = [box.x + box.width / 2, box.y];
  const said = () => page.evaluate(() => document.getElementById("bar")!.textContent!);
  await page.mouse.move(x, high + 80);
  await page.mouse.down();
  await page.mouse.move(x, high + 1);
  await page.mouse.up();
  check((await said()) === "Waves of 128 m to 256 m: 8.00 times", `a bar can be raised (${await said()})`);
  await page.mouse.click(x, high + 130);
  check((await said()).endsWith("alone"), "a bar can be heard alone");
  // Twice as large, then flat: the labels follow, and the landforms go to zero.
  await page.click("#double");
  const label = () => bar.locator("b").textContent();
  check((await label()) === "256 m", `an octave shift moves the lengths (${await label()})`);
  await page.click("#flat");
  const strengths = await page.evaluate(() => JSON.parse((window as any).lohko.demo.landforms()).map((f: any) => f.strength));
  check(strengths.length === 4 && strengths.every((s: number) => s === 0), "Flat takes the landforms away");
  await page.click("#reset");
  check((await label()) === "128 m", "Reset undoes the shift");

  // Each biome has a tab with its own bars and settings, and can be found.
  await page.getByRole("tab", { name: "Taiga" }).click();
  await page.click("#find");
  const biome = () => page.evaluate(() => (window as any).lohko.demo.status().split(" | ")[3]);
  check((await biome()) === "Taiga", `Find goes to the biome (${await biome()})`);
  await bar.scrollIntoViewIfNeeded();
  const own = (await bar.boundingBox())!;
  const stands = () => bar.locator("i").evaluate((e) => getComputedStyle(e).getPropertyValue("--height"));
  await page.mouse.click(x, own.y + 1);
  const raised = await stands();
  await page.getByRole("tab", { name: "All land" }).click();
  check(raised === "100%" && (await stands()) === "50%", `a biome has its own bars (${raised})`);
  await page.click("#reset");

  const smoothing = () => page.evaluate(() => (document.getElementById("smooth") as HTMLInputElement).value);
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.keyboard.press("KeyV");
  const voxels = await smoothing();
  await page.keyboard.press("KeyV");
  check(voxels === "0" && (await smoothing()) === "1", "V switches between voxels and smooth");

  // A dropped world opens, and choosing a scene leaves it. A broken one changes nothing.
  const hut = Buffer.from(await Bun.file(join(import.meta.dir, "../demo/src/testbed/hut.world")).arrayBuffer()).toString("base64");
  const drop = (cut: number) => page.evaluate(async ([hut, cut]) => {
    const bytes = Uint8Array.from(atob(hut as string), (c) => c.charCodeAt(0));
    const dataTransfer = new DataTransfer();
    dataTransfer.items.add(new File([bytes.slice(cut as number)], "hut.world"));
    dispatchEvent(new DragEvent("drop", { dataTransfer }));
    await new Promise((done) => setTimeout(done, 300));
    return (window as any).lohko.demo.status() as string;
  }, [hut, cut] as const);
  const alerts: string[] = [];
  page.on("dialog", (d) => (alerts.push(d.message()), d.accept()));
  check((await drop(1)).startsWith("huge") && alerts[0] === "hut.world: not an IOWORLD1 file", `a broken world is refused (${alerts})`);
  check((await drop(0)).startsWith("world of 8 m"), "a dropped world opens");
  const spot = () => page.evaluate(() => (window as any).lohko.demo.status().split(" | ")[1]);
  await page.click("#land");
  const stood = await spot();
  await page.click("#reset");
  check(stood === (await spot()), `terrain settings leave the camera in it alone (${stood}, ${await spot()})`);
  await page.selectOption("#scene", "huge");
  check(await page.evaluate(() => (window as any).lohko.demo.status().startsWith("huge")), "a scene can be chosen after it");

  // The function: curves follow while a number is dragged, the world when it is let go.
  await page.click("#function");
  const hills = page.locator('.number[data-key="hills"]');
  await page.waitForFunction(() => document.querySelector('.number[data-key="hills"]')!.textContent === "1.00");
  const state = () => page.evaluate(() => [document.querySelectorAll("canvas")[5].toDataURL(), (window as any).lohko.demo.param("hills")]);
  const [curve, usual] = await state();
  const at = (await hills.boundingBox())!;
  await page.mouse.move(at.x + 5, at.y + 5);
  await page.mouse.down();
  await page.mouse.move(at.x + 125, at.y + 5);
  const [dragged, same] = await state();
  await page.mouse.up();
  const [, after] = await state();
  check(usual === 1 && dragged !== curve && same === 1 && after === 2.5, `a number in the function can be dragged (${same}, then ${after})`);
  await page.waitForTimeout(500);
  await page.screenshot({ path: join(folder, "function.png") });
  await hills.dblclick();
  check((await state())[1] === 1, "a double click resets it");
  await page.click("#stop");

  // A grown form: step by step, by number, by text, and from a search.
  await page.selectOption("#scene", "form");
  const form = () => page.evaluate(() => (window as any).lohko.demo.status().split(" | ").slice(1, 5));
  const shows = (part: string) => page.waitForFunction((part) => (window as any).lohko.demo.status().includes(part), part);
  await shows("score");
  await page.click('[data-grow="reset"]');
  const [, start] = await form();
  await page.click('[data-grow="step"]');
  const [, stepped] = await form();
  check(start.startsWith("step 0 of") && stepped.startsWith("step 1 of"), `a form grows step by step (${start}, then ${stepped})`);
  await page.click('[data-grow="run"]');
  await page.waitForTimeout(600);
  await page.click('[data-grow="pause"]');
  const [, ran] = await form();
  await page.waitForTimeout(300);
  check(+ran.split(" ")[1] > 1 && (await form())[1] === ran, `it runs until paused (${ran})`);
  await page.locator("#form-shade").evaluate((input: HTMLInputElement) => {
    input.value = "0.8";
    input.dispatchEvent(new Event("change"));
  });
  const text = () => page.locator("#form-text").inputValue();
  check((await text()) === "tree:4539,shade=0.8", `a number changes the form (${await text()})`);
  await page.fill("#form-text", "elm:1");
  await page.press("#form-text", "Enter");
  check(await page.locator("#form-problem").isVisible(), "a wrong text says what is wrong");
  await page.fill("#form-text", "grass:22");
  await page.press("#form-text", "Enter");
  check((await form())[0] === "grass:22" && !(await page.locator("#form-problem").isVisible()), "a form can be written");
  await page.click("#form-keep");
  check((await page.locator("#favourites .row").count()) === 1, "and kept");
  await page.click("#search summary");
  await page.click("#search-go");
  await page.waitForFunction(() => document.querySelectorAll("#found button").length >= 6);
  await page.click("#search-go");
  const found = page.locator("#found button").first();
  const title = (await found.getAttribute("title"))!;
  await found.click();
  check(title.startsWith(`${(await form())[0]}, score`), `a search finds others (${title})`);
  // The wall: one of each species, then others like the one that was clicked, and back.
  const tiles = () => page.locator("#wall-tiles button canvas").count();
  const filled = () => page.waitForFunction(() => document.querySelectorAll("#wall-tiles button canvas").length === 12, undefined, { timeout: 60000 });
  await filled();
  const texts = () => page.locator("#wall-tiles button").evaluateAll((all) => all.map((b) => (b as HTMLElement).title));
  const each = await texts();
  await page.screenshot({ path: join(folder, "wall.png") });
  await page.locator("#wall-tiles button").nth(1).click();
  await filled();
  const like = await texts();
  check((await form())[0] === each[1] && like[0] === each[1] && new Set(like).size === 12 && like.every((t) => t.startsWith("birch:")), `a click shows a tree and others like it (${like[1]})`);
  await page.click("#wall-back");
  check((await texts()).join() === each.join(), "and one can go back");
  await page.selectOption("#wall-like", "willow");
  check((await texts()).every((t) => t.startsWith("willow:")) && (await tiles()) < 12, "one can look at a single species");
  // The rule that grows it: numbers in its formulas can be changed and given back.
  await page.fill("#form-text", "birch:3");
  await page.press("#form-text", "Enter");
  await page.click("#function");
  const steps = await page.locator("#rules-steps section").count();
  const clear = page.locator('#rules [data-key="clear"]');
  const drawnAs = await clear.textContent();
  await clear.scrollIntoViewIfNeeded();
  await clear.press("ArrowUp");
  const more = (await form())[0];
  const marked = await page.locator("#rules-steps .number.changed").count();
  await page.waitForTimeout(1500);
  await page.screenshot({ path: join(folder, "rules.png") });
  await clear.dblclick();
  const covered = await page.locator("#wall").isVisible();
  check(steps === 16 && !covered && more === `birch:3,clear=${+(+drawnAs! + 0.02).toFixed(3)}` && marked === 1 && (await form())[0] === "birch:3", `the function of a form shows its ${steps} steps, and its numbers can be changed (${more})`);
  await page.click("#rules-stop");
  check(await page.locator("#wall").isVisible(), "closed, it gives way to the pictures again");
  await page.fill("#form-text", "tree:3122");
  await page.press("#form-text", "Enter");
  await shows("score");
  await page.waitForTimeout(1000);
  await page.screenshot({ path: join(folder, "form.png") });
  // It can stand for a plant of the huge scene, which can be looked at and put back.
  await page.click("#plant-as");
  await page.selectOption("#scene", "huge");
  await page.click("#planted summary");
  const oak = () => page.locator("#plant-oak").inputValue();
  check((await oak()) === "tree:3122", `a form can be planted (${await oak()})`);
  const planted = performance.now();
  await page.waitForFunction(() => /\d plants \|/.test((window as any).lohko.demo.status()), null, { timeout: 120_000 });
  check(true, `the page grows the plants a little at a time (${((performance.now() - planted) / 1000).toFixed(1)} s)`);
  await page.fill("#plant-fern", "elm:1");
  await page.press("#plant-fern", "Enter");
  check(await page.locator("#plant-problem").isVisible(), "a wrong one says what is wrong");
  await page.locator("#plant-forms button", { hasText: "Look" }).nth(1).click();
  check((await text()).startsWith("tree:1703,"), "Look opens a plant in the form scene");
  await page.selectOption("#scene", "huge");
  await page.click("#reset");
  check((await oak()) === "tree:4539", "Reset brings the usual plants back");

  // The huge scene on foot, and as a cube.
  const status = () => page.evaluate(() => (window as any).lohko.demo.status().split(" | "));
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.keyboard.press("KeyM");
  check((await status())[2] === "on foot", "M goes from flying to walking");
  const from = (await status())[1];
  await page.keyboard.down("w");
  await page.waitForTimeout(1500);
  await page.keyboard.up("w");
  check((await status())[1] !== from, `holding W walks (${from} to ${(await status())[1]})`);
  await page.keyboard.press("KeyB");
  await page.click("#throw");
  check((await status())[2] === "on foot, 2 things thrown", `B and Throw throw things (${(await status())[2]})`);
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.keyboard.press("KeyX");
  check((await status())[2] === "on foot", "X takes them away");

  // A gamepad, as a browser gives it.
  const hold = (axes: number[], ...held: number[]) => page.evaluate(([axes, held]) => {
    const buttons = Array.from({ length: 17 }, (_, i) => ({ value: +held.includes(i) }));
    navigator.getGamepads = () => [null, { connected: true, mapping: "standard", axes, buttons }] as any;
    // It is read once in a frame.
    return new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done())));
  }, [axes, held] as const);
  const rest = [0, 0, 0, 0];
  const unmoved = (await status())[1];
  await hold([0, -1, 0, 0]);
  await page.waitForTimeout(1500);
  await hold(rest);
  check((await status())[1] !== unmoved, `the left stick walks (${unmoved} to ${(await status())[1]})`);
  await hold(rest, 2);
  await hold(rest, 2);
  await hold(rest);
  check((await status())[2] === "on foot, 1 thing thrown", `X on a gamepad throws one thing (${(await status())[2]})`);
  await hold(rest, 8);
  await hold(rest, 3);
  check((await status())[2].startsWith("cube of"), `Y goes on to the cube (${(await status())[2]})`);
  check((await page.inputValue("#mode")) === "cube", "the panel follows the gamepad");
  await hold(rest);
  await page.selectOption("#mode", "cube");
  await page.locator("#cube").evaluate((input: HTMLInputElement) => {
    input.value = "7";
    input.dispatchEvent(new Event("input"));
  });
  check((await status())[2] === "cube of 128 m", `the slider sets the cube's side (${(await status())[2]})`);
  await page.waitForFunction(() => (window as any).lohko.demo.status().includes(" 0 loading"));
  await page.screenshot({ path: join(folder, "cube.png") });
  await page.selectOption("#mode", "fly");

  // The testbed sets up its pictures, and the panel follows.
  await page.click("#testbed");
  const heading = () => page.locator("#guide h2").textContent();
  // Through all, as each must open.
  for (const _ of await page.evaluate(() => (window as any).lohko.screens)) await page.click("#next");
  while ((await heading()) !== "The terrain spectrum") await page.click("#next");
  await page.click("#check");
  await page.waitForFunction(() => document.querySelectorAll("#checks .ok").length === 4);
  const second = page.locator("#views button").nth(1);
  await second.click();
  check((await stands()) === "100%", "the testbed shows its screens");
  await page.waitForTimeout(1000);
  await page.screenshot({ path: join(folder, "page.png") });
}

/** Everything of the testbed in the browser, on several pages. */
async function web(screens: Screen[]) {
  const checks = screens.flatMap((s, i) => s.checks.map((_, k) => ({ at: [i, k] })));
  const pictures = screens.flatMap((s) => s.views.map(([, view]) => view));
  type Job = { run: (page: Page) => Promise<void>; weight: number };
  const said: { text: string; ms: number }[] = [];
  const seen: { bytes: Uint8Array; ms: number }[] = [];
  const timed = async <T>(run: () => Promise<T>) => {
    const from = performance.now();
    return { value: await run(), ms: performance.now() - from };
  };
  const jobs: Job[] = [
    ...pictures.map((view, i) => ({
      // Ground over air takes the longest.
      weight: /(^|[ .])y=/.test(view) ? 2 : 0,
      run: async (page: Page) => {
        const { value, ms } = await timed(() => page.evaluate((i) => {
          let binary = "";
          for (const byte of (window as any).lohko.demo.picture(i)) binary += String.fromCharCode(byte);
          return btoa(binary);
        }, i));
        seen[i] = { bytes: new Uint8Array(Buffer.from(value, "base64")), ms };
      },
    })),
    ...checks.map(({ at }, i) => ({
      weight: at[0] >= 4 ? 1 : 0,
      run: async (page: Page) => {
        const { value, ms } = await timed(() => page.evaluate(([s, c]) => (window as any).lohko.demo.check(s, c), at));
        said[i] = { text: value, ms };
      },
    })),
  ].sort((a, b) => b.weight - a.weight);
  await Promise.all(Array.from({ length: PAGES }, async () => {
    const page = await open(true);
    for (let job; (job = jobs.shift()); ) await job.run(page);
    await page.context().close();
  }));
  return { said, seen };
}

const escape = (text: string) => text.replace(/[&<>]/g, (c) => `&#${c.charCodeAt(0)};`);
const item = ({ ok, says, said }: Row) =>
  `<li class="${ok ? "ok" : "failed"}">${escape(says)}${said ? ` <small>${escape(said)}</small>` : ""}</li>`;

async function test() {
  const process = Bun.spawn([native, "--test", folder], { stdout: "ignore", stderr: "inherit" });
  const list = async () => {
    const page = await open(true);
    const screens: Screen[] = await page.evaluate(() => (window as any).lohko.screens);
    await page.context().close();
    return screens;
  };
  const [{ said, seen }] = await Promise.all([list().then(web), controls(), process.exited]);
  const own = rows.splice(0);
  const report: Native = await Bun.file(join(folder, "native.json")).json();

  let [picture, checked] = [0, 0];
  const sections: string[] = [];
  for (const { title, text, views, checks } of report.screens) {
    const from = rows.length;
    for (const says of checks) {
      const [a, b] = [report.checks[checked], said[checked++]];
      const same = b.text === `${a.ok ? "+" : "-"}${a.said}`;
      check(a.ok && same, says, same ? a.said : `native: ${a.said}; web: ${b.text}`, a.ms + b.ms);
    }
    const figures: string[] = [];
    for (const [says, view] of views) {
      const file = join(folder, `${picture}.rgba`);
      const [a, b] = [new Uint8Array(await Bun.file(file).arrayBuffer()), seen[picture]];
      await unlink(file);
      let different = 0;
      for (let i = 0; i < a.length; i += 4) {
        if ([0, 1, 2].some((c) => Math.abs(a[i + c] - b.bytes[i + c]) > 8) || !a[i + 3] !== !b.bytes[i + 3]) different++;
      }
      const share = (400 * different) / a.length;
      const row = report.pictures[picture];
      const alike = a.length === b.bytes.length && share < 100 * TOLERANCE;
      check(row.ok && alike, `Picture: ${says}`, `${row.said}, ${share.toFixed(3)} % differ on the web`, row.ms + b.ms);
      figures.push(`<figure><img src="${picture++}.png" alt=""><figcaption>${escape(says)}<br><code>${escape(view)}</code></figcaption></figure>`);
    }
    const paragraphs = text.split("\n").map((line) => `<p>${escape(line)}</p>`).join("");
    const results = rows.slice(from).filter((r) => !r.ok || !r.says.startsWith("Picture"));
    sections.push(`<h2>${escape(title)}</h2>${paragraphs}<div>${figures.join("")}</div><ul>${results.map(item).join("")}</ul>`);
  }
  own.push(...report.checks.slice(checked));
  rows.push(...own);
  for (const row of report.checks.slice(checked)) if (!row.ok) console.log(`FAIL ${row.says} ${row.said}`);
  sections.push(`<h2>The app's controls</h2><p>The web page, tried with a mouse and keyboard.</p><div><img src="function.png" alt="The generator as cards"><img src="form.png" alt="One grown form"><img src="rules.png" alt="The rule that grows it"><img src="page.png" alt="A screen of the testbed"></div><ul>${own.map(item).join("")}</ul>`);
  await Bun.write(join(folder, "index.html"), `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Lohko testbed</title>
<style>:root{color-scheme:light dark;font:16px/1.5 system-ui,sans-serif}body{max-width:1000px;margin:32px auto;padding:0 16px}
h2{margin-top:48px}p{max-width:70ch}div{display:grid;grid-template-columns:repeat(auto-fit,minmax(300px,1fr));gap:12px}figure{margin:0}img{width:100%;border-radius:6px}
figcaption,small,code{font-size:13px;opacity:.75}code{overflow-wrap:anywhere}ul{padding:0;list-style:none}li::before{content:"OK ";color:#2e9e4f;font-weight:600}li.failed::before{content:"Failed ";color:#d64545}</style>
<h1>Lohko</h1><p>Advanced Terrain Optimized Model: what it is, shown and checked. Made by <code>just test</code> from <code>demo/src/testbed.rs</code>.</p>${sections.join("\n")}</html>`);
  // The slowest first, to keep the testbed fast.
  const slow = [...rows].sort((a, b) => b.ms - a.ms).slice(0, 5);
  console.log(`slowest: ${slow.map((r) => `${r.says} ${(r.ms / 1000).toFixed(1)} s`).join("; ")}`);
}

async function benchmark() {
  // Before the browser starts, which would compete for the CPU and GPU.
  const process = Bun.spawn([native, "--bench", "--json", join(output, "native-bench.json")], { stdout: "ignore", stderr: "inherit" });
  if (await process.exited) throw new Error("the native benchmark failed");
  browser = await launch();
  const page = await open(true);
  const a: Report = await Bun.file(join(output, "native-bench.json")).json();
  const b: Report = await page.evaluate(() => (window as any).lohko.bench());
  await Bun.write(join(output, "web.json"), JSON.stringify(b, null, 2));
  check(a.cases.length === b.cases.length, `${b.cases.length} benchmark cases in both runtimes`);
  const rows = a.cases.map((n, i) => {
    const w = b.cases[i];
    if (n.checksum) check(n.name === w.name && n.checksum === w.checksum, `same result: ${n.name}`);
    return `| ${n.name} | ${n.items} ${n.unit} | ${n.ms.toFixed(3)} | ${w.ms.toFixed(3)} | ${(w.ms / n.ms).toFixed(2)}× |`;
  });
  const table = [
    `Native: ${a.renderer}  `, `Web: ${b.renderer}`, "",
    "| Case | Work | Native ms | Web ms | Web / native |", "|---|---|--:|--:|--:|", ...rows, "",
  ].join("\n");
  await Bun.write(join(output, "benchmark.md"), table);
  console.log(`\n${table}`);
}

const bench = process.argv.includes("--bench");
try {
  if (bench) await benchmark();
  else {
    browser = await launch();
    await test();
  }
  check(errors.length === 0, "no page errors", errors.join("; "));
} finally {
  await browser!?.close();
  server.stop(true);
}
const failed = rows.filter((r) => !r.ok).length;
console.log(`${rows.length - failed} ok, ${failed} failed, ${((performance.now() - start) / 1000).toFixed(0)} s${bench ? "" : `; read ${join(folder, "index.html")}`}`);
process.exit(failed ? 1 : 0);
