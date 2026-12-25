// Static server for the demo. The isolation headers give the benchmark a
// finer performance.now().
import { join, normalize } from "node:path";

export function serve(port: number) {
  return Bun.serve({
    port,
    hostname: "127.0.0.1",
    async fetch(request) {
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
  console.log(`ATOM demo: ${serve(Number(process.env.PORT ?? 8080)).url}`);
}
