// How fast a game is drawn and how evenly the network goes: F3 opens it, over the game.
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

const PARTS = [1, 0.8, 0.65, 0.5, 0.4], EASED = "lohko:eased", WINDOW = 45, SETTLES = 15, SLOW = 1.15, QUICK = 1.06;
/**
 * Which part of the pixels along a side a picture gets, and of the detail of the land, so that it
 * reaches the rate that is aimed at. When pictures are slower, it goes on with less and less. If
 * they are slow even with the least, it looks whether they are any slower with all. If not, it was
 * something else, and all is drawn. A browser starts with what was right the last time.
 */
export function easing() {
  let step = 0, skips = SETTLES, waits = 0, times = [], least, patience = 8, quick = 0, raised = false;
  try { step = Math.max(0, PARTS.indexOf(Number(localStorage.getItem(EASED) ?? 1))); } catch {}
  const go = (to) => {
    step = to;
    [times, skips, quick] = [[], SETTLES, 0];
    try { localStorage.setItem(EASED, PARTS[step]); } catch {}
  };
  return {
    get part() { return PARTS[step]; },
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

/** `change` is called when something was switched. */
export function meter(change) {
  const all = Object.fromEntries(Object.keys(GRAPHS).map((name) => [name, []]));
  const add = (name, value) => { const own = all[name]; own.push(value); if (own.length > LONG) own.shift(); };
  const box = document.createElement("div");
  box.id = "meter";
  box.hidden = true;
  box.style.cssText = "position:fixed;top:8px;left:8px;z-index:50;width:290px;max-height:calc(100vh - 16px);overflow:auto;padding:10px;border-radius:8px;background:#10141ce0;color:#e8edf5;font:12px/1.4 system-ui,sans-serif";
  const line = (...parts) => { const row = document.createElement("div"); row.append(...parts); box.append(row); return row; };
  const text = (tag, words) => Object.assign(document.createElement(tag), { textContent: words });
  const sums = line("");
  sums.setAttribute("role", "status");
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
  line(text("small", "F3 closes this. The switches are kept in this browser."));
  document.body.append(box);
  // Keys in here are not for the game.
  for (const event of ["keydown", "keyup", "pointerdown", "wheel"]) box.addEventListener(event, (e) => { if (e.key !== "F3") e.stopPropagation(); });

  let lastFrame = 0, lastPacket = 0, lastShown = 0, latest;
  const middle = (own, part) => own.length ? [...own].sort((a, b) => a - b)[Math.floor((own.length - 1) * part)] : 0;
  function show(now) {
    if (now - lastShown < 250) return;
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
    get open() { return !box.hidden; },
    toggle() { box.hidden = !box.hidden; lastFrame = lastPacket = 0; },
    /** What gives the numbers of the network, or nothing in a world of one's own. */
    from(ask) { latest = ask; },
    frame(now) { if (lastFrame) add("frame", now - lastFrame); lastFrame = now; if (!box.hidden) show(now); },
    step(ms) { add("step", ms); },
    packet(now) { if (lastPacket) add("packet", now - lastPacket); lastPacket = now; },
  };
}
