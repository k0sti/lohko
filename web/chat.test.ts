import { expect, test } from "bun:test";
import { Chat, type Hearing } from "./chat";
import { speech } from "./chat.js";

function person(chat: Chat, name: string) {
  const got: any[] = [], own = { got, closed: "", all: (key: string) => got.filter(g => key in g).map(g => g[key]) };
  const within = chat.enter({ send: text => got.push(JSON.parse(text)), close: why => { own.closed = why; } }, name);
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
  expect(a.own.all("person").at(-1)).toEqual({ id: 2, name: "B", call: false, voice: false, video: false });
  b.tell({ state: { call: true } });
  a.tell({ to: 2, signal: "now" });
  expect(b.own.all("signal")).toEqual(["now"]);
  expect(c.own.all("signal")).toEqual([]);
});

test("speech is written while it goes on and once more at its end", async () => {
  const lengths: number[] = [];
  const hear: Hearing = async (wav, language) => { lengths.push((wav.length - 44) / 32_000); return ` [music] words ${language} `; };
  const chat = new Chat({ most: 4, hear }), a = person(chat, "A"), b = person(chat, "B");
  a.hear(sound(0.5));
  expect(a.own.got.length).toBe(2);
  a.tell({ state: { call: true, voice: true, language: "fi" } });
  for (let i = 0; i < 4; i++) { a.hear(sound(0.4)); await Bun.sleep(1); }
  a.tell({ end: true });
  await Bun.sleep(5);
  expect(lengths.map(n => Math.round(n * 10) / 10)).toEqual([1.2, 1.6]);
  const heard = { number: 1, from: 1, name: "A", text: "words fi" };
  expect(b.own.all("heard")).toEqual([{ ...heard, done: false }, { ...heard, done: true }]);
  // Without a microphone nothing is taken, and short noises are nothing.
  a.hear(sound(0.1));
  a.tell({ state: {} });
  a.hear(sound(0.5));
  a.tell({ end: true });
  await Bun.sleep(5);
  expect(lengths.length).toBe(2);
});

test("speech that ends while it is being written is written to its end", async () => {
  const turns: Array<(text: string) => void> = [];
  const chat = new Chat({ most: 4, hear: () => new Promise(done => turns.push(done)) }), a = person(chat, "A");
  a.tell({ state: { call: true, voice: true } });
  for (let i = 0; i < 3; i++) a.hear(sound(0.45));
  a.tell({ end: true });
  expect(turns.length).toBe(1);
  turns[0]("one");
  await Bun.sleep(1);
  turns[1]("one two");
  await Bun.sleep(1);
  expect(a.own.all("heard").map((h: any) => [h.text, h.done])).toEqual([["one", false], ["one two", true]]);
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
