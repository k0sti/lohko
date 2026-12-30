import { expect, test } from "bun:test";
import { createHash } from "node:crypto";
import { RoomAuth, network } from "./room-auth";

const origin = "https://play.example";
const kota = "https://kota.example";
const key = "a".repeat(64);

function fixture(more: object = {}) {
  const calls: string[] = [];
  const api = {
    key, challenge: "", lasts: 3600, stopped: false, broken: false, delay: Promise.resolve(),
    async request(url: string, init: RequestInit) {
      expect(url.startsWith(kota + "/api/apps/identity/v1/")).toBe(true);
      expect(init.redirect).toBe("error");
      const action = url.split("/").pop()!;
      calls.push(action);
      if (action === "token") {
        const {code, code_verifier, redirect_uri} = JSON.parse(String(init.body));
        expect(code).toBe("approved");
        expect(redirect_uri).toBe(origin + "/auth/callback");
        expect(createHash("sha256").update(code_verifier).digest("base64url")).toBe(api.challenge);
        return Response.json({ token_type: "Bearer", access_token: "private", expires_in: api.lasts });
      }
      expect(new Headers(init.headers).get("authorization")).toBe("Bearer private");
      if (action === "revoke") return new Response(null, {status: 204});
      expect(action).toBe("me");
      await api.delay;
      if (api.broken) return new Response(null, {status: 503});
      if (api.stopped) return new Response(null, {status: 401});
      return Response.json({ key: api.key, name: "Player", picture: "/pictures/me.png", secret: "private" });
    },
  };
  const auth = new RoomAuth({ origin, kota, request: api.request, ...more });
  async function get(path: string, headers = {}) {
    return (await auth.handle(new Request(origin + path, { headers })))!;
  }
  async function post(path: string, body: unknown, headers: HeadersInit = {origin}) {
    return (await auth.handle(new Request(origin + "/auth/" + path, {
      method: "POST", headers: { "content-type": "application/json", ...headers }, body: JSON.stringify(body),
    })))!;
  }
  async function start(native = false) {
    const s = await post("start", {native}, native ? {} : {origin});
    const {url, claim} = await s.json();
    const params = new URL(url).searchParams;
    api.challenge = params.get("code_challenge")!;
    expect(url.includes(claim)).toBe(false);
    const cookie = s.headers.get("set-cookie")?.split(";")[0];
    const callback = "/auth/callback?" + new URLSearchParams({state:params.get("state")!,code:"approved",iss:kota});
    return {callback, claim, cookie};
  }
  return { auth, get, post, start, calls, api };
}

test("web login binds the browser and issuer and never returns a grant to JS", async () => {
  const {auth, get, post, start, calls, api} = fixture();
  expect(await auth.account(new Request(origin))).toBeNull();
  expect((await post("start", {}, {origin:"https://other.example"})).status).toBe(403);
  const { callback, claim, cookie } = await start();
  expect((await post("finish", {claim}, {origin,cookie})).status).toBe(202);
  expect((await get(callback)).status).toBe(403);
  expect((await get(callback.replace("kota.example","wrong.example"), {cookie})).status).toBe(400);
  expect((await get(callback, {cookie})).status).toBe(200);
  expect((await get(callback, {cookie})).status).toBe(403);
  expect((await post("finish", {claim})).status).toBe(403);
  expect(calls).toEqual([]);
  const done = await post("finish", {claim}, {origin,cookie});
  expect(await done.json()).toEqual({person:{key,name:"Player",picture:kota+"/pictures/me.png"}});
  expect((await post("finish", {claim}, {origin,cookie})).status).toBe(403);
  const set = done.headers.getSetCookie()[0];
  expect(set).toContain("Secure; HttpOnly");
  const headers = {cookie:set.split(";")[0]};
  expect(await auth.account(new Request(origin, {headers}))).toBe(key);
  api.stopped = true;
  expect(await auth.account(new Request(origin, {headers}))).toBeNull();
  expect((await get("/auth/me",headers)).status).toBe(401);
  expect(calls).toEqual(["token","me","me","me"]);
});

test("a page that signs in without another window gets the browser back, and nobody else does", async () => {
  const {auth, get, post, api} = fixture();
  for (const back of ["//else.example/", "https://else.example/", "/a/../b/", "/\\else.example/", "/plaza", "/", "/plaza/?x", "/plaza/\n", 7, null])
    expect((await post("start", {back})).status).toBe(400);
  expect((await post("start", {native:true, back:"/plaza/"}, {})).status).toBe(400);
  for (const given of [{code:"approved"}, {error:"access_denied"}]) {
    const begun = await post("start", {back:"/plaza/"});
    const {url, claim} = await begun.json(), params = new URL(url).searchParams;
    api.challenge = params.get("code_challenge")!;
    const cookie = begun.headers.getSetCookie().map(c => c.split(";")[0]).join("; ");
    const callback = "/auth/callback?" + new URLSearchParams({state:params.get("state")!, iss:kota, ...given} as any);
    expect((await get(callback)).status).toBe(403);
    // Coming back is enough, also in another tab, which knows nothing of the claim.
    const gone = await get(callback, {cookie});
    expect([gone.status, gone.headers.get("location")]).toEqual([303, origin + "/plaza/"]);
    const session = gone.headers.getSetCookie().find(c => c.startsWith("__Host-lohko-session="));
    expect(!!session).toBe(!!given.code);
    if (session) {
      expect(session).toContain("Secure; HttpOnly");
      expect(await auth.account(new Request(origin, {headers: {cookie: session.split(";")[0]}}))).toBe(key);
    }
    expect((await post("finish", {claim}, {origin, cookie})).status).toBe(403);
    // The same address again, as by the way back in the browser, leads to the game and signs nobody in.
    const again = await get(callback, {cookie});
    expect([again.status, again.headers.get("location")]).toEqual([303, origin + "/plaza/"]);
    expect(again.headers.getSetCookie().some(c => c.startsWith("__Host-lohko-session="))).toBe(false);
  }
});

test("whoever takes long at Kota is still signed in, and later at least gets back to the game", async () => {
  const {get, post, api} = fixture(), now = Date.now;
  try {
    for (const [minutes, signed] of [[16, true], [30, false]] as const) {
      const begun = await post("start", {back:"/plaza/"}), params = new URL((await begun.json()).url).searchParams;
      api.challenge = params.get("code_challenge")!;
      const set = begun.headers.getSetCookie(), cookie = set.map(c => c.split(";")[0]).join("; ");
      expect(Number(/Max-Age=(\d+)/.exec(set.find(c => c.includes("pending"))!)![1])).toBeGreaterThan(16 * 60);
      Date.now = () => now() + minutes * 60_000;
      const back = await get("/auth/callback?" + new URLSearchParams({state:params.get("state")!, iss:kota, code:"approved"}), {cookie});
      expect([back.status, back.headers.get("location")]).toEqual([303, origin + "/plaza/"]);
      expect(back.headers.getSetCookie().some(c => c.startsWith("__Host-lohko-session="))).toBe(signed);
      Date.now = now;
    }
  } finally { Date.now = now; }
});

test("a return that leads nowhere is told in words, and never sends to another server", async () => {
  const {get} = fixture(), callback = "/auth/callback?" + new URLSearchParams({state:"gone", iss:kota, code:"approved"});
  for (const cookie of ["", "__Host-lohko-back=//else.example/", "__Host-lohko-back=https://else.example/"]) {
    const answer = await get(callback, cookie ? {cookie} : {});
    expect([answer.status, answer.headers.get("location")]).toEqual([400, null]);
    expect(answer.headers.get("content-type")).toContain("text/html");
    expect(await answer.text()).toContain('<a href="/">');
  }
});

test("trying again and again to sign in doesn't use up the sign-ins of a client", async () => {
  const {post} = fixture({ clientHeader: "x-real-ip" });
  let cookie = "";
  for (let i = 0; i < 20; i++) {
    const begun = await post("start", {back:"/plaza/"}, {origin, "x-real-ip":"192.0.2.1", ...cookie ? {cookie} : {}});
    expect(begun.status).toBe(200);
    cookie = begun.headers.getSetCookie().map(c => c.split(";")[0]).join("; ");
  }
});

test("native pairing requires browser PIN, pins identity and rejects cookie substitution", async () => {
  const {auth, get, post, start, api} = fixture();
  const {callback, claim} = await start(true);
  const code = /<b>(\d{6})<\/b>/.exec(await (await get(callback)).text())![1];
  expect((await post("finish", {claim}, {})).status).toBe(403);
  expect((await post("finish", {claim,code})).status).toBe(403);
  const {session} = await (await post("finish",{claim,code},{})).json();
  const request = new Request(origin, {headers:{authorization:"Bearer "+session}});
  expect(await auth.account(request)).toBe(key);
  expect((await get("/auth/me",{cookie:"__Host-lohko-session="+session})).status).toBe(401);
  api.key = "b".repeat(64);
  expect(await auth.account(request)).toBeNull();
});

test("logout invalidates pending account reads before revoke", async () => {
  const {auth, get, post, start, calls, api} = fixture();
  const {callback, claim, cookie} = await start();
  await get(callback,{cookie});
  const done = await post("finish",{claim},{origin,cookie});
  const headers = {origin,cookie:done.headers.getSetCookie()[0].split(";")[0]};
  let release!: () => void;
  api.delay = new Promise<void>(resolve => release = resolve);
  const loggedOut: string[] = [];
  auth.onLogout(ref => loggedOut.push(ref));
  const req = new Request(origin, { headers });
  const ref = auth.sessionId(req)!;
  expect(ref).toBeTruthy();
  expect(headers.cookie.includes(ref)).toBe(false);
  const pending = auth.account(req);
  expect((await post("logout",{},headers)).status).toBe(200);
  release();
  expect(await pending).toBeNull();
  expect(auth.sessionId(req)).toBeUndefined();
  expect(loggedOut).toEqual([ref]);
  expect(calls).toEqual(["token","me","me","revoke"]);
});

test("failed pairing attempts consume the claim without ever exchanging a grant", async () => {
  const { get, post, start, calls } = fixture();
  const { callback, claim } = await start(true);
  const code = /<b>(\d{6})<\/b>/.exec(await (await get(callback)).text())![1];
  for (let i = 0; i < 5; i++) {
    expect((await post("finish", { claim, code: "invalid" }, {})).status).toBe(403);
  }
  expect((await post("finish", { claim, code }, {})).status).toBe(403);
  expect(calls).toEqual([]);
});

test("no cached account if Kota cannot be reached", async () => {
  const { auth, get, post, start, api } = fixture();
  const { callback, claim, cookie } = await start();
  await get(callback, { cookie });
  const result = await post("finish", { claim }, { origin, cookie });
  const headers = { cookie: result.headers.getSetCookie()[0].split(";")[0] };
  const request = new Request(origin, { headers });
  api.broken = true;
  await expect(auth.account(request)).rejects.toThrow();
  api.broken = false;
  // Kota was away, and they are still signed in.
  expect(await auth.account(request)).toBe(key);
  api.delay = Promise.reject(new Error("offline"));
  await expect(auth.account(request)).rejects.toThrow("offline");
});

test("many questions at once are one question to Kota", async () => {
  const { auth, get, post, start, calls } = fixture();
  const { callback, claim, cookie } = await start();
  await get(callback, { cookie });
  const result = await post("finish", { claim }, { origin, cookie });
  const request = new Request(origin, { headers: { cookie: result.headers.getSetCookie()[0].split(";")[0] } });
  const before = calls.length;
  const all = await Promise.all(Array.from({ length: 50 }, () => auth.account(request)));
  expect(all.every(k => k === key)).toBe(true);
  expect(calls.length).toBe(before + 1);
});

test("one client can't take all sign-ins, and one account not all sessions", async () => {
  const { auth, get, post, start } = fixture({ clientHeader: "x-real-ip" });
  const ask = (ip: string) => post("start", {}, { origin, "x-real-ip": ip });
  for (let i = 0; i < 8; i++) expect((await ask("2001:db8:1:2::" + i)).status).toBe(200);
  expect((await ask("2001:db8:1:2:ffff::1")).status).toBe(429);
  expect((await ask("192.0.2.1")).status).toBe(200);
  // Nor with the many networks that some have.
  let more = 0;
  for (let i = 3; i < 60; i++) if ((await ask(`2001:db8:1:${i}::1`)).ok) more++;
  expect(more).toBe(24);
  expect(["2001:db8::13", "2001:DB8:0:0::1", "::1", "::ffff:192.0.2.1", "192.0.2.1", "fe80::1%eth0", "odd:", ""].map(network))
    .toEqual(["2001:db8:0:0", "2001:db8:0:0", "0:0:0:0", "192.0.2.1", "192.0.2.1", "fe80:0:0:0", "odd:", ""]);
  const sessions: Request[] = [];
  for (let i = 0; i < 9; i++) {
    const { callback, claim, cookie } = await start();
    await get(callback, { cookie });
    const result = await post("finish", { claim }, { origin, cookie });
    sessions.push(new Request(origin, { headers: { cookie: result.headers.getSetCookie()[0].split(";")[0] } }));
  }
  expect(sessions.map(s => auth.sessionId(s) !== undefined)).toEqual([false, ...Array(8).fill(true)]);
});

test("a session lasts as long as Kota says, up to 12 hours", async () => {
  for (const [given, hours] of [[3600, 1], [12 * 3600, 12], [48 * 3600, 12]]) {
    const { get, post, start, api } = fixture();
    api.lasts = given;
    const { callback, claim, cookie } = await start();
    await get(callback, { cookie });
    const set = (await post("finish", { claim }, { origin, cookie })).headers.getSetCookie()[0];
    expect(Math.round(Number(/Max-Age=(\d+)/.exec(set)![1]) / 360) / 10).toBe(hours);
  }
});

test("sessions in use are checked with Kota, and end only when it says so", async () => {
  const { auth, get, post, start, calls, api } = fixture();
  const { callback, claim, cookie } = await start();
  await get(callback, { cookie });
  const done = await post("finish", { claim }, { origin, cookie });
  const req = new Request(origin, { headers: { cookie: done.headers.getSetCookie()[0].split(";")[0] } });
  const ref = auth.sessionId(req)!, ended: string[] = [];
  auth.onLogout((session) => ended.push(session));
  const before = calls.length;
  await auth.check(new Set(["nobody's"]));
  expect(calls.length).toBe(before);
  await auth.check(new Set([ref]));
  expect(calls.slice(before)).toEqual(["me"]);
  // Kota is away for a moment, which says nothing about them.
  api.broken = true;
  await auth.check(new Set([ref]));
  api.broken = false;
  expect([ended, auth.sessionId(req)]).toEqual([[], ref]);
  api.stopped = true;
  await auth.check(new Set([ref]));
  expect([ended, auth.sessionId(req)]).toEqual([[ref], undefined]);
});

test("only the popup may close itself, and each sign-in page allows exactly its own inline content", async () => {
  const {get, start} = fixture();
  const popup = await start(), native = await start(true);
  for (const [kind, response] of [
    ["expired", await get("/auth/callback?state=%3Cimg%3E")],
    ["popup", await get(popup.callback, {cookie: popup.cookie})],
    ["native", await get(native.callback)],
  ] as const) {
    const html = await response.text();
    expect(response.headers.get("cache-control")).toBe("no-store");
    expect(response.headers.get("referrer-policy")).toBe("no-referrer");
    expect(html).toContain('<meta name="viewport"');
    expect(html).toContain('<a href="/">Back to the game</a>');
    expect(html).not.toContain("<img>");
    expect(html.includes("Never share it.")).toBe(kind === "native");
    const style = /<style>([^<]+)<\/style>/.exec(html)![1];
    const digest = (s: string) => "'sha256-" + createHash("sha256").update(s).digest("base64") + "'";
    expect(html.match(/<script>.*?<\/script>/g) ?? []).toEqual(kind === "popup" ? ["<script>window.close()</script>"] : []);
    expect(response.headers.get("content-security-policy")).toBe(
      "default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; style-src " + digest(style) +
      (kind === "popup" ? "; script-src " + digest("window.close()") : ""));
  }
});

test("an immediate Kota approval in a returning browser still goes through the popup", async () => {
  for (const previous of ["", "__Host-lohko-session=expired; __Host-lohko-back=/plaza/"]) {
    const {get, post, start, calls} = fixture();
    const old = await start();
    const before = previous ? previous + "; " + old.cookie : "";
    expect((await get("/auth/me", {cookie: before})).status).toBe(401);
    const begun = await post("start", {}, {origin, cookie: before});
    const pending = begun.headers.getSetCookie()[0].split(";")[0];
    const state = new URL((await begun.json()).url).searchParams.get("state")!;
    const callback = "/auth/callback?" + new URLSearchParams({state, iss:kota, code:"approved"});
    const cookie = [previous, pending].filter(Boolean).join("; ");
    if (previous) {
      // The old attempt is gone. The remembered game is only a way back.
      for (const answer of [await get(old.callback, {cookie}), await get(callback, {cookie: before})]) {
        expect([answer.status, answer.headers.get("location")]).toEqual([303, origin + "/plaza/"]);
        expect(answer.headers.getSetCookie()).toEqual([]);
      }
    }
    const answer = await get(callback, {cookie});
    expect(answer.status).toBe(200);
    expect(await answer.text()).toContain("Return to Lohko");
    expect(calls).toEqual([]);
  }
});
