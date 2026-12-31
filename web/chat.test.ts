import { expect, test } from "bun:test";
import { Chat, soniox, type Hearing } from "./chat";
import { speech } from "./chat.js";

function person(chat: Chat, name: string, how = {}) {
  const got: any[] = [], own = { got, closed: "", all: (key: string) => got.filter(g => key in g).map(g => g[key]) };
  const within = chat.enter({ send: text => got.push(JSON.parse(text)), close: why => { own.closed = why; } }, name, how);
  return { ...within!, own, tell: (what: object) => within!.hear(JSON.stringify(what)) };
}
const sound = (seconds: number) => new Uint8Array(seconds * 32_000);

test("text reaches everyone, and those who come later", () => {
  const chat = new Chat({ most: 2 }), a = person(chat, " Aino\n"), b = person(chat, "");
  a.tell({ say: " hi <b>\n\u202eyou " });
  a.tell({ say: "  " });
  const said = { from: 1, name: "Aino", text: "hi <b> you" };
  expect(a.own.all("said")).toEqual([said]);
  expect(b.own.all("said")).toEqual([said]);
  expect(chat.enter({ send() {}, close() {} }, "Third")).toBeUndefined();
  b.leave();
  expect(a.own.all("left")).toEqual([2]);
  expect(person(chat, "Late").own.got[0].past).toEqual([said]);
});

test("one can't write without end, and what isn't from the page ends the connection", () => {
  const chat = new Chat({ most: 4 }), a = person(chat, "A"), b = person(chat, "B");
  for (let i = 0; i < 500; i++) a.tell({ say: "x".repeat(600) });
  expect(b.own.all("said").length).toBeLessThan(80);
  expect(b.own.all("said")[0].text.length).toBe(500);
  expect(chat.size).toBe(2);
  b.hear("{");
  expect(b.own.closed).not.toBe("");
  expect(chat.size).toBe(1);
});

test("browsers learn of each other only when both are in the call", () => {
  const chat = new Chat({ most: 4 }), a = person(chat, "A"), b = person(chat, "B"), c = person(chat, "C");
  a.tell({ state: { call: true, voice: true } });
  a.tell({ to: 2, signal: "early" });
  b.tell({ state: { voice: true } });
  expect(a.own.all("person").at(-1)).toMatchObject({ id: 2, name: "B", call: false, voice: false, video: false });
  b.tell({ state: { call: true } });
  a.tell({ to: 2, signal: "now" });
  expect(b.own.all("signal")).toEqual(["now"]);
  expect(c.own.all("signal")).toEqual([]);
});

test("speech goes on as it is said, and its words come while it does", () => {
  const all: Array<{ language: string; seconds: number; ended: boolean; tell(text: string, done: boolean): void }> = [];
  const hear: Hearing = (language, tell) => {
    const own = { language, seconds: 0, ended: false, tell };
    all.push(own);
    return { sound(bytes) { own.seconds += bytes.length / 32_000; }, end() { own.ended = true; } };
  };
  hear.by = "Somebody";
  const chat = new Chat({ most: 4, hear }), a = person(chat, "A"), b = person(chat, "B");
  expect(a.own.got[0].hears).toBe("Somebody");
  a.hear(sound(0.5));
  expect(all.length).toBe(0);
  a.tell({ state: { call: true, voice: true, language: "fi" } });
  for (let i = 0; i < 4; i++) a.hear(sound(0.2));
  expect(all.length).toBe(1);
  expect(all[0]).toMatchObject({ language: "fi", ended: false });
  expect(all[0].seconds).toBeCloseTo(0.8);
  all[0].tell(" one", false);
  a.tell({ end: true });
  expect(all[0].ended).toBe(true);
  all[0].tell(" one\ntwo ", true);
  const heard = { number: 1, from: 1, name: "A" };
  expect(b.own.all("heard")).toEqual([{ ...heard, text: "one", done: false }, { ...heard, text: "one two", done: true }]);
  // Short noises are nothing, and without a microphone nothing is taken.
  a.hear(sound(0.1));
  a.tell({ end: true });
  a.hear(sound(0.5));
  a.tell({ state: {} });
  a.hear(sound(0.5));
  expect(all.length).toBe(2);
  expect(all[1].ended).toBe(true);
  // Who leaves is heard no further.
  a.tell({ state: { call: true, voice: true } });
  a.hear(sound(0.5));
  a.leave();
  expect(all[2].ended).toBe(true);
  all[2].tell("late", true);
  expect(b.own.all("heard").length).toBe(2);
});

test("Soniox gets the key, the languages and the sound, and tells the words", async () => {
  const got: any[] = [], keys: Array<string | null> = [];
  const answer = (socket: any, what: object) => socket.send(JSON.stringify(what));
  const server = Bun.serve({
    port: 0, hostname: "127.0.0.1",
    fetch(request, server) { keys.push(request.headers.get("authorization")); return server.upgrade(request) ? undefined : new Response(); },
    websocket: { message(socket, data) {
      got.push(typeof data === "string" ? data && JSON.parse(data) : data.length);
      if (typeof data !== "string") answer(socket, { tokens: [{ text: "Hi", is_final: true }, { text: " yo", is_final: false }] });
      else if (data === "") {
        answer(socket, { tokens: [{ text: " you", is_final: true }, { text: "<end>", is_final: true }] });
        answer(socket, { tokens: [], finished: true });
      } else if (JSON.parse(data).language_hints[0] === "de") answer(socket, { error_code: 402, error_message: "No money" });
    } },
  });
  const say = (language: string, end = true) => new Promise<Array<[string, boolean]>>(done => {
    const told: Array<[string, boolean]> = [];
    const one = soniox({ key: "secret", languages: ["fi", "en"], address: `ws://127.0.0.1:${server.port}` })(language, (text, over) => { told.push([text, over]); if (over) done(told); });
    one.sound(sound(0.5));
    if (end) one.end();
  });
  expect(await say("auto")).toEqual([["Hi yo", false], ["Hi you", false], ["Hi you", true]]);
  expect(keys).toEqual(["Bearer secret"]);
  expect(got[0]).toMatchObject({ audio_format: "pcm_s16le", sample_rate: 16_000, num_channels: 1, language_hints: ["fi", "en"] });
  expect(got.slice(1)).toEqual([16_000, ""]);
  // Nothing hangs when it refuses, or isn't there.
  expect((await say("de", false)).at(-1)?.[1]).toBe(true);
  await server.stop(true);
  expect(await say("sv")).toEqual([["", true]]);
});

test("only speech is sent, at the rate of the server", () => {
  for (const rate of [48_000, 44_100, 16_000]) {
    const cut = speech(rate), part = (loud: number) => Float32Array.from({ length: 480 }, (_, i) => Math.sin(i / rate * 6.283 * 300) * loud);
    const run = (loud: number, seconds: number) => Array.from({ length: Math.round(seconds * rate / 480) }, () => cut(part(loud))).flat();
    expect(run(0.003, 5)).toEqual([]);
    const said = [...run(0.2, 2), ...run(0.003, 2)];
    expect(said.filter((w: any) => w.end).length).toBe(1);
    const seconds = said.reduce((sum: number, w: any) => sum + (w.length ?? 0), 0) / 32_000;
    expect(seconds).toBeGreaterThan(2.8);
    expect(seconds).toBeLessThan(3.2);
    // A steady hum, such as of a fan, is soon the noise of the room.
    run(0.03, 90);
    expect(run(0.03, 5)).toEqual([]);
  }
});

test("what is left of an AI's voice in a microphone is not sent, and who speaks meanwhile is", () => {
  const rate = 48_000, part = (loud: number) => Float32Array.from({ length: 480 }, (_, i) => Math.sin(i / rate * 6.283 * 300) * loud);
  const run = (cut: any, loud: number, seconds: number, least: number) => Array.from({ length: seconds * 100 }, () => cut(part(loud), least)).flat();
  const silent = (all: any[]) => all.every((w) => w.end || w.every((byte: number) => !byte));
  const cut = speech(rate);
  // As loud as somebody who speaks quietly: without `least` it is sent.
  expect(run(speech(rate), 0.03, 2, 0).length).toBeGreaterThan(0);
  expect(run(cut, 0.03, 5, 0.03)).toEqual([]);
  const said = run(cut, 0.2, 1, 0.03);
  expect(said.length).toBeGreaterThan(90);
  // One stops, and the AI is still heard: what ends the speech is only silence.
  expect(silent(said.slice(-50))).toBe(false);
  expect(silent(run(cut, 0.03, 3, 0.03))).toBe(true);
});

test("everyone sees who is there, what they look like and what they do", () => {
  const face = "data:image/webp;base64,AAAA", chat = new Chat({ most: 9 }), a = person(chat, "A", { face }), b = person(chat, "B");
  expect(b.own.got[0].people).toEqual([{ id: 1, name: "A", quiet: false, face, call: false, voice: false, video: false, status: "", away: false, player: 0 }]);
  const does = (state: object) => { a.tell({ state }); const { status, away, player } = b.own.all("person").at(-1); return [status, away, player]; };
  expect(does({ status: "🤔", away: true, player: 3 })).toEqual(["🤔", true, 3]);
  expect(does({ status: "👩‍🚀" })).toEqual(["👩‍🚀", false, 0]);
  for (const status of ["hi", "🤔🤔", "7", "<b>", 5]) expect(does({ status, away: 1, player: -1 })).toEqual(["", false, 0]);
  expect(b.own.all("person").at(-1)).not.toHaveProperty("face");
  for (const wrong of ["https://a.test/a.png", "data:image/svg+xml;base64,AAAA", `data:image/png;base64,${"A".repeat(12_000)}`, "data:image/png;base64,A\" onerror=", 7])
    person(chat, "C", { face: wrong }).leave();
  expect(b.own.all("person").filter((p: any) => p.name === "C").map((p: any) => p.face)).toEqual(["", "", "", "", ""]);
});

test("visitors are seen, and neither write nor hear", () => {
  const chat = new Chat({ most: 4, hear: () => ({ sound() { throw new Error("heard"); }, end() {} }) }), a = person(chat, "A");
  a.tell({ say: "before" });
  const v = person(chat, "V", { quiet: true, face: "data:image/png;base64,AAAA" });
  expect(v.own.got[0]).toMatchObject({ quiet: true, hears: false, past: [], people: [{ name: "A" }] });
  expect(a.own.all("person").at(-1)).toMatchObject({ name: "V", quiet: true, face: "" });
  a.tell({ say: "hello" });
  v.tell({ say: "me too" });
  v.tell({ state: { call: true, voice: true, status: "👋" } });
  v.hear(sound(0.4));
  expect(v.own.all("said")).toEqual([]);
  expect(a.own.all("said").map((s: any) => s.text)).toEqual(["before", "hello"]);
  expect(a.own.all("person").at(-1)).toMatchObject({ call: false, voice: false, status: "👋" });
});

test("one can have another name and picture in the middle of it", () => {
  const chat = new Chat({ most: 4 }), a = person(chat, "Aino"), b = person(chat, "Eero"), c = person(chat, "Guest", { quiet: true });
  const face = "data:image/webp;base64,AAAA";
  a.tell({ called: { name: " Aada\n", face } });
  expect(b.own.all("person").at(-1)).toMatchObject({ id: 1, name: "Aada", face });
  a.tell({ say: "hi" });
  expect(b.own.all("said")[0].name).toBe("Aada");
  a.tell({ called: { name: " ", face: "https://example.org/a.png" } });
  expect(b.own.all("person").at(-1)).toMatchObject({ name: "Aada", face: "" });
  c.tell({ called: { name: "Someone", face } });
  expect(b.own.all("person").at(-1)).toMatchObject({ id: 3, name: "Someone", face: "" });
  expect(a.own.closed).toBe("");
});

test("LiveKit grants only the signed-in caller a short microphone grant in this game", async () => {
  const { liveKit } = await import("./livekit");
  const { mkdtempSync, rmSync, writeFileSync } = await import("node:fs");
  const { createHmac } = await import("node:crypto");
  const dir = mkdtempSync("/tmp/lohko-grant-");
  try {
    const keyFile = dir + "/id", secretFile = dir + "/secret";
    writeFileSync(keyFile, "fixture\n");
    writeFileSync(secretFile, "fake\n");
    const kit = liveKit({ address: "wss://voice.example", keyFile, secretFile });
    const chat = new Chat({ most: 3, token: kit.room() });
    const guest = person(chat, "Guest"), a = person(chat, "A", { signedIn: true }), b = person(chat, "B", { signedIn: true });
    const call = { state: { call: true } };
    guest.tell(call);
    a.tell(call);
    a.tell(call);
    expect(guest.own.all("live")).toHaveLength(0);
    expect(b.own.all("live")).toHaveLength(0);
    expect(a.own.all("live")).toHaveLength(1);
    function claims(token: string) {
      const [head, body, signature] = token.split(".");
      expect(signature).toBe(createHmac("sha256", "fake").update(head + "." + body).digest("base64url"));
      return JSON.parse(Buffer.from(body, "base64url").toString());
    }
    const grant = claims(a.own.all("live")[0].token);
    expect(grant.sub).toBe(String(a.own.got[0].you));
    expect(grant.iss).toBe("fixture");
    expect(grant.exp - Date.now() / 1000).toBeCloseTo(300, -1);
    expect(grant.video.room).toStartWith("lohko-game-");
    expect(grant.video.canPublishSources).toEqual(["microphone"]);
    b.tell(call);
    expect(claims(b.own.all("live")[0].token).video.room).toBe(grant.video.room);
    expect(claims(kit.room()(1).token).video.room).not.toBe(grant.video.room);
    a.tell({ state: {} });
    a.tell(call);
    expect(a.own.all("live")).toHaveLength(2);
  } finally { rmSync(dir, { recursive: true }); }
});

test("only an owner who is signed in is marked as one", () => {
  const got: any[] = [], wire = { send: (text: string) => { got.push(JSON.parse(text)); }, close() {} };
  const chat = new Chat({ most: 5, owners: ["k0"] });
  chat.enter(wire, "Listener");
  const says = (name: string, who: object) => { got.length = 0; chat.enter({ send() {}, close() {} }, name, who)!.hear(JSON.stringify({ say: "Hello", owner: true })); return got.find((what) => what.said).said; };
  expect(says("Kosti", { account: "k0", signedIn: true }).owner).toBe(true);
  expect(says("Kosti", { account: "k0" }).owner).toBeUndefined();
  expect(says("Kosti", { account: "other", signedIn: true }).owner).toBeUndefined();
  expect(says("owner", {}).owner).toBeUndefined();
});
