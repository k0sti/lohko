// The account belongs to the player. A game's script never sees the session or admin controls.
export function roomLink(invite, origin) {
  try {
    const page = new URL(invite);
    if (page.origin !== origin || page.pathname !== "/app.html") return;
    const link = new URLSearchParams(page.hash.slice(1)).get("visit");
    return socketRoom(link, origin) ? link : undefined;
  } catch { return; }
}

export function socketRoom(link, origin) {
  try {
    const url = new URL(link);
    const server = new URL(origin);
    server.protocol = server.protocol === "https:" ? "wss:" : "ws:";
    if (url.origin !== server.origin || url.username || url.password || !url.hash.slice(1)) return;
    return /^\/rooms\/([a-zA-Z0-9_-]+)\/socket$/.exec(url.pathname)?.[1];
  } catch { return; }
}

export async function request(path, data) {
  const response = await fetch(path, {
    method: data === undefined ? "GET" : "POST", credentials: "same-origin", redirect: "error", cache: "no-store",
    headers: data === undefined ? {} : { "Content-Type": "application/json" },
    body: JSON.stringify(data),
  });
  if (response.status === 202) return null;
  if (!response.ok) throw Object.assign(new Error("Room request failed"), { status: response.status });
  return response.status === 204 ? {} : response.json();
}

export function mountRooms({ join, leave }) {
  const box = document.createElement("div");
  box.id = "lohko-account";
  document.body.append(box);
  const root = box.attachShadow({ mode: "open" });
  root.innerHTML = `
    <style>
      :host{position:fixed;left:12px;top:12px;z-index:5;font:15px/1.45 system-ui;color:var(--ink)}
      button,input,select{font:inherit;color:inherit;background:var(--panel);border:1px solid var(--line);border-radius:8px;padding:8px 12px;min-width:0}
      button{cursor:pointer} button:hover{border-color:var(--accent)}
      #icon{display:grid;place-items:center;overflow:hidden;padding:0;border-radius:50%;width:44px;height:44px}
      img{width:100%;height:100%;object-fit:cover}
      aside{margin-top:6px;max-height:calc(100dvh - 100px);overflow:auto;width:min(300px,calc(100vw - 56px));background:var(--panel);border:1px solid var(--line);border-radius:12px;box-shadow:0 12px 30px #0002;padding:14px;overflow-wrap:anywhere}
      aside:not([hidden]){display:grid;gap:8px} p,h2{margin:0} h2{font-size:17px}
      button.primary{background:var(--accent);color:var(--bg)} button.stop{color:#c24030}
      ul{margin:0;padding-left:22px}
    </style>
    <button id="icon" aria-expanded="false" aria-label="Log in to Kota"></button>
    <aside hidden aria-label="Kota account"></aside>`;
  const icon = root.querySelector("#icon"), menu = root.querySelector("aside");
  let person, active, claim, popup, busy = false, generation = 0;
  function account(value) {
    person = value;
    icon.setAttribute("aria-label", person ? "Account menu" : "Log in to Kota");
    icon.title = person?.name || "Log in to Kota";
    icon.textContent = person ? person.name?.[0] || "K" : "";
    if (!person) {
      icon.innerHTML = '<svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><circle cx="12" cy="8" r="4"/><path d="M4 21a8 8 0 0 1 16 0"/></svg>';
    } else if (person.picture?.startsWith("https://")) {
      const img = document.createElement("img");
      img.referrerPolicy = "no-referrer";
      img.alt = "";
      img.onload = () => { if (value === person) icon.replaceChildren(img); };
      img.src = person.picture;
    }
  }
  function show(visible) {
    menu.hidden = !visible;
    icon.setAttribute("aria-expanded", String(visible));
    menu.replaceChildren();
  }
  function put(tag, text) {
    const item = document.createElement(tag);
    item.textContent = text;
    menu.append(item);
    return item;
  }
  async function act(work) {
    if (busy) return;
    busy = true;
    const before = generation;
    try { await work(() => before === generation); }
    catch (e) {
      if (before !== generation) return;
      if (e.status === 401) account(null);
      show(true);
      put("p", e.status === 401 ? "Log in again to continue." :
        e.status === 403 ? "Only the owner can manage this game." : "Could not reach this game. Try again.");
      button("Close", () => show(false));
    } finally { busy = false; }
  }
  function button(label, work, css = "") {
    const b = put("button", label);
    b.className = css;
    b.onclick = () => act(work);
  }
  async function login(current) {
    popup = window.open("about:blank", "_blank");
    if (!popup) {
      show(true);
      put("p", "Allow pop-ups to sign in with Kota.");
      return;
    }
    popup.opener = null;
    const start = await request("/auth/start", {});
    if (!current()) return popup.close();
    if (new URL(start.url).protocol !== "https:") throw new Error("Invalid sign-in link");
    claim = start.claim;
    popup.location.replace(start.url);
    pending();
  }
  function pending() {
    show(true);
    put("p", "Finish signing in with Kota, then return here.");
    button("Check sign-in", finish);
    button("Cancel", () => { claim = null; popup?.close(); show(false); });
  }
  async function finish(current) {
    if (!claim) return;
    const result = await request("/auth/finish", { claim });
    if (!current()) return;
    if (!result) return pending();
    claim = null;
    popup?.close();
    account(result.person);
    show(false);
  }
  async function inspect(current) {
    const id = active;
    const info = await request("/rooms/" + id);
    if (!current() || active !== id) return;
    show(true);
    put("h2", "Admin panel");
    const link = put("input", "");
    link.readOnly = true;
    link.value = info.invite;
    link.setAttribute("aria-label", "Invite link");
    button("Copy invite link", async () => {
      link.select();
      try { await navigator.clipboard.writeText(info.invite); }
      catch { put("p", "Copy the selected link."); }
    });
    put("strong", info.rosterAvailable === false ? "Player list unavailable" : "Players (" + info.players.length + ")");
    const list = put("ul", "");
    for (const player of info.players) {
      const name = document.createElement("li");
      name.textContent = player.name || "Player " + player.id;
      list.append(name);
    }
    button("Refresh", inspect);
    button("Stop game", async valid => {
      if (!confirm("Stop the game for everyone?")) return;
      await request("/rooms/" + id + "/stop", {});
      if (!valid() || active !== id) return;
      active = null;
      leave();
      show(false);
    }, "stop");
    button("Back", openMenu);
  }
  async function openMenu(current) {
    const me = await request("/auth/me");
    if (!current()) return;
    account(me);
    show(true);
    put("h2", me.name || "Kota");
    if (active) {
      try {
        await request("/rooms/" + active);
        if (!current()) return;
        button("Admin panel", inspect);
      } catch (e) { if (![403,404].includes(e.status)) throw e; }
    } else {
      button("Host a game", async valid => {
        const games = await request("/games");
        if (!valid()) return;
        show(true);
        put("h2", "Choose a game");
        for (const game of games) button(game.name, async here => {
          const info = await request("/rooms", { game: game.id });
          if (!here()) return;
          const link = roomLink(info.invite, location.origin);
          if (!link) throw new Error("Unrecognized invitation");
          active = info.id;
          show(false);
          join(link, me.name || "");
        }, "primary");
        button("Back", openMenu);
      });
    }
    if (!current()) return;
    button("Log out", async () => {
      await request("/auth/logout", {});
      account(null);
      show(false);
    });
  }
  icon.onclick = () => {
    if (!menu.hidden) { generation++; show(false); return; }
    if (claim) pending();
    else act(person ? openMenu : login);
  };
  root.addEventListener("keydown", event => {
    if (event.key === "Escape") { generation++; show(false); icon.focus(); }
    event.stopPropagation();
  });
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) { if (!popup || popup.closed) generation++; account(null); show(false); }
    else if (!claim) refresh();
  });
  window.addEventListener("focus", () => { if (claim) act(finish); });
  function refresh() {
    const before = generation;
    request("/auth/me").then(me => { if (generation === before && !busy) account(me); }).catch(() => {});
  }
  account(null);
  refresh();
  return link => {
    generation++;
    active = socketRoom(link, location.origin);
    show(false);
  };
}
