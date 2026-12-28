import { expect, test } from "bun:test";
import { checked, fresh, group_of, move, place } from "./tabs.js";

const seen = (layout: any) => ["left", "right"].map((side) => layout[side].groups.map((g: any) => g.tabs.map((t: string) => t === g.now ? `[${t}]` : t).join(" ")));
function three() {
  const layout = fresh();
  for (const id of ["menu", "bag", "map"]) place(layout, id, "left");
  place(layout, "chat", "right");
  return layout;
}

test("new panels join the others of their side, and one that had a place keeps it", () => {
  const layout = three();
  expect(seen(layout)).toEqual([["[menu] bag map"], ["[chat]"]]);
  place(layout, "map", "right");
  expect(seen(layout)).toEqual([["[menu] bag map"], ["[chat]"]]);
});

test("a panel can be before another one, and is open instead of it", () => {
  const layout = fresh();
  for (const id of ["speed", "people", "chat"]) place(layout, id, "right", id === "speed" ? undefined : "speed");
  expect(seen(layout)).toEqual([[], ["[people] chat speed"]]);
});

test("a tab goes above, below, into another group and to the other side", () => {
  const layout: any = three(), left = () => layout.left.groups;
  move(layout, "map", { side: "left", group: left()[0], how: "below" });
  expect(seen(layout)).toEqual([["[menu] bag", "[map]"], ["[chat]"]]);
  move(layout, "bag", { side: "left", group: left()[1], how: "above" });
  expect(seen(layout)).toEqual([["[menu]", "[bag]", "[map]"], ["[chat]"]]);
  move(layout, "map", { side: "left", group: left()[0], how: "in", before: "menu" });
  expect(seen(layout)).toEqual([["[map] menu", "[bag]"], ["[chat]"]]);
  // The last of a side takes the side with it, and an empty side can be filled again.
  move(layout, "chat", { side: "left", group: left()[1], how: "in" });
  expect(seen(layout)).toEqual([["[map] menu", "bag [chat]"], []]);
  move(layout, "bag", { side: "right" });
  expect(seen(layout)).toEqual([["[map] menu", "[chat]"], ["[bag]"]]);
});

test("a tab that is dropped where it is stays", () => {
  const layout: any = three(), before = JSON.stringify(layout);
  move(layout, "chat", { side: "right", group: layout.right.groups[0], how: "above" });
  move(layout, "bag", { side: "left", group: layout.left.groups[0], how: "in", before: "bag" });
  move(layout, "nothing", { side: "left" });
  expect(JSON.stringify(layout)).toBe(before);
});

test("what was kept is only taken as far as it makes sense", () => {
  const layout = three();
  expect(checked(JSON.parse(JSON.stringify(layout)))).toEqual(layout);
  for (const bad of [null, 5, "x", { left: 3 }, { left: { groups: [null, { tabs: "a" }, { tabs: [] }] } }]) expect(checked(bad)).toEqual(fresh());
  const twice = checked({ left: { wide: 9e9, groups: [{ tabs: ["a", 4], now: "b", part: -1 }] }, right: { groups: [{ tabs: ["a", "b"], now: "b" }] } });
  expect(seen(twice)).toEqual([["a"], ["[b]"]]);
  expect(twice.left.wide).toBe(540);
  expect(group_of(twice, "b")!.side).toBe("right");
});
