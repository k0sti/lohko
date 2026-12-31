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

test("slow pictures keep exclusive times and expire even when idle", async () => {
  const { historyOfFrames } = await import("./meter.js");
  const h = historyOfFrames();
  h.begin(0, true, [0,0,0,0,0], 200);
  h.eye([123456, 0, 0]);
  h.draw(108);
  h.step(8);
  h.hear(4);
  h.begin(125, false, [3,100,10,5,6], 100);
  expect(h.reason(125)).toContain("new land, 85 ms");
  expect(h.report(125)).toContain("shared arrival|125.0|new land|1|5.0|3.0|4.0|85.0|10.0|5.0|6.0|2.0|5.0");
  expect(h.report(125)).not.toContain("123456");
  expect(h.report(120126).split("\n")).toHaveLength(1);
});

test("heavy views lose distant detail before pixels and recover slowly", () => {
  const view = easing();
  for (let i=0; i<3; i++) view.adjust(100, 60, false, false);
  expect(view.detail).toBe(0.72);
  expect(view.part).toBe(1);
  for (let i=0; i<3; i++) view.adjust(100, 60, false, false);
  expect(view.detail).toBe(0.5);
  expect(view.part).toBe(1);
  for (let i=0; i<3; i++) view.adjust(100, 60, false, false);
  expect(view.part).toBe(0.8);
  for (let i=0; i<300; i++) view.adjust(16.7, 60, false, false);
  expect(view.part).toBe(0.8);
  for (let i=0; i<100; i++) view.adjust(16.7, 60, false, false);
  expect(view.part).toBe(1);
});

test("a busy page or fixed sharpness keeps its pixels", () => {
  for (const fixed of [true,false]) {
    const view = easing();
    for (let i=0; i<80; i++) view.adjust(80, 60, fixed, !fixed);
    expect(view.detail).toBe(0.5);
    expect(view.part).toBe(1);
  }
});

test("foreground work reserves time before a missed frame", async () => {
  const { frameBudget } = await import("./meter.js");
  const plan = frameBudget();
  const first = plan(16, 1, 8, 16, 800, undefined);
  const busy = plan(16, 14, 8, 16, 800, undefined);
  expect(busy.limit).toBeLessThan(first.limit);
  expect(busy.spare).toBe(0);
  expect(plan(16, 1, 2, 16, 800, undefined).limit).toBeLessThan(first.limit);
});

test("holds 30 after sustained overload at minimum detail", async () => {
  const { frameBudget } = await import("./meter.js");
  const plan = frameBudget();
  const next = () => plan(1000 / 60, 19, 3, 34, 900, undefined);
  expect(next().interval).toBe(1000 / 60);
  for (let i = 0; i < 15; i++) next();
  expect(next().interval).toBe(1000 / 30);
});

test("the camera returns and reports tail latency without identity", async () => {
  const { routeYaw, routeReport } = await import("./meter.js");
  expect([0, 2000, 6000, 10000, 11000, 12000].map(routeYaw)).toEqual([0, 0, Math.PI, 2 * Math.PI, Math.PI, 0]);
  const report = routeReport([40, 12, 16], 60, true, 480, 320);
  expect(report).toContain("budget on");
  expect(report).toContain("over target 1 | over 33 ms 1");
  expect(report).toContain("median 16.0 | p95 40.0 | p99 40.0");
});

test("a gap gives the speaker more time only until playback is smooth", async () => {
  const { audioBuffer } = await import("./meter.js");
  const next = audioBuffer();
  for (const n of [0, 0, 512, 1024]) expect(next(n, 48000)).toBe(0.07);
  expect(next(1024, 48000)).toBeCloseTo(0.09);
  for (let i = 0; i < 100; i++) next(1024, 48000);
  expect(next(1024, 48000)).toBe(0.16);
  expect(next(49024, 48000)).toBeCloseTo(0.155);
  expect(next(1024 + 30 * 48000, 48000)).toBe(0.07);
});
