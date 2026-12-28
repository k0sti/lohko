// The page around the world and the painted pictures. All that must last is in the round, on the
// server. Here is only what is looked at now.
const $ = (id) => document.getElementById(id);
const make = (tag, text = "", props = {}, ...inner) => {
  const element = document.createElement(tag);
  element.textContent = text;
  element.append(...inner);
  return Object.assign(element, props);
};
const button = (text, onclick, props = {}) => make("button", text, { type: "button", onclick, ...props });
async function call(name, what) {
  const reply = await fetch(`/${name}`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(what) });
  const answer = await reply.json();
  if (!reply.ok) throw new Error(answer.why);
  return answer;
}
const say = (text) => { $("state").textContent = text; $("state").className = ""; };
/** Does something that may fail, and tells so. */
const tried = (what) => async (event) => {
  event?.preventDefault?.();
  try { await what(event); } catch (error) { say(error.message); $("state").className = "failed"; }
};

let round, picture = "", from = [], box, brushing = false, opened = "", jobs = [], games = [], opening = 0;
const mask = document.createElement("canvas");
Object.assign(mask, { width: 640, height: 360 });
let marked = false;
const address = (file) => `/rounds/${round.id}/${file}`;

// The world.
const ready = new Promise((done) => addEventListener("studio-ready", done, { once: true }));
$("world").src = "/player/app.html";
const studio = () => $("world").contentWindow.studio;
function busy(text) { $("busy").hidden = !text; $("busy").textContent = text ?? ""; }
async function open(what, name) {
  const own = ++opening;
  opened = name;
  busy("Making the land…");
  $("take").disabled = true;
  try {
    await ready;
    await studio().open(await call("place", what));
    if (own !== opening) return false;
    $("take").disabled = false;
    return true;
  } finally { if (own === opening) busy(); }
}
const land = () => ({ view: { seed: +$("seed").value, hour: +$("hour").value } });
/** What the world of the round has, to see if it is open already. */
const state = (r) => JSON.stringify([r.id, r.models.filter((m) => m.verdict !== "rejected" && m.versions.length).map((m) => m.versions.at(-1).file)]);
async function world() {
  const now = state(round);
  if (opened === now) return;
  if (!await open({ round: round.id }, now)) return;
  // Models that nobody has seen yet are seen now, from where the round was begun.
  const fresh = round.models.filter((m) => m.verdict !== "rejected" && m.versions.length && !m.versions.at(-1).seen).map((m) => m.name);
  if (!fresh.length) return;
  busy("Looking at the model…");
  show("world");
  try {
    const seen = await studio().picture();
    if (opened !== now) return;
    await call("seen", { round: round.id, models: fresh, picture: seen });
  } finally { busy(); }
  await refresh();
}

$("look").onsubmit = tried(async () => { leave(); show("world"); await open(land(), "land"); });
$("other").onclick = tried(async () => { $("seed").value = 1 + Math.floor(Math.random() * 999); leave(); show("world"); await open(land(), "land"); });
$("take").onclick = tried(async () => {
  busy("Taking the view…");
  try {
    const shot = await studio().picture(), view = await studio().view();
    // What is in the world of this round comes along.
    const base = round && opened === state(round) ? { ...round.view, things: round.id } : { ...land().view };
    const { things, ...rest } = base;
    const { id } = await call("begin", { view: { ...rest, ...view }, picture: shot, things });
    await go(id);
  } finally { busy(); }
});

// The round.
function leave() { round = undefined; picture = ""; from = []; box = undefined; clear(); location.hash = ""; draw(); }
async function go(id) {
  clear();
  box = undefined;
  round = { id };
  location.hash = id;
  await refresh();
  Object.assign($("seed"), { value: round.view.seed });
  Object.assign($("hour"), { value: round.view.hour });
  from = ["view.png"];
  look("view.png");
  await world();
}
async function refresh() {
  const id = round?.id;
  const told = await (await fetch(`/told${id ? `?round=${id}` : ""}`)).json();
  if (id !== round?.id) return;
  const old = JSON.stringify([round, jobs.map((j) => [j.number, j.state])]);
  jobs = told.jobs;
  games = told.games;
  if (told.round) round = told.round;
  const options = [make("option", "New", { value: "" }), ...told.rounds.map((r) => make("option", `${r.id.slice(0, 13)} ${r.words.slice(0, 40)}${r.models ? ` (${r.models})` : ""}`, { value: r.id }))];
  $("rounds").replaceChildren(...options);
  $("rounds").value = id ?? "";
  if (JSON.stringify([round, jobs.map((j) => [j.number, j.state])]) !== old) draw();
  work();
}
$("rounds").onchange = tried(async () => { if ($("rounds").value) await go($("rounds").value); else { leave(); await open(land(), "land"); } });

// The large picture, and what is marked on it.
function show(what) {
  $("flat").hidden = what !== "picture";
  // The world stays loaded, and doesn't take keys meanwhile.
  $("world").style.visibility = what === "world" ? "" : "hidden";
  for (const tab of $("tabs").querySelectorAll("button")) tab.ariaPressed = tab.dataset.show === what;
  $("help").textContent = what === "world" ? "W A S D fly, E and Q go up and down, Shift is faster. Drag to look around."
    : brushing ? "Paint over the place where it should be, about as large as it should be." : picture === "view.png" ? "This is the view that is painted over." : "Drag a box around a thing to make a model of it.";
  if (what === "world") $("world").focus();
}
for (const tab of $("tabs").querySelectorAll("button")) tab.onclick = () => show(tab.dataset.show);
function look(file) {
  if (file !== picture) box = undefined;
  picture = file;
  $("shown").src = address(file);
  $("shown").alt = file === "view.png" ? "The view" : "A painted picture";
  $("tabs").children[1].disabled = false;
  show("picture");
  draw();
}
const pen = $("marks").getContext("2d");
function marks() {
  const { clientWidth: w, clientHeight: h } = $("marks");
  Object.assign($("marks"), { width: w, height: h });
  if (marked && (brushing || picture === from[0])) {
    pen.globalAlpha = 0.45;
    pen.drawImage(mask, 0, 0, w, h);
    pen.globalAlpha = 1;
  }
  if (box) {
    pen.lineWidth = 3;
    pen.strokeStyle = "#ff4fd0";
    pen.strokeRect(box[0] * w, box[1] * h, (box[2] - box[0]) * w, (box[3] - box[1]) * h);
  }
}
addEventListener("resize", marks);
let start;
const spot = (e) => { const r = $("marks").getBoundingClientRect(); return [(e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height].map((n) => Math.min(1, Math.max(0, n))); };
$("marks").onpointerdown = (e) => { $("marks").setPointerCapture(e.pointerId); start = spot(e); if (brushing) stroke(start, start); };
$("marks").onpointermove = (e) => {
  if (!start) return;
  const now = spot(e);
  if (brushing) { stroke(start, now); start = now; return; }
  if (picture === "view.png") return;
  box = [Math.min(start[0], now[0]), Math.min(start[1], now[1]), Math.max(start[0], now[0]), Math.max(start[1], now[1])];
  marks();
};
$("marks").onpointerup = $("marks").onpointercancel = () => { start = undefined; if (box && (box[2] - box[0] < 0.01 || box[3] - box[1] < 0.01)) box = undefined; marks(); able(); };
function stroke(a, b) {
  const m = mask.getContext("2d");
  Object.assign(m, { lineWidth: 44, lineCap: "round", strokeStyle: "#fff" });
  m.beginPath();
  m.moveTo(a[0] * 640, a[1] * 360);
  m.lineTo(b[0] * 640, b[1] * 360);
  m.stroke();
  marked = true;
  $("wipe").hidden = false;
  marks();
}
function clear() { mask.getContext("2d").clearRect(0, 0, 640, 360); marked = brushing = false; $("wipe").hidden = true; $("brush").ariaPressed = false; }
$("brush").onclick = () => { brushing = !brushing; $("brush").ariaPressed = brushing; if (brushing) look(from[0] ?? "view.png"); show("picture"); marks(); };
$("wipe").onclick = () => { clear(); show("picture"); marks(); };

// Painting.
function masked() {
  const out = document.createElement("canvas");
  Object.assign(out, { width: 640, height: 360 });
  const m = out.getContext("2d");
  m.fillRect(0, 0, 640, 360);
  m.drawImage(mask, 0, 0);
  return out.toDataURL("image/png");
}
$("paint").onsubmit = tried(async () => {
  await call("paint", { round: round.id, words: $("words").value, from, count: +$("count").value, mask: marked ? masked() : null });
  brushing = false;
  $("brush").ariaPressed = false;
  say("");
  await refresh();
});
const judge = (what, verdict) => tried(async () => { await call("judge", { round: round.id, what, verdict }); await refresh(); });
function variant(p) {
  const picked = p.verdict === "picked", rejected = p.verdict === "rejected";
  const used = from.includes(p.file);
  return make("figure", "", { className: p.verdict ?? "" },
    make("img", "", { src: address(p.file), alt: p.words, loading: "lazy", onclick: () => look(p.file) }),
    make("figcaption", "", {}, make("p", p.words), make("div", "", { className: "row" },
      button("Pick", judge(p.file, picked ? null : "picked"), { ariaPressed: picked }),
      button("No", judge(p.file, rejected ? null : "rejected"), { ariaPressed: rejected }),
      button("Paint on this", () => { from = [p.file]; clear(); look(p.file); $("words").focus(); }, { ariaPressed: used && from[0] === p.file }),
      button("Use too", () => { from = used ? from.filter((f) => f !== p.file) : [...from, p.file].slice(-4); if (!from.length) from = ["view.png"]; draw(); }, { ariaPressed: used && from[0] !== p.file, title: "Let the next pictures take something from this one", disabled: from[0] === p.file }))));
}

// Models.
$("what").oninput = $("words").oninput = able;
$("thing").onsubmit = tried(async () => {
  await call("model", { round: round.id, picture, box, words: $("what").value });
  if (round.pictures.find((p) => p.file === picture)?.verdict !== "picked") await call("judge", { round: round.id, what: picture, verdict: "picked" });
  $("what").value = "";
  box = undefined;
  marks();
  await refresh();
});
/** The part of a picture that a box shows, with a little around it. */
function part(file, [a, b, c, d], alt) {
  const canvas = make("canvas", "", { className: "crop", role: "img", ariaLabel: alt }), image = new Image();
  image.onload = () => {
    const [w, h] = [image.width, image.height], [dx, dy] = [(c - a) * 0.3, (d - b) * 0.3];
    const [x, y] = [Math.max(0, a - dx) * w, Math.max(0, b - dy) * h];
    Object.assign(canvas, { width: Math.min(w, (c + dx) * w) - x, height: Math.min(h, (d + dy) * h) - y });
    canvas.getContext("2d").drawImage(image, -x, -y);
  };
  image.src = address(file);
  return canvas;
}
function modelled(m) {
  const last = m.versions.at(-1), rejected = m.verdict === "rejected";
  const working = jobs.find((j) => j.round === round.id && j.kind === "write" && j.state !== "failed" && (j.what.startsWith(`${m.name}:`) || (!last && j.what === `Model: ${m.words}`)));
  const card = make("div", "", { className: `model ${m.verdict ?? ""}`, id: `model-${m.name}` }, make("h2", m.words),
    make("div", "", { className: "two" }, make("div", "", {}, part(m.picture, m.box, "Painted"), make("span", "Painted")),
      make("div", "", {}, last?.seen ? part(last.seen, m.box, "The model") : make("div", "", { className: "crop" }), make("span", last ? `Model, version ${m.versions.length}` : "Not made yet"))));
  if (working) card.append(make("p", working.state === "waits" ? "Waits for its turn…" : "Claude writes… This takes a minute or a few."));
  if (!last) return card;
  if (last.said) card.append(make("p", last.said));
  const wish = make("input", "", { placeholder: "Taller, more moss on the roof…", ariaLabel: `What to change in ${m.name}` });
  const change = (words) => tried(async () => { await call("change", { round: round.id, model: m.name, words: words ? wish.value : "" }); await refresh(); });
  const form = make("form", "", { onsubmit: (e) => change(true)(e) }, wish, make("div", "", { className: "row" },
    make("button", "Change it", { disabled: !!working || !last.seen }), button("More like the picture", change(false), { disabled: !!working || !last.seen }),
    ...(m.versions.length > 1 ? [button("Back one version", tried(async () => { await call("back", { round: round.id, model: m.name }); await refresh(); }), { disabled: !!working })] : [])));
  card.append(form, make("div", "", { className: "row" }, button("Good", judge(m.name, m.verdict === "picked" ? null : "picked"), { ariaPressed: m.verdict === "picked" }),
    button("Throw away", judge(m.name, rejected ? null : "rejected"), { ariaPressed: rejected })));
  const alone = make("details", "", { open: !!m.alone?.length }, make("summary", "Pictures of it alone"),
    make("p", "On a clear background, for tools that make polygon models of a picture."),
    make("div", "", { className: "alone" }, ...(m.alone ?? []).map((a) => make("figure", "", { className: a.verdict ?? "" },
      make("img", "", { src: address(a.cut), alt: `${m.words}, alone`, loading: "lazy" }), make("div", "", { className: "row" },
        button("Pick", judge(a.file, a.verdict === "picked" ? null : "picked"), { ariaPressed: a.verdict === "picked" }),
        button("No", judge(a.file, a.verdict === "rejected" ? null : "rejected"), { ariaPressed: a.verdict === "rejected" }))))),
    button("Paint two", tried(async () => { await call("alone", { round: round.id, model: m.name, count: 2 }); await refresh(); })));
  card.append(alone);
  if (m.verdict === "picked" && games.length) {
    const which = make("select", "", { ariaLabel: "Game" }, ...games.map((g) => make("option", g, { value: g })));
    which.value = games.includes(localStorage.game) ? localStorage.game : games[0];
    which.onchange = () => { localStorage.game = which.value; };
    const put = tried(async () => {
      say(`Trying it in ${which.value}…`);
      const done = await call("game", { round: round.id, model: m.name, game: which.value });
      await refresh();
      say(`${done.name} is in ${done.game}. ${done.how}`);
    });
    card.append(make("div", "", { className: "row" }, which, button("Put into this game", put)));
    for (const g of m.games ?? []) card.append(make("p", `In ${g.game} as ${g.name}, ${g.version.split("-").at(-1)}: ${g.files.join(", ")}. ${g.how}`));
  }
  const code = make("details", "", {}, make("summary", `models/${last.file}.koto`));
  code.ontoggle = async () => { if (code.open && code.children.length < 2) code.append(make("pre", await (await fetch(address(`models/${last.file}.koto`))).text())); };
  card.append(code);
  return card;
}

function able() {
  $("paint").querySelector(".main").disabled = !round?.view || !$("words").value.trim();
  $("thing").querySelector(".main").disabled = !box || !$("what").value.trim() || picture === "view.png";
}
function draw() {
  const pictures = round?.pictures ?? [];
  const names = from.map((f) => f === "view.png" ? "the view" : `picture ${pictures.findIndex((p) => p.file === f) + 1}`);
  $("from").textContent = !round ? "Take a view first." : `Paints over ${names[0] ?? "the view"}${names.length > 1 ? `, and looks at ${names.slice(1).join(", ")}` : ""}.`;
  if (round?.view && from[0] !== "view.png") $("from").append(" ", button("Begin from the view", () => { from = ["view.png"]; clear(); look("view.png"); }));
  $("which").textContent = picture && round ? (picture === "view.png" ? "The view" : `Picture ${pictures.findIndex((p) => p.file === picture) + 1} of ${pictures.length}`) : "";
  $("tabs").children[1].disabled = !picture;
  const order = { picked: 0, rejected: 2 };
  const view = round?.view ? [make("figure", "", {}, make("img", "", { src: address("view.png"), alt: "The view", onclick: () => look("view.png") }), make("figcaption", "", {}, make("p", "The view")))] : [];
  $("variants").replaceChildren(...pictures.toReversed().sort((a, b) => (order[a.verdict] ?? 1) - (order[b.verdict] ?? 1)).map(variant), ...view);
  // What someone writes in now stays.
  const own = document.activeElement?.closest?.(".model"), words = own && document.activeElement.value;
  $("models").replaceChildren(...(round?.models ?? []).toReversed().map(modelled));
  if (own && words !== undefined) { const input = document.getElementById(own.id)?.querySelector("input"); if (input) { input.value = words; input.focus(); } }
  able();
  marks();
}
function work() {
  const failed = jobs.filter((j) => j.state === "failed"), now = jobs.filter((j) => j.state !== "failed");
  if (failed.length) {
    $("state").className = "failed";
    $("state").replaceChildren(`${failed[0].what}: ${failed[0].why}`, button("All right", tried(async () => { say(""); await call("dismiss", { job: failed[0].number }); await refresh(); })));
  } else if (now.length || $("state").textContent.endsWith("…")) {
    const works = now.find((j) => j.state === "works"), left = now.filter((j) => j.kind === "paint").length;
    say(!now.length ? "" : works?.kind === "write" || !left ? "Claude writes a model…" : `Painting, ${left} to go…`);
  }
}

setInterval(async () => {
  try { await refresh(); } catch { return say("The studio's server doesn't answer. Start it again with `just studio`."); }
  // A new version, or one that was taken away: the world shows it.
  if (round?.view && opened && opened !== "land" && opened !== state(round) && $("busy").hidden) tried(world)();
}, 1500);
tried(async () => {
  draw();
  const id = location.hash.slice(1);
  if (id) await go(id); else { await refresh(); show("world"); await open(land(), "land"); }
})();
