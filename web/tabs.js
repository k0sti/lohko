// Panels in tabs, over a game. They stand in a column on the left and one on the right, and each
// column has groups of tabs above each other. A tab can be dragged to another group, above or below
// one, or to the other side. A panel is an element of the page, or one that the app draws: then the
// page only has a frame with a hole for it, and `docks` says where that is.
const KEPT = "lohko:tabs", SIDES = ["left", "right"], NARROW = 760, LEAST = 90;

// The layout: { left: { wide, groups: [{ tabs, now, part }] }, right: ... }. `now` is the tab that is
// open, or null if the group is only its row of tabs, and `part` its share of the height. Tabs of
// panels that aren't there now keep their places.

export const fresh = () => ({ left: { wide: 540, groups: [] }, right: { wide: 340, groups: [] } });

/** A layout from storage, without what doesn't fit. */
export function checked(kept) {
  const all = fresh(), seen = new Set();
  for (const side of SIDES) {
    const own = kept?.[side];
    if (own?.wide >= 200 && own.wide <= 2000) all[side].wide = own.wide;
    for (const group of Array.isArray(own?.groups) ? own.groups : []) {
      const tabs = (Array.isArray(group?.tabs) ? group.tabs : []).filter((id) => typeof id === "string" && !seen.has(id) && seen.add(id));
      if (tabs.length) all[side].groups.push({ tabs, now: tabs.includes(group.now) ? group.now : null, part: group.part > 0 && group.part < 100 ? group.part : 1 });
    }
  }
  return all;
}

export function group_of(layout, id) {
  for (const side of SIDES) for (const group of layout[side].groups) if (group.tabs.includes(id)) return { side, group };
}

/** Puts a new panel to the others of its side, unless it had a place already. If `next` is there, it
    comes before that, and is open instead of it. One that is `apart` has a group of its own. */
export function place(layout, id, side, next, apart = false) {
  if (group_of(layout, id)) return;
  const { groups } = layout[side], other = groups.find((g) => g.tabs.includes(next));
  if (other) {
    other.tabs.splice(other.tabs.indexOf(next), 0, id);
    if (other.now === next) other.now = id;
  } else if (groups.length && !apart) groups[0].tabs.push(id);
  else groups.push({ tabs: [id], now: apart ? null : id, part: 1 });
}

/** Moves a tab. `to` is { side, group, how }: `in` a group, before the tab `before` if there is one,
    `above` or `below` it, or without a group at the foot of that side. */
export function move(layout, id, { side, group, how = "below", before }) {
  const from = group_of(layout, id);
  if (!from || (group === from.group && (before === id || (how !== "in" && group.tabs.length === 1)))) return;
  from.group.tabs = from.group.tabs.filter((other) => other !== id);
  if (from.group.now === id) from.group.now = from.group.tabs[0] ?? null;
  const { groups } = layout[side];
  if (group && how === "in") {
    const at = before ? group.tabs.indexOf(before) : -1;
    group.tabs.splice(at < 0 ? group.tabs.length : at, 0, id);
    group.now = id;
  } else {
    const at = group ? groups.indexOf(group) + (how === "below" ? 1 : 0) : groups.length;
    groups.splice(at, 0, { tabs: [id], now: id, part: 1 });
  }
  for (const one of SIDES) layout[one].groups = layout[one].groups.filter((g) => g.tabs.length);
}

const STYLE = `
#tabs { position: fixed; inset: 0; z-index: 42; pointer-events: none; color: #e2dfd4; font: 14px/1.35 system-ui, sans-serif; text-align: left; }
#tabs[hidden], #tabs [hidden] { display: none !important; }
#tabs, #tabs * { box-sizing: border-box; }
#tabs .side { position: absolute; top: 64px; bottom: 12px; display: flex; flex-direction: column; gap: 8px; max-width: calc(100vw - 24px); }
#tabs .left { left: 12px; } #tabs .right { right: 12px; }
#tabs .group { display: flex; flex-direction: column; min-height: 0; border-radius: 14px; overflow: hidden; box-shadow: 0 0 0 1px #3c4b45; }
#tabs .row-of-tabs { display: flex; flex: none; gap: 2px; padding: 4px; background: #16211e; pointer-events: auto; overflow-x: auto; scrollbar-width: none; }
#tabs [role=tab] { all: unset; box-sizing: border-box; flex: none; padding: 7px 12px; border-radius: 10px; cursor: pointer; font-weight: 600; color: #b3b9ae; white-space: nowrap; touch-action: none; user-select: none; }
#tabs [role=tab]:hover { background: #35483f; } #tabs [role=tab][aria-selected=true] { background: #3c4b45; color: #fff; }
#tabs [role=tab]:focus-visible { outline: 3px solid #ffb347; outline-offset: -3px; } #tabs [role=tab].taken { opacity: .4; }
#tabs .body { flex: 1; min-height: 0; overflow: auto; } #tabs .body.own { background: #16211ef2; pointer-events: auto; padding: 12px; }
#tabs .wider, #tabs .higher { position: absolute; pointer-events: auto; touch-action: none; }
#tabs .wider { top: 0; bottom: 0; width: 10px; cursor: ew-resize; } #tabs .left .wider { right: -10px; } #tabs .right .wider { left: -10px; }
#tabs .higher { position: relative; flex: none; height: 8px; margin: -8px 0; cursor: ns-resize; }
body:has(> #tabs:not([hidden], .playing)) > #chat { display: none; }
#tabs .mark { position: fixed; z-index: 1; border-radius: 10px; background: #a4d64a55; box-shadow: inset 0 0 0 2px #a4d64a; }
`;

/** Panels are used, with a free mouse, or they stay beside a game that is played: `play` and `use` go
    from one to the other, and `plays` hears which it is. Tabs without an open panel, and panels that
    `leaves`, are away in the game. A panel with `mouse` is only ever beside the game, which has the
    mouse "held", or "free" for what is done in the world with it.
    `free` lets the mouse go and gives true if the game had it, and `back` gives it back. `moved` is
    called when the panels of the app have other places. `turned(node, open)` tells the app that the
    tab of one of its panels was opened or closed. */
export function tabs({ free, back, moved, turned, plays }) {
  const make = (tag, more = {}) => Object.assign(document.createElement(tag), more);
  let layout = fresh(), shown = false, playing = false, had = false, alone = null, box, mark, narrow = innerWidth < NARROW, single, queued = 0;
  try { layout = checked(JSON.parse(localStorage.getItem(KEPT))); } catch {}
  const keep = () => { try { localStorage.setItem(KEPT, JSON.stringify(layout)); } catch {} };
  // By id: { id, title, element or node, shown (by the app), asked (of the app), changed, focus }.
  const all = new Map(), bodies = new Map();
  /** On a small screen all tabs are in one group, and nobody's layout is changed by that. */
  const now = () => {
    if (!narrow) return layout;
    const ids = SIDES.flatMap((side) => layout[side].groups.flatMap((g) => g.tabs));
    single ??= { tabs: [], now: SIDES.flatMap((side) => layout[side].groups).find((g) => all.has(g.now))?.now ?? null, part: 1 };
    single.tabs = ids;
    return { left: { wide: innerWidth - 24, groups: [single] }, right: { wide: 0, groups: [] } };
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
    // What is done in here is not for the game. Some keys are for all of the page: those of tabs too.
    for (const event of ["keydown", "keyup", "pointerdown", "mousedown", "wheel"]) box.addEventListener(event, (e) => {
      if (event === "keydown" && e.key === "Escape") { e.preventDefault(); show(false); }
      e.stopPropagation();
    });
    addEventListener("resize", () => {
      if (narrow !== innerWidth < NARROW) { narrow = !narrow; single = undefined; }
      if (shown) draw();
    });
  }

  /** How wide a side may be here, so that both fit. */
  function room(side, view) {
    const other = view[side === "left" ? "right" : "left"], { wide } = view[side], all = innerWidth - 40;
    const both = other.groups.some((g) => is_there(g) && has_any(g));
    return both && wide + other.wide > all ? all * wide / (wide + other.wide) : all;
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
    const view = now(), focused = box.contains(document.activeElement) && document.activeElement.dataset.id;
    // Elements of panels keep what they have, so they are taken out before the rest is made anew.
    const scrolls = [...bodies].map(([id, body]) => [id, body.scrollTop]);
    bodies.clear();
    box.replaceChildren(mark, ...SIDES.map((side) => {
      const { wide, groups } = view[side], column = make("div", { className: `side ${side}` });
      column.style.width = `${Math.min(wide, room(side, view))}px`;
      const there = groups.filter((g) => is_there(g) && has_any(g) && (!playing || is_on(g.now)));
      there.forEach((group, i) => {
        const above = there[i - 1];
        if (above && all.has(above.now) && all.has(group.now)) column.append(divider(above, group));
        column.append(drawn(side, group));
      });
      if (there.some((g) => all.has(g.now)) && !narrow) column.append(edge(side, column));
      return column;
    }));
    for (const [id, top] of scrolls) if (bodies.has(id)) bodies.get(id).scrollTop = top;
    const left = shown && box.querySelector(".left .group");
    document.body.style.setProperty("--beside", left ? `${left.offsetWidth + 12}px` : "0px");
    if (focused) box.querySelector(`[data-id="${CSS.escape(focused)}"]`)?.focus();
    settle();
  }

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
      const tab = make("button", { type: "button", textContent: panel.title, title: panel.key ? `${panel.title} (${panel.key})` : panel.title });
      tab.setAttribute("role", "tab");
      tab.dataset.id = id;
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
    const { side, group } = group_of(now(), id), flat = e.key === "ArrowLeft" || e.key === "ArrowRight";
    if (e.altKey && !narrow) {
      const { groups } = layout[side];
      if (flat) move(layout, id, { side: way < 0 ? "left" : "right", group: layout[way < 0 ? "left" : "right"].groups[0], how: "in" });
      else if (group.tabs.length > 1) move(layout, id, { side, group, how: way < 0 ? "above" : "below" });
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
      const above = y < rect.top + rect.height / 2;
      return { to: { side, group, how: above ? "above" : "below" }, rect: [rect.left, above ? rect.top : rect.top + rect.height / 2, rect.width, rect.height / 2] };
    }
    const side = x < innerWidth / 4 ? "left" : x > innerWidth * 3 / 4 ? "right" : undefined;
    if (!side) return;
    const last = [...box.querySelectorAll(`.${side} .group`)].at(-1)?.getBoundingClientRect(), wide = layout[side].wide;
    const top = last ? last.bottom + 8 : 64, left = side === "left" ? 12 : innerWidth - 12 - wide;
    return { to: { side }, rect: [left, Math.min(top, innerHeight - 60), wide, Math.max(48, innerHeight - 12 - top)] };
  }

  function drags(tab, id) {
    let from, target;
    const drop = () => { from = target = undefined; mark.hidden = true; tab.classList.remove("taken"); };
    tab.onpointerdown = (e) => { if (e.button === 0) { from = [e.clientX, e.clientY]; tab.setPointerCapture(e.pointerId); } };
    tab.onpointermove = (e) => {
      if (!from || narrow) return;
      if (!tab.classList.contains("taken") && Math.hypot(e.clientX - from[0], e.clientY - from[1]) < 8) return;
      tab.classList.add("taken");
      target = aim(e.clientX, e.clientY, id);
      mark.hidden = !target;
      if (target) ["left", "top", "width", "height"].forEach((name, i) => { mark.style[name] = `${target.rect[i]}px`; });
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
  const edge = (side, column) => grip("wider", () => {
    const { wide } = layout[side], other = layout[side === "left" ? "right" : "left"];
    return (dx) => {
      const most = Math.max(240, innerWidth - 40 - (other.groups.length ? other.wide : 0));
      layout[side].wide = Math.min(most, Math.max(240, wide + (side === "left" ? dx : -dx)));
      column.style.width = `${layout[side].wide}px`;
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
    for (const { groups } of Object.values(now())) for (const group of groups) {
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
    is_on, show, turn, play, use,
    /** An element of the page as a panel. `changed(open)` hears when it can be seen or no longer.
        `side` is where it is until someone drags it, and `next` the panel that it is before. */
    add(panel) {
      if (all.has(panel.id)) return;
      all.set(panel.id, panel);
      place(layout, panel.id, panel.side ?? "right", panel.next);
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
      for (const { node, title, shown: is, key: action, letter: key, leaves, mouse, side, high } of panels) {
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
        all.set(id, { id, title, node, shown: is, on: false, action, key, leaves, mouse, high });
        place(layout, id, side === "right" ? "right" : "left", undefined, mouse === "held");
        changed = true;
        if (is) opened.push(id);
      }
      for (const [id, panel] of all) if (panel.node !== undefined && !ids.has(id)) { all.delete(id); changed = true; }
      if (!all.size) show(false);
      if (changed && shown) draw();
      // What opens comes first, so that the mouse stays free when it is one instead of another.
      for (const id of opened) turn(id, true);
      for (const id of closed) turn(id, false);
      if (changed) moved();
    },
    /** For each panel of the app its node, and where it is on the page, or null if it isn't seen. */
    docks() {
      return [...all.values()].filter((p) => p.node !== undefined).map((p) => {
        const rect = is_on(p.id) ? bodies.get(p.id)?.getBoundingClientRect() : undefined;
        return [p.node, rect?.width && rect.height ? [rect.left, rect.top, rect.width, rect.height] : null];
      });
    },
    get has_app() { return [...all.values()].some((p) => p.node !== undefined); },
    /** Is a panel of the app open that has the mouse? */
    get app_on() { return [...all.values()].some((p) => p.node !== undefined && p.on && !p.mouse); },
    /** The first open tab gets the focus. */
    focus() { box?.querySelector("[role=tab][tabindex='0']")?.focus(); },
  };
}
