// Run only on a dedicated display and null audio sink. No desktop capture.
import { renameSync, writeFileSync } from "node:fs";
import { chromium, type Page } from "playwright-core";

export async function watch(page: Page, origin: string, places: object[] = []) {
  const world = await (await page.request.get(origin + "/world")).json();
  if (!world.camera || !world.invite || !world.left || new URL(world.invite).origin !== origin)
    throw Error("Need the camera account and one free place");
  await page.goto(world.invite);
  await page.locator("html[data-ready]").waitFor({ state: "attached" });
  await page.getByPlaceholder("Your name").fill("Camera (AI)");
  await page.getByRole("button", { name: "Join the world" }).click();
  console.log("Joined");
  // An existing opt-out can already be hiding the rendered canvas.
  await page.waitForFunction(() => document.getElementById("picture")?.hidden === false, null, {timeout: 60000});
  console.log("Rendering");
  // Its chat connects after the world is there. A promise in waitForFunction counts as true at once.
  for (let n = 0; !await page.evaluate(async () => { const path = "/app.js"; return (await import(path)).cameraReady(); }); n++) {
    if (n > 150) throw Error("No camera control channel");
    await page.waitForTimeout(200);
  }
  await page.evaluate(async sites => {
    const canvas = document.querySelector<HTMLCanvasElement>("#picture")!;
    await canvas.requestFullscreen();
    const path = "/app.js";
    await (await import(path)).cameraView(sites);
  }, places);
  // Xvfb has no window manager. Account for browser decorations explicitly.
  await page.waitForTimeout(1000);
  await page.waitForFunction(() => document.fullscreenElement?.id === "picture" &&
    innerWidth === 1920 && innerHeight >= 1080);
}

/** What is written on the picture: the time that is left in a corner, and the last seconds in the middle. */
export function countdown(left: number, text: string) {
  const s = Math.ceil(left), two = (n: number) => String(n).padStart(2, "0");
  if (s > 10) return { corner: `${Math.floor(s / 3600)}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}`, middle: "" };
  if (s > 0) return { corner: "", middle: String(s) };
  return s > -20 ? { corner: "", middle: text } : { corner: s > -10_800 ? text : "", middle: "" };
}

/** Keeps the words in files that ffmpeg reads for each picture, and gives the filter that writes them. */
function written({ to, text }: { to: number; text: string }) {
  const folder = process.env.XDG_RUNTIME_DIR!, last: Record<string, string> = {};
  const now = () => {
    for (const [name, words] of Object.entries(countdown(to - Date.now() / 1000, text))) if (last[name] !== words) {
      // An empty file would stop ffmpeg, and half a file would be seen.
      writeFileSync(`${folder}/${name}.new`, words || " ");
      renameSync(`${folder}/${name}.new`, `${folder}/${name}`);
      last[name] = words;
    }
  };
  now();
  const timer = setInterval(now, 50), font = import.meta.dir + "/site/app/screen/fonts/saira-semibold.ttf";
  const draw = (name: string, size: number, at: string) =>
    `drawtext=fontfile=${font}:textfile=${folder}/${name}:reload=1:expansion=none:fontsize=${size}:fontcolor=0xffd98a:borderw=${Math.ceil(size / 24)}:bordercolor=black@0.7:${at}`;
  return { filter: [draw("corner", 76, "x=w-tw-56:y=h-th-48"), draw("middle", 190, "x=(w-tw)/2:y=(h-th)/2")].join(","), stop: () => clearInterval(timer) };
}

export async function publish(page: Page, endpoint: string, file: string, test = false, clock?: { to: number; text: string }) {
  const top = await page.evaluate(() => screenY + outerHeight - innerHeight + Math.floor((innerHeight - 1080) / 2));
  const words = clock && written(clock);
  const ff = Bun.spawn(["ffmpeg", "-nostdin", "-loglevel", "error", "-f", "x11grab",
    "-framerate", "30", "-draw_mouse", "0", "-video_size", "1920x1080", "-i", process.env.DISPLAY + "+0," + top,
    "-f", "pulse", "-i", "game.monitor", ...words ? ["-vf", words.filter] : [], "-c:v", test ? "libx264" : "h264_nvenc",
    "-preset", test ? "ultrafast" : "p4", "-pix_fmt", "yuv420p", "-b:v", "5M", "-g", "60",
    "-c:a", "aac", "-b:a", "128k", "-ar", "48000", "-f", "flv", "-fpre", file, endpoint],
    { stdout: "ignore", stderr: test ? "inherit" : "ignore" });
  const stop = () => ff.kill();
  page.once("close", stop);
  page.once("framenavigated", stop);
  process.once("SIGTERM", stop);
  process.once("SIGINT", stop);
  // If the renderer stalls even the page-side heartbeat timeout cannot run.
  let checking = false, deadline: ReturnType<typeof setTimeout> | undefined;
  const check = setInterval(async () => {
    if (checking) return;
    checking = true;
    deadline = setTimeout(stop, 2000);
    const ready = await page.evaluate(async () => {
      const path = "/app.js";
      return (await import(path)).cameraReady() && document.fullscreenElement?.id === "picture" &&
        !document.getElementById("running")!.hidden;
    }).catch(() => false);
    clearTimeout(deadline);
    checking = false;
    if (!ready) stop();
  }, 500);
  try { return await ff.exited; }
  finally { words?.stop(); clearInterval(check); clearTimeout(deadline); }
}

if (import.meta.main) {
  const [origin, profile, endpoint, file, config] = process.argv.slice(2);
  const context = await chromium.launchPersistentContext(profile, {
    executablePath: Bun.which("chromium")!, headless: false, viewport: null,
    args: ["--window-size=1920,1250", "--window-position=0,0", "--kiosk", "--autoplay-policy=no-user-gesture-required", "--disable-notifications"],
  });
  try {
    const page = context.pages()[0];
    if (endpoint === "login") {
      await page.goto(origin);
      await context.waitForEvent("close", { timeout: 0 });
    } else {
      const settings = await Bun.file(config).json();
      if (settings.origin !== origin || !Array.isArray(settings.places)) throw Error("Camera settings");
      if (settings.director?.enabled === true) {
        try {
          const {model} = await import("./camera-model");
          const decide = model(settings.director, profile + "/camera-budget.sqlite");
          if (decide) await page.exposeBinding("chooseCameraShot", ({frame}, data) => {
            if (frame !== page.mainFrame() || new URL(frame.url()).origin !== origin) return;
            return decide(data).catch(() => undefined);
          });
        } catch { console.warn("Local scoring only"); }
      }
      await watch(page, origin, settings.places);
      process.exitCode = await publish(page, endpoint, file, false, settings.countdown);
    }
  } catch (error: any) { console.error("Camera unavailable:", String(error?.message).split("\n")[0].slice(0, 200)); process.exitCode = 1; }
  finally { await context.close(); }
}
