// Opens the test apps in a browser and compares with the native command.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright-core";
import { serve } from "./serve";

const apps = join(import.meta.dir, "../app/tests/apps");
const native = join(import.meta.dir, "../target/release/atom-app");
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
  return { folder: name, texts: Object.fromEntries(files.map((p) => [p, readFileSync(join(root, p), "utf8")])) };
}

const server = serve(0);
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM ?? Bun.which("chromium") ?? undefined });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto(`${server.url}app.html`);
  await page.waitForSelector("html[data-ready]");

  const kits = JSON.stringify([folder("kit")]);
  for (const [name, actions] of [["lamp", ["toggle"]], ["checklist", ["new"]], ["needs", []]] as const) {
    const file = join(tmpdir(), `atom-app-${process.pid}.json`);
    const orders = ["--chance", "5", "--join", "1", ...actions.flatMap((a) => ["--press", a]), "--steps", "30", "--save", file];
    const run = Bun.spawnSync([native, join(apps, name), ...orders]);
    if (run.exitCode) throw new Error(run.stderr.toString());
    const expected = await Bun.file(file).text();
    await Bun.file(file).delete();
    const got = await page.evaluate(async ([app, kits, actions]) => {
      const { WebApp } = await import("./pkg/atom_app.js" as string);
      const a = new WebApp(app, kits, 5);
      a.join(1); a.step();
      for (const action of actions) for (const down of [true, false]) { a.press(1, action, down); a.step(); }
      for (let i = 0; i < 30; i++) a.step();
      return a.save();
    }, [JSON.stringify(folder(name)), kits, actions as readonly string[]] as const);
    check(got === expected, `${name}: the same save in the browser as native`, `\n  ${got}\n  ${expected}`);
  }

  const broken = Bun.spawnSync([native, join(apps, "broken")]).stderr.toString().trim().split("\n");
  const got = await page.evaluate(async (app) => {
    const { WebApp } = await import("./pkg/atom_app.js" as string);
    try { new WebApp(app, "[]", 1); } catch (e) { return (e as Error).message.split("\n"); }
  }, JSON.stringify(folder("broken")));
  same(got, broken, "broken: the same faults in the browser as native");

  // As a script without end would stop the page.
  const endless = await page.evaluate(async () => {
    const { WebApp } = await import("./pkg/atom_app.js" as string);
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

  // As a person does it.
  await page.setInputFiles("#folder", join(apps, "lamp"));
  await page.getByRole("button", { name: "Lamp on or off" }).waitFor();
  const lamp = page.locator("#tree li", { hasText: "app/lamp" }).last();
  const on = (value: boolean) => lamp.getByText(`on: ${value}`, { exact: true }).waitFor({ timeout: 3000 });
  await on(false);
  await page.getByRole("button", { name: "Lamp on or off" }).click();
  await on(true);
  await page.locator("h1").click();
  await page.keyboard.press("Space");
  await on(false);
  await page.getByRole("button", { name: "Lamp on or off" }).focus();
  await page.keyboard.press("Enter");
  await on(true);
  check(true, "the lamp changes by pointer, by its key and by Enter on the button");
  await page.getByText("Asleep").waitFor({ timeout: 3000 });
  check(true, "and then the page rests");
  await page.screenshot({ path: join(import.meta.dir, "../output/app.png") });

  await page.setInputFiles("#folder", apps);
  await page.getByRole("button", { name: "broken" }).waitFor();
  same(await page.locator("#apps button").allTextContents(), ["broken", "checklist", "lamp", "needs"], "a folder of apps lists them");
  await page.getByRole("button", { name: "needs" }).click();
  await page.getByText('greeting: "from the app"').waitFor({ timeout: 3000 });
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
if (failed) process.exit(1);
