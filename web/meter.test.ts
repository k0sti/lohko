import { beforeEach, expect, test } from "bun:test";

const kept = new Map<string, string>();
(globalThis as any).localStorage ??= { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: unknown) => kept.set(k, String(v)) };
const { easing } = await import("./meter.js");
beforeEach(() => kept.clear());

/** Draws so many pictures, which take as long as `cost` says for a part. Gives the parts one after another. */
function drawn(cost: (part: number) => number, pictures = 6000, target?: number) {
  const eased = easing(), parts = [eased.part];
  for (let i = 0; i < pictures; i++) {
    eased.frame(cost(eased.part), target);
    if (eased.part !== parts.at(-1)) parts.push(eased.part);
  }
  return parts;
}

test("a quick computer draws everything", () => {
  expect(drawn(() => 16.7)).toEqual([1]);
  // It aims no higher than it is told.
  expect(drawn(() => 30, 6000, 30)).toEqual([1]);
});

test("a slow graphics card draws less until it is quick enough, and the browser remembers that", () => {
  const cost = (part: number) => Math.max(16.7, 40 * part * part);
  expect(drawn(cost, 400)).toEqual([1, 0.8, 0.65]);
  expect(easing().part).toBe(0.65);
});

test("where less doesn't help, all is drawn again", () => {
  expect(drawn(() => 40, 6000)).toEqual([1, 0.8, 0.65, 0.5, 0.4, 1]);
});

test("where even the least is slow, but less slow, it stays", () => {
  expect(drawn(part => 20 + 80 * part * part, 6000)).toEqual([1, 0.8, 0.65, 0.5, 0.4, 1, 0.4]);
});

test("less helps also while more and more comes into sight", () => {
  const eased = easing();
  for (let i = 0; i < 3000; i++) eased.frame(Math.max(16.7, Math.min(60, 20 + i / 10) * eased.part ** 2));
  expect(eased.part).toBeLessThan(0.8);
});

test("it tries more again, but ever more seldom", () => {
  const parts = drawn(part => part > 0.9 ? 30 : 16.7, 20_000);
  expect(parts.slice(0, 5)).toEqual([1, 0.8, 1, 0.8, 1]);
  expect(parts.length).toBeLessThan(14);
});
