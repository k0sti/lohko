// The chat over a game: text, voices and pictures of those in the same world, and what they say as
// text. F2 opens it and F4 is the microphone. The server's side is chat.ts, and voices and pictures
// go straight from browser to browser. Nothing of a person is sent before they press for it.
const RATE = 16000, FADES = 9000, LINES = 100, KEPT = "lohko:chat";
const LANGUAGES = [["auto", "Any language"], ["en", "English"], ["fi", "Suomi"], ["sv", "Svenska"], ["de", "Deutsch"], ["fr", "Français"], ["es", "Español"], ["et", "Eesti"]];
const STYLE = `
#chat { position: fixed; left: 12px; bottom: 12px; z-index: 40; width: min(340px, calc(100vw - 24px)); display: flex; flex-direction: column; gap: 6px; pointer-events: none; color: #eef2f8; font: 14px/1.4 system-ui, sans-serif; text-align: left; }
#chat [hidden] { display: none !important; }
#chat * { box-sizing: border-box; }
#chat :is(button, input, select) { all: unset; box-sizing: border-box; pointer-events: auto; cursor: pointer; padding: 6px 10px; border-radius: 6px; background: #1a2130e6; color: inherit; font: inherit; font-size: 13px; white-space: nowrap; }
#chat :is(button, input, select):focus-visible { outline: 2px solid #8ec5ff; outline-offset: 1px; }
#chat button:hover { background: #2b3650; }
#chat button[aria-pressed="true"] { background: #2f7d4f; }
#chat .row { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
#chat .lines { display: flex; flex-direction: column; gap: 3px; overflow: hidden; max-height: 40vh; justify-content: flex-end; }
#chat .lines p { margin: 0; padding: 3px 8px; border-radius: 6px; background: #10141cb8; color: inherit; overflow-wrap: anywhere; max-width: 100%; align-self: flex-start; transition: opacity .6s; }
#chat .lines p.old { opacity: 0; }
#chat .lines p b { color: #9fd0ff; font-weight: 600; } #chat .lines p.heard { font-style: italic; } #chat .lines p.note { color: #c3cbd8; }
#chat .lines p.begun { opacity: .75; }
#chat.open { pointer-events: auto; padding: 10px; border-radius: 10px; background: #10141ce6; }
#chat.open .lines { overflow: auto; height: min(260px, 40vh); display: block; } #chat.open .lines p { background: none; padding: 2px 0; opacity: 1; }
#chat input { cursor: text; width: 100%; background: #ffffff1c; white-space: normal; }
#chat select { background: #ffffff1c; } #chat option { color: #111; background: #fff; }
#chat small { color: #c3cbd8; font-size: 12px; }
#chat .people { margin: 0; font-size: 13px; color: #c3cbd8; } #chat .people .loud { color: #8ff0b0; }
#faces { position: fixed; right: 12px; top: 64px; z-index: 39; display: flex; flex-direction: column; gap: 8px; pointer-events: none; }
#faces figure { margin: 0; position: relative; width: clamp(110px, 14vw, 200px); }
#faces video { display: block; width: 100%; aspect-ratio: 4 / 3; object-fit: cover; border-radius: 8px; background: #000; }
#faces .own video { transform: scaleX(-1); }
#faces .loud video { outline: 2px solid #8ff0b0; }
#faces figcaption { position: absolute; left: 6px; bottom: 6px; padding: 1px 6px; border-radius: 4px; background: #10141cb8; color: #eef2f8; font: 12px/1.4 system-ui, sans-serif; }
@media not ((hover: hover) and (pointer: fine)) { #chat { bottom: auto; top: 12px; } #chat .lines { max-height: 25vh; } }
`;

/** `free` lets the mouse and all keys go, and gives true if the game had the mouse. `back` gives them back. */
export function chat({ free, back }) {
  const make = (tag, text = "", more = {}) => Object.assign(document.createElement(tag), { textContent: text }, more);
  let kept = {};
  try { kept = JSON.parse(localStorage.getItem(KEPT) ?? "{}"); } catch {}
  const keep = () => { try { localStorage.setItem(KEPT, JSON.stringify(kept)); } catch {} };
  let box, faces, parts, own, open = false, unread = 0, held = false, brief = false;

  function build() {
    if (box) return;
    document.head.append(make("style", STYLE));
    box = make("div", "", { id: "chat" });
    box.setAttribute("role", "region");
    box.ariaLabel = "Chat";
    faces = make("div", "", { id: "faces" });
    parts = {
      lines: make("div", "", { className: "lines" }), people: make("p", "", { className: "people" }),
      form: make("form"), field: make("input", "", { maxLength: 500, placeholder: "Write to everyone here", autocomplete: "off" }),
      toggle: make("button", "", { type: "button" }), voice: make("button", "", { type: "button" }), video: make("button", "", { type: "button" }),
      call: make("button", "", { type: "button" }), more: make("div", "", { className: "row" }),
      writes: make("button", "", { type: "button" }), language: make("select"), about: make("small"),
    };
    parts.lines.setAttribute("role", "log");
    parts.field.ariaLabel = "Message";
    parts.language.ariaLabel = "What language you speak";
    for (const [value, name] of LANGUAGES) parts.language.append(make("option", name, { value }));
    parts.language.value = kept.language ?? "auto";
    parts.form.append(parts.field);
    parts.more.append(parts.writes, parts.language);
    const row = make("div", "", { className: "row" });
    row.append(parts.toggle, parts.voice, parts.video, parts.call);
    box.append(parts.people, parts.lines, parts.form, row, parts.more, parts.about);
    document.body.append(box, faces);
    parts.toggle.onclick = () => show(!open);
    parts.voice.onclick = () => own?.turn("voice");
    parts.video.onclick = () => own?.turn("video");
    parts.call.onclick = () => own?.call(!own.state.call);
    parts.writes.onclick = () => { kept.writes = kept.writes === false; keep(); own?.tell(); draw(); };
    parts.language.onchange = () => { kept.language = parts.language.value; keep(); own?.tell(); };
    parts.form.onsubmit = (e) => {
      e.preventDefault();
      const text = parts.field.value.trim();
      if (text && !own?.say(text)) return note("The chat has no connection now. Try again in a moment.");
      parts.field.value = "";
      // Opened by its key, it is for one message, and the game goes on.
      if (!text || brief) show(false);
    };
    // What is done in here is not for the game.
    for (const event of ["keydown", "keyup", "pointerdown", "mousedown", "wheel"]) box.addEventListener(event, (e) => {
      if (event === "keydown" && e.key === "Escape" && open) { e.preventDefault(); show(false); }
      e.stopPropagation();
    });
  }

  function show(yes, key = false) {
    if (!box || open === yes) return;
    open = yes;
    brief = key;
    unread = 0;
    draw();
    if (yes) {
      held = free();
      parts.lines.scrollTop = parts.lines.scrollHeight;
      parts.field.focus();
    } else {
      document.activeElement?.blur?.();
      back(held);
      held = false;
    }
  }

  function draw() {
    if (!box) return;
    box.hidden = faces.hidden = !own;
    if (!own) return;
    const { state, people, hears } = own, calling = [...people.values()].filter((p) => p.call);
    box.classList.toggle("open", open);
    for (const part of [parts.people, parts.form, parts.more, parts.about]) part.hidden = !open;
    parts.toggle.textContent = open ? "Close" : `Chat F2${unread ? ` (${unread})` : ""}`;
    parts.voice.textContent = state.voice ? "Microphone ON F4" : "Microphone off F4";
    parts.voice.ariaPressed = state.voice;
    parts.video.textContent = state.video ? "Camera ON" : "Camera off";
    parts.video.ariaPressed = state.video;
    parts.video.hidden = !open && !state.video;
    parts.call.textContent = state.call ? "Leave the call" : calling.length ? `Join the call (${calling.length})` : "Join the call";
    parts.call.hidden = !open && (state.call || !calling.length);
    parts.more.hidden = !open || !hears;
    parts.writes.textContent = own.writes ? "My speech is written here" : "My speech is not written";
    parts.writes.ariaPressed = own.writes;
    parts.language.hidden = !own.writes;
    parts.about.textContent = "In a call your voice and picture go straight to the others, whose computers then see your internet address." +
      (hears ? ` To be written down, your speech goes through the server of this game${typeof hears === "string" ? ` to ${hears}, a service that turns it into text` : ""}. The server keeps none of it.` : "");
    parts.people.replaceChildren("Here: you", ...[...people.values()].flatMap((p) => [", ", make("span", p.name + (p.voice ? " 🎤" : "") + (p.video ? " 📷" : "") + (p.call && !p.voice && !p.video ? " 🎧" : ""), { className: p.loud ? "loud" : "" })]));
  }

  /** Adds a line, or changes the one of the same speech. */
  const speeches = new Map();
  function put(name, text, kind = "", key) {
    let line = key && speeches.get(key);
    if (key && !text) { line?.remove(); speeches.delete(key); return; }
    const near = parts.lines.scrollHeight - parts.lines.scrollTop - parts.lines.clientHeight < 40;
    if (!line) {
      line = make("p");
      if (key) speeches.set(key, line);
      parts.lines.append(line);
      if (parts.lines.childElementCount > LINES) parts.lines.firstChild.remove();
      if (!open && !kind.includes("note") && !kind.includes("own")) { unread++; draw(); }
    }
    line.className = kind;
    line.replaceChildren(...(name ? [make("b", `${name}: `)] : []), text);
    clearTimeout(line.fades);
    line.fades = setTimeout(() => line.classList.add("old"), FADES);
    if (open && near) parts.lines.scrollTop = parts.lines.scrollHeight;
  }
  const note = (text) => put("", text, "note");

  addEventListener("keydown", (e) => {
    if (!own || e.repeat || (e.key !== "F2" && e.key !== "F4") || e.altKey || e.ctrlKey || e.metaKey) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "F2") show(!open, true);
    else own.turn("voice");
  }, true);

  return {
    /** Goes to the chat of a world. `address` gives where it is now, `code` is its invitation. */
    enter(address, code, name) {
      own?.leave();
      build();
      parts.lines.replaceChildren();
      speeches.clear();
      unread = 0;
      const here = own = connect({ address, code, name, kept, keep, faces, make, draw, put, note, refused: () => { if (own === here) this.leave(); } });
      draw();
    },
    leave() {
      if (!own) return;
      if (open) show(false);
      own.leave();
      own = undefined;
      draw();
    },
  };
}

function connect({ address, code, name, kept, keep, faces, make, draw, put, note, refused }) {
  const state = { call: false, voice: false, video: false }, people = new Map(), local = {};
  const me = { state, people, hears: false, get writes() { return kept.writes !== false; } };
  let socket, over = false, again = 0, you = 0, stun = [], greeted = false, ear, busy = Promise.resolve();
  const send = (what) => socket?.readyState === WebSocket.OPEN && (socket.send(what instanceof Uint8Array ? what : JSON.stringify(what)), true);
  me.tell = () => { send({ state: { ...state, language: kept.language ?? "auto" } }); listen(); };
  me.say = (text) => send({ say: text });

  function open() {
    const own = socket = new WebSocket(address());
    own.onopen = () => { if (socket === own) send({ hello: name, code }); };
    own.onmessage = ({ data }) => { if (socket === own) heard(JSON.parse(data)); };
    own.onclose = ({ code }) => {
      if (over || socket !== own) return;
      for (const id of [...people.keys()]) gone(id);
      // The server lets only those have it who are signed in.
      if (code === 4001) return refused();
      draw();
      again = setTimeout(open, 2000);
    };
  }
  function heard(what) {
    if (what.you) {
      you = what.you;
      me.hears = what.hears;
      stun = what.stun;
      for (const person of what.people) people.set(person.id, person);
      if (!greeted) for (const { name, text } of what.past) put(name, text);
      greeted = true;
      me.tell();
      meet();
    } else if (what.said) put(what.said.name, what.said.text, what.said.from === you ? "own" : "");
    else if (what.heard) {
      const { number, from, name, text, done } = what.heard;
      put(name, text, `heard${done ? "" : " begun"}${from === you ? " own" : ""}`, `${you}/${number}`);
    } else if (what.person) {
      const old = people.get(what.person.id);
      if (!old) note(`${what.person.name} is here.`);
      else if (!old.call && what.person.call && !state.call) note(`${what.person.name} is in the call. Press “Join the call” to hear them.`);
      people.set(what.person.id, Object.assign(old ?? {}, what.person));
      meet();
    } else if (what.left) {
      const old = people.get(what.left);
      if (old) note(`${old.name} left.`);
      gone(what.left);
    } else if (what.from) signal(what.from, what.signal).catch((error) => console.warn("A call:", error));
    draw();
  }

  // One way to each other person in the call. The one with the lower number begins it.
  function meet() {
    for (const person of people.values()) {
      if (state.call && person.call) { if (!person.way && you < person.id) begin(person); }
      else end(person);
      picture(person);
    }
  }
  function way(person) {
    const link = person.way = new RTCPeerConnection({ iceServers: stun.length ? [{ urls: stun }] : [] });
    const to = (signal) => { if (person.way === link) send({ to: person.id, signal }); };
    person.early = [];
    person.stream = new MediaStream();
    person.sound = new Audio();
    link.onicecandidate = ({ candidate }) => { if (candidate) to({ candidate }); };
    link.ontrack = ({ track }) => {
      if (track.kind === "audio") {
        person.sound.srcObject = new MediaStream([track]);
        person.sound.play().catch(() => note(`Click on the game to hear ${person.name}.`));
      } else { person.stream.addTrack(track); picture(person); }
    };
    link.onconnectionstatechange = () => {
      if (person.way !== link) return;
      if (link.connectionState === "connected") person.tried = 0;
      if (link.connectionState !== "failed") return;
      person.tried = (person.tried ?? 0) + 1;
      if (person.tried === 2) note(`There is no direct way to ${person.name}, so you can't hear each other. Another network may help. Text works.`);
      end(person);
      // Whoever begins it tries again, and the other one waits for that.
      setTimeout(() => { if (!over) meet(); }, 3000 * person.tried);
    };
    return { link, to };
  }
  async function begin(person) {
    const { link, to } = way(person);
    for (const kind of ["audio", "video"]) link.addTransceiver(kind, { direction: "sendrecv" });
    await give(person);
    await link.setLocalDescription();
    to({ description: link.localDescription });
  }
  async function signal(from, { description, candidate }) {
    const person = people.get(from);
    if (!person || !state.call) return;
    if (description?.type === "offer") {
      end(person);
      const { link, to } = way(person);
      await link.setRemoteDescription(description);
      for (const each of link.getTransceivers()) each.direction = "sendrecv";
      await give(person);
      await link.setLocalDescription();
      to({ description: link.localDescription });
      await late(person, link);
    } else if (description) {
      const link = person.way;
      await link?.setRemoteDescription(description);
      if (link) await late(person, link);
    } else if (candidate && person.way) {
      if (person.way.remoteDescription) await person.way.addIceCandidate(candidate);
      else person.early.push(candidate);
    }
  }
  async function late(person, link) {
    for (const candidate of person.early.splice(0)) await link.addIceCandidate(candidate).catch(() => {});
  }
  /** Sends what the person has turned on, and nothing else. */
  async function give(person) {
    for (const each of person.way?.getTransceivers() ?? []) {
      const kind = each.receiver.track.kind;
      await each.sender.replaceTrack(kind === "audio" ? local.voice ?? null : local.video ?? null);
      if (kind !== "video" || !local.video) continue;
      const how = each.sender.getParameters();
      if (how.encodings?.length) { how.encodings[0].maxBitrate = 500_000; await each.sender.setParameters(how).catch(() => {}); }
    }
  }
  function end(person) {
    if (!person.way) return;
    person.way.close();
    person.sound.srcObject = null;
    person.way = person.stream = person.sound = undefined;
    person.loud = false;
    picture(person);
  }
  function gone(id) {
    const person = people.get(id);
    people.delete(id);
    if (person) { person.video = false; end(person); picture(person); }
  }

  function tile(name, stream, mine) {
    const figure = make("figure", "", { className: mine ? "own" : "" }), video = make("video", "", { muted: true, autoplay: true, playsInline: true, srcObject: stream });
    figure.append(video, make("figcaption", name));
    faces.append(figure);
    video.play().catch(() => {});
    return figure;
  }
  function picture(person) {
    const there = person.video && person.stream?.getTracks().length;
    if (there && person.face?.firstChild.srcObject !== person.stream) { person.face?.remove(); person.face = tile(person.name, person.stream); }
    else if (!there) { person.face?.remove(); person.face = undefined; }
  }

  me.call = (yes) => {
    if (state.call === yes) return;
    state.call = yes;
    if (!yes) { drop("voice"); drop("video"); }
    me.tell();
    meet();
    draw();
  };
  function drop(kind) {
    local[kind]?.stop();
    local[kind] = undefined;
    state[kind] = false;
    if (kind === "video") { me.face?.remove(); me.face = undefined; }
  }
  /** Turns the microphone or the camera on or off. One after the other, as a browser may ask first. */
  me.turn = (kind) => busy = busy.then(async () => {
    if (over) return;
    if (state[kind]) drop(kind);
    else {
      const what = kind === "voice" ? { audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true } }
        : { video: { width: { ideal: 640 }, height: { ideal: 480 }, frameRate: { ideal: 24, max: 30 } } };
      let track;
      try {
        if (!navigator.mediaDevices) throw new Error("the page must be open by https");
        [track] = (await navigator.mediaDevices.getUserMedia(what)).getTracks();
      } catch (error) { return note(`The ${kind === "voice" ? "microphone" : "camera"} can't be used: ${error.message}`); }
      if (over) return track.stop();
      local[kind] = track;
      state[kind] = true;
      // The person may pull it out, or take the permission back.
      track.onended = () => { if (local[kind] === track) me.turn(kind); };
      // Before any of it goes there.
      if (kind === "voice" && me.writes && typeof me.hears === "string" && kept.told !== me.hears) {
        note(`What you say is written here by ${me.hears}, a service that gets your speech for it. You can turn that off in the chat, F2.`);
        kept.told = me.hears;
        keep();
      }
      if (kind === "video") me.face = tile("You", new MediaStream([track]), true);
      me.call(true);
    }
    me.tell();
    draw();
    for (const person of people.values()) await give(person).catch(() => {});
  }).catch((error) => {
    // Never on without a way to turn it off.
    drop(kind);
    me.tell();
    draw();
    note(`The ${kind === "voice" ? "microphone" : "camera"} is off, as something went wrong: ${error.message}`);
  });

  /** Sends one's speech to be written down, while the microphone is on and the person wants that. */
  function listen() {
    const track = state.voice && me.hears && me.writes ? local.voice : undefined;
    if (ear?.track === track) return;
    ear?.close();
    ear = undefined;
    if (!track) return;
    const own = ear = { track, close() { over = true; void audio.close(); send({ end: true }); } }, audio = new AudioContext();
    let over = false;
    audio.audioWorklet.addModule("speaker.js").then(() => {
      if (over) return;
      const node = new AudioWorkletNode(audio, "ear", { numberOfOutputs: 0 }), cut = speech(audio.sampleRate);
      node.port.onmessage = ({ data }) => { if (ear === own) for (const what of cut(data)) send(what); };
      audio.createMediaStreamSource(new MediaStream([track])).connect(node);
      void audio.resume();
    }).catch((error) => note(`Speech can't be written down: ${error.message}`));
  }

  const loud = setInterval(() => {
    let changed = false;
    for (const person of people.values()) {
      const level = person.voice && person.way?.getReceivers().find((r) => r.track.kind === "audio")?.getSynchronizationSources()[0]?.audioLevel || 0;
      if (person.loud !== level > 0.02) { person.loud = level > 0.02; person.face?.classList.toggle("loud", person.loud); changed = true; }
    }
    if (changed) draw();
  }, 250);

  me.leave = () => {
    over = true;
    clearTimeout(again);
    clearInterval(loud);
    state.call = false;
    drop("voice");
    drop("video");
    listen();
    for (const id of [...people.keys()]) gone(id);
    socket?.close();
  };
  open();
  return me;
}

/** Cuts what a microphone gives into pieces of speech: samples for the server, and `end` after each.
    What is only the noise of a room is never sent. */
export function speech(rate) {
  let floor = 0.004, speaks = false, quiet = 0, rest = 0, sum = 0, many = 0, before = [];
  const step = rate / RATE;
  /** Whole samples at the lower rate, each the mean of those it stands for. */
  function lower(samples) {
    const out = [];
    for (const sample of samples) {
      sum += sample; many++; rest++;
      if (rest >= step) { rest -= step; out.push(Math.max(-1, Math.min(1, sum / many)) * 32767); sum = many = 0; }
    }
    return new Uint8Array(Int16Array.from(out).buffer);
  }
  return (samples) => {
    const seconds = samples.length / rate, part = lower(samples);
    const level = Math.hypot(...samples) / Math.sqrt(samples.length);
    const now = level > Math.max(0.008, floor * 3);
    // The noise of the room is learned slowly upwards and at once downwards.
    floor = level < floor ? level * 0.2 + floor * 0.8 : floor + (Math.min(level, 0.05) - floor) * seconds * (speaks ? 0.02 : 0.3);
    if (!speaks) {
      before.push(part);
      if (before.length * seconds > 0.35) before.shift();
      if (!now) return [];
      speaks = true;
      quiet = 0;
      return before.splice(0);
    }
    quiet = now ? 0 : quiet + seconds;
    if (quiet < 0.7) return [part];
    speaks = false;
    return [part, { end: true }];
  };
}
