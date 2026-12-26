// Makes the bundle that Kota pins and serves, in dist/kota: worker.js, world.wasm and
// BUILD.json with their hashes.
import { createHash } from "node:crypto";
import { join } from "node:path";

const out = join(import.meta.dir, "../dist/kota");
const built = await Bun.build({
  entrypoints: [join(import.meta.dir, "worker.js")],
  outdir: out,
  target: "browser",
  format: "esm",
});
if (!built.success) throw new AggregateError(built.logs, "worker.js");
await Bun.write(join(out, "world.wasm"), Bun.file(join(import.meta.dir, "pkg/lohko_kota_bg.wasm")));
const files = await Promise.all(
  ["worker.js", "world.wasm"].map(async (path) => {
    const bytes = await Bun.file(join(out, path)).bytes();
    return { path, bytes: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex") };
  }),
);
await Bun.write(join(out, "BUILD.json"), `${JSON.stringify({ entry: "worker.js", files }, null, 2)}\n`);
console.log(files);
