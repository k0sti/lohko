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

  const views = [
    ["world", 7, 96, false, false],
    ["terrain", 7, 0, false, false],
    ["terrain", 7, 12, true, false],
    ["sierpinski", 6, 0, false, false],
  ] as const;
  for (const [scene, lod, detail, tint, outlines] of views) {
    const file = join(output, "native.rgba");
    await run("--scene", scene, "--lod", `${lod}`, "--detail", `${detail}`, ...(tint ? ["--tint"] : []),
      "--size", `${width}x${height}`, "--pixels", file);
    const expected = new Uint8Array(await Bun.file(file).arrayBuffer());
    const base64 = await page.evaluate(([args, w, h]) => {
      const { demo } = (window as any).atom;
      demo.set(...args);
      let binary = "";
      for (const byte of demo.pixels(w, h)) binary += String.fromCharCode(byte);
      return btoa(binary);
    }, [[scene, 7, lod, detail, tint, outlines], width, height] as const);
    const actual = new Uint8Array(Buffer.from(base64, "base64"));
    let [different, drawn] = [0, 0];
    for (let i = 0; i < expected.length; i += 4) {
      const delta = (a: Uint8Array, at: number) =>
        Math.max(...[0, 1, 2].map((c) => Math.abs(a[i + c] - expected[at + c])));
      if (delta(actual, i) > 8) different++;
      if (delta(expected, 0) > 8) drawn++;
    }
    const pixels = width * height;
    const share = different / pixels;
    check(
      actual.length === expected.length && share < TOLERANCE && drawn > pixels / 20,
      `${scene} LOD ${lod} detail ${detail}: ${(share * 100).toFixed(3)}% of pixels differ, ${((drawn / pixels) * 100).toFixed(0)}% drawn`,
    );
  }

  if (process.argv.includes("--bench")) {
    const file = join(output, "native.json");
    await run("--bench", "--json", file);
    const a: Report = await Bun.file(file).json();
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
