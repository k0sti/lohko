// Compares the runtimes: the same scenes must look alike in native OpenGL and
// WebGL2. With --bench, also runs both benchmarks, checks that their results
// agree and writes a table to output/benchmark.md.
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { chromium } from "playwright-core";
import { serve } from "./serve";

const root = join(import.meta.dir, "..");
const output = join(root, "output");
const native = join(root, "target/release/atom-demo");
const [width, height] = [640, 360];
// Rasterisers may disagree along edges, so a few pixels can differ.
const TOLERANCE = 0.01;

type Case = { name: string; ms: number; items: number; unit: string; checksum: string | null };
type Report = { renderer: string; cases: Case[] };

async function run(...args: string[]) {
  const process = Bun.spawn([native, ...args], { stdout: "ignore", stderr: "inherit" });
  if (await process.exited) throw new Error(`atom-demo ${args.join(" ")} failed`);
}

mkdirSync(output, { recursive: true });
const bench = process.argv.includes("--bench");
// Before the browser starts, which would compete for the CPU and GPU.
if (bench) await run("--bench", "--json", join(output, "native.json"));
const server = serve(0);
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM ?? Bun.which("chromium") ?? undefined,
  args: process.env.SOFTWARE_GL
    ? ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"]
    : ["--use-angle=gl-egl", "--ignore-gpu-blocklist", "--enable-gpu"],
});
let failed = false;
const check = (ok: boolean, text: string) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${text}`);
  failed ||= !ok;
};

try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  await page.goto(server.url.href);
  await page.waitForFunction(() => /fps/.test(document.getElementById("status")!.textContent!));
  await page.screenshot({ path: join(output, "web.png") });
  console.log(`web: ${await page.evaluate(() => (window as any).atom.renderer())}`);

  // Keys must reach the scene: holding W moves the camera of the huge terrain.
  const place = () => page.evaluate(() => (window as any).atom.demo.status().split(" | ")[1]);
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
    const { demo } = (window as any).atom;
    demo.land();
    demo.pixels(64, 36);
    return demo.status().match(/cells down to ([\d.]+) m/)[1];
  }, value);
  for (const [value, size] of [[0, "1"], [1, "0.5"], [2, "0.25"], [3, "0.125"]] as const) {
    check((await slide(value)) === size, `${value} subdivisions give cells of ${size} m`);
  }
  await page.screenshot({ path: join(output, "web-panel.png") });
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
  await page.waitForTimeout(1500);
  await page.screenshot({ path: join(output, "web-spectrum.png") });
  // Twice as large, then flat: the labels follow, and the landforms go to zero.
  await page.click("#double");
  const label = () => bar.locator("b").textContent();
  check((await label()) === "256 m", `an octave shift moves the lengths (${await label()})`);
  await page.click("#flat");
  const strengths = await page.evaluate(() => JSON.parse((window as any).atom.demo.landforms()).map((f: any) => f.strength));
  check(strengths.length === 4 && strengths.every((s: number) => s === 0), "Flat takes the landforms away");
  await page.screenshot({ path: join(output, "web-flat.png") });
  await page.click("#reset");
  check((await label()) === "128 m", "Reset undoes the shift");

  type View = { scene: string; lod?: number; detail: number; tint?: boolean; look?: number[]; full?: boolean; set?: Record<string, number>; smooth?: number; edges?: boolean; bare?: boolean };
  const smoothing = () => page.evaluate(() => (document.getElementById("smooth") as HTMLInputElement).value);
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.keyboard.press("KeyV");
  const voxels = await smoothing();
  await page.keyboard.press("KeyV");
  check(voxels === "0" && (await smoothing()) === "1", "V switches between voxels and smooth");

  const views: View[] = [
    { scene: "world", detail: 96 },
    { scene: "terrain", detail: 0 },
    { scene: "terrain", detail: 12, tint: true },
    { scene: "sierpinski", lod: 6, detail: 0 },
    { scene: "shapes", detail: 0 },
    { scene: "shapes", detail: 6, tint: true },
    { scene: "shapes", detail: 0, smooth: 0, edges: true },
    { scene: "huge", detail: 96, look: [1930000, 2300000, 2500, 0.3, -0.5], smooth: 0, bare: true },
    { scene: "huge", detail: 96, look: [2193000, 2152000, 6, 2.6, -0.25], smooth: 0.5, edges: true },
    { scene: "huge", detail: 48, look: [2160000, 2070000, 900, 0.3, -1.5], full: true, smooth: 0, bare: true },
    { scene: "huge", detail: 48, look: [1930000, 2300000, 5000, 0.3, -1.5], full: true, smooth: 0, bare: true },
    { scene: "huge", detail: 96, look: [2100000, 2100000, 600, 0.6, -0.25] },
    { scene: "huge", detail: 96, look: [2193000, 2152000, 45, 0.6, -0.12] },
    { scene: "huge", detail: 96, look: [2214000, 2178000, 14, 1.6, -0.08] },
    { scene: "huge", detail: 96, look: [2100000, 2100000, 60000, 0.6, -0.9], tint: true },
    // Straight down, terrain must fill the view: a gap between LODs would show.
    ...[[2100000, 2100000, 40], [2160000, 2070000, 900], [1930000, 2300000, 5000], [2100000, 2100000, 40000]].map(
      ([x, z, above]) => ({ scene: "huge", detail: 48, look: [x, z, above, 0.3, -1.5], full: true }),
    ),
    // As it starts, and with one bar of the spectrum raised or alone.
    ...[{}, { "wave-16384": 2 }, { "wave-64": 2 }, { "wave-512": 2, solo: 512 }].flatMap((set) => [
      { scene: "huge", detail: 96, look: [2055000, 2300000, 1500, 1.5, -0.15], set: { size: 0.25, ...set } },
      { scene: "huge", detail: 48, look: [2090000, 2263000, 900, 0.3, -1.5], full: true, set: { size: 0.25, ...set } },
    ]),
    // Flat, shifted by an octave, and with other landforms.
    ...[
      { ...Object.fromEntries(Array.from({ length: 20 }, (_, i) => [`wave-${2 ** i}`, 0])), "volcano-height": 0, rivers: 0, "red-rock": 0, swamps: 0 },
      { shift: 1 },
      { "volcano-height": 2, "volcano-size": -1.5, rivers: 2, "river-size": -1, "red-rock": 2, "red-rock-size": -1.5, "swamp-size": 1 },
    ].flatMap((set) => [
      { scene: "huge", detail: 96, look: [2055000, 2300000, 1500, 1.5, -0.15], set: { size: 0.25, ...set } },
      { scene: "huge", detail: 48, look: [2090000, 2263000, 900, 0.3, -1.5], full: true, set: { size: 0.25, ...set } },
    ]),
    // The same with other parameters: steep land is the hardest for seams.
    ...[
      { subdivisions: 0, trees: 3, grass: 0 },
      { subdivisions: 3, "tree-size": 2, grass: 4, branches: 2, forks: 1, leaves: 2 },
      { size: 0.25, height: 3, mountains: 2.5, hills: 2.5 },
      { seed: 7, land: 0.2, temperature: 0.2, moisture: 0.2, "object-range": 1, "object-detail": -1 },
    ].flatMap((set) => [
      { scene: "huge", detail: 64, look: [2193000, 2152000, 20, 0.6, -0.2], set },
      { scene: "huge", detail: 48, look: [2193000, 2152000, 60, 0.3, -1.5], full: true, set },
      { scene: "huge", detail: 48, look: [2100000, 2100000, 5000, 0.3, -1.5], full: true, set },
    ]),
  ];
  for (const { scene, lod = 7, detail, tint = false, look, full, set: changes = {}, smooth = 1, edges = false, bare = false } of views) {
    // The places above were chosen in a world with wide features.
    const set = scene === "huge" ? { size: 1, ...changes } : changes;
    const file = join(output, "native.rgba");
    await run("--scene", scene, "--lod", `${lod}`, "--detail", `${detail}`, ...(tint ? ["--tint"] : []),
      "--smooth", `${smooth}`, ...(edges ? ["--outlines"] : []), ...(bare ? ["--no-plants"] : []),
      ...(look ? ["--look", look.join(",")] : []), ...Object.entries(set).flatMap(([key, value]) => ["--set", `${key}=${value}`]), "--size", `${width}x${height}`, "--pixels", file);
    const expected = new Uint8Array(await Bun.file(file).arrayBuffer());
    const base64 = await page.evaluate(([args, view, look, w, h, set]) => {
      const { demo } = (window as any).atom;
      demo.set(...args);
      demo.set_view(...view);
      demo.reset_params();
      for (const [key, value] of Object.entries(set)) demo.set_param(key, value);
      if (look) demo.look(...look);
      let binary = "";
      for (const byte of demo.pixels(w, h)) binary += String.fromCharCode(byte);
      return btoa(binary);
    }, [[scene, 7, lod, detail, tint, edges], [smooth, !bare, true], look, width, height, set] as const);
    const actual = new Uint8Array(Buffer.from(base64, "base64"));
    let [different, open] = [0, 0];
    for (let i = 0; i < expected.length; i += 4) {
      if ([0, 1, 2].some((c) => Math.abs(actual[i + c] - expected[i + c]) > 8)) different++;
      // Alpha is 0 where nothing was drawn.
      if (!expected[i + 3] || !actual[i + 3]) open++;
    }
    const pixels = width * height;
    const share = different / pixels;
    check(
      actual.length === expected.length && share < TOLERANCE && (full ? open === 0 : open < pixels * 0.95),
      `${scene} LOD ${lod} detail ${detail}${look ? ` at ${look}` : ""}${Object.keys(set).length ? ` ${JSON.stringify(set)}` : ""}${smooth < 1 ? ` smoothing ${smooth}` : ""}: ${(share * 100).toFixed(3)}% of pixels differ, ${open} of ${pixels} open`,
    );
  }

  if (bench) {
    const a: Report = await Bun.file(join(output, "native.json")).json();
    const b: Report = await page.evaluate(() => (window as any).atom.bench());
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
  check(errors.length === 0, `no page errors ${errors.join("; ")}`);
} finally {
  await browser.close();
  server.stop(true);
}
process.exit(failed ? 1 : 0);
