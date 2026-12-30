// Run from the repository root with the local dependencies in rehearsal.md.
import { chromium } from "playwright-core";
import { mkdtempSync, rmSync } from "node:fs";

const home = mkdtempSync("/tmp/visitor-");
const test = Bun.spawn(["bun", "web/rehearsal.ts", "--local", "--en"], { stdout: "pipe", stderr: "inherit" });
try {
  const { value } = await test.stdout.getReader().read();
  if (!value) throw Error("No rehearsal link");
  const browser = await chromium.launch({ executablePath: Bun.which("chromium")!,
    env: { HOME: home, XDG_CONFIG_HOME: home, PATH: process.env.PATH },
    args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream", "--autoplay-policy=no-user-gesture-required"] });
  try {
    const page = await browser.newPage();
    await page.goto(new TextDecoder().decode(value).trim());
    await page.click("#join");
    await page.waitForSelector(".on", { timeout: 20000 });
    await page.waitForFunction(() => document.getElementById("status")!.textContent!.includes("Three replies"));
    await page.click("#mic");
    await page.waitForTimeout(1900);
    await page.click("#mic");
    const ended = Date.now();
    await page.waitForFunction(() => document.getElementById("text1")!.textContent!.includes("What is your name?"));
    await page.waitForSelector("#bot1.on", { timeout: 7000 });
    console.log("Visitor received a reply after microphone off in", Date.now() - ended, "ms");
  } finally { await browser.close(); }
} finally {
  test.kill();
  await test.exited;
  rmSync(home, { recursive: true, force: true });
}
