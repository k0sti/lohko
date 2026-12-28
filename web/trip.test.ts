import { expect, test } from "bun:test";
import { trips } from "./trip.js";

test("a bar while one is brought far away", () => {
  const all = trips(), here = [0, 0, 0], there = [500, 0, 0];
  expect(all(0, [], undefined, 90)).toBeUndefined();
  expect(all(10, here, undefined, 90)).toBeUndefined();          // the first place is none that one was brought to
  expect(all(20, [9, 0, 0], undefined, 90)).toBeUndefined();
  expect(all(30, here, "Palikka is being made", 0)).toEqual({ words: "Palikka is being made" });
  expect(all(2000, there, undefined, 0)).toMatchObject({ part: expect.any(Number) });
  expect(all(2100, there, undefined, 100)!.part).toBe(0);
  expect(all(2200, there, undefined, 50)!.part).toBeCloseTo(0.57, 2);
  expect(all(2600, there, undefined, 5)).toBeUndefined();
  expect(all(2700, there, undefined, 100)).toBeUndefined();
  // Without a word of the app, and never without end.
  expect(all(3000, here, undefined, 100)!.words).toContain("land");
  expect(all(9000, here, undefined, 100)).toBeDefined();
  expect(all(11500, here, undefined, 100)).toBeUndefined();
});
