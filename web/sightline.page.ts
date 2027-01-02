// just build-sightline && bun web/sightline.page.ts [FOLDER for pictures] [PART]
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { type Browser, chromium } from "playwright-core";
import { serve } from "./serve";

// Draws with a graphics card if there is one. ANGLE=swiftshader does without.
const angle = process.env.ANGLE ?? (existsSync("/dev/dri/renderD128") ? "vulkan" : "swiftshader");
const card = angle !== "swiftshader";
// Without a card, pages in one browser wait for each other, so each part has its own.
const launch = () => chromium.launch({
  executablePath: process.env.CHROMIUM ?? Bun.which("chromium")!,
  headless: true,
  args: ["--no-sandbox", "--use-angle=" + angle, "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"],
});
const server = serve(0, "/sightline/index.html"), folder = process.argv[2];
const errors: string[] = [], browsers: Browser[] = [];
async function open() {
  const browser = await launch();
  browsers.push(browser);
  const page = await browser.newPage({ viewport: card ? { width: 1280, height: 720 } : { width: 800, height: 450 } });
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => { if (["error", "warning"].includes(m.type()) && !/ReadPixels/.test(m.text())) errors.push(m.text()); });
  await page.goto(server.url.href);
  await page.waitForSelector("#loading", { state: "hidden", timeout: 20000 });
  // Coarse land is enough to draw without a card.
  if (!card) await page.locator("#pixels").fill("8");
  return {
    page,
    text: (id: string) => page.locator("#" + id).innerText(),
    settled: (most: number) => page.waitForFunction((n) => {
      const t = document.querySelector("#missing")!.textContent!;
      return t !== "–" && parseFloat(t) <= n;
    }, most, { timeout: 30000 }),
    picture: async (name: string) => { if (folder) await page.screenshot({ path: `${folder}/${name}.png` }); },
  };
}

async function land() {
  const { page, text, settled, picture } = await open();
  await page.waitForTimeout(3000);
  await settled(0.02);
  await picture("endless");
  for (const mode of ["Rectangles", "Detail"]) {
    await page.getByRole("button", { name: mode }).click();
    await page.waitForTimeout(400);
    await picture(mode.toLowerCase());
  }
  await page.getByRole("button", { name: "Shaded" }).click();
  await page.click("#outside");
  await page.waitForTimeout(500);
  await picture("outside");
  await page.click("#outside");
  await page.check("#show");
  await page.click("#fly");
  await page.waitForTimeout(1500);
  await picture("rays");
  await page.uncheck("#show");
  await page.waitForTimeout(6000);
  await picture("flying");
  console.log("flying:", await text("missing"), await text("bricks"), await text("quads"), await text("tiles"),
    await page.getAttribute("#tiles", "title"), await text("time"), await text("sent"));
  await page.click("#fly");
  await settled(0.05);
  await page.setViewportSize({ width: 390, height: 800 });
  await page.waitForTimeout(400);
  assert(await page.evaluate(() => document.body.scrollWidth <= innerWidth));
}

async function mouse() {
  const { page, settled, picture } = await open();
  const held = (yes: boolean) => page.waitForFunction((yes) => (document.pointerLockElement?.tagName === "CANVAS") === yes, yes, { timeout: 8000 });
  const panel = () => page.locator("#panel").isVisible();
  await page.mouse.click(300, 220);
  await held(true);
  await page.waitForSelector("#cross", { state: "visible" });
  assert(!(await panel()));
  await page.keyboard.press("Tab");
  await held(false);
  await page.waitForSelector("#panel", { state: "visible" });
  await page.keyboard.press("Tab");
  await held(true);
  await page.waitForSelector("#panel", { state: "hidden" });
  await settled(0.05);
  const before = await page.screenshot();
  await page.mouse.move(400, 220);
  await page.mouse.move(500, 250);
  await page.waitForTimeout(300);
  assert(!before.equals(await page.screenshot()));
  for (let i = 0; i < 3; i++) await page.mouse.down().then(() => page.mouse.up());
  await page.mouse.click(500, 250, { button: "right" });
  await settled(0.05);
  await picture("dug");
  await page.keyboard.press("Tab");
  await held(false);
  // Shift and Tab still goes between settings.
  await page.locator("#rays").focus();
  await page.keyboard.press("Shift+Tab");
  assert.equal(await page.evaluate(() => document.activeElement!.id), "radius");
  await held(false);
}

async function gorge() {
  const { page, settled, picture } = await open();
  await page.selectOption("#world", "gorge");
  await page.waitForTimeout(2500);
  await settled(0.02);
  await picture("gorge");
  // Without rays nothing comes back.
  await page.click("#stop");
  await page.click("#clear");
  await page.waitForFunction(() => document.querySelector("#bricks")!.textContent === "0");
  await page.click("#stop");
  await settled(0.05);
}

try {
  const parts = { land, mouse, gorge }, only = process.argv[3];
  await Promise.all(Object.entries(parts).filter(([name]) => !only || name === only).map(async ([name, part]) => {
    const start = performance.now();
    await part();
    console.log(name, "in", ((performance.now() - start) / 1000).toFixed(0), "s");
  }));
  assert.deepEqual(errors, []);
} finally {
  server.stop(true);
  await Promise.all(browsers.map((b) => b.close()));
}
