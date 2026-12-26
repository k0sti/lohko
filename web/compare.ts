// Compares this renderer with the Kota World Renderer, in one page that a phone can
// open too: bun compare.ts RUNTIME WORLD, where RUNTIME has worker.js and world.wasm.
// It listens on HOST (this machine only by default) and PORT, under a random path, and
// prints each result.
import { join } from "node:path";

const [runtime, world] = process.argv.slice(2);
if (!runtime || !world) throw new Error("usage: bun compare.ts RUNTIME WORLD");

// The worker is used as it is, but for the field of view, and with a way in for the page.
let worker = await Bun.file(join(runtime, "worker.js")).text();
for (const [from, to] of [
  ["1 / Math.tan((50 * Math.PI) / 360)", "1 / Math.tan(0.5)"],
  ["(f / Math.max(aspect, 1))", "(f / aspect)"],
  ["f * Math.min(aspect, 1)", "f"],
]) {
  if (worker.split(from).length !== 2) throw new Error(`worker.js has changed: ${from}`);
  worker = worker.replace(from, to);
}
worker += `
import { measure } from './compare.mjs';
self.addEventListener('message', async ({ data }) => {
  if (data.t !== 'measure') return;
  const show = ([x, y, z, yaw, pitch]) => {
    mode = 'fly';
    Object.assign(camera, { distance: FLY_EYE, yaw, pitch: -pitch });
    const { back } = frame();
    camera.target = [x, y, z].map((v, i) => v - back[i] * FLY_EYE);
    dirty = true;
    draw();
  };
  post({ t: 'measured', results: await measure(gl, show, () => canvas.convertToBlob(), data) });
});
`;

const files: Record<string, [string | Blob, string]> = {
  "": [Bun.file(join(import.meta.dir, "compare.html")), "text/html"],
  "compare.mjs": [Bun.file(join(import.meta.dir, "compare.mjs")), "text/javascript"],
  "worker.js": [worker, "text/javascript"],
  "world.wasm": [Bun.file(join(runtime, "world.wasm")), "application/wasm"],
  "world": [Bun.file(world), "application/octet-stream"],
  "pkg/lohko_demo.js": [Bun.file(join(import.meta.dir, "pkg/lohko_demo.js")), "text/javascript"],
  "pkg/lohko_demo_bg.wasm": [Bun.file(join(import.meta.dir, "pkg/lohko_demo_bg.wasm")), "application/wasm"],
};
const secret = process.env.SECRET ?? crypto.randomUUID().slice(0, 8);
const server = Bun.serve({
  hostname: process.env.HOST ?? "127.0.0.1",
  port: Number(process.env.PORT ?? 8090),
  maxRequestBodySize: 1 << 20,
  async fetch(request) {
    const path = new URL(request.url).pathname;
    if (!path.startsWith(`/${secret}/`)) return new Response("Not found", { status: 404 });
    const name = path.slice(secret.length + 2);
    if (request.method === "POST" && name === "result") {
      console.log(`RESULT ${JSON.stringify(await request.json())}`);
      return new Response("ok");
    }
    const file = files[name];
    if (!file) return new Response("Not found", { status: 404 });
    return new Response(file[0], {
      headers: {
        "Content-Type": file[1],
        "Cache-Control": "no-store",
        "Cross-Origin-Opener-Policy": "same-origin",
        "Cross-Origin-Embedder-Policy": "require-corp",
      },
    });
  },
});
console.log(`http://${server.hostname}:${server.port}/${secret}/`);
