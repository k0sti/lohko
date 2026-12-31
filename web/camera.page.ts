import { watch, publish } from "./camera";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright-core";
import { RoomAuth } from "./room-auth";
import { serveRooms } from "./rooms";
const folder = mkdtempSync(join(tmpdir(), "lohko-rooms-"));
const [key, cert] = ["key.pem", "cert.pem"].map((name) => join(folder, name));
await Bun.$`openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 1 -subj /CN=127.0.0.1 -addext subjectAltName=IP:127.0.0.1 -addext basicConstraints=critical,CA:FALSE -keyout ${key} -out ${cert}`.quiet();
const spare = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => new Response() });
const port = spare.port!;
await spare.stop(true);
const origin = `https://127.0.0.1:${port}`, kota = "https://kota.test";

// What Kota does, for one person.
const auth = new RoomAuth({ origin, kota, async request(url) {
  if (url.endsWith("/token")) return Response.json({ token_type: "Bearer", access_token: "test", expires_in: 3600 });
  if (url.endsWith("/me")) return Response.json({ key: "a".repeat(64), name: "Aino Test", picture: "" });
  return new Response(null, { status: 204 });
} });
const originalId = auth.sessionId.bind(auth), originalAccount = auth.account.bind(auth);
auth.sessionId = req => req.headers.has("x-test-watcher") ? "synthetic" : originalId(req);
auth.account = async req => req.headers.has("x-test-watcher") ? "b".repeat(64) : originalAccount(req);
const rooms = serveRooms({
  origin, port, kota, auth, cameraAccount: "a".repeat(64), world: { game: "plaza", places: 4, save: join(folder, "world") }, idleMs: 60_000,
  tls: { key: await Bun.file(key).text(), cert: await Bun.file(cert).text() },
  binary: process.env.LOHKO_APP ?? join(import.meta.dir, "../target/quick/lohko-app"),
  games: [{ id: "plaza", name: "Plaza", folder: join(import.meta.dir, "../app/tests/apps/plaza"), requiresLogin: false }],
});
console.log("Launching");
const browser = await chromium.launch({ executablePath: Bun.which("chromium")!, headless: false,
  args: ["--window-size=1920,1250", "--window-position=0,0", "--kiosk", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--autoplay-policy=no-user-gesture-required"] });
try {
  const context = await browser.newContext({ ignoreHTTPSErrors: true, viewport: null });
  await context.route(`${kota}/**`, (route) => {
    const asked = new URL(route.request().url()).searchParams;
    const back = new URL(asked.get("redirect_uri")!);
    back.search = String(new URLSearchParams({ code: "test", state: asked.get("state")!, iss: kota }));
    return route.fulfill({ status: 302, headers: { location: back.href } });
  });
  const page = await context.newPage();
  await page.goto(origin);
  console.log("Loaded");
  await page.getByText("Sign in with Kota", { exact: true }).click();
  await page.getByText("Aino Test", { exact: true }).first().waitFor();
  console.log("Signed in");
  await watch(page, origin, [{id:"harbour",name:"satama",p:[1,1,1]}]);
  const guest = new WebSocket(origin.replace("https:", "wss:") + "/rooms/the-shared-world/chat", {
    headers: { origin, "x-test-watcher": "1" }, tls: { rejectUnauthorized: false },
  } as any);
  await new Promise<void>((resolve, reject) => {
    guest.onopen = () => guest.send(JSON.stringify({hello:"Jussi",code:"everyone-may-come-in"}));
    guest.onmessage = () => resolve();
    guest.onerror = () => reject(Error("Test guest did not connect"));
  });
  const visibility = (value:string) => page.waitForFunction(v =>
    document.getElementById("picture")!.style.visibility === v, value, {timeout:8000});
  await visibility("visible");
  guest.send(JSON.stringify({say:"Camera, don't film me"}));
  await visibility("hidden");
  guest.send(JSON.stringify({say:"Saat kuvata minua"}));
  await visibility("visible");
  guest.send(JSON.stringify({say:"Kamera, näytä satama"}));
  guest.close();
  console.log("Camera opt-out and reversal passed");
  const began = performance.now();
  const exit = publish(page, "rtmp://127.0.0.1:1935/live", process.env.HOME + "/publish", true);
  while (performance.now() - began < 40000) {
    const response = await fetch("http://127.0.0.1:8080/api/status");
    if (response.ok && (await response.json()).online) {
      console.log("Online ms", Math.round(performance.now() - began));
      const url = "http://127.0.0.1:8080/hls/stream.m3u8";
      const stream = await Bun.$`ffprobe -v error -show_entries stream=codec_name,width,height,r_frame_rate -of json ${url}`.json();
      const [video, audio] = stream.streams;
      if (video.width !== 1920 || video.height !== 1080 || video.r_frame_rate !== "30/1" ||
          video.codec_name !== "h264" || audio.codec_name !== "aac") throw Error("Unexpected HLS format");
      console.log("1080p30 H264 + AAC probed ms", Math.round(performance.now() - began));
      await Bun.$`ffmpeg -v error -i ${url} -frames:v 1 -an -f null -`;
      console.log("First decoded frame ms", Math.round(performance.now() - began));
      await Bun.sleep(6000);
      const frames = await Bun.$`ffmpeg -v error -i ${url} -an -vf fps=1/3,scale=160:90 -frames:v 2 -pix_fmt gray -f rawvideo -`.quiet().arrayBuffer();
      const pixels = new Uint8Array(frames);
      if (pixels.length !== 28800) throw Error("No frames");
      let change = 0;
      for (let i = 0; i < 14400; i++) change += Math.abs(pixels[i] - pixels[i + 14400]);
      console.log("Two frames decoded ms", Math.round(performance.now() - began), "mean luma change", change / 14400);
      if (change < 1440) throw Error("Static stream");
      await page.close();
      await exit;
      break;
    }
    await Promise.race([Bun.sleep(250), exit.then(code => { throw Error("Encoder exit " + code); })]);
  }
  if (!page.isClosed()) throw Error("No stream");
} finally {
  await browser.close();
  await rooms.stop();
  rmSync(folder, { recursive: true, force: true });
}
