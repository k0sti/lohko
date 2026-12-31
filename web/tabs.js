// Panels in tabs, over a game. They stand in columns on the left and on the right, and each column has
// groups of tabs above each other. A tab can be dragged into another group, to any of the four sides
// of one, or to a side of the screen, and each has a function key that opens and closes it there. A panel is an element of the page, or one that the app draws: then the
// page only has a frame with a hole for it, and `docks` says where that is.
const KEPT = "lohko:tabs", SIDES = ["left", "right"], LEAST = 90;
// Keep one group when a phone turns sideways, including the tab one is writing in.
const compact = () => innerWidth < 760 || matchMedia("(pointer: coarse) and (max-width: 900px)").matches;

// The layout: { left: [{ wide, groups: [{ tabs, now, part }] }], right: ... }, with the column at the
// edge of the screen first. `now` is the tab that is open, or null if the group is only its row of
// tabs, and `part` its share of the height. Tabs of panels that aren't there now keep their places.
const WIDE = { left: 540, right: 340 };

export const fresh = () => ({ left: [], right: [] });
/** The groups of a side, or of both. */
export const groups_of = (layout, side) => (side ? [side] : SIDES).flatMap((one) => layout[one].flatMap((column) => column.groups));

/** All tabs as they stand on the screen, from left to right and down: Alt with a number is for the first nine. On the
    right the column at the edge of the screen comes first in the layout. */
export const in_order = (layout) => [...layout.left, ...layout.right.toReversed()].flatMap((column) => column.groups.flatMap((g) => g.tabs));

/** A layout from storage, without what doesn't fit. Before, each side was only one column. */
export function checked(kept) {
  const all = fresh(), seen = new Set();
  for (const side of SIDES) for (const own of [kept?.[side] ?? []].flat()) {
    const column = { wide: own?.wide >= 200 && own.wide <= 2000 ? own.wide : WIDE[side], groups: [] };
    for (const group of Array.isArray(own?.groups) ? own.groups : []) {
      const tabs = (Array.isArray(group?.tabs) ? group.tabs : []).filter((id) => typeof id === "string" && !seen.has(id) && seen.add(id));
      if (tabs.length) column.groups.push({ tabs, now: tabs.includes(group.now) ? group.now : null, part: group.part > 0 && group.part < 100 ? group.part : 1 });
    }
    if (column.groups.length) all[side].push(column);
  }
  return all;
}

export function group_of(layout, id) {
  for (const side of SIDES) for (const column of layout[side]) for (const group of column.groups) if (group.tabs.includes(id)) return { side, column, group };
}

/** Puts a new panel to the others of its side, unless it had a place already. If `next` is there, it
    comes before that, and is open instead of it. One that is `apart` has a group of its own. */
export function place(layout, id, side, next, apart = false) {
  if (group_of(layout, id)) return;
  const groups = groups_of(layout, side), other = groups.find((g) => g.tabs.includes(next));
  if (other) {
    other.tabs.splice(other.tabs.indexOf(next), 0, id);
    if (other.now === next) other.now = id;
  } else if (groups.length && !apart) groups[0].tabs.push(id);
  else {
    if (!layout[side].length) layout[side].push({ wide: WIDE[side], groups: [] });
    layout[side][0].groups.push({ tabs: [id], now: apart ? null : id, part: 1 });
  }
}

/** Moves a tab. `to` is { side, group, how }: `in` a group, before the tab `before` if there is one,
    `above` or `below` it, or in a new column to the `left` or `right` of it. Without a group it goes
    to the foot of `column`, or into a new one: at the edge of the screen if `edge`, or before all others. */
export function move(layout, id, { side, group, how = "below", before, column, edge }) {
  const from = group_of(layout, id);
  const beside = (how === "left" || how === "right") && from?.column.groups.length > 1;
  if (!from || (group === from.group && (before === id || (group.tabs.length === 1 && !beside)))) return;
  from.group.tabs = from.group.tabs.filter((other) => other !== id);
  if (from.group.now === id) from.group.now = from.group.tabs[0] ?? null;
  const columns = layout[side], alone = { tabs: [id], now: id, part: 1 };
  const other = group && columns.find((c) => c.groups.includes(group));
  if (group && how === "in") {
    const at = before ? group.tabs.indexOf(before) : -1;
    group.tabs.splice(at < 0 ? group.tabs.length : at, 0, id);
    group.now = id;
  } else if (group && (how === "left" || how === "right")) {
    // Columns are counted from the edge, so that on the right they go the other way.
    columns.splice(columns.indexOf(other) + (how === side ? 0 : 1), 0, { wide: Math.min(other.wide, WIDE.right), groups: [alone] });
  } else if (group) other.groups.splice(other.groups.indexOf(group) + (how === "below" ? 1 : 0), 0, alone);
  else if (column) column.groups.push(alone);
  else columns.splice(edge ? 0 : columns.length, 0, { wide: columns.length ? WIDE.right : WIDE[side], groups: [alone] });
  for (const one of SIDES) {
    for (const c of layout[one]) c.groups = c.groups.filter((g) => g.tabs.length);
    layout[one] = layout[one].filter((c) => c.groups.length);
  }
}

/** Gives each panel its function key: the one that it asks for with `number`, or else the first that is
    free. F5, F11 and F12 are the browser's own, and F1 to F4 the page's. */
export function numbered(panels) {
  const used = new Set(), late = [];
  for (const panel of panels) {
    const { number } = panel;
    if (number >= 1 && number <= 12 && !used.has(number)) used.add(panel.f = number);
    else late.push(panel);
  }
  for (const panel of late) {
    panel.f = [6, 7, 8, 9, 10].find((n) => !used.has(n));
    if (panel.f) used.add(panel.f);
  }
}

/** The one key that a tab and the bar both show: its own, or Alt with its place, or its function key. */
export const shown_key = ({ key, f }, at = 0) => key ?? (at ? `Alt ${at}` : f ? `F${f}` : "");

const STYLE = `
#tabs { position: fixed; inset: 0; z-index: 42; pointer-events: none; color: #e2dfd4; font: 14px/1.35 system-ui, sans-serif; text-align: left; }
#tabs[hidden], #tabs [hidden] { display: none !important; }
#tabs, #tabs * { box-sizing: border-box; }
#tabs .side { position: absolute; top: calc(var(--under, 52px) + 12px); bottom: var(--below-panels, 12px); display: flex; gap: 10px; }
#tabs .left { left: 12px; } #tabs .right { right: 12px; flex-direction: row-reverse; }
#tabs .column { position: relative; flex: none; display: flex; flex-direction: column; gap: 8px; max-width: calc(100vw - 24px); }
#tabs .group { display: flex; flex-direction: column; min-height: 0; border-radius: 14px; overflow: hidden; box-shadow: 0 0 0 1px #3c4b45; }
#tabs .row-of-tabs { display: flex; flex: none; gap: 2px; padding: 4px; background: #16211e; pointer-events: auto; overflow-x: auto; scrollbar-width: none; }
#tabs [role=tab] { all: unset; box-sizing: border-box; flex: none; padding: 7px 12px; border-radius: 10px; cursor: pointer; font-weight: 600; color: #b3b9ae; white-space: nowrap; touch-action: none; user-select: none; }
#tabs [role=tab][data-f]::after { content: attr(data-f); margin-left: 7px; font-size: 11px; font-weight: 500; opacity: .6; }
#tabs [role=tab]:hover { background: #35483f; } #tabs [role=tab][aria-selected=true] { background: #3c4b45; color: #fff; }
#tabs [role=tab]:focus-visible { outline: 3px solid #ffb347; outline-offset: -3px; } #tabs [role=tab].taken { opacity: .4; }
#tabs .body { flex: 1; min-height: 0; overflow: auto; } #tabs .body.own { background: #16211ef2; pointer-events: auto; padding: 12px; }
#tabs .wider, #tabs .higher { position: absolute; pointer-events: auto; touch-action: none; }
#tabs .wider { top: 0; bottom: 0; width: 10px; cursor: ew-resize; } #tabs .left .wider { right: -10px; } #tabs .right .wider { left: -10px; }
#tabs .higher { position: relative; flex: none; height: 8px; margin: -8px 0; cursor: ns-resize; }
body:has(> #tabs:not([hidden], .playing)) > #chat { display: none; }
#tabs .mark { position: fixed; z-index: 3; border-radius: 10px; background: #a4d64a55; box-shadow: inset 0 0 0 2px #a4d64a; }
#tabs .goal { position: fixed; z-index: 2; border-radius: 10px; background: #0f1816aa; box-shadow: inset 0 0 0 1px #a4d64a99; }
#tabs .ghost { position: fixed; z-index: 4; padding: 7px 12px; border-radius: 10px; background: #3c4b45; color: #fff; font-weight: 600; box-shadow: 0 4px 14px #0008; }
#tabs.compact [role=tab] { touch-action: pan-x; }
#tabs .row-of-tabs, #tabs .body { overscroll-behavior: contain; }
#tabs .body.own:focus-within { max-height: var(--visible, none); }
body:has(> #tabs:not([hidden], .playing)) > #trip { visibility: hidden; }
@media (pointer: coarse) {
  #tabs [role=tab], #tabs .map-tab .act { min-width: 44px; min-height: 44px; }
  @media (max-height: 450px) {
    #tabs .side { top: calc(var(--under, 52px) + 6px); bottom: var(--below-panels, 4px); }
    #tabs .row-of-tabs { padding-block: 0; }
  }
}
`;

/** Panels are used, with a free mouse, or they stay beside a game that is played: `play` and `use` go
    from one to the other, and `plays` hears which it is. `counts` says if Alt and a number is for tabs here. Tabs without an open panel, and panels that
    `leaves`, are away in the game. A panel with `mouse` is only ever beside the game, which has the
    mouse "held", or "free" for what is done in the world with it.
    `free` lets the mouse go and gives true if the game had it, and `back` gives it back. `moved` is
    called when the panels of the app have other places, and `drawn` when others may be open or there. `turned(node, open)` tells the app that the
    tab of one of its panels was opened or closed. */
export function tabs({ free, back, moved, turned, plays, drawn: tells, counts = () => true }) {
  const make = (tag, more = {}) => Object.assign(document.createElement(tag), more);
  let layout = fresh(), shown = false, playing = false, had = false, alone = null, box, mark, narrow = compact(), single, queued = 0;
  try { layout = checked(JSON.parse(localStorage.getItem(KEPT))); } catch {}
  const keep = () => { try { localStorage.setItem(KEPT, JSON.stringify(layout)); } catch {} };
  // By id: { id, title, element or node, shown (by the app), asked (of the app), changed, focus }.
  const all = new Map(), bodies = new Map();
  /** On a small screen all tabs are in one group, and nobody's layout is changed by that. */
  const now = () => {
    if (!narrow) return layout;
    const groups = groups_of(layout);
    single ??= { tabs: [], now: groups.find((g) => all.has(g.now))?.now ?? null, part: 1 };
    single.tabs = groups.flatMap((g) => g.tabs);
    return { left: [{ wide: innerWidth - 24, groups: [single] }], right: [] };
  };
  /** With `alone`, a set, only the groups are there that have one of these tabs. */
  const has_any = (group) => group.tabs.some((id) => all.has(id));
  const is_there = (group) => !alone || group.tabs.some((id) => alone.has(id));
  const stays = (id) => !playing || (all.has(id) && !all.get(id).leaves);
  function is_on(id) {
    const group = shown && all.has(id) && group_of(now(), id)?.group;
    return !!group && group.now === id && is_there(group) && stays(id);
  }

  function build() {
    if (box) return;
    document.head.append(make("style", { textContent: STYLE }));
    box = make("div", { id: "tabs", hidden: true });
    box.setAttribute("role", "region");
    box.ariaLabel = "Panels";
    mark = make("div", { className: "mark", hidden: true });
    document.body.append(box);
    // The phone keyboard can shrink only the visual viewport. Keep the
    // focused field in the scrollable panel above it, without moving the game.
    function aboveKeyboard() {
      const field = document.activeElement;
      const body = field?.closest("#tabs .body.own");
      if (!body || !field.matches("input, textarea, select")) return;
      const view = window.visualViewport;
      const bottom = view.offsetTop + view.height;
      if (bottom < innerHeight && view.scale === 1) {
        body.style.setProperty("--visible", `${Math.max(48, bottom - body.getBoundingClientRect().top - 4)}px`);
        field.scrollIntoView({ block: "nearest", inline: "nearest" });
      } else body.style.removeProperty("--visible");
    }
    if (window.visualViewport) {
      visualViewport.addEventListener("resize", aboveKeyboard);
      visualViewport.addEventListener("scroll", aboveKeyboard);
      box.addEventListener("focusin", aboveKeyboard);
      box.addEventListener("focusout", (e) => e.target.closest(".body")?.style.removeProperty("--visible"));
    }
    // What is done in here is not for the game. Some keys are for all of the page: those of tabs too.
    for (const event of ["keydown", "keyup", "pointerdown", "mousedown", "wheel"]) box.addEventListener(event, (e) => {
      if (event === "keydown" && e.key === "Escape") { e.preventDefault(); show(false); }
      e.stopPropagation();
    });
    addEventListener("resize", () => {
      if (narrow !== compact()) { narrow = !narrow; single = undefined; }
      if (shown) draw();
    });
  }

  /** The groups of a column that can be seen now. */
  const seen = (column) => column.groups.filter((g) => is_there(g) && has_any(g) && (!playing || is_on(g.now)));
  /** By how much columns are narrower here than they were made, so that all fit. */
  function squeeze(view) {
    const columns = SIDES.flatMap((side) => view[side]).filter((c) => seen(c).length);
    return Math.min(1, (innerWidth - 24 - 10 * columns.length) / columns.reduce((sum, c) => sum + c.wide, 1));
  }

  /** Tells everyone whose tab is open now, once. */
  function settle() {
    clearTimeout(queued);
    queued = 0;
    let points = false;
    // Those that close come first, as an app may have only one open at a time.
    const order = [...all.values()].map((panel) => [panel, is_on(panel.id)]).sort(([, a], [, b]) => a - b);
    for (const [panel, on] of order) {
      if (panel.node !== undefined) {
        // The app decides whether it is there. It is asked once for each change.
        if (on !== panel.on && on !== (panel.asked ?? panel.shown)) ask(panel, on);
      } else if (on !== !!panel.on) panel.changed?.(on);
      points ||= on && !panel.on && panel.mouse === "free";
      panel.on = on;
    }
    moved();
    if (points) play();
    tells?.();
  }

  /** From a server the answer takes a while. What the app says until then is from before it knew, so
      nothing follows that, unless no other answer comes. */
  function ask(panel, on) {
    panel.asked = on;
    panel.other = false;
    clearTimeout(panel.late);
    panel.late = setTimeout(() => {
      panel.asked = undefined;
      if (panel.other && all.get(panel.id) === panel && panel.shown !== !!panel.on) turn(panel.id, panel.shown);
    }, 3000);
    turned(panel.node, on);
  }

  function draw() {
    if (!box) return;
    box.hidden = !shown;
    box.classList.toggle("playing", playing);
    box.classList.toggle("compact", narrow);
    const view = now(), focused = box.contains(document.activeElement) && document.activeElement.dataset.id;
    // Elements of panels keep what they have, so they are taken out before the rest is made anew.
    // That loses how far their parts are scrolled and what one writes in, so these are put back.
    const scrolls = [...bodies].map(([id, body]) => [id, body.scrollTop]), inside = document.activeElement;
    const inner = [...bodies.values()].flatMap((body) => [...body.querySelectorAll("*")]).filter((e) => e.scrollTop).map((e) => [e, e.scrollTop]);
    bodies.clear();
    const part = squeeze(view);
    box.replaceChildren(mark, ...SIDES.map((side) => {
      const whole = make("div", { className: `side ${side}` });
      for (const one of view[side]) {
        const there = seen(one), column = make("div", { className: "column" });
        if (!there.length) continue;
        column.column = one;
        column.side = side;
        column.style.width = `${one.wide * part}px`;
        there.forEach((group, i) => {
          const above = there[i - 1];
          if (above && all.has(above.now) && all.has(group.now)) column.append(divider(above, group));
          column.append(drawn(side, group));
        });
        if (there.some((g) => all.has(g.now)) && !narrow) column.append(edge(side, one, column));
        whole.append(column);
      }
      return whole;
    }));
    // A tab opened from the bar may be beyond the end of the visible row.
    if (shown) for (const tab of box.querySelectorAll('[role=tab][aria-selected=true]')) {
      tab.scrollIntoView({ block: "nearest", inline: "nearest" });
    }
    for (const [id, top] of scrolls) if (bodies.has(id)) bodies.get(id).scrollTop = top;
    for (const [element, top] of inner) element.scrollTop = top;
    const left = shown && box.querySelector(".left");
    document.body.style.setProperty("--beside", left?.firstChild && !narrow ? `${left.offsetWidth + 12}px` : "0px");
    if (focused) box.querySelector(`[data-id="${CSS.escape(focused)}"]`)?.focus();
    else if (inside !== document.activeElement && box.contains(inside)) inside.focus({ preventScroll: true });
    settle();
  }

  /** The number of a tab, with Alt, or 0. */
  const place_of = (id) => {
    const at = counts() ? in_order(layout).filter((one) => all.has(one)).indexOf(id) + 1 : 0;
    return at <= 9 ? at : 0;
  };
  const keys_of = ({ id, title, f, key }) => {
    const at = place_of(id), keys = [at && `Alt+${at}`, key, f && `F${f}`].filter(Boolean).join(", ");
    return keys ? `${title} (${keys})` : title;
  };

  function drawn(side, group) {
    const element = make("div", { className: "group" }), head = make("div", { className: "row-of-tabs" });
    element.group = group;
    element.side = side;
    head.setAttribute("role", "tablist");
    const open = all.get(group.now);
    element.style.flex = open ? `${group.part} 1 0` : "none";
    if (open?.high) element.style.maxHeight = `${open.high + 45}px`;
    for (const id of group.tabs) {
      const panel = all.get(id);
      if (!panel) continue;
      const tab = make("button", { type: "button", textContent: panel.title, title: keys_of(panel) });
      tab.setAttribute("role", "tab");
      tab.dataset.id = id;
      tab.ariaLabel = panel.title;
      const at = place_of(id), keys = [at && `Alt+${at}`, panel.f && `F${panel.f}`].filter(Boolean);
      if (keys.length) tab.ariaKeyShortcuts = keys.join(" ");
      if (shown_key(panel, at) && !narrow) tab.dataset.f = shown_key(panel, at);
      tab.ariaSelected = group.now === id;
      tab.tabIndex = group.now === id || (!open && id === group.tabs.find((t) => all.has(t))) ? 0 : -1;
      drags(tab, id, group);
      tab.onkeydown = (e) => by_key(e, id);
      head.append(tab);
    }
    element.append(head);
    if (open) {
      const body = make("div", { className: open.element ? "body own" : "body" });
      body.setAttribute("role", "tabpanel");
      body.ariaLabel = open.title;
      if (open.element) body.append(open.element);
      bodies.set(open.id, body);
      element.append(body);
    }
    return element;
  }

  /** Closes the tab that is open in this group. With nothing else there, all is away. */
  function closes(id, group) {
    group.now = null;
    for (const other of alone ? group.tabs : []) alone.delete(other);
    keep();
    if (alone?.size === 0 || (playing && ![...all.keys()].some(is_on))) return show(false);
    draw();
    // Only what is beside the game is left.
    if (alone && [...all.values()].every((p) => p.mouse || !is_on(p.id))) play();
  }

  /** Opens a tab, or closes it if it was open. */
  function press(id) {
    const { group } = group_of(now(), id);
    if (group.now === id) return closes(id, group);
    group.now = id;
    alone?.add(id);
    keep();
    draw();
  }

  /** Arrows go to other tabs. With Alt they move the tab. */
  function by_key(e, id) {
    const way = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -1, ArrowDown: 1 }[e.key];
    if (e.key === "Enter" || e.key === " ") { e.preventDefault(); return press(id); }
    if (!way) return;
    e.preventDefault();
    const { side, column, group } = group_of(now(), id), flat = e.key === "ArrowLeft" || e.key === "ArrowRight";
    if (e.altKey && !narrow) {
      const { groups } = column;
      if (flat) {
        // Out of a group into a column of its own, and from that into the next one.
        const at = layout[side].indexOf(column), step = (way < 0) === (side === "left") ? -1 : 1, next = layout[side][at + step];
        if (group.tabs.length > 1 || groups.length > 1) move(layout, id, { side, group, how: way < 0 ? "left" : "right" });
        else if (next) move(layout, id, { side, group: next.groups[0], how: "in" });
        else if (step > 0) { const to = side === "left" ? "right" : "left"; move(layout, id, { side: to }); }
      } else if (group.tabs.length > 1) move(layout, id, { side, group, how: way < 0 ? "above" : "below" });
      else { const next = groups[groups.indexOf(group) + way]; if (next) move(layout, id, { side, group: next, how: "in" }); }
      keep();
      return draw();
    }
    const tabs = [...box.querySelectorAll("[role=tab]")], next = tabs[tabs.findIndex((t) => t.dataset.id === id) + way];
    next?.focus();
  }

  /** Where a tab would go if it were dropped here, and the rectangle that shows it. */
  function aim(x, y, id) {
    const inside = (r) => x >= r.left && x < r.right && y >= r.top && y < r.bottom;
    for (const element of box.querySelectorAll(".group")) {
      const rect = element.getBoundingClientRect(), { group, side } = element;
      if (!inside(rect)) continue;
      const head = element.firstChild.getBoundingClientRect();
      if (inside(head)) {
        const tabs = [...element.querySelectorAll("[role=tab]")].map((t) => [t.dataset.id, t.getBoundingClientRect()]);
        const next = tabs.find(([, r]) => x < r.left + r.width / 2), last = tabs.at(-1)[1];
        return { to: { side, group, how: "in", before: next?.[0] }, rect: [(next ? next[1].left : last.right) - 2, head.top, 5, head.height] };
      }
      if (group.tabs.length === 1 && group.tabs[0] === id) return;
      // The nearest of its four sides, or in the middle the group itself.
      const [dx, dy] = [(x - rect.left) / rect.width, (y - rect.top) / rect.height];
      const [far, how] = [[dx, "left"], [1 - dx, "right"], [dy, "above"], [1 - dy, "below"]].sort(([a], [b]) => a - b)[0];
      if (far > 0.28) return { to: { side, group, how: "in" }, rect: [rect.left, rect.top, rect.width, rect.height] };
      const flat = how === "left" || how === "right", [w, h] = flat ? [rect.width / 2, rect.height] : [rect.width, rect.height / 2];
      return { to: { side, group, how }, rect: [how === "right" ? rect.left + w : rect.left, how === "below" ? rect.top + h : rect.top, w, h] };
    }
    for (const element of box.querySelectorAll(".column")) {
      const rect = element.getBoundingClientRect(), last = [...element.querySelectorAll(".group")].at(-1).getBoundingClientRect();
      if (x < rect.left || x >= rect.right || y < last.bottom) continue;
      const top = Math.min(last.bottom + 8, innerHeight - 60);
      return { to: { side: element.side, column: element.column }, rect: [rect.left, top, rect.width, innerHeight - 12 - top] };
    }
    return goals().find(({ rect: [left, top, width, height] }) => inside({ left, top, right: left + width, bottom: top + height }));
  }

  /** New columns: at the edges of the screen, and beside the columns that are there. */
  function goals() {
    const high = innerHeight - 76;
    return SIDES.flatMap((side) => {
      const own = box.querySelector(`.${side}`).getBoundingClientRect(), left = side === "left", there = own.width > 0;
      const inner = there ? (left ? own.right + 4 : own.left - 68) : left ? 4 : innerWidth - 68;
      const all = [{ to: { side }, rect: [inner, 64, 64, high] }];
      if (there) all.push({ to: { side, edge: true }, rect: [left ? 0 : innerWidth - 11, 64, 11, high] });
      return all;
    });
  }

  function drags(tab, id) {
    let from, target, ghost, hints = [];
    const drop = () => {
      from = target = undefined;
      mark.hidden = true;
      tab.classList.remove("taken");
      for (const element of [ghost, ...hints]) element?.remove();
      hints = [];
    };
    const at = (element, rect) => ["left", "top", "width", "height"].forEach((name, i) => { element.style[name] = `${rect[i]}px`; });
    tab.onpointerdown = (e) => { if (e.button === 0) { from = [e.clientX, e.clientY]; tab.setPointerCapture(e.pointerId); } };
    tab.onpointermove = (e) => {
      if (!from || narrow) return;
      if (!tab.classList.contains("taken") && Math.hypot(e.clientX - from[0], e.clientY - from[1]) < 8) return;
      if (!tab.classList.contains("taken")) {
        tab.classList.add("taken");
        ghost = make("div", { className: "ghost", textContent: all.get(id).title });
        hints = goals().map(({ rect }) => { const hint = make("div", { className: "goal" }); at(hint, rect); return hint; });
        box.append(...hints, ghost);
      }
      ghost.style.left = `${e.clientX + 12}px`;
      ghost.style.top = `${e.clientY + 12}px`;
      target = aim(e.clientX, e.clientY, id);
      mark.hidden = !target;
      if (target) at(mark, target.rect);
    };
    tab.onpointerup = () => {
      if (!from) return;
      const taken = tab.classList.contains("taken"), to = target?.to;
      drop();
      if (!taken) return press(id);
      if (!to) return;
      move(layout, id, to);
      alone = null;
      keep();
      draw();
    };
    tab.onpointercancel = drop;
    // A screen reader presses without a pointer.
    tab.onclick = (e) => { if (e.detail === 0) press(id); };
  }

  /** Something that is dragged to change a size. `begin` gives what a move by so much does. */
  function grip(className, begin) {
    const element = make("div", { className });
    element.onpointerdown = (e) => {
      const change = begin(), [x, y] = [e.clientX, e.clientY];
      e.preventDefault();
      element.setPointerCapture(e.pointerId);
      element.onpointermove = (e) => { change(e.clientX - x, e.clientY - y); settle(); };
      element.onpointerup = element.onpointercancel = () => { element.onpointermove = null; keep(); };
    };
    return element;
  }
  const edge = (side, own, column) => grip("wider", () => {
    const { wide } = own, part = squeeze(layout);
    const others = SIDES.flatMap((one) => layout[one]).filter((c) => c !== own && seen(c).length).reduce((sum, c) => sum + c.wide + 10, 0);
    return (dx) => {
      const most = Math.max(240, innerWidth - 34 - others);
      own.wide = Math.min(most, Math.max(240, wide + (side === "left" ? dx : -dx) / part));
      column.style.width = `${own.wide * squeeze(layout)}px`;
    };
  });
  const divider = (above, below) => {
    const element = grip("higher", () => {
      const [a, b] = [element.previousSibling, element.nextSibling], [high, low] = [a, b].map((g) => g.getBoundingClientRect().height);
      const sum = above.part + below.part;
      return (_, dy) => {
        const now = Math.min(high + low - LEAST, Math.max(LEAST, high + dy));
        above.part = sum * now / (high + low);
        below.part = sum - above.part;
        a.style.flexGrow = above.part;
        b.style.flexGrow = below.part;
      };
    });
    return element;
  };

  /** What is only open while the world is worked on with it isn't opened again by all of them. */
  function rested() {
    for (const group of groups_of(now())) {
      const panel = all.get(group.now);
      if (panel?.mouse === "free" && !panel.shown) group.now = null;
    }
  }
  /** Shows all panels, or none but those that are beside the game. With `beside`, people go on playing. */
  function show(yes, beside = false) {
    if (shown === yes || (yes && !all.size)) return;
    build();
    const stay = yes ? [] : [...all.values()].filter((p) => p.mouse === "held" && is_on(p.id)).map((p) => p.id);
    if (stay.length) {
      alone = new Set(stay);
      return playing ? draw() : play();
    }
    shown = yes;
    if (yes && !beside) { if (!alone) rested(); had = free(); }
    else if (yes) { playing = true; plays?.(true); }
    else { alone = null; if (playing) { playing = false; plays?.(false); } if (box.contains(document.activeElement)) document.activeElement.blur(); }
    draw();
    if (!yes) { back(had); had = false; }
  }

  /** To the game, with what is open still there. Without anything open, all of it is away. */
  function play() {
    if (!shown || playing) return;
    playing = true;
    if (![...all.keys()].some(is_on)) { playing = false; return show(false); }
    if (box.contains(document.activeElement)) document.activeElement.blur();
    draw();
    plays?.(true);
    back(had);
    had = false;
  }

  /** And back to the panels, all of them if `whole`. */
  function use(whole = false) {
    if (!shown || !playing) return;
    playing = false;
    if (whole) { alone = null; rested(); }
    had = free();
    draw();
    plays?.(false);
  }

  /** All tabs are there, whatever was open, or nothing is if they were. */
  function everything() {
    if (!shown) return show(true);
    if (playing) return use(true);
    if (!alone) return show(false);
    alone = null;
    rested();
    draw();
  }

  /** Opens or closes one tab. If nothing was open, only its group is there, until it closes. */
  function turn(id, yes, focus = false) {
    if (!all.has(id)) return;
    build();
    const { group } = group_of(now(), id);
    if (yes) {
      const was = shown;
      const beside = !!all.get(id).mouse;
      if (!beside) use();
      if (group.now !== id) { group.now = id; keep(); }
      if (!was) { alone = new Set([id]); show(true, beside); } else { alone?.add(id); draw(); }
      if (focus) all.get(id).focus?.();
    } else if (is_on(id)) {
      closes(id, group);
    }
  }

  return {
    get shown() { return shown; },
    /** Are they only beside a game that is played? */
    get playing() { return playing; },
    /** Is all that is open only ever beside the game? */
    get mere() { return ![...all.values()].some((p) => p.on && !p.mouse); },
    /** Is the mouse free for the world, because of a panel? */
    get points() { return playing && [...all.values()].some((p) => p.on && p.mouse === "free"); },
    /** Whose tab opens and closes with this action. */
    of_key(key) { return [...all.values()].find((p) => p.node !== undefined && p.action === key)?.id; },
    /** Whose tab opens and closes with this function key. */
    of_number(f) { return [...all.values()].find((p) => p.f === f)?.id; },
    /** Whose tab opens and closes with Alt and this number. */
    of_place(n) { return in_order(layout).filter((id) => all.has(id))[n - 1]; },
    is_on, show, turn, play, use, everything,
    /** Are all tabs there to choose from, with a free mouse? */
    get whole() { return shown && !playing && !alone; },
    /** All panels, as { id, title, key, on }, those of the left side first. `key` is the one that its tab shows. */
    get all() {
      return groups_of(layout).flatMap((g) => g.tabs).filter((id) => all.has(id)).map((id) => {
        const panel = all.get(id);
        return { id, title: panel.title, key: shown_key(panel, place_of(id)), on: is_on(id) };
      });
    },
    /** An element of the page as a panel. `changed(open)` hears when it can be seen or no longer.
        `side` is where it is until someone drags it, and `next` the panel that it is before. */
    add(panel) {
      if (all.has(panel.id)) return;
      all.set(panel.id, panel);
      place(layout, panel.id, panel.side ?? "right", panel.next);
      numbered([...all.values()]);
      if (shown) draw();
    },
    remove(id) {
      const panel = all.get(id);
      if (!panel) return;
      // It is gone before it hears of it, as it may ask for that again.
      all.delete(id);
      if (alone?.delete(id) && !alone.size) show(false);
      if (panel.on) panel.changed?.(false);
      if (!all.size) show(false);
      if (shown) draw();
    },
    /** What panels the app has now: [{ node, title, shown }]. If it opens or closes one itself, the tab follows. */
    app(panels) {
      let changed = false;
      const ids = new Set(), opened = [], closed = [];
      for (const { node, title, shown: is, key: action, letter: key, leaves, mouse, side, high, number, element } of panels) {
        let id = `app:${title}`;
        while (ids.has(id)) id += "'";
        ids.add(id);
        const old = all.get(id);
        if (old?.node === node) {
          if (old.shown === is) continue;
          old.shown = is;
          if (old.asked !== undefined) {
            old.other = is !== old.asked;
            if (!old.other) { old.asked = undefined; clearTimeout(old.late); }
          } else if (is !== !!old.on) (is ? opened : closed).push(id);
          continue;
        }
        all.set(id, { id, title, node, shown: is, on: false, action, key, leaves, mouse, high, number, element });
        place(layout, id, side === "right" ? "right" : "left", undefined, mouse === "held");
        changed = true;
        if (is) opened.push(id);
      }
      let went = false;
      for (const [id, panel] of all) if (panel.node !== undefined && !ids.has(id)) { all.delete(id); alone?.delete(id); changed = went = true; }
      if (changed) numbered([...all.values()]);
      // Where only those of the app were open, nothing is any more, or the next app would begin with them.
      if (!all.size || (went && ![...all.keys()].some(is_on))) show(false);
      if (changed && shown) draw();
      // What opens comes first, so that the mouse stays free when it is one instead of another.
      for (const id of opened) turn(id, true);
      for (const id of closed) turn(id, false);
      if (changed) moved();
    },
    /** For each panel of the app its node, and where it is on the page, or null if it isn't seen. */
    docks() {
      return [...all.values()].filter((p) => p.node !== undefined).map((p) => {
        // What the page shows itself is not drawn by the app.
        const rect = is_on(p.id) && !p.element ? bodies.get(p.id)?.getBoundingClientRect() : undefined;
        return [p.node, rect?.width && rect.height ? [rect.left, rect.top, rect.width, rect.height] : null];
      });
    },
    /** Something else of the page has pushed them to another place. */
    pushed() { if (shown) moved(); },
    get has_app() { return [...all.values()].some((p) => p.node !== undefined); },
    /** Is a panel of the app open that has the mouse? */
    get app_on() { return [...all.values()].some((p) => p.node !== undefined && p.on && !p.mouse); },
    /** The first open tab gets the focus. */
    focus() { box?.querySelector("[role=tab][tabindex='0']")?.focus(); },
  };
}
