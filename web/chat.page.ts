// Two people in a room of a real server write to each other, talk, show their cameras, and see what
// they say as text. The microphones and cameras are made up by the browser: just test-rooms
// With SONIOX_API_KEY Soniox writes it down, SPEECH=file.wav is what is said.
import { cpSync, readFileSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Page } from "playwright-core";
import { soniox, type Hearing } from "./chat";
import { serveRooms } from "./rooms";

// With a local LiveKit using the test-talk fixture, run once per size.
const size = Number(process.env.PARTY ?? 0);
if (![0, 2, 4, 8].includes(size)) throw Error("PARTY must be 2, 4 or 8");
let failed = 0;
const began = performance.now();
const check = (ok: boolean, what: string, more = "") => {
  console.log(`${ok ? "ok    " : "FAILED"} ${((performance.now() - began) / 1000).toFixed(1).padStart(5)} s  ${what}${ok ? "" : ` ${more}`}`);
  if (!ok) failed++;
};
const folder = mkdtempSync(join(tmpdir(), "lohko-chat-")), shots = process.env.SHOTS;
/** Two seconds of a voice, as loud as one, and two of nothing. */
function voice() {
  const rate = 48_000, all = new Int16Array(rate * 4), bytes = new Uint8Array(44 + all.length * 2), view = new DataView(bytes.buffer);
  for (let i = 0; i < rate * 2; i++) all[i] = 9000 * Math.sin(i / rate * 6.283 * 220) * (0.6 + 0.4 * Math.sin(i / rate * 6.283 * 4));
  bytes.set(new TextEncoder().encode("RIFF____WAVEfmt "));
  bytes.set(new TextEncoder().encode("data"), 36);
  for (const [at, value] of [[4, 36 + all.length * 2], [16, 16], [24, rate], [28, rate * 2], [40, all.length * 2]]) view.setUint32(at, value, true);
  for (const [at, value] of [[20, 1], [22, 1], [32, 2], [34, 16]]) view.setUint16(at, value, true);
  bytes.set(new Uint8Array(all.buffer), 44);
  return bytes;
}
const speech = (!size && process.env.SPEECH || undefined) ?? join(folder, "speech.wav");
if (size || !process.env.SPEECH) writeFileSync(speech, voice());
const [key, cert] = ["key.pem", "cert.pem"].map((name) => join(folder, name));
await Bun.$`openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 1 -subj /CN=127.0.0.1 -addext subjectAltName=IP:127.0.0.1 -addext basicConstraints=critical,CA:FALSE -keyout ${key} -out ${cert}`.quiet();
const spare = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => new Response() });
const port = spare.port!;
await spare.stop(true);
const origin = `https://127.0.0.1:${port}`;
const heard: number[] = [], real = !size && process.env.SONIOX_API_KEY;
const pretend: Hearing = (_, tell) => {
  heard.push(heard.length);
  return { sound() { tell("these are", false); }, end() { tell("these are the words", true); } };
};
// A service that people are told about.
pretend.by = "Somebody";
let plaza = join(import.meta.dir, "../app/tests/apps/plaza");
const livekit = { address: "ws://127.0.0.1:7880", keyFile: join(folder, "id"), secretFile: join(folder, "secret") };
if (size) {
  writeFileSync(livekit.keyFile, "testkey");
  writeFileSync(livekit.secretFile, "a-secret-only-for-tests-0123456789abcdef");
  cpSync(plaza, join(folder, "plaza"), { recursive: true });
  plaza = join(folder, "plaza");
  const file = join(plaza, "app.toml");
  writeFileSync(file, readFileSync(file, "utf8").replace("people = [1, 4]", "people = [1, 8]"));
}
const rooms = serveRooms({
  ...(size ? { livekit, profile: "world64" as const, maxPeople: 8 } : {}),
  origin, port, owners: "any", idleMs: 60_000, tls: { key: await Bun.file(key).text(), cert: await Bun.file(cert).text() },
  hear: real ? soniox({ key: real, languages: ["en"] }) : pretend,
  auth: { async handle() { return null; }, name: () => "Aino", sessionId: () => "one", holder: () => "a", onLogout() {}, account: async (req: Request) => req.headers.get("cookie") === "eero=1" ? "b" : "a" } as any,
  binary: process.env.LOHKO_APP ?? join(import.meta.dir, "../target/release/lohko-app"),
  games: [{ id: "plaza", name: "Plaza", folder: plaza, requiresLogin: false }],
});
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM ?? Bun.which("chromium") ?? undefined,
  args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream", `--use-file-for-fake-audio-capture=${speech}`, "--autoplay-policy=no-user-gesture-required",
    ...(process.env.SOFTWARE_GL ? ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] : ["--use-angle=gl-egl", "--ignore-gpu-blocklist", "--enable-gpu"])],
});
const errors: string[] = [];
async function come(link: string, name: string) {
  const context = await browser.newContext({ ignoreHTTPSErrors: true, viewport: { width: 900, height: 600 } });
  if (name === "Eero") await context.addCookies([{ url: origin, name: "eero", value: "1" }]);
  // Loading another copy of the engine can take a while on a busy machine.
  context.setDefaultTimeout(60_000);
  const page = await context.newPage();
  page.on("pageerror", (e) => { errors.push(e.message); console.log(e.stack); });
  page.on("console", (m) => { if (/Content Security Policy|A call:/.test(m.text())) errors.push(m.text()); });
  // How many ways to others there are, and what comes by them.
  await page.addInitScript(() => {
    const all: RTCPeerConnection[] = (window as any).ways = [], Own = RTCPeerConnection;
    (window as any).RTCPeerConnection = class extends Own { constructor(how: any) { super(how); all.push(this); } };
    (window as any).comes = async (kind: string) => {
      let sum = 0;
      for (const way of all) if (way.connectionState === "connected") for (const one of (await way.getStats()).values())
        if (one.type === "inbound-rtp" && one.kind === kind) sum += kind === "video" ? one.framesDecoded ?? 0 : one.totalAudioEnergy ?? 0;
      return sum;
    };
  });
  // With RELAY voices go only through the relay of that LiveKit.
  await page.goto(process.env.RELAY ? link.replace("#", "?relay=only#") : link);
  await page.locator("html[data-ready]").waitFor({ state: "attached" });
  await page.getByPlaceholder("Your name").fill(name);
  // The chat can open before the game has given the player a seat.
  await Promise.all([
    page.waitForEvent("websocket", s => s.url().endsWith("/chat")).then(s =>
      s.waitForEvent("framesent", ({ payload }) => typeof payload === "string" && !!JSON.parse(payload).state?.player)),
    page.getByRole("button", { name: /^(Play|Wait for a place)$/ }).click(),
  ]);
  await page.locator("#live .tool:not(.barred)[aria-label^='Chat']").waitFor();
  return page;
}
const chat = (page: Page) => page.locator("#chat");
/** Asks again until it is so. waitForFunction takes the promise of an async function for a yes. */
async function becomes(so: () => Promise<boolean>, ms: number) {
  for (const end = performance.now() + ms; performance.now() < end; await Bun.sleep(50)) if (await so()) return true;
  return false;
}
const comes = (page: Page, kind: string, more: number) => becomes(async () => await page.evaluate((kind) => (window as any).comes(kind), kind) > more, 15_000);
const shot = async (page: Page, name: string) => { if (shots) await page.screenshot({ path: join(shots, `${name}.png`) }); };

async function pictures(aino: Page, eero: Page) {
  const field = chat(aino).getByLabel("Message", { exact: true }), preview = chat(aino).getByAltText("Picture to send");
  await aino.bringToFront();
  await aino.context().grantPermissions(["clipboard-read", "clipboard-write"], { origin });
  await aino.keyboard.press("Enter");
  await aino.evaluate(() => navigator.clipboard.writeText("a gap"));
  await aino.keyboard.press("Control+v");
  await aino.waitForFunction(() => document.querySelector<HTMLInputElement>("#chat [aria-label=Message]")?.value === "a gap");
  const png = await aino.evaluate(async () => {
    const canvas = document.createElement("canvas");
    canvas.width = 2000;
    canvas.height = 1000;
    const pen = canvas.getContext("2d")!;
    pen.fillStyle = "#487636";
    pen.fillRect(0, 0, 2000, 1000);
    pen.fillStyle = "#111";
    pen.fillRect(940, 470, 120, 60);
    const blob = await new Promise<Blob>(resolve => canvas.toBlob(b => resolve(b!)));
    await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
    return canvas.toDataURL().split(",")[1];
  });
  let posted = 0;
  aino.on("request", r => { if (r.url().endsWith("/pictures") && r.method() === "POST") posted++; });
  await aino.keyboard.press("Control+v");
  await preview.waitFor();
  await shot(aino, "preview");
  await chat(aino).getByRole("button", { name: "Remove picture" }).click();
  check(!posted && await preview.isHidden() && await field.inputValue() === "a gap", "plain text pastes and a pasted picture can be taken off before anything is sent");
  await aino.keyboard.press("Control+v");
  await preview.waitFor();
  const sent = eero.waitForResponse(r => r.url().includes("/pictures/"));
  await aino.keyboard.press("Enter");
  const response = await sent;
  check(/^image\/(webp|jpeg)$/.test(response.headers()["content-type"]) && (await response.body()).length <= 400_000, "the page sends only a small WebP or JPEG");
  await eero.keyboard.press("F2");
  const pictures = chat(eero).getByAltText("Picture from Aino");
  await pictures.first().waitFor();
  check(await pictures.first().evaluate((img: HTMLImageElement) => img.naturalWidth === 1600 && img.naturalHeight === 800 && img.width <= 168 && img.parentElement!.parentElement!.textContent === "Aino: a gap"),
    "the picture keeps its shape and comes small with the words");
  const large = eero.getByRole("dialog", { name: "Picture from Aino" });
  await pictures.first().click();
  await large.waitFor();
  await shot(eero, "large");
  await eero.evaluate(() => {
    (window as any).gameKeys = [];
    for (const event of ["keydown", "keyup"]) addEventListener(event, e => (window as any).gameKeys.push(e.type));
  });
  for (const key of ["w", "p", "Tab", "F2"]) await eero.keyboard.press(key);
  check(await large.locator("img").evaluate(img => img.clientWidth > innerWidth * .9) && await chat(eero).getByLabel("Message", { exact: true }).isVisible()
    && await eero.evaluate(() => !(window as any).gameKeys.length), "keys stay with the large picture");
  await eero.keyboard.press("Escape");
  await large.waitFor({ state: "hidden" });
  await pictures.first().click();
  await large.getByRole("button", { name: "Close" }).click();
  await pictures.first().click();
  await large.locator("img").click();
  check(await large.isHidden(), "Escape, Close and a press on the picture close it");
  await aino.keyboard.press("Enter");
  const choosing = aino.waitForEvent("filechooser");
  await chat(aino).getByRole("button", { name: "Add picture" }).click();
  const chooser = await choosing;
  check(await chooser.element().getAttribute("accept") === "image/*", "the chooser asks for pictures");
  await chooser.setFiles({ name: "gap.png", mimeType: "image/png", buffer: Buffer.from(png, "base64") });
  await preview.waitFor();
  await chat(aino).getByRole("button", { name: "Send", exact: true }).click();
  await pictures.nth(1).waitFor();
  check(posted === 2 && await preview.isHidden(), "Send also works without words");
  await aino.keyboard.press("Enter");
  await chat(aino).evaluate((box, png) => {
    const dataTransfer = new DataTransfer();
    dataTransfer.items.add(new File([Uint8Array.from(atob(png), c => c.charCodeAt(0))], "gap.png", { type: "image/png" }));
    box.dispatchEvent(new DragEvent("drop", { dataTransfer, bubbles: true, cancelable: true }));
  }, png);
  await preview.waitFor();
  await eero.route("**/pictures/*", route => route.fulfill({ status: 404 }), { times: 1 });
  await aino.keyboard.press("Enter");
  await chat(eero).getByText("The picture is no longer here").waitFor();
  check(posted === 3, "a drop works and a missing picture is explained");
  await eero.keyboard.press("Escape");
}

async function party(invite: string) {
  const pages = await Promise.all(Array.from({ length: size - 1 }, (_, i) => come(invite, "Guest" + i)));
  const fps = async () => {
    const rates = await Promise.all(pages.map(page => page.evaluate(() => new Promise<number>(resolve => {
      const start = performance.now();
      let frames = 0;
      function frame() {
        const elapsed = performance.now() - start;
        frames++;
        if (elapsed < 2000) requestAnimationFrame(frame);
        else resolve(frames * 1000 / elapsed);
      }
      requestAnimationFrame(frame);
    }))));
    return (rates.reduce((a, b) => a + b) / rates.length).toFixed(1);
  };
  const first = pages[0];
  await first.evaluate(() => { navigator.mediaDevices.getUserMedia = async () => { throw new DOMException("Denied", "NotAllowedError"); }; });
  await first.keyboard.press("p");
  await chat(first).getByText(/microphone can't be used/).waitFor({ state: "attached" });
  const why = first.locator("#live .why");
  await why.getByText(/doesn't allow it/).waitFor();
  // It stays, also when something else is drawn.
  await Bun.sleep(600);
  if (!await why.isVisible()) throw Error("the fault of the microphone went away by itself");
  await why.getByRole("button", { name: "Close" }).click();
  await first.reload();
  await first.locator("html[data-ready]").waitFor({ state: "attached" });
  await first.getByPlaceholder("Your name").fill("Guest0");
  await first.getByRole("button", { name: /^(Play|Wait for a place)$/ }).click();
  await first.locator("#live .tool:not(.barred)[aria-label^='Chat']").waitFor();
  await first.keyboard.press("p");
  await chat(first).getByText("What you say is written here by").waitFor();
  pages.push(await come(invite, "Late"));
  const before = await fps();
  const start = performance.now();
  await Promise.all(pages.slice(1).map(page => page.keyboard.press("p")));
  // How many others each of them hears.
  const hears = (page: Page) => page.evaluate(async () => {
    const tracks = new Set();
    for (const way of (window as any).ways) if (way.connectionState === "connected")
      for (const stat of (await way.getStats()).values())
        if (stat.type === "inbound-rtp" && stat.kind === "audio" && stat.totalAudioEnergy > 0.001) tracks.add(stat.trackIdentifier);
    return tracks.size;
  });
  const all = await Promise.all(pages.map(page => becomes(async () => await hears(page) === size - 1, 30_000)));
  check(all.every(Boolean), "everyone hears everyone", `${await Promise.all(pages.map(hears))} of ${size - 1}`);
  const delay = Math.round(performance.now() - start);
  const during = await fps();
  await Promise.all(pages.map(page => page.waitForFunction(count => {
    const names = new Set([...document.querySelectorAll("#chat .heard:not(.begun)")].map(line => line.textContent?.split(":")[0]));
    return names.size >= count;
  }, size)));
  console.log({ size, paths: size * (size - 1), allAudibleMs: delay, fpsOneMic: before, fpsAll: during, mockTranscripts: size });
}

try {
  const made = await fetch(`${origin}/rooms`, { method: "POST", headers: { origin, "content-type": "application/json" }, body: JSON.stringify({ game: "plaza" }), tls: { rejectUnauthorized: false } } as any);
  const { invite, id, ...why } = await made.json() as any;
  if (!invite) throw new Error(`No room: ${JSON.stringify(why)}`);
  if (size) await party(invite);
  else await ordinary(invite);
  async function ordinary(invite: string) {
  const [aino, eero] = await Promise.all([come(invite, "Aino"), come(invite, "Eero")]);
  await eero.locator("#picture").waitFor();
  const message = aino.getByLabel("Message", { exact: true });
  await aino.keyboard.press("Enter");
  check(await message.evaluate((e) => e === document.activeElement), "Enter opens the chat, and one can write at once");
  await aino.keyboard.type("Hello wasd");
  await aino.keyboard.press("Enter");
  await chat(eero).getByText("Aino: Hello wasd").waitFor();
  check(true, "the other one sees it");
  const bubble = eero.locator("#bubbles div:not(.away)");
  await bubble.filter({ hasText: "Hello wasd" }).waitFor();
  const { x, y, width, height } = (await bubble.boundingBox())!, view = eero.viewportSize()!;
  check(await bubble.count() === 1 && (await bubble.innerText()).startsWith("Aino") && x >= 0 && y >= 0 && x + width <= view.width && y + height <= view.height, "it is in a bubble where the one who said it is");
  await shot(eero, "closed");
  check(await message.isHidden(), "and the game goes on after one message");
  await aino.keyboard.press("F2");
  await aino.keyboard.press("Escape");
  check(await message.isHidden() && await aino.evaluate(() => document.activeElement?.id === "picture"), "Escape closes it, and the keys are for the game again");
  check(await aino.evaluate(() => (window as any).ways.length) === 0, "nothing goes to the other browser before a call");
  await pictures(aino, eero);

  await aino.keyboard.press("F1");
  await aino.locator("#people .row", { hasText: "Eero" }).getByText("Playing").waitFor();
  const tick = (page: Page) => page.locator("#people").getByRole("checkbox", { name: "Send all my messages" });
  check(await tick(aino).count() === 1 && !await tick(aino).isChecked() && !!(await tick(aino).getAttribute("title"))?.includes("Eero"),
    "only the other player has a checkbox, off at first, with their name in the title");
  await eero.keyboard.press("F1");
  const receives = eero.locator("#people .row", { hasText: "Aino" }).getByText("Sends you all messages");
  await tick(aino).check();
  await receives.waitFor();
  check(await tick(aino).isChecked() && !await tick(eero).isChecked(), "the other player sees who sends them everything, one way");
  await tick(aino).uncheck();
  await receives.waitFor({ state: "hidden" });
  await eero.keyboard.press("F1");
  await aino.locator("#people").getByRole("button", { name: "Puzzled" }).click();
  await eero.locator("#live .bar [title='Aino, Human player, Puzzled']").waitFor();
  await aino.getByLabel("Any emoji").fill("🦊");
  await eero.locator("#live .bar [title='Aino, Human player, 🦊']").waitFor();
  await shot(aino, "people");
  check(await aino.locator("#people").getByRole("button", { name: "Go to" }).count() === 0, "each sees who is there and what they do");
  await aino.keyboard.press("F1");
  check(await aino.locator("#people").isHidden() && await aino.evaluate(() => document.activeElement?.id === "picture"), "and the list closes by its key");

  await aino.keyboard.press("F1");
  const groups = () => aino.evaluate(() => [...document.querySelectorAll("#tabs .side")].map((side) => [...side.querySelectorAll(".group")].map((g) => [...g.querySelectorAll("[role=tab]")].map((t) => t.textContent).sort().join(" "))));
  const one = (name: string) => aino.getByRole("tab", { name });
  const drag = async (name: string, x: number, y: number) => {
    const { x: left, y: top, width, height } = (await one(name).boundingBox())!;
    await aino.mouse.move(left + width / 2, top + height / 2);
    await aino.mouse.down();
    await aino.mouse.move(x, y, { steps: 4 });
    await aino.mouse.up();
  };
  const was = JSON.stringify(await groups());
  await drag("Chat", 60, 300);
  // All tabs are there now, and the bar above them has the names of all, so they are farther down.
  await aino.locator("#live").getByRole("button", { name: "Sound" }).waitFor();
  await aino.waitForTimeout(300);
  const apart = JSON.stringify(await groups());
  check(was === '[[],["Chat People Speed"]]' && apart === '[["Chat"],["People Speed"]]', "a tab can be dragged to the other side", `${was} ${apart}`);
  const at = (await aino.locator("#tabs .left .body").boundingBox())!;
  await drag("Speed", at.x + 40, at.y + at.height - 20);
  const below = JSON.stringify(await groups());
  check(below === '[["Chat","Speed"],["People"]]', "and below another one", below);
  check(await message.isVisible() && await aino.locator("#people").isVisible(), "and all of them are there at once");
  // First into a column of its own, then to the other side, and there to the others.
  const keyed: string[] = [];
  for (let n = 0; n < 3; n++) { await one("Speed").press("Alt+ArrowRight"); keyed.push(JSON.stringify(await groups())); }
  check(keyed.join() === '[["Chat","Speed"],["People"]],[["Chat"],["People","Speed"]],[["Chat"],["People Speed"]]', "keys move tabs too", keyed.join());
  await aino.keyboard.press("Escape");
  await aino.reload();
  await aino.locator("html[data-ready]").waitFor({ state: "attached" });
  await aino.getByPlaceholder("Your name").fill("Aino");
  await aino.getByRole("button", { name: /^(Play|Wait for a place)$/ }).click();
  await aino.locator("#live .tool:not(.barred)[aria-label^='Chat']").waitFor();
  await aino.keyboard.press("F2");
  check(await one("Chat").isVisible() && await one("People").isHidden(), "a key opens only its own panel, where one had put it");
  await aino.keyboard.press("F2");

  // Where one writes, it is only a letter.
  await aino.keyboard.press("F2");
  await aino.keyboard.press("p");
  check(await message.inputValue() === "p" && await aino.getByRole("button", { name: "Microphone off (P)" }).isVisible(), "the letter of the microphone can be written");
  await message.fill("");
  await aino.keyboard.press("Escape");
  await aino.keyboard.press("p");
  await chat(eero).getByText("Aino is in the call").waitFor();
  await chat(aino).getByText("What you say is written here by").waitFor();
  check(true, "who turns on the microphone is told where the speech goes");
  check(await eero.evaluate(() => (window as any).ways.length) === 0, "who didn't join gives no address");
  await eero.getByRole("button", { name: "Join the call (1)" }).click();
  check(await comes(eero, "audio", 0.001), "who joins hears the other one");
  check(await aino.evaluate(() => (window as any).comes("audio")) === 0, "and isn't heard without a microphone");
  await chat(eero).locator(".heard:not(.begun)").first().waitFor();
  const words = await chat(eero).locator(".heard:not(.begun)").first().innerText();
  check(real ? words.length > 12 : words === "Aino: these are the words", "what is said comes as text", words);
  console.log(`       ${words}`);

  await eero.keyboard.press("F2");
  await eero.getByRole("button", { name: "Camera off" }).click();
  await aino.locator("#live .face.seen video").waitFor();
  check(await comes(aino, "video", 10), "the picture of a camera comes to the other one");
  const moves = (page: Page, where: string) => page.locator(where).first().evaluate(async (v: HTMLVideoElement) => { const was = v.currentTime; await new Promise((r) => setTimeout(r, 800)); return !v.paused && v.videoWidth > 0 && v.currentTime > was; });
  check(await moves(aino, "#live .face.seen:not(.own) video"), "and plays in the place of their icon");
  check(await moves(eero, "#live .face.own.seen video"), "one's own camera is in the place of one's own icon");
  await aino.keyboard.press("F1");
  check(await moves(aino, "#people .face.seen video") && await moves(aino, "#live .face.seen video"), "it is bigger in the list of people, and still in the bar");
  await shot(aino, "faces");
  await aino.keyboard.press("F1");
  await eero.getByRole("button", { name: "Microphone off (P)" }).click();
  check(await comes(aino, "audio", 0.001), "both hear each other");
  await eero.waitForTimeout(3000);
  await shot(aino, "call");
  await shot(eero, "open");
  await aino.keyboard.press("F4");
  await aino.getByRole("button", { name: "Microphone off (P)" }).waitFor();
  // What was on its way still comes.
  await eero.waitForTimeout(500);
  const energy = await eero.evaluate(() => (window as any).comes("audio"));
  await eero.waitForTimeout(2500);
  check(await eero.evaluate(() => (window as any).comes("audio")) - energy < 0.00001, "a microphone that is turned off is silent");
  if (!real) {
    await eero.getByRole("button", { name: "My speech is written here" }).click();
    await eero.waitForTimeout(500);
    const many = heard.length;
    await eero.waitForTimeout(4500);
    check(heard.length === many, "nobody's speech is written who doesn't want it");
    await eero.getByRole("button", { name: "Transcription off" }).click();
    await eero.getByRole("button", { name: "Transcription ON" }).waitFor();
    for (let n = 0; heard.length === many && n < 40; n++) await eero.waitForTimeout(250);
    check(heard.length > many, "the button in the bar turns that on again");
  }
  await eero.getByRole("button", { name: "Leave the call" }).click();
  await aino.locator(".face.seen").first().waitFor({ state: "detached" });
  check(await eero.evaluate(() => (window as any).ways.every((w: any) => w.connectionState === "closed")), "leaving the call ends all of it");

  // Who comes later sees what was written, but not what was said.
  const late = await come(invite, "Iida");
  await chat(late).getByText("Aino: Hello wasd").waitFor();
  await chat(late).getByAltText("Picture from Aino").first().waitFor({ state: "attached" });
  check(await chat(late).locator(".heard").count() === 0, "who comes later sees what was written before, and nothing that was said");
  }
  await fetch(`${origin}/rooms/${id}/stop`, { method: "POST", headers: { origin, "content-type": "application/json" }, body: "{}", tls: { rejectUnauthorized: false } } as any);
  await browser.contexts()[0].pages()[0].locator("#chat").waitFor({ state: "hidden" });
  check(true, "the chat ends with the room");
  check(!errors.length, "no errors", errors.join("\n"));
} finally {
  await browser.close();
  await rooms.stop();
  rmSync(folder, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
