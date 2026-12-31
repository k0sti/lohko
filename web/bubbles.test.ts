import { expect, test } from "bun:test";
import { arrange, below, lasts, spot, tail } from "./bubbles.js";

const area = { left: 14, top: 60, w: 1172, h: 580 };
let count = 0;
const one = (x: number, y: number, more = {}) => ({ x, y, w: 160, h: 50, since: count++, ...more }) as any;
const E = 1e-6;
const apart = (all: any[]) => all.every((a, i) => all.every((b, j) => i >= j || a.left + a.w <= b.left + E || b.left + b.w <= a.left + E || a.top + a.h <= b.top + E || b.top + b.h <= a.top + E));
const within = (all: any[]) => all.every((a) => a.left >= area.left - E && a.top >= area.top - E && a.left + a.w <= area.left + area.w + E && a.top + a.h <= area.top + area.h + E);

test("a bubble is over the head of who speaks", () => {
  const [a] = arrange([one(600, 300)], area);
  expect([a.fits, a.left, a.top + a.h < 300, a.top + a.h > 270]).toEqual([true, 520, true, true]);
});

test("people beside and behind are at their side of the screen", () => {
  expect(spot([0.25, 0.5, -1, 0, 4], 1200, 750)).toEqual({ x: 300, y: 375 });
  // Before one, but too far to the right.
  expect(spot([1.7, 0.5, 8, 0, 4], 1200, 750)).toMatchObject({ side: "right", y: 375 });
  // Behind, where a picture would have them on the other side.
  expect(spot([0.8, 0.5, -2, 0, -9], 1200, 750)).toMatchObject({ side: "left" });
  expect(spot([0.5, 0.5, 0.1, 6, -6], 1200, 750).y).toBeLessThan(200);
  // Over the picture it is at the top, where they are.
  expect(spot([0.5, -0.6, 0, 9, 4], 1200, 750)).toEqual({ x: 600, y: 0 });
});

test("people close together have bubbles over each other, the higher one on top", () => {
  const all = arrange([one(600, 300), one(620, 310), one(580, 290)], area);
  expect(all.every((b) => b.fits) && apart(all) && within(all)).toBe(true);
  expect(all[1].top).toBeGreaterThan(all[0].top);
  expect(all[0].top).toBeGreaterThan(all[2].top);
});

test("those at a side are in the order of where they are", () => {
  const all = arrange([one(0, 400, { side: "left" }), one(0, 380, { side: "left" }), one(0, 745, { side: "left" }), one(0, 700, { side: "left" })], area);
  expect(all.every((b) => b.fits && b.left === 14) && apart(all) && within(all)).toBe(true);
  expect([...all].sort((a, b) => a.top - b.top).map((b) => b.y)).toEqual([380, 400, 700, 745]);
});

test("nothing that is taken gets covered", () => {
  const chat = { left: 12, top: 500, w: 340, h: 140 };
  const all = arrange([one(100, 600), one(0, 620, { side: "left" }), one(200, 560)], area, [chat]);
  expect(all.every((b) => b.fits) && apart([...all, chat]) && within(all)).toBe(true);
});

test("many who speak at once never cover each other, and the newest are seen", () => {
  let seed = 7;
  const random = () => (seed = seed * 16807 % 2147483647) / 2147483647;
  for (let round = 0; round < 300; round++) {
    const all = Array.from({ length: 14 }, () => {
      const side = [undefined, undefined, "left", "right"][Math.floor(random() * 4)];
      return one(side === "left" ? 0 : side === "right" ? 1200 : random() * 1200, random() * 750, { side, w: 60 + random() * 200, h: 40 + random() * 70 });
    });
    arrange(all, area);
    const seen = all.filter((b) => b.fits);
    expect(apart(seen) && within(seen)).toBe(true);
    expect(seen.length).toBeGreaterThanOrEqual(6);
    expect(seen).toContain(all[13]);
  }
});

test("a tail goes to who speaks, and a long text is there for longer", () => {
  expect(tail({ left: 520, top: 230, w: 160, h: 50, x: 600, y: 296 })).toBe("M593 278L600 292L607 278Z");
  expect(tail({ left: 14, top: 230, w: 160, h: 50, x: 0, y: 250, side: "left" })).toBe("M16 242L3 250L16 258Z");
  expect([lasts("Hi"), lasts("a".repeat(100)), lasts("a".repeat(900))]).toEqual([5000, 10500, 13000]);
});

test("the overseer sits above the bar, moves up past phone buttons and makes room in narrow panels", () => {
  expect(below(240, 60, area, 1200, 640, [])).toMatchObject({ left: 480, top: 580, reserve: false });
  const phone = { left: 16, top: 60, w: 358, h: 668 };
  const stick = { left: 20, top: 704, w: 120, h: 120 };
  const helper = below(320, 80, phone, 390, 728, [stick]);
  expect(helper).toMatchObject({ left: 35, top: 616, reserve: false });
  expect(below(320, 80, { ...phone, w: 0 }, 390, 728, [])).toMatchObject({ left: 35, reserve: true });
  const [head] = arrange([one(195, 700)], phone, [helper]);
  expect(head.fits && apart([helper, head])).toBe(true);
});
