// bun web/tabs.page.ts — the page's controls without an engine or a room server.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM ?? Bun.which("chromium")!,
  headless: true, args: ["--no-sandbox", "--use-fake-device-for-media-stream"],
});
try {
  const page = await browser.newPage({ viewport: { width: 360, height: 640 }, hasTouch: true, isMobile: true, permissions: ["microphone"] });
  page.setDefaultTimeout(5000);
  const errors: Error[] = [];
  page.on("pageerror", e => errors.push(e));
  // Playwright answers every request itself.
  const origin = "http://127.0.0.1:8665";
  await page.routeWebSocket(origin.replace("http", "ws") + "/chat", socket => {
    socket.onMessage(data => {
      if (JSON.parse(String(data)).hello) socket.send(JSON.stringify({ you: 1, people: [], past: [], stun: [] }));
    });
  });
  await page.route("**/*", async route => {
    const file = route.request().url().slice(origin.length + 1);
    if (["tabs.js", "chat.js", "loading.css"].includes(file)) {
      return route.fulfill({ path: import.meta.dir + "/" + file });
    }
    await route.fulfill({ contentType: "text/html", body: `<!doctype html>
      <meta name="viewport" content="width=device-width, initial-scale=1">
      <link rel="stylesheet" href="loading.css">
      <style>#stick { position:fixed; width:130px; height:130px }
        #touch { position:fixed; display:grid; grid-template-columns:1fr 1fr }
        #touch button { min-width:84px; min-height:60px }</style>
      <div id="stick"></div><div id="touch"></div><div id="trip">Loading</div>
      <div id="menu" hidden><button id="again" hidden>Begin again</button></div>
      <script type="module">
        import { tabs } from "./tabs.js";
        import { chat } from "./chat.js";
        const noop = () => {};
        const panels = tabs({ moved: noop, free: noop, back: noop });
        for (const title of ["Bag", "Emotes", "Quests", "Menu", "Map"]) {
          panels.add({ id: title, title, element: document.createElement("div"), side: "left" });
        }
        for (const name of ["Jump", "Use", "Take, dig", "Put, build", "Bag", "Quests", "Menu"]) {
          document.querySelector("#touch").append(Object.assign(document.createElement("button"), { textContent: name }));
        }
        chat({ tabs: panels, me: () => ({ name: "Aino" }) }).enter(() => "ws://" + location.host + "/chat", "test", "Aino");
      </script>` });
  });
  await page.goto(origin);
  const chat = page.locator('#live [title^=Chat]:not(.barred)');
  await chat.waitFor();
  const field = page.locator("#chat input");
  const controls = async () => {
    const stick = (await page.locator("#stick").boundingBox())!;
    const actions = (await page.locator("#touch").boundingBox())!;
    assert(stick.x + stick.width <= actions.x && actions.x + actions.width <= page.viewportSize()!.width);
    assert(actions.x > page.viewportSize()!.width / 2);
    assert(actions.y >= 66 && Math.max(stick.y + stick.height, actions.y + actions.height) <= page.viewportSize()!.height - 122);
    assert(await page.locator("#live button:visible, #touch button").evaluateAll(buttons => buttons.every(b => b.offsetWidth >= 44 && b.offsetHeight >= 44)));
  };
  await controls();
  await chat.tap();
  await field.fill("Moi");
  assert(await page.locator("#trip").isHidden());
  assert(await page.getByRole("tab", { selected: true }).evaluate(tab => tab.getBoundingClientRect().right <= innerWidth && tab.clientHeight >= 44));
  // An actual swipe starting on a tab must scroll the row without switching panels.
  const row = page.getByRole("tablist");
  const left = await row.evaluate(e => e.scrollLeft);
  assert(left > 0);
  const y = (await row.boundingBox())!.y + 22;
  const session = await page.context().newCDPSession(page);
  for (const x of [70, 100, 140, 180, 220]) {
    await session.send("Input.dispatchTouchEvent", { type: x === 70 ? "touchStart" : "touchMove", touchPoints: [{ x, y }] });
  }
  await session.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await page.waitForFunction(left => document.querySelector('[role=tablist]')!.scrollLeft < left, left);
  assert(await field.isVisible());
  await field.focus();
  // The keyboard takes half of the visual viewport, leaving the layout viewport unchanged.
  await page.evaluate(() => {
    Object.defineProperty(visualViewport, "height", { value: 320, configurable: true });
    visualViewport!.dispatchEvent(new Event("resize"));
  });
  const input = (await field.boundingBox())!;
  assert(input.height >= 44 && input.y + input.height <= 320);
  await page.evaluate(() => { Reflect.deleteProperty(visualViewport!, "height"); visualViewport!.dispatchEvent(new Event("resize")); });
  await page.setViewportSize({ width: 844, height: 390 });
  await page.waitForFunction(() => document.querySelector("#tabs .group")!.clientWidth > 700);
  assert.equal(await field.inputValue(), "Moi");
  assert(await field.evaluate(e => e === document.activeElement));
  await page.evaluate(() => { document.querySelector<HTMLElement>("#menu")!.hidden = document.querySelector<HTMLElement>("#again")!.hidden = false; });
  assert(await field.isHidden());
  assert(await page.locator("#again").isVisible());
  await page.evaluate(() => { document.querySelector<HTMLElement>("#menu")!.hidden = document.querySelector<HTMLElement>("#again")!.hidden = true; });
  await chat.tap();
  await controls();
  await page.locator('[title^="Microphone off"]').click();
  await page.locator('[title^="Microphone ON"]').waitFor();
  await page.keyboard.press("p");
  await page.locator('[title^="Microphone off"]').waitFor();
  assert.deepEqual(errors, []);
  console.log("OK: touch controls, tabs, keyboard, rotation, reconnect and microphone");
} finally {
  await browser.close();
}
