import { test, expect } from "bun:test";
import { budget, pieces, shorten, streaming, styled } from "./kodama";
import { Circle, same } from "./circle";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";

test("one daily reservation shared across restarts", () => {
  const dir = mkdtempSync(tmpdir() + "/ledger-");
  try {
    const take = budget(dir + "/db", 2);
    expect(take()).toBe(true);
    expect(budget(dir + "/db", 2)()).toBe(true);
    expect(take()).toBe(false);
  } finally { rmSync(dir, { recursive: true }); }
});
test("200 Unicode characters, including supplementary letters", () => {
  expect(shorten("🦉".repeat(201))).toBe("🦉".repeat(200));
});
test("three answers per person, silent audio never restarts it", () => {
  const turn = new Circle();
  for (let i=0; i<3; i++) expect(turn.answer("Moi",false,"fi")).toBeTruthy();
  expect(turn.answer("",true,"fi")).toBeUndefined();
  expect(turn.answer("Moi",false,"fi")).toBeUndefined();
  expect(turn.answer("Hello",true,"en")).toContain("heard");
  expect(turn.remaining).toBe(2);
  expect(same("Hyvää vuotta!", "hyvää vuotta")).toBe(true);
  expect(same("two", "three")).toBe(false);
});

import { parts, publisher, language, WHISPER } from "./ai-speaker";
import { Chat } from "./chat";

test("the speaker serializes whole lines, obeys the live list, and preserves every character", async () => {
  const spoken: string[] = [];
  let playing = false;
  const settings = { enabled: true, accounts: { a: "Kuusi", b: "Koivu" } };
  const publish = publisher({
    async join() {}, async leave() {},
    async play(id, bytes) {
      expect(playing).toBe(false);
      playing = true;
      await Bun.sleep(2);
      spoken.push(id + ":" + bytes.toString());
      playing = false;
    },
  }, settingsOf, async (voice, lang, text, limit) => {
    expect(limit).toBe(300);
    expect(Array.from(text).length).toBeLessThanOrEqual(200);
    return Buffer.from(voice + "/" + lang + "/" + text);
  });
  function settingsOf() { return settings; }
  const line = { id: 2, world: "world", account: "a", grant: { address: "", token: "" } };
  const long = "Hei " + "🌲".repeat(450);
  expect(parts(long).join("")).toBe(long);
  const a = publish({ ...line, text: long });
  const b = publish({ ...line, account: "b", id: 3, text: "Happy New Year!" });
  await Promise.all([a,b]);
  await publish({ ...line, account: "other", text: "No" });
  settings.enabled = false;
  await publish({ ...line, text: "No" });
  expect(spoken).toEqual([...parts(long).map(s => "2:Kuusi/fi/" + s), "3:Koivu/en/Happy New Year!"]);
  expect(language("Mitä kuuluu?")).toBe("fi");
  expect(language("How are you?")).toBe("en");
});

test("chat survives a failed speaker and the third response cannot trigger another AI", () => {
  const chat = new Chat({ most: 3, token: () => ({ address: "", token: "" }), speaker() { throw Error("offline"); } });
  function enter(name: string) {
    const heard: string[] = [];
    const p = chat.enter({ close() {}, send(raw) {
      const msg = JSON.parse(raw);
      if (msg.said) heard.push(msg.said.text);
    } }, name, { signedIn: true, account: name })!;
    const send = (say: string) => p.hear(JSON.stringify({ say }));
    if (name.endsWith("(AI)")) p.hear(JSON.stringify({ state: { status: "🤖", player: 2 } }));
    return { heard, send };
  }
  const a = enter("A (AI)"), b = enter("B (AI)"), person = enter("P");
  a.send("1"); b.send("2"); a.send("3"); b.send("4");
  expect(person.heard).toEqual(["1", "2", "3"]);
  expect(b.heard).toEqual(["1", "2"]);
  person.send("Hello"); a.send("5");
  expect(person.heard.slice(-2)).toEqual(["Hello", "5"]);
});

test("the evening counter survives a restart and an allowance change", () => {
  const dir = mkdtempSync(tmpdir() + "/evening-");
  try {
    const file = dir + "/ledger";
    expect(budget(file, 1, "party")()).toBe(true);
    expect(budget(file, 1, "party")()).toBe(false);
    expect(budget(file, 2, "party")()).toBe(true);
    expect(budget(file, 2, "party")()).toBe(false);
  } finally { rmSync(dir, { recursive: true }); }
});

test("how to speak comes from the settings only", () => {
  expect(styled(WHISPER, "[shouting] Hei!")).toBe("[softly] [whispering] shouting Hei!");
  expect(styled("", "Hei!")).toBe("Hei!");
});

test("the first piece is there before the sound is whole, and no sample is torn", async () => {
  const dir = mkdtempSync(tmpdir() + "/stream-");
  let finish = () => {}, asked: any;
  const rest = new Promise<void>(r => finish = r);
  const server = Bun.serve({ hostname: "127.0.0.1", port: 0, async fetch(req) {
    asked = await req.json();
    return new Response(new ReadableStream({ async start(c) {
      c.enqueue(new Uint8Array(9601).fill(1));
      await rest;
      c.enqueue(new Uint8Array(4001).fill(2));
      c.close();
    } }));
  } });
  try {
    await Bun.write(dir + "/key", "made-up");
    const say = streaming({ address: `http://127.0.0.1:${server.port}/tts`, keyFile: dir + "/key", voices: ["A"],
      ledger: dir + "/db", dailyCents: 5, style: WHISPER });
    const sound = say(0, "fi", "Hei");
    const first = await sound.next();
    expect(first.value!.length).toBe(9600);
    finish();
    const last = await sound.next();
    expect(last.value!.length).toBe(4002);
    expect((await sound.next()).done).toBe(true);
    expect(asked.text).toBe("[softly] [whispering] Hei");
  } finally { await server.stop(true); rmSync(dir, { recursive: true }); }
  await expect((async () => { for await (const _ of pieces((async function* () { yield new Uint8Array(3); })())); })()).rejects.toThrow("audio");
});

test("pieces are given to the player in order, without waiting for each to end", async () => {
  const given: string[] = [];
  let ends: (() => void)[] = [];
  const publish = publisher({ async join() {}, async leave() {}, play(_, b) {
    given.push(b.toString());
    return new Promise<void>(r => ends.push(r));
  } } as any, () => ({ enabled: true, accounts: { a: "Kuusi" } }), async function* () {
    yield Buffer.from("1"); yield Buffer.from("2");
  });
  const done = publish({ id: 2, world: "w", account: "a", text: "Hei", grant: { address: "", token: "" } });
  await Bun.sleep(5);
  expect(given).toEqual(["1", "2"]);
  ends.forEach(end => end());
  await done;
});

test("a new answer takes the place of an older one, which is not taken up again", async () => {
  const said: string[] = [], hushed: number[] = [], ends = new Set<() => void>();
  const publish = publisher({ async join() {}, async leave() {},
    async hush(id: number) { hushed.push(id); for (const end of ends) end(); },
    play(_: number, b: Buffer) {
      said.push(b.toString());
      return new Promise<void>(r => { const end = () => { ends.delete(end); r(); }; ends.add(end); });
    },
  } as any, () => ({ enabled: true, accounts: { a: "Kuusi" } }), async (_v, _l, text) => Buffer.from(text));
  const line = { id: 2, world: "w", account: "a", grant: { address: "", token: "" } };
  const long = "old ".repeat(120);
  const first = publish({ ...line, text: long });
  await Bun.sleep(5);
  expect(said).toEqual([parts(long)[0]]);
  void publish({ ...line, text: "between" });
  const last = publish({ ...line, text: "new" });
  await Bun.sleep(5);
  for (const end of ends) end();
  await Promise.all([first, last]);
  expect(said).toEqual([parts(long)[0], "new"]);
  expect(hushed).toEqual([2, 2]);
});
