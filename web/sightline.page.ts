// just build-sightline && bun web/sightline.page.ts [FOLDER for pictures]
import assert from "node:assert/strict";
import { chromium } from "playwright-core";
import { serve } from "./serve";

const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM ?? Bun.which("chromium")!,
  headless: true,
  args: ["--no-sandbox", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"],
});
const server = serve(0), folder = process.argv[2];
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => { if (["error", "warning"].includes(m.type()) && !/ReadPixels/.test(m.text())) errors.push(m.text()); });
  await page.goto(new URL("sightline/index.html", server.url).href);
  const text = (id: string) => page.locator("#" + id).innerText();
  const settled = (most: number) => page.waitForFunction((n) => {
    const t = document.querySelector("#missing")!.textContent!;
    return t !== "–" && parseFloat(t) <= n;
  }, most, { timeout: 60000 });
  const picture = async (name: string) => { if (folder) await page.screenshot({ path: `${folder}/${name}.png` }); };
  await page.waitForSelector("#loading", { state: "hidden", timeout: 60000 });
  await settled(0.02);
  await picture("shaded");
  for (const mode of ["Normals", "Rectangles", "Detail"]) {
    await page.getByRole("button", { name: mode }).click();
    await page.waitForTimeout(500);
    await picture(mode.toLowerCase());
  }
  await page.getByRole("button", { name: "Shaded" }).click();
  await page.click("#outside");
  await page.waitForTimeout(700);
  await picture("outside");
  await page.click("#outside");
  await page.locator("canvas").focus();
  for (let i = 0; i < 3; i++) await page.keyboard.press("KeyX");
  await page.keyboard.press("KeyC");
  await settled(0.02);
  await picture("dug");
  // Without rays nothing comes back.
  await page.click("#stop");
  await page.click("#clear");
  await page.waitForFunction(() => document.querySelector("#bricks")!.textContent === "0");
  await page.click("#stop");
  await settled(0.05);
  await page.click("#fly");
  await page.waitForTimeout(6000);
  await picture("flying");
  await page.selectOption("#world", "1024");
  await page.waitForSelector("#loading", { state: "visible" });
  await page.waitForSelector("#loading", { state: "hidden", timeout: 90000 });
  await settled(0.1);
  await page.keyboard.down("KeyE");
  await page.waitForTimeout(4000);
  await page.keyboard.up("KeyE");
  await settled(0.2);
  await picture("large");
  console.log(await text("missing"), await text("bricks"), await text("quads"), await text("time"), await text("sent"));
  await page.setViewportSize({ width: 390, height: 800 });
  await page.waitForTimeout(600);
  await picture("phone");
  assert(await page.evaluate(() => document.body.scrollWidth <= innerWidth));
  assert.deepEqual(errors, []);
} finally {
  server.stop(true);
  await browser.close();
}
