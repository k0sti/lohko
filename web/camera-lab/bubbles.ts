// Local Plaza, two sizes of the game page and a real fullscreen camera.
import { strict as assert } from "node:assert";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Page } from "playwright-core";
import { watch } from "../camera";
import { serveRooms } from "../rooms";

const web = join(import.meta.dir, ".."), folder = mkdtempSync(join(tmpdir(), "video-"));
const spare = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => new Response() });
const origin = spare.url.origin, port = spare.port!;
await spare.stop(true);
const cameraAccount = "c".repeat(64), overseer = "b".repeat(64);
const account = (req: Request) => req.headers.get("cookie")?.slice(3);
const rooms = serveRooms({ origin, port, cameraAccount, world: { game: "plaza", places: 4, overseer, save: join(folder, "world") },
  auth: { sessionId: account, holder: account, async account(req) { return account(req) ?? null; }, onLogout() {},
    async handle(req) { return new URL(req.url).pathname === "/auth/me" ? Response.json({ name: "Ann" }) : null; } },
  games: [{ id: "plaza", name: "Plaza", requiresLogin: false, folder: join(web, "../app/tests/apps/plaza") }],
  binary: process.env.LOHKO_APP ?? join(web, "../target/release/lohko-app") });
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM ?? Bun.which("chromium")!,
  args: process.env.SOFTWARE_GL ? ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] : ["--use-angle=gl-egl", "--ignore-gpu-blocklist", "--enable-gpu"] });
const errors: string[] = [];
const shot = async (page: Page, file: string) => {
  if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, file + ".png") });
};
try {
  const { invite } = await (await fetch(origin + "/world")).json();
  const oak = new WebSocket(origin.replace("http", "ws") + "/rooms/the-shared-world/chat", { headers: { origin, cookie: "id=" + overseer } });
  await new Promise<void>((resolve, reject) => {
    oak.onopen = () => oak.send(JSON.stringify({ hello: "Oak", code: invite.split(".").at(-1) }));
    oak.onmessage = ({ data }) => JSON.parse(data).overseer && resolve();
    oak.onerror = reject;
  });
  async function open(id: string, phone = false) {
    const viewport = id === cameraAccount ? { width: 1920, height: 1080 } : phone ? { width: 390, height: 844 } : { width: 1240, height: 760 };
    const page = await browser.newPage({ viewport,
      isMobile: phone, hasTouch: phone });
    page.on("pageerror", e => { errors.push(e.message); console.error(e); });
    await page.context().addCookies([{ url: origin, name: "id", value: id }]);
    page.setDefaultTimeout(60000);
    if (id === cameraAccount) return async () => { await watch(page, origin); return page; };
    await page.goto(invite);
    await page.locator("html[data-ready]").waitFor({ state: "attached" });
    return async () => {
      await page.getByPlaceholder("Your name").fill(phone ? "Sam" : "Ann");
      await page.getByRole("button", { name: "Join the world" }).click();
      await page.locator("#picture:not([hidden])").waitFor({ state: "attached" });
      await page.locator("#live .bar").first().waitFor();
      return page;
    };
  }
  const settings = async (page: Page) => {
    await page.getByRole("tab", { name: /Video settings/ }).click();
    return page.getByRole("switch", { name: "Show my words in the video" });
  };
  const [desktop, phonePage, video] = await Promise.all([open("a".repeat(64)), open("d".repeat(64), true), open(cameraAccount)]);
  const page = await desktop();
  await page.keyboard.press("F1");
  const share = await settings(page);
  assert(!await share.isChecked());
  await shot(page, "settings");
  await share.click();
  await page.locator('[role=switch]:checked').waitFor();
  await page.keyboard.press("Escape");
  const camera = await video();
  await camera.locator("#film:fullscreen #picture").waitFor();
  console.log("Camera ready");
  await page.keyboard.press("Enter");
  await page.getByLabel("Message", { exact: true }).fill("Hello from the plaza!");
  await page.keyboard.press("Enter");
  const filmed = camera.locator("#film #bubbles div:not(.away)");
  await filmed.waitFor();
  assert.match(await filmed.innerText(), /Hello from the plaza!/);
  assert.equal(await camera.locator("#film > *").count(), 2);
  await camera.waitForTimeout(600);
  await shot(camera, "film");
  await page.keyboard.press("F1");
  await settings(page);
  assert(await share.isChecked());
  assert(await filmed.isVisible());
  await share.click();
  await camera.locator("#film #bubbles div").waitFor({ state: "detached", timeout: 2000 });
  await page.locator('[role=switch]:not(:checked)').waitFor();
  console.log("The switch starts off, shares a bubble in fullscreen and takes it away");
  for (const phone of [false, true]) {
    const player = phone ? await phonePage() : page;
    if (phone) await player.keyboard.press("F1");
    else {
      await player.getByRole("tab", { name: /People/ }).click();
      await player.getByRole("button", { name: "Don't film me" }).click();
      await camera.locator("#film").waitFor({ state: "hidden", timeout: 3000 });
      await player.getByRole("button", { name: /Allow filming again/ }).click();
      await camera.locator("#film #picture").waitFor();
    }
    const tick = player.locator('input[title^="Send written and transcribed messages to Oak"]');
    const chosen = new Promise<void>((resolve, reject) => {
      const timer = setTimeout(() => reject(Error("The overseer did not see the tick")), 10000);
      oak.onmessage = ({ data }) => {
        if (JSON.parse(data).person?.receiving) { clearTimeout(timer); resolve(); }
      };
    });
    await tick.check();
    await chosen;
    const text = "The path to the harbour starts behind the tall tree.";
    oak.send(JSON.stringify({ say: text }));
    const helper = player.locator("#bubbles .overseer:not(.away)");
    await helper.waitFor();
    for (const panels of [true, false]) {
      if (!panels) await player.keyboard.press("Escape");
      await player.waitForTimeout(650);
      const rect = (await helper.boundingBox())!, size = player.viewportSize()!;
      assert(Math.abs(rect.x + rect.width / 2 - size.width / 2) < 2);
      assert(rect.y > size.height / 2 && rect.y + rect.height <= size.height - 110);
      for (const control of await player.locator("#tabs .group:visible, #stick:visible, #actions button:visible").all()) {
        const c = (await control.boundingBox())!;
        assert(c.x + c.width <= rect.x || c.x >= rect.x + rect.width || c.y + c.height <= rect.y || c.y >= rect.y + rect.height);
      }
      await shot(player, (phone ? "phone" : "desktop") + (panels ? "-panel" : ""));
    }
    assert.equal(await camera.locator("#bubbles div").count(), 0);
    await helper.waitFor({ state: "detached", timeout: 10000 });
    await player.close();
    console.log("Overseer with panels open and closed, expiry and no camera copy", phone ? "phone" : "desktop");
  }
  oak.close();
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
  await rooms.stop();
  rmSync(folder, { recursive: true, force: true });
}
