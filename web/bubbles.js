// What others said last, in a bubble over their head. For whoever is out of sight it is at the side of the
// screen where they are. Bubbles are never on each other, and each is gone after a while.
// Speech is in the chat too. Short activity indicators are transient.
import { playerLabel } from "./chat.js";
const GAP = 8, TAIL = 16, MOST = 8, FADE = 500;
const STYLE = `
#bubbles { position: fixed; inset: 0; z-index: 38; pointer-events: none; overflow: hidden; font: 15px/1.35 system-ui, sans-serif; }
#bubbles svg { position: absolute; inset: 0; width: 100%; height: 100%; }
#bubbles path { fill: #f7f5ec; transition: opacity ${FADE}ms; }
#bubbles div { position: absolute; left: 0; top: 0; box-sizing: border-box; width: max-content; max-width: min(260px, 42vw); padding: 6px 11px 7px; border-radius: 14px; background: #f7f5ec; color: #1b2420; text-align: left; will-change: transform; transition: opacity ${FADE}ms; }
#bubbles b { display: block; font-size: 12px; font-weight: 700; color: #a3154f; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
#bubbles span { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 4; overflow: hidden; overflow-wrap: anywhere; }
#bubbles div.overseer { max-width: min(480px, 92vw); padding: 9px 16px 11px; font-size: 16px; text-align: center; box-shadow: 0 2px 8px #0005; }
#bubbles .overseer b { color: #155878; }
#film #bubbles { font-size: 22px; }
#film #bubbles div { max-width: 380px; }
#film #bubbles b { font-size: 17px; }
#bubbles div.activity { background: #e1f4ff; border-radius: 22px; }
#bubbles .activity b { color: #155878; }
#bubbles path.activity { fill: #e1f4ff; }
#bubbles .begun span { opacity: .7; } #bubbles .away { opacity: 0; }
`;
const clamp = (v, a, b) => Math.max(a, Math.min(v, b));

/** How long a text is there: as long as it takes to notice and read it. */
export const lasts = (text) => clamp(4500 + 60 * text.length, 5000, 13000);

/** Where on the screen someone is, from what `Picture::sees` gives: `side` is "left" or "right" for whoever is
    beside or behind what is seen, and none for whoever is before one. */
export function spot([x, y, right, up, ahead], width, height) {
  if (ahead > 0.1 && x >= 0 && x <= 1) return { x: x * width, y: clamp(y, 0, 1) * height };
  const steep = clamp(up / Math.max(Math.hypot(right, ahead), 0.01), -0.8, 0.8);
  return { side: right < 0 ? "left" : "right", x: right < 0 ? 0 : width, y: height * (0.5 - steep / 2) };
}

const meet = (a, b) => a.left < b.left + b.w + GAP && b.left < a.left + a.w + GAP && a.top < b.top + b.h + GAP && b.top < a.top + a.h + GAP;

/** Gives each bubble its `left` and `top`. They have `x` and `y`, what they point at, `w`, `h`, `side` as from
    `spot`, and `since`: of too many the oldest have to go, and `fits` is false for them. `area` is where they
    may be, and `taken` what they may not cover, each as { left, top, w, h }. */
export function arrange(all, area, taken = []) {
  const { left, top } = area, right = left + area.w, bottom = top + area.h, done = [...taken];
  for (const one of all) one.fits = false;
  const newest = [...all].sort((a, b) => b.since - a.since).slice(0, MOST);
  for (const side of ["left", "right"]) {
    let high = top, low = bottom, sum = 0;
    const at = (one) => side === "left" ? left : right - one.w;
    const stack = newest.filter((one) => one.side === side);
    const wide = Math.max(0, ...stack.map((one) => one.w));
    // What is taken at this side is at its top or its bottom.
    for (const t of taken) {
      if (!meet({ left: side === "left" ? left : right - wide, top, w: wide, h: area.h }, t)) continue;
      if (t.top + t.h / 2 > (top + bottom) / 2) low = Math.min(low, t.top - GAP); else high = Math.max(high, t.top + t.h + GAP);
    }
    const fit = stack.filter((one) => { if (sum + one.h > low - high) return false; sum += one.h + GAP; return true; });
    fit.sort((a, b) => Math.round(a.y / 12) - Math.round(b.y / 12) || a.since - b.since);
    let next = high;
    for (const one of fit) { one.top = Math.max(next, one.y - one.h / 2); next = one.top + one.h + GAP; }
    next = low;
    for (const one of fit.reverse()) { one.top = Math.min(one.top, next - one.h); next = one.top - GAP; one.left = at(one); one.fits = true; done.push(one); }
  }
  // Those that are seen: the lowest first, so that the one over it goes up and no tail crosses another bubble.
  const seen = newest.filter((one) => !one.side).sort((a, b) => Math.round(b.y / 12) - Math.round(a.y / 12) || a.since - b.since);
  for (const one of seen) {
    const wanted = clamp(one.y - TAIL - one.h, top, bottom - one.h), middle = clamp(one.x - one.w / 2, left, Math.max(left, right - one.w));
    let best;
    // Right over them, or as little beside that as there is room for.
    for (const by of [0, -0.4, 0.4, -0.8, 0.8]) {
      const place = { left: clamp(middle + by * one.w, left, Math.max(left, right - one.w)), w: one.w, h: one.h };
      for (const way of [-1, 1]) {
        place.top = wanted;
        // A little more than the gap, or rounding could leave it where it is for ever.
        for (let hit; (hit = done.find((other) => meet(place, other)));) place.top = way < 0 ? hit.top - GAP - one.h - 0.01 : hit.top + hit.h + GAP + 0.01;
        if (place.top < top || place.top + one.h > bottom) continue;
        const off = Math.abs(place.top - wanted) * (way < 0 ? 1 : 2) + Math.abs(place.left - middle) * 1.5;
        if (!best || off < best.off) best = { left: place.left, top: place.top, off };
      }
    }
    if (!best) continue;
    Object.assign(one, { left: best.left, top: best.top, fits: true });
    done.push(one);
  }
  return all;
}

/** Centre the helper between panels where possible. Move up past the controls. */
export function below(w, h, area, width, bottom, taken) {
  const reserve = w > area.w;
  const middle = (width - w) / 2;
  const left = reserve ? middle : clamp(middle, area.left, area.left + area.w - w);
  const place = { left, top: bottom - h, w, h, reserve };
  for (const other of [...taken].sort((a, b) => b.top - a.top)) {
    if (meet(place, other) && other.top - GAP - h >= area.top) place.top = other.top - GAP - h;
  }
  return place;
}

/** The tail of a bubble, from its edge to who speaks, as a path. */
export function tail({ left, top, w, h, x, y, side }) {
  const n = (v) => Math.round(v * 10) / 10;
  if (side) {
    const from = side === "left" ? left + 2 : left + w - 2, to = side === "left" ? left - 11 : left + w + 11, at = clamp(y, top + 14, top + h - 14);
    return `M${n(from)} ${n(at - 8)}L${n(to)} ${n(at)}L${n(from)} ${n(at + 8)}Z`;
  }
  const under = y > top + h / 2, from = under ? top + h - 2 : top + 2, at = clamp(x, left + 18, left + w - 18);
  // A long one gets thin, and none is so long that it hides who speaks.
  const far = Math.hypot(x - at, y - from), part = far > 4 ? Math.max(0, far - 4) / far : 1;
  return `M${n(at - 7)} ${n(from)}L${n(at + (x - at) * part)} ${n(from + (y - from) * part)}L${n(at + 7)} ${n(from)}Z`;
}

/** `sees(player)` is what `Picture::sees` gives for one, or nothing, and `room()` gives the `area` and what is
    `taken` in it. */
export function bubbles({ sees, room, calm = () => false, reserve = () => {} }) {
  const NS = "http://www.w3.org/2000/svg", all = new Map();
  let box, lines, asked = 0, last = 0;
  let reserved = 0;
  function space(pixels) {
    if (pixels !== reserved) reserve(reserved = pixels);
  }
  function build() {
    box = Object.assign(document.createElement("div"), { id: "bubbles" });
    box.ariaHidden = "true";
    lines = document.createElementNS(NS, "svg");
    box.append(lines);
    document.head.append(Object.assign(document.createElement("style"), { textContent: STYLE }));
    document.body.append(box);
  }
  function drop(id) {
    const one = all.get(id);
    if (one?.person.overseer) space(0);
    one?.element.remove();
    one?.path.remove();
    all.delete(id);
  }
  /** Goes on while there are bubbles, also when nothing else moves. */
  function wake() { asked ||= requestAnimationFrame((now) => { asked = 0; if (now - last > 5) step(now); else wake(); }); }
  function step(now = performance.now()) {
    if (!all.size) return;
    const passed = Math.min(now - last, 100);
    last = now;
    wake();
    const { innerWidth: width, innerHeight: height } = window, there = [];
    let helper;
    for (const [id, one] of all) {
      const over = now - one.until;
      if (over > FADE) { drop(id); continue; }
      one.fading = over > 0;
      if (one.person.overseer) { helper = one; continue; }
      const seen = sees(one.person.player), at = seen?.length ? spot(seen, width, height) : undefined;
      // One's own are only over one's own body, where a camera sees it from outside.
      const shown = at && !(one.person.own && (at.side || Math.hypot(seen[2], seen[3], seen[4]) < 1.5));
      if (!shown) { one.fits = false; one.was = undefined; show(one); continue; }
      one.side = undefined;
      Object.assign(one, at);
      if (!one.w) { one.w = one.element.offsetWidth; one.h = one.element.offsetHeight; }
      there.push(one);
    }
    const { area, taken = [] } = room();
    if (helper) {
      // The overseer has no head. On a phone the panels may need to leave a strip for it.
      const controls = [...document.querySelectorAll("#stick, #actions button, #touch button, #keys, #line, #hotbar, #items")]
        .filter(el => el.checkVisibility({ visibilityProperty: true }))
        .map(el => el.getBoundingClientRect()).filter(r => r.width && r.height);
      const view = window.visualViewport;
      const place = below(helper.element.offsetWidth, helper.element.offsetHeight, area, width,
        Math.min(area.top + area.h, view ? view.offsetTop + view.height - GAP : height),
        [...taken, ...controls.map(r => ({ left: r.left, top: r.top, w: r.width, h: r.height }))]);
      space(place.reserve ? Math.ceil(height - place.top + GAP) : 0);
      helper.element.style.transform = `translate(${place.left}px, ${place.top}px)`;
      helper.fits = true;
      show(helper);
      taken.push(place);
    }
    arrange(there, area, taken);
    for (const one of there) {
      if (!one.fits) { one.was = undefined; show(one); continue; }
      // It is fast with who speaks, and slow to its place beside other bubbles.
      const goal = [one.left - one.x, one.top - one.y], from = one.was && one.was.side === one.side ? one.was.off : one.was && [one.was.left - one.x, one.was.top - one.y];
      const part = !from || calm() || Math.hypot(goal[0] - from[0], goal[1] - from[1]) > width / 2 ? 1 : 1 - Math.exp(-passed / 90);
      const off = from ? goal.map((v, i) => from[i] + (v - from[i]) * part) : goal;
      one.left = one.x + off[0];
      one.top = one.y + off[1];
      one.was = { off, side: one.side, left: one.left, top: one.top };
      one.element.style.transform = `translate(${one.left.toFixed(1)}px, ${one.top.toFixed(1)}px)`;
      one.path.setAttribute("d", tail(one));
      show(one);
    }
  }
  function show(one) {
    const away = !one.fits || one.fading;
    if (one.hidden === away) return;
    one.hidden = away;
    for (const part of [one.element, one.path]) part.classList.toggle("away", away);
  }
  return {
    step,
    position: sees,
    layer() { if (!box) build(); return box; },
    /** `person` is { id, name, player, own }, as it is from then on too. Without a text their bubble goes. */
    say(person, text, done = true, activity = false) {
      if (!person) return;
      if (!text) return drop(person.id);
      if (!box) build();
      let one = all.get(person.id);
      if (!one) {
        const element = document.createElement("div"), path = document.createElementNS(NS, "path");
        element.append(document.createElement("b"), document.createElement("span"));
        element.classList.add("away");
        path.classList.add("away");
        box.append(element);
        lines.append(path);
        all.set(person.id, one = { element, path, hidden: true });
        // Or it would not appear but be there.
        element.offsetWidth;
      }
      const now = performance.now();
      Object.assign(one, { person, since: now, until: now + lasts(text), w: 0, h: 0 });
      for (const part of [one.element, one.path]) part.classList.toggle("activity", activity);
      one.element.classList.toggle("overseer", !!person.overseer);
      one.element.classList.toggle("begun", !done);
      one.element.firstChild.replaceChildren(...(person.own ? [] : playerLabel(person.name, person.overseer, person.kodama)));
      one.element.firstChild.hidden = !!person.own;
      one.element.lastChild.textContent = text;
      wake();
    },
    clear() { for (const id of [...all.keys()]) drop(id); },
    leaves(id) { const one = all.get(id); if (one) one.until = Math.min(one.until, performance.now()); },
  };
}
