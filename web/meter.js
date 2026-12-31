// How fast a game is drawn and how evenly the network goes: a tab of tabs.js, which F3 opens.
// It has graphs of the last seconds, and switches to try out what makes it smooth.
const KEPT = "lohko:meter", LONG = 240;
export const tuning = { between: true, ahead: true, loose: true, buffer: -1, sharp: 0, target: 60 };
try { Object.assign(tuning, JSON.parse(localStorage.getItem(KEPT) ?? "{}")); } catch {}

const SWITCHES = [
  ["between", "Draw between steps"],
  ["ahead", "Move before the server answers"],
  ["loose", "Push balls before the server answers"],
];
const CHOICES = [
  ["buffer", "Others are shown later by", [[-1, "as needed"], [50, "50 ms"], [100, "100 ms"], [200, "200 ms"]]],
  ["sharp", "Sharpness", [[0, "as needed"], [2, "full"], [1, "normal"], [0.7, "low"]]],
  ["target", "Pictures a second to aim at", [[30, "30"], [60, "60"], [120, "120"]]],
];
// Name, unit, digits, what is still good, and the least that the graph reaches up to.
const GRAPHS = {
  frame: ["Picture", "ms", 1, 20, 40],
  step: ["Steps of the game", "ms", 1, 8, 16],
  packet: ["Between packets", "ms", 0, 80, 150],
  answer: ["Answer of the server", "ms", 0, 120, 200],
  mistake: ["Corrected", "cm", 1, 10, 20],
};

/** Seconds to mix ahead. The speaker reports the same count twice when it runs dry.
 * Give it more time then, and take back 5 ms for each second of smooth playback. */
export function audioBuffer() {
  let last, seconds = 0.07;
  return (played, rate) => {
    if (played && played === last) seconds = Math.min(0.16, seconds + 0.02);
    else if (last !== undefined) seconds = Math.max(0.07, seconds - 0.005 * (played - last) / rate);
    last = played;
    return seconds;
  };
}

const PARTS = [1, 0.8, 0.65, 0.5, 0.4], EASED = "lohko:eased", WINDOW = 45, SETTLES = 15, SLOW = 1.15, QUICK = 1.06;
/**
 * Which part of the pixels along a side a picture gets, and of the detail of the land, so that it
 * reaches the rate that is aimed at. When pictures are slower, it goes on with less and less. If
 * they are slow even with the least, it looks whether they are any slower with all. If not, it was
 * something else, and all is drawn. A browser starts with what was right the last time.
 */
export function easing() {
  let detail = 0, overdue = 0, calm = 0, count = 0;
  let step = 0, skips = SETTLES, waits = 0, times = [], least, patience = 8, quick = 0, raised = false;
  try { step = Math.max(0, PARTS.indexOf(Number(localStorage.getItem(EASED) ?? 1))); } catch {}
  const go = (to) => {
    step = to;
    [times, skips, quick] = [[], SETTLES, 0];
    try { localStorage.setItem(EASED, PARTS[step]); } catch {}
  };
  return {
    get part() { return PARTS[step]; },
    get detail() { return [1, 0.72, 0.5][detail]; },
    // Far shapes, then tiny objects, before reducing the number of pixels.
    // Wait for several late pictures so one pause cannot change the whole view.
    adjust(ms, target, fixed, busy) {
      if (!(ms > 0) || ms > 1000) return;
      const interval = 1000 / target;
      // Near the target keep the existing trimmed-window pixel controller.
      // Its longer window also detects when fewer pixels do not help.
      if (detail === 2 && !fixed && !busy && ms <= interval * 1.5) {
        this.frame(ms, target);
        if (step || ms > interval * SLOW) {
          calm = overdue = count = 0;
          return;
        }
      }
      if (ms > interval * SLOW) {
        calm = 0;
        overdue += Math.min(ms, 150);
        count++;
        if (count < 3 || overdue < (ms > interval * 1.5 ? 220 : 650)) return;
        overdue = count = 0;
        if (detail < 2) detail++;
        else if (!fixed && !busy && step + 1 < PARTS.length) go(step + 1);
      } else {
        overdue = count = 0;
        calm = ms <= interval * QUICK ? calm + ms : 0;
        if (calm < 8000) return;
        calm = 0;
        if (!fixed && step) go(step - 1);
        else if (detail) detail--;
      }
    },
    /** Hears how many milliseconds after the one before a picture came, and how many a second there should be. */
    frame(ms, target = 60) {
      // Nobody looked, or something else took long.
      if (ms > 500) return;
      if (skips) return void skips--;
      if (times.push(ms) < WINDOW) return;
      // Without the few that something else held up. A screen shows some late and others in time.
      const most = times.sort((a, b) => a - b).slice(0, WINDOW - 4), should = 1000 / target;
      const middle = most.reduce((sum, v) => sum + v, 0) / most.length;
      times = [];
      if (least) {
        const helps = middle > least * 1.08;
        least = undefined;
        waits = 200;
        if (helps) go(PARTS.length - 1);
        return;
      }
      if (waits && (step === 0 || step === PARTS.length - 1) && middle > should * SLOW) return void waits--;
      if (middle > should * SLOW) {
        // The last try with more was too much, so the next one comes later.
        if (raised) patience = Math.min(256, patience * 2);
        raised = false;
        if (step + 1 < PARTS.length) return go(step + 1);
        least = middle;
        return go(0);
      }
      raised = false;
      quick = middle <= should * QUICK && step ? quick + 1 : 0;
      if (quick >= patience) { go(step - 1); raised = true; }
    },
  };
}

/** `change` is called when something was switched, and `tabs` are of tabs.js. */
export function meter(change, tabs) {
  const all = Object.fromEntries(Object.keys(GRAPHS).map((name) => [name, []]));
  const add = (name, value) => { const own = all[name]; own.push(value); if (own.length > LONG) own.shift(); };
  const box = document.createElement("div");
  box.id = "meter";
  box.hidden = true;
  box.style.cssText = "font:12px/1.4 system-ui,sans-serif";
  const line = (...parts) => { const row = document.createElement("div"); row.append(...parts); box.append(row); return row; };
  const text = (tag, words) => Object.assign(document.createElement(tag), { textContent: words });
  const sums = line("");
  sums.setAttribute("role", "status");
  const history = historyOfFrames(), reason = line("");
  const copy = text("button", "Copy last two minutes");
  copy.type = "button";
  copy.onclick = async () => {
    const report = history.report(performance.now());
    try {
      await navigator.clipboard.writeText(report);
      copy.textContent = "Copied timings";
    } catch { window.prompt("Copy the timings", report); }
  };
  line(copy);
  const drawn = {};
  for (const [name, [title]] of Object.entries(GRAPHS)) {
    const canvas = Object.assign(document.createElement("canvas"), { width: 540, height: 64 }), value = text("span", "");
    canvas.style.cssText = "display:block;position:static;inset:auto;width:100%;height:32px;margin-bottom:4px;background:#ffffff0d";
    const head = line(text("span", title), value);
    head.style.cssText = "display:flex;justify-content:space-between";
    box.append(canvas);
    drawn[name] = { head, canvas, value };
  }
  const set = (name, value) => {
    tuning[name] = value;
    try { localStorage.setItem(KEPT, JSON.stringify(tuning)); } catch {}
    change();
  };
  for (const [name, title] of SWITCHES) {
    const input = Object.assign(document.createElement("input"), { type: "checkbox", checked: tuning[name] });
    input.onchange = () => set(name, input.checked);
    input.style.cssText = "display:inline;width:auto;margin:0 6px 0 0;vertical-align:middle";
    const label = text("label", "");
    label.style.cssText = "display:block;margin:2px 0";
    label.append(input, title);
    line(label);
  }
  for (const [name, title, choices] of CHOICES) {
    const select = document.createElement("select");
    for (const [value, words] of choices) select.append(Object.assign(text("option", words), { value }));
    select.value = String(tuning[name]);
    select.onchange = () => set(name, Number(select.value));
    const label = text("label", `${title} `);
    label.style.cssText = "display:block;margin:2px 0";
    label.append(select);
    line(label);
  }
  line(text("small", "The switches are kept in this browser."));

  let lastFrame = 0, lastPacket = 0, lastShown = 0, latest;
  const middle = (own, part) => own.length ? [...own].sort((a, b) => a - b)[Math.floor((own.length - 1) * part)] : 0;
  function show(now) {
    if (now - lastShown < 250) return;
    reason.textContent = history.reason(now);
    const seconds = (now - lastShown) / 1000;
    lastShown = now;
    const net = latest?.();
    if (net) { add("answer", net.answer); add("mistake", net.mistake * 100); }
    const frames = all.frame.reduce((a, b) => a + b, 0) / (all.frame.length || 1);
    sums.textContent = `${frames ? Math.round(1000 / frames) : 0} pictures a second` + (net
      ? `. Server: ${Math.round(net.host)} steps a second (60 is right), ${Math.round(net.packets / seconds)} packets and ${(net.bytes / 1024 / seconds).toFixed(1)} KB a second, uneven by ${Math.round(net.uneven)} ms. Others are shown ${Math.round(net.buffer)} ms later.`
      : ". This world is on your own computer.");
    for (const [name, [, unit, digits, good, high]] of Object.entries(GRAPHS)) {
      const { head, canvas, value } = drawn[name], own = all[name], isNet = name !== "frame" && name !== "step";
      head.hidden = canvas.hidden = isNet && !net;
      head.style.display = head.hidden ? "none" : "flex";
      canvas.style.display = canvas.hidden ? "none" : "block";
      if (canvas.hidden) continue;
      value.textContent = `${middle(own, 0.5).toFixed(digits)} ${unit}, at worst ${middle(own, 1).toFixed(digits)}`;
      const pen = canvas.getContext("2d"), top = Math.max(high, middle(own, 0.98)), wide = canvas.width / LONG;
      pen.clearRect(0, 0, canvas.width, canvas.height);
      own.forEach((v, i) => {
        const tall = Math.max(1, Math.min(1, v / top) * canvas.height);
        pen.fillStyle = v > good ? "#ffb35c" : "#6fc3ff";
        pen.fillRect((LONG - own.length + i) * wide, canvas.height - tall, Math.max(1, wide - 0.5), tall);
      });
    }
  }
  return {
    history,
    get open() { return !box.hidden; },
    /** There is something to measure, or nothing. */
    here(yes) {
      if (!yes) return tabs.remove("speed");
      tabs.add({ id: "speed", title: "Speed", number: 3, element: box, changed(on) { box.hidden = !on; lastFrame = lastPacket = 0; } });
    },
    toggle() { tabs.turn("speed", !tabs.is_on("speed")); },
    /** What gives the numbers of the network, or nothing in a world of one's own. */
    from(ask) { latest = ask; },
    frame(now) { if (lastFrame) add("frame", now - lastFrame); lastFrame = now; if (!box.hidden) show(now); },
    step(ms) { add("step", ms); },
    packet(now) { if (lastPacket) add("packet", now - lastPacket); lastPacket = now; },
  };
}

// Start-to-start intervals. Browser scheduling and GPU waits cannot be separated
// here. A falling heap is a clue only, never a measurement of collection time.
const stages = ["world steps", "scripts", "network", "new land", "meshes", "uploads", "models", "drawing", "other or waiting"];
export function historyOfFrames() {
  let rows = [], first = 0, last, heap, slow, session, arrived, previous;
  let steps = 0, network = 0, drawing = 0;
  function trim(now) {
    while (first < rows.length && rows[first].at < now - 120000) first++;
    if (first > 1024) { rows = rows.slice(first); first = 0; }
  }
  return {
    get foreground() { return steps + network; },
    get drawing() { return drawing; },
    get busy() { return steps + network + drawing > 1000 / tuning.target; },
    step(ms) { steps += ms; },
    hear(ms) { network += ms; },
    draw(ms) { drawing += ms; },
    pause() { last = previous = undefined; },
    reset() { last = previous = slow = undefined; steps = network = drawing = 0; },
    begin(now, shared, [scripts, land, mesh, upload, models], used) {
      trim(now);
      if (last !== undefined) {
        const ms = now - last;
        const parts = [Math.max(0, steps - scripts), scripts, network, Math.max(0, land - mesh - upload),
          mesh, upload, models, Math.max(0, drawing - land - models), Math.max(0, ms - steps - network - drawing)];
        const biggest = parts.indexOf(Math.max(...parts));
        const row = { at: now, ms, session, parts, biggest, drop: used < heap };
        rows.push(row);
        if (ms > 33) slow = row;
      } else arrived = now;
      last = now;
      session = shared ? "shared" : "solo";
      heap = used;
      steps = network = drawing = 0;
    },
    eye(at, moving = false) {
      const distance = previous && at.length && previous.length ?
        Math.hypot(at[0] - previous[0], at[1] - previous[1], at[2] - previous[2]) : 0;
      const speed = distance * 1000 / Math.max(1, rows.at(-1)?.ms ?? 1);
      session += last - arrived < 3000 || distance > 60 ? " arrival" :
        speed > 7 ? " driving?" : speed > 0.1 || moving ? " walking?" : " standing";
      previous = at;
    },
    reason(now) {
      return slow && now - slow.at <= 120000 ?
        `Last slow picture: ${stages[slow.biggest]}, ${Math.round(slow.parts[slow.biggest])} ms of ${Math.round(slow.ms)} ms` : "";
    },
    report(now) {
      trim(now);
      return ["ago ms|mode (motion estimated)|frame ms|largest|heap fell|" + stages.join("|"),
        ...rows.slice(first).map(r => [Math.round(now - r.at), r.session, r.ms.toFixed(1), stages[r.biggest],
          +r.drop, ...r.parts.map(v => v.toFixed(1))].join("|"))].join("\n");
    },
  };
}

// Learn the time per weighted terrain unit. Do not charge the entire refresh
// interval to rendering on frames that completed before the next refresh.
export function frameBudget() {
  let price = 0.01, limit = 800, slow = 0, calm = 0, half = false;
  return (interval, foreground, draw, elapsed, units, gpu) => {
    const base = interval;
    if (base > 17) half = false;
    // At the minimum resident detail, a lower cap cannot buy more time.
    slow = elapsed > base * 1.3 && elapsed < 250 && (units >= limit || !units) ? slow + elapsed : 0;
    calm = foreground + Math.max(draw, gpu ?? 0) < base * 0.65 ? calm + elapsed : 0;
    if (!half && base <= 17 && slow > 450) {
      half = true;
      calm = 0;
    } else if (half && calm > 4000) {
      half = false;
      slow = 0;
    }
    if (half) interval *= 2;
    const available = Math.max(0, interval * 0.8 - foreground);
    const missed = elapsed > interval * 1.25 && elapsed < 250;
    const cost = Math.max(draw, gpu ?? (missed ? elapsed - foreground : 0));
    if (units > 0 && cost > 0) {
      const sample = cost / units;
      price += (sample - price) * (sample > price ? 0.35 : 0.04);
    }
    const wanted = available * 0.8 / price;
    if (wanted < limit * 0.95) limit = Math.max(wanted, limit * 0.75);
    else if (wanted > limit * 1.1) limit = Math.min(wanted, limit * 1.015);
    return { interval, limit, spare: Math.max(0, Math.min(interval * 0.3, available - price * Math.min(units || limit, limit))) };
  };
}

// Keep one asynchronous query in flight. Never wait for the GPU.
export function gpuClock(gl) {
  const timer = gl?.getExtension("EXT_disjoint_timer_query_webgl2");
  if (!timer) return;
  let query, active;
  return {
    read() {
      if (!query) return;
      const invalid = gl.getParameter(timer.GPU_DISJOINT_EXT);
      if (!invalid && !gl.getQueryParameter(query, gl.QUERY_RESULT_AVAILABLE)) return;
      const ms = invalid ? undefined : gl.getQueryParameter(query, gl.QUERY_RESULT) / 1e6;
      gl.deleteQuery(query);
      query = undefined;
      return ms;
    },
    start() {
      if (query || gl.isContextLost()) return;
      query = gl.createQuery();
      if (query) {
        gl.beginQuery(timer.TIME_ELAPSED_EXT, query);
        active = true;
      }
    },
    end() {
      if (active) gl.endQuery(timer.TIME_ELAPSED_EXT);
      active = false;
    },
  };
}

// Same still view, slow panorama and quick return, without sending game input.
export function routeYaw(ms) {
  if (ms < 2000 || ms >= 12000) return 0;
  return Math.PI * 2 * (ms < 10000 ? (ms - 2000) / 8000 : (12000 - ms) / 2000);
}

export function routeReport(samples, target, budget, width, height) {
  const sorted = [...samples].sort((a, b) => a - b);
  const at = p => sorted[Math.ceil(sorted.length * p) - 1]?.toFixed(1) ?? "-";
  const late = ms => sorted.filter(n => n > ms).length;
  return [
    "Maailma camera turn 12s | budget " + (budget ? "on" : "off") + " | " + width + "x" + height,
    "target " + target + " fps | frames " + sorted.length + " | over target " + late(1000 / target) + " | over 33 ms " + late(33),
    "frame ms | median " + at(.5) + " | p95 " + at(.95) + " | p99 " + at(.99) + " | max " + at(1),
    "intervals ms | " + samples.map(n => n.toFixed(1)).join(" "),
  ].join("\n");
}
