import { expect, test } from "bun:test";
import { checked, fresh, group_of, groups_of, in_order, move, numbered, place, shown_key } from "./tabs.js";

const seen = (layout: any) => ["left", "right"].map((side) => groups_of(layout, side).map((g: any) => g.tabs.map((t: string) => t === g.now ? `[${t}]` : t).join(" ")));
const columns = (layout: any) => ["left", "right"].map((side) => layout[side].map((c: any) => c.groups.map((g: any) => g.tabs.join(" ")).join(" / ")));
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
  const layout: any = three(), left = () => groups_of(layout, "left") as any[];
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
  move(layout, "chat", { side: "right", group: layout.right[0].groups[0], how: "above" });
  move(layout, "bag", { side: "left", group: layout.left[0].groups[0], how: "in", before: "bag" });
  move(layout, "nothing", { side: "left" });
  expect(JSON.stringify(layout)).toBe(before);
});

test("what was kept is only taken as far as it makes sense", () => {
  const layout = three();
  expect(checked(JSON.parse(JSON.stringify(layout)))).toEqual(layout);
  for (const bad of [null, 5, "x", { left: 3 }, { left: { groups: [null, { tabs: "a" }, { tabs: [] }] } }]) expect(checked(bad)).toEqual(fresh());
  const twice = checked({ left: { wide: 9e9, groups: [{ tabs: ["a", 4], now: "b", part: -1 }] }, right: { groups: [{ tabs: ["a", "b"], now: "b" }] } });
  expect(seen(twice)).toEqual([["a"], ["[b]"]]);
  expect(twice.left[0].wide).toBe(540);
  expect(group_of(twice, "b")!.side).toBe("right");
});

test("a tab goes to the left or right of a panel, into a column of its own", () => {
  const layout: any = three(), group = (id: string) => group_of(layout, id)!.group;
  move(layout, "map", { side: "left", group: group("menu"), how: "right" });
  expect(columns(layout)).toEqual([["menu bag", "map"], ["chat"]]);
  move(layout, "bag", { side: "left", group: group("menu"), how: "left" });
  expect(columns(layout)).toEqual([["bag", "menu", "map"], ["chat"]]);
  // On the right the column at the edge of the screen is the first one.
  move(layout, "bag", { side: "right", group: group("chat"), how: "left" });
  move(layout, "map", { side: "right", group: group("chat"), how: "right" });
  expect(columns(layout)).toEqual([["menu"], ["map", "chat", "bag"]]);
  move(layout, "chat", { side: "right", column: layout.right[0] });
  // Alone in its group it can still leave the others of its column.
  move(layout, "chat", { side: "right", group: group("chat"), how: "left" });
  expect(columns(layout)).toEqual([["menu"], ["map", "chat", "bag"]]);
  move(layout, "chat", { side: "right", column: layout.right[0] });
  move(layout, "bag", { side: "left", edge: true });
  expect(columns(layout)).toEqual([["bag", "menu"], ["map / chat"]]);
  expect(checked(JSON.parse(JSON.stringify(layout)))).toEqual(layout);
});

test("every panel has a function key, its own if nobody has that", () => {
  const panels: any[] = [{ number: 1 }, {}, { number: 7 }, { number: 7 }, { number: 6 }, {}, {}];
  numbered(panels);
  expect(panels.map((p) => p.f)).toEqual([1, 8, 7, 9, 6, 10, undefined]);
});

test("tabs are counted as they stand on the screen, from the left", () => {
  const layout: any = three();
  expect(in_order(layout)).toEqual(["menu", "bag", "map", "chat"]);
  // A column of its own, on the inner side of the one at the right edge.
  move(layout, "bag", { side: "right" });
  expect(columns(layout)).toEqual([["menu map"], ["chat", "bag"]]);
  expect(in_order(layout)).toEqual(["menu", "map", "bag", "chat"]);
});

test("a tab and the bar show the same key", () => {
  expect(shown_key({ f: 3 }, 5)).toBe("Alt 5");
  expect(shown_key({ f: 3 })).toBe("F3");
  expect(shown_key({ key: "Enter", f: 2 }, 1)).toBe("Enter");
  expect(shown_key({})).toBe("");
});
