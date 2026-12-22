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
      return new Response(file, {
        headers: {
          "Cache-Control": "no-store",
          "Cross-Origin-Opener-Policy": "same-origin",
          "Cross-Origin-Embedder-Policy": "require-corp",
        },
      });
    },
  });
}

if (import.meta.main) {
  console.log(`ATOM demo: ${serve(Number(process.env.PORT ?? 8080)).url}`);
}
