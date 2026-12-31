import { test, expect } from "bun:test";
import { budget, shorten } from "./kodama";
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

import { parts, publisher, language } from "./ai-speaker";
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
