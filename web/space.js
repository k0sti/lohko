// Opens an app of a space in a frame. For the page around it, such as Kota's page of a space, which
// knows the person and what they may read. The frame has no origin of its own, so it reaches
// neither that page nor the network's cookies: all goes through the calls below.
//
//   const running = await openSpace(frame, {
//     engine: "https://…/app.html",
//     wasm: async () => ArrayBuffer,                         // pkg/lohko_app_bg.wasm, if the page has it. Without
//                                                            // this the frame gets it, anew each time
//     files: { list: () => ["app.toml", …], read: (path) => ArrayBuffer,
//              later: () => ({ "screen/map.png": [640, 480] }) }, // if there are pictures that are read only
//                                                            // when they are to be seen, with their sizes
//     kits: (ids) => [{ list, read }, …],                    // spaces with a share.toml of that id
//     allow: (asks, about, reasons) => ["Lists", "mind"],    // asks the person: {Lists: true} writes too
//     docs: { read, write, list },                           // their own files, as told at `errand`
//     services: { able: ["say", "ask"], fulfil },          // gets a wish, and gives its answer
//     saved: "…",                                            // of an earlier `running.save()`
//   });

const TEXTS = /^(app\.toml|share\.toml|(data|input|models|nodes|rules|screen|scripts|shapes|sounds|tests)\/.+\.(toml|json|koto))$/;
const BYTES = /^(sounds\/.+\.(ogg|wav)|screen\/.+\.(png|ttf)|models\/.+\.figure|data\/.+\.land)$/;
// Wishes that need no files, and what the person has allowed for them.
const MODULES = { say: "speech", ask: "mind" };
// More than an app may have. The engine tells the exact limits.
const MOST_FILES = 1000, MOST_BYTES = 80 << 20;

/** If the engine needs a file of this name in an app. */
export const asked = (path) => TEXTS.test(path) || BYTES.test(path);

async function folder(name, { list, read, later }) {
  const names = (await list()).filter(asked), sizes = (await later?.()) ?? {};
  const late = (path) => /^screen\/.+\.png$/.test(path) && path in sizes;
  const paths = names.filter((path) => !late(path));
  if (names.length > MOST_FILES) throw new Error(`${name} has ${names.length} files`);
  const own = { folder: name, texts: {}, bytes: [], later: names.filter(late).map((path) => [path, ...sizes[path]]) };
  let all = 0;
  await Promise.all(paths.map(async (path) => {
    const bytes = await read(path);
    all += bytes.byteLength;
    if (all > MOST_BYTES) throw new Error(`${name} is too large`);
    if (TEXTS.test(path)) own.texts[path] = new TextDecoder().decode(bytes);
    else own.bytes.push([path, bytes]);
  }));
  return own;
}

/** The ids in `uses`, without reading all of TOML: the engine does that, and tells what is wrong. */
export function uses(manifest) {
  const [, list = ""] = /^\s*uses\s*=\s*\[([^\]]*)\]/m.exec(manifest) ?? [];
  return [...list.matchAll(/["']([^"']+)["']/g)].map(([, id]) => id);
}

export async function openSpace(frame, { engine, wasm, files, kits, allow, docs, services, saved }) {
  frame.setAttribute("sandbox", "allow-scripts");
  frame.setAttribute("allow", "gamepad; autoplay");
  // All that is needed comes at the same time.
  // A new frame may first tell of its empty page, which can be reached from here, unlike the engine's.
  const loaded = new Promise((done) => { frame.onload = () => { if (!frame.contentDocument) done(); }; });
  frame.src = `${engine}#inside${wasm ? "-given" : ""}`;
  const bytes = wasm?.();
  bytes?.catch(() => {}); // It is told below, also if the files fail first.
  const app = await folder("app", files);
  const ids = uses(app.texts["app.toml"] ?? "");
  const given = ids.length ? await kits(ids) : [];
  const found = await Promise.all(given.map((kit, i) => folder(`kit-${i}`, kit)));
  const { port1: port, port2: other } = new MessageChannel();
  const waiting = new Map();
  const next = (t) => new Promise((done) => waiting.set(t, done));
  const ready = next("ready"), told = Promise.race([next("opened"), next("failed")]);
  const allowed = new Set();
  // The microphone can't be reached from a frame like this.
  const able = (services?.able ?? []).filter((how) => MODULES[how]);
  let asks = {}, reasons = {};

  // Asked once more here, as the frame is not trusted.
  async function errand(wish) {
    const { do: what, path, folder, text, version } = wish;
    if (MODULES[what]) {
      if (!able.includes(what) || !allowed.has(MODULES[what])) return { refused: "it is not allowed" };
      return services.fulfil(wish).catch(() => ({ refused: "it did not work" }));
    }
    const at = path ?? folder;
    const name = [...allowed].find((n) => at === n || at?.startsWith(`${n}/`));
    if (!name || at.split("/").some((p) => !p || p.startsWith(".")) || /[\\:]/.test(at)) return { refused: `\`${at}\` is not allowed` };
    try {
      // `read` gives {text, version}, both null if it isn't there. `write` gives {version}, and
      // throws if the file has another version than the one given.
      if (what === "read") return { read: await docs.read(at) };
      if (what === "list") return { listed: { names: await docs.list(at) } };
      if (what === "write" && asks[name]) return { written: await docs.write(at, text, version ?? null) };
      return { refused: "it is not allowed" };
    } catch (error) {
      return { refused: error.message };
    }
  }
  // The app's own picture is the one that counts, as in the engine.
  const from = new Map();
  for (const [own, { read }] of [...found.map((kit, i) => [kit, given[i]]), [app, files]]) {
    for (const [path] of own.bytes) from.delete(path);
    for (const [path] of own.later) from.set(path, read);
  }
  async function picture(path) {
    for (let wait = 1000; from.has(path); wait *= 2) try {
      const bytes = await from.get(path)(path);
      from.delete(path);
      return port.postMessage({ t: "picture", path, bytes });
    } catch (error) {
      if (wait > 30000) throw error;
      await new Promise((done) => setTimeout(done, wait));
    }
  }
  port.onmessage = async ({ data }) => {
    if (data.t === "want") for (const path of data.paths) picture(path).catch(console.error);
    else if (data.t === "wish") port.postMessage({ t: "answer", number: data.number, answer: await errand(data.wish) });
    else { waiting.get(data.t)?.(data); waiting.delete(data.t); }
  };
  await loaded;
  frame.contentWindow.postMessage({ t: "lohko", wasm: await bytes }, "*", [other]);
  await ready;
  port.postMessage({ t: "open", app, kits: found, saved, able, allowed: [] });
  const result = await told;
  if (result.t === "failed") throw new Error(result.why);
  ({ asks, reasons } = result);
  const change = (name, yes) => {
    if (!(name in asks) && !(name in reasons)) return;
    allowed[yes ? "add" : "delete"](name);
    port.postMessage({ t: "allow", name, yes });
  };
  if (Object.keys({ ...asks, ...reasons }).length) for (const name of await allow(asks, result.about, reasons)) change(name, true);
  return {
    about: result.about,
    allow: change,
    save: async () => { const save = next("saved"); port.postMessage({ t: "save" }); return (await save).save; },
    close: async () => { const closed = next("closed"); port.postMessage({ t: "close" }); await closed; port.close(); frame.src = "about:blank"; },
  };
}
