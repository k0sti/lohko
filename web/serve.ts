// Static server for the demo. The isolation headers give the benchmark a
// finer performance.now().
import { join, normalize } from "node:path";

// Speech and language models, for apps in the page: a program does it that has the keys. See
// `services`. Without the program or its settings there is nothing.
const program = process.env.LOHKO_SERVICES ?? join(import.meta.dir, "../target/release/lohko-services");
const MOST = 4 << 20;
let started: Promise<{ able: string[]; ask: (what: object) => Promise<object> }> | undefined;
async function start() {
  const none = { able: [], ask: async () => ({ answer: { refused: "there is nothing for it" } }) };
  if (!(await Bun.file(program).exists())) return none;
  const settings = process.env.LOHKO_HOST ? [process.env.LOHKO_HOST] : [];
  const child = Bun.spawn([program, ...settings], { stdin: "pipe", stdout: "pipe", stderr: "inherit" });
  const waiting = new Map<number, (line: object) => void>();
  let number = 0, ended = false, able: (names: string[]) => void;
  const first = new Promise<string[]>((done) => { able = done; });
  (async () => {
    let text = "";
    for await (const part of child.stdout.pipeThrough(new TextDecoderStream())) {
      const lines = (text + part).split("\n");
      text = lines.pop()!;
      for (const line of lines.map((l) => JSON.parse(l))) {
        if (line.able) able(line.able);
        waiting.get(line.number)?.(line);
        waiting.delete(line.number);
      }
    }
    ended = true;
    able([]);
    for (const done of waiting.values()) done({ answer: { refused: "it has ended" } });
    started = undefined;
  })();
  return { able: await first, ask: (what: object) => new Promise<object>((done) => {
    if (ended) return done({ answer: { refused: "it has ended" } });
    waiting.set(++number, done);
    child.stdin.write(`${JSON.stringify({ ...what, number })}\n`);
    child.stdin.flush();
  }) };
}
/** Only for this page itself: others in the browser could use it up. */
async function services(request: Request) {
  const { hostname, origin } = new URL(request.url), from = request.headers.get("origin");
  const same = request.headers.get("sec-fetch-site") === "same-origin" && (from === null || from === origin);
  if (!["127.0.0.1", "localhost"].includes(hostname) || !same) return new Response("Not for you", { status: 403 });
  const { able, ask } = await (started ??= start());
  if (request.method === "GET") return Response.json({ able });
  if (request.method !== "POST" || Number(request.headers.get("content-length") ?? MOST + 1) > MOST) return new Response("No", { status: 400 });
  const { wish, transcribe } = await request.json();
  return Response.json(await ask(wish ? { wish } : { transcribe: String(transcribe) }));
}

/** `start` is the page that the root leads to, if not the demo. */
export function serve(port: number, start = "/") {
  return Bun.serve({
    port,
    hostname: "127.0.0.1",
    async fetch(request) {
      if (new URL(request.url).pathname === "/services") return services(request);
      if (start !== "/" && new URL(request.url).pathname === "/") return new Response(null, { status: 302, headers: { Location: start } });
      const path = normalize(decodeURIComponent(new URL(request.url).pathname));
      const file = Bun.file(join(import.meta.dir, path === "/" ? "index.html" : path));
      if (!(await file.exists())) return new Response("Not found", { status: 404 });
      // As a page that shows apps of others should have it: they reach nothing but this server.
      const closed = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'unsafe-inline'; connect-src 'self'; img-src data:; sandbox allow-scripts";
      return new Response(file, {
        headers: {
          "Cache-Control": "no-store",
          "Cross-Origin-Opener-Policy": "same-origin",
          "Cross-Origin-Embedder-Policy": "require-corp",
          // For a page that shows it in a frame without an origin.
          "Cross-Origin-Resource-Policy": "cross-origin",
          "Access-Control-Allow-Origin": "*",
          ...(new URL(request.url).searchParams.has("closed") ? { "Content-Security-Policy": closed } : {}),
        },
      });
    },
  });
}

if (import.meta.main) {
  // bun web/serve.ts [PAGE]
  const start = process.argv[2] ?? "/";
  console.log(`Lohko ${start === "/" ? "demo" : start.split("/")[1]}: ${new URL(start, serve(Number(process.env.PORT ?? 8080), start).url)}`);
}
