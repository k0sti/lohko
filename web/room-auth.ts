// The server holds Kota's identity-only grant. Lohko clients only receive an
// opaque, process-local session. Every protected operation calls account().
import { createHash, randomBytes, randomInt } from "node:crypto";

type Options = {
  origin: string;
  kota: string;
  clientId?: string;
  /** The header in which the proxy says whose request it is, such as `x-real-ip`. Only the proxy
      may set it. With it, nobody can take all sign-ins from the others. */
  clientHeader?: string;
  request?: (url: string, init: RequestInit) => Promise<Response>;
};
type Login = {
  client: string;
  native: boolean;
  state: string;
  verifier: string;
  /** The page here that signs in without another window. The browser goes back to it. */
  back?: string;
  expires: number;
  code?: string;
  pin?: string;
  attempts: number;
};
type Person = { key: string; name: string; picture: string };
type Session = { asking?: Promise<Person | null>; ref: string; timeout: ReturnType<typeof setTimeout>; token: string; key: string; name: string; expires: number; native: boolean };

const LOGINS = 1024, LOGINS_EACH = 8, LOGINS_NEAR = 32, SESSIONS = 8192, SESSIONS_EACH = 8;
/** Seconds that a session lasts at most, if Kota gives as long: see ACCESS_SECS in its identity.rs. */
const LASTS = 12 * 3600;
const pending = "__Host-lohko-pending";
const session = "__Host-lohko-session";
/** Where a browser was when it went to Kota. Not a secret: it only leads back when nothing else does. */
const returns = "__Host-lohko-back";
/** Only the page of a game here, and never another server. */
const GAME = /^\/[a-z0-9-]+\/$/;
/** Seconds that a sign-in may take. In place of the page there is time for the email of Kota, whose
    link is good for 15 minutes. */
const WINDOW = 300, PLACE = 1200;
const random = () => randomBytes(32).toString("hex");
const headers = { "Cache-Control": "no-store", "Referrer-Policy": "no-referrer" };

function json(value: unknown, status = 200, cookie?: string) {
  const h = new Headers(headers);
  if (cookie) h.append("Set-Cookie", cookie);
  return Response.json(value, { status, headers: h });
}

function cookie(name: string, value: string, seconds: number) {
  return `${name}=${value}; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=${seconds}`;
}

function readCookie(req: Request, name: string) {
  const values = req.headers.get("cookie")?.split(";").map(s => s.trim())
    .filter(s => s.startsWith(name + "="));
  return values?.length === 1 ? values[0].slice(name.length + 1) : "";
}

/** An address of version 4, or the first half of one of version 6: a home has all that begin so. */
export function network(address: string) {
  const old = /^(?:::ffff:)?(\d+(?:\.\d+){3})$/i.exec(address)?.[1];
  if (old || !address.includes(":")) return old ?? address;
  // This writes the same address always in the same way.
  const same = URL.parse(`http://[${address.replace(/%.*/, "")}]`)?.hostname.slice(1, -1);
  if (!same) return address;
  const [first, last] = same.split("::").map(half => half.split(":").filter(Boolean));
  const zeros = last ? Array(8 - first.length - last.length).fill("0") : [];
  return [...first, ...zeros, ...last ?? []].slice(0, 4).join(":");
}

const style = `
:root { color-scheme: light dark; --pond: #16211e; --bank: #1b2925; --spruce: #2f5a3c; --leaf: #c4d1c0; --amber: #ffb347;
  --sky: #dceef8; --ground: #e6efdf; --card: white; --ink: var(--pond); --soft: #40594e; --button: var(--spruce); --label: white; --blue: #246086; }
@media (prefers-color-scheme: dark) {
  :root { --sky: #18364a; --ground: var(--pond); --card: var(--bank); --ink: #e9efe6; --soft: var(--leaf);
    --button: var(--leaf); --label: var(--pond); --blue: #9bd5ff; }
}
* { box-sizing: border-box; }
body { margin: 0; min-height: 100vh; min-height: 100svh; display: grid; place-items: center; padding: 16px;
  background: radial-gradient(ellipse at top right, var(--sky), transparent 70%), var(--ground);
  font: 1.0625rem/1.55 system-ui, sans-serif; color: var(--ink); text-align: center; }
main { width: min(100%, 27rem); min-width: 0; overflow-wrap: anywhere; padding: clamp(24px, 6vw, 44px);
  background: var(--card); border-radius: 24px; box-shadow: 0 16px 54px #102d2321; }
header { display: flex; align-items: center; justify-content: center; gap: 10px; font-size: 1.25rem; font-weight: 750; }
header::before { content: ""; width: 26px; height: 26px; border-radius: 7px;
  background: linear-gradient(90deg, var(--amber) 50%, var(--blue) 50%) top / 100% 50% no-repeat, var(--spruce); }
h1 { margin: 24px 0 12px; font-size: clamp(1.55rem, 6vw, 2rem); line-height: 1.16; text-wrap: balance; }
p { margin: 0; color: var(--soft); text-wrap: pretty; }
b { display: block; margin-top: 16px; font: bold clamp(2rem, 10vw, 3rem)/1.3 monospace;
  letter-spacing: .12em; padding-left: .12em; color: var(--blue); user-select: all; }
a { display: block; margin-top: 28px; padding: 13px; border-radius: 12px; text-decoration: none;
  background: var(--button); color: var(--label); font-weight: 650; }
a:hover { text-decoration: underline; }
a:focus-visible { outline: 3px solid var(--blue); outline-offset: 4px; }
`;
const closePopup = "window.close()";
const hash = (source: string) => "'sha256-" + createHash("sha256").update(source).digest("base64") + "'";

function page(status: number, title: string, message: string, action?: "close" | { pin: string }) {
  const heading = Bun.escapeHTML(title);
  const policy = `default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; style-src ${hash(style)}`;
  return new Response(`<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>${heading} · Lohko</title><style>${style}</style>
<main><header>Lohko</header><h1>${heading}</h1>
<p>${Bun.escapeHTML(message)}</p>
${typeof action === "object" ? `<b>${Bun.escapeHTML(action.pin)}</b>` : ""}
<a href="/">Back to the game</a></main>
${action === "close" ? `<script>${closePopup}</script>` : ""}</html>`, {
    status, headers: { ...headers, "Content-Type": "text/html; charset=utf-8",
      "Content-Security-Policy": action === "close" ? policy + "; script-src " + hash(closePopup) : policy },
  });
}

function told(status: number) {
  return page(status, "Sign-in didn’t finish", "You may have run out of time. Go back to the game and try again.");
}

function failure(status: number) {
  return json({ error: "Sign-in unavailable" }, status);
}

export class RoomAuth {
  private logins = new Map<string, Login>();
  private sessions = new Map<string, Session>();
  private onEnd?: (session: string) => void;
  private id: string;
  private callback: string;
  private api: string;

  constructor(private options: Options) {
    for (const origin of [options.origin, options.kota]) {
      const url = new URL(origin);
      if (url.origin !== origin || url.protocol !== "https:") throw Error("Expected an HTTPS origin");
    }
    this.id = options.clientId ?? "lohko";
    this.callback = options.origin + "/auth/callback";
    this.api = options.kota + "/api/apps/identity/v1";
  }

  // Session references let the socket owner close restricted connections
  // on expiry/logout without holding a reusable client credential.
  onLogout(callback: (session: string) => void) {
    this.onEnd = callback;
  }

  sessionId(req: Request) {
    return this.lookup(req)?.info.ref;
  }

  /** As it was when they signed in. */
  name(req: Request) {
    return this.lookup(req)?.info.name;
  }

  /** Whose session it was when they signed in, without asking Kota whether it still is. */
  holder(req: Request) {
    return this.lookup(req)?.info.key;
  }

  private end(id: string) {
    const info = this.sessions.get(id);
    if (!info) return;
    this.sessions.delete(id);
    clearTimeout(info.timeout);
    this.onEnd?.(info.ref);
  }

  private call(path: string, init: RequestInit) {
    return (this.options.request ?? fetch)(this.api + path, {
      ...init, redirect: "error", credentials: "omit", signal: AbortSignal.timeout(5000),
    });
  }

  /** Who asks, or nothing if nobody tells. */
  client(req: Request) {
    return this.options.clientHeader ? network(req.headers.get(this.options.clientHeader)?.trim() ?? "") : "";
  }

  private start(native: boolean, client: string, back?: string, before?: string) {
    // A browser has one at a time, as its cookie only fits the last.
    for (const [claim, login] of this.logins) if (login.expires <= Date.now() || (before && !login.native && login.state === before)) this.logins.delete(claim);
    if (client && [...this.logins.values()].filter(l => l.client === client).length >= LOGINS_EACH) return failure(429);
    // Someone may have many networks of version 6, all beginning alike.
    const wide = (c: string) => c.split(":").slice(0, 3).join(":");
    if (client.includes(":") && [...this.logins.values()].filter(l => wide(l.client) === wide(client)).length >= LOGINS_NEAR)
      return failure(429);
    if (this.logins.size >= LOGINS || this.sessions.size >= SESSIONS) return failure(503);
    const claim = random(), state = random(), verifier = random(), seconds = back ? PLACE : WINDOW;
    this.logins.set(claim, { client, native, state, verifier, back, expires: Date.now() + seconds * 1000, attempts: 0 });
    const params = new URLSearchParams({
      response_type: "code", client_id: this.id, redirect_uri: this.callback, state,
      code_challenge_method: "S256",
      code_challenge: createHash("sha256").update(verifier).digest("base64url"),
    });
    const result = json({ claim, url: this.api + "/authorize?" + params }, 200,
      native ? undefined : cookie(pending, state, seconds));
    if (back) result.headers.append("Set-Cookie", cookie(returns, back, 86_400));
    return result;
  }

  private goes(back: string, ...cookies: string[]) {
    const answer = new Response(null, { status: 303, headers: { ...headers, Location: this.options.origin + back } });
    for (const one of cookies) answer.headers.append("Set-Cookie", one);
    return answer;
  }

  /** A return that signs nobody in: it came too late, or a second time by the way back in the browser. */
  private astray(req: Request, status: number) {
    const back = readCookie(req, returns);
    return GAME.test(back) ? this.goes(back) : told(status);
  }

  private async receive(req: Request, params: URLSearchParams) {
    const state = params.get("state");
    const entry = [...this.logins.entries()].find(([, login]) => login.state === state);
    if (!entry || params.get("iss") !== this.options.kota) return this.astray(req, 400);
    const [claim, login] = entry;
    if (login.code || login.expires <= Date.now() ||
        (!login.native && readCookie(req, pending) !== state)) return this.astray(req, 403);
    const code = params.get("code");
    if (params.has("error") || !code || code.length > 1024) {
      this.logins.delete(claim);
      return login.back ? this.goes(login.back, cookie(pending, "", 0)) : told(403);
    }
    login.code = code;
    // The cookie shows that this is the browser that began, so nothing else is needed. It may be another
    // tab, as the link in an email of Kota opens one, and that one doesn't know the claim.
    if (login.back) {
      this.logins.delete(claim);
      const done = await this.exchange(login).catch(() => undefined);
      return this.goes(login.back, cookie(pending, "", 0), ...done && "id" in done ? [this.keep(req, done)] : []);
    }
    // Exchange only after the initiating client proves possession. A native
    // pairing URL alone must not let its sender sign in as whoever opens it.
    login.expires = Math.min(login.expires, Date.now() + 120_000);
    login.pin = login.native ? randomInt(1_000_000).toString().padStart(6, "0") : undefined;
    return login.pin
      ? page(200, "Your sign-in code", "Enter this code only in your own Lohko app. Never share it.", { pin: login.pin })
      : page(200, "Return to Lohko", "Switch back to the tab where you started to finish signing in.", "close");
  }

  private async profile(token: string): Promise<Person | null> {
    const response = await this.call("/me", { headers: { Authorization: "Bearer " + token } });
    // Only these say that the grant is over. Otherwise Kota doesn't answer now, and may again.
    if ([401, 403].includes(response.status)) return null;
    if (!response.ok) throw Error("Kota doesn't answer");
    const p = await response.json();
    if (typeof p?.key !== "string" || !/^[0-9a-f]{64}$/.test(p.key) || typeof p.name !== "string") return null;
    let picture = "";
    if (typeof p.picture === "string" && p.picture) {
      const url = URL.parse(p.picture, this.options.kota);
      if (url?.origin === this.options.kota && !url.username && !url.password &&
          url.pathname.startsWith("/pictures/")) picture = url.href;
    }
    return { key: p.key, name: p.name, picture };
  }

  private async finish(req: Request, claim: string, code: string) {
    const login = this.logins.get(claim);
    if (!login || login.expires <= Date.now() ||
      (login.native ? req.headers.has("origin") : readCookie(req, pending) !== login.state)) return failure(403);
    if (!login.code) return json({}, 202);
    if (login.native && login.pin !== code) {
      if (++login.attempts >= 5) this.logins.delete(claim);
      return failure(403);
    }
    this.logins.delete(claim);
    const done = await this.exchange(login);
    if ("status" in done) return failure(done.status);
    if (login.native) return json({ person: done.person, session: done.id });
    const result = json({ person: done.person }, 200, this.keep(req, done));
    result.headers.append("Set-Cookie", cookie(pending, "", 0));
    return result;
  }

  /** The cookie of a new session, in place of the one that this browser had. */
  private keep(req: Request, { id, expires }: { id: string; expires: number }) {
    this.end(readCookie(req, session));
    return cookie(session, id, Math.floor((expires - Date.now()) / 1000));
  }

  /** A session for the code that Kota gave, or the status that tells why there is none. */
  private async exchange(login: Login): Promise<{ id: string; person: Person; expires: number } | { status: number }> {
    const before = Date.now();
    const response = await this.call("/token", {
      method: "POST", headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ client_id: this.id, redirect_uri: this.callback, code: login.code,
        code_verifier: login.verifier, grant_type: "authorization_code" }),
    });
    if (!response.ok) return { status: 401 };
    const grant = await response.json();
    if (grant?.token_type !== "Bearer" || typeof grant.access_token !== "string" ||
      !grant.access_token || !Number.isSafeInteger(grant.expires_in) || grant.expires_in <= 0) return { status: 502 };
    const expires = before + Math.min(grant.expires_in, LASTS) * 1000;
    const person = await this.profile(grant.access_token);
    if (!person || expires <= Date.now()) return { status: 401 };
    const id = random();
    // The oldest are first.
    const own = [...this.sessions].filter(([, s]) => s.key === person.key);
    for (const [old] of own.slice(0, Math.max(0, own.length - SESSIONS_EACH + 1))) this.end(old);
    const timeout = setTimeout(() => this.end(id), expires - Date.now());
    timeout.unref();
    this.sessions.set(id, { ref: random(), timeout, token: grant.access_token, key: person.key, name: person.name, native: login.native, expires });
    return { id, person, expires };
  }

  private lookup(req: Request) {
    const bearer = req.headers.get("authorization");
    const id = bearer === null ? readCookie(req, session) : /^Bearer ([a-f0-9]{64})$/.exec(bearer)?.[1];
    if (!id) return;
    const info = this.sessions.get(id);
    if (info && info.native === (bearer !== null) && info.expires > Date.now()) return { id, info };
  }

  private async current(req: Request) {
    const auth = this.lookup(req);
    return auth ? this.verify(auth.id, auth.info) : null;
  }

  /** Whose session it is, as Kota says now. It ends if it is nobody's any more. */
  private async verify(id: string, info: Session) {
    // All who ask at once wait for the same answer.
    const asking = info.asking ??= this.profile(info.token).finally(() => { info.asking = undefined; });
    const person = await asking;
    // A concurrent local logout also invalidates a successful in-flight read.
    if (!person || person.key !== info.key || info.expires <= Date.now() || this.sessions.get(id) !== info) {
      this.end(id);
      return null;
    }
    return person;
  }

  /** Asks Kota about these sessions, whose sockets stay open for hours. One is over if Kota says so, and
      goes on if Kota doesn't answer. */
  check = async (refs: Set<string>) => {
    const asked = [...this.sessions].filter(([, info]) => refs.has(info.ref));
    await Promise.all(asked.map(([id, info]) => this.verify(id, info).catch(() => undefined)));
  };

  /** Nobody if they are not signed in. Fails if Kota doesn't answer, as then nobody knows. */
  account = async (req: Request): Promise<string | null> => (await this.current(req))?.key ?? null;

  handle = async (req: Request): Promise<Response | null> => {
    const { pathname, searchParams } = new URL(req.url);
    if (!pathname.startsWith("/auth/")) return null;
    try {
      if (req.method === "GET" && pathname === "/auth/callback") return await this.receive(req, searchParams);
      if (req.method === "GET" && pathname === "/auth/me") {
        const person = await this.current(req);
        return person ? json(person) : failure(401);
      }
      if (req.method !== "POST") return failure(405);
      const origin = req.headers.get("origin");
      if (origin !== null ? origin !== this.options.origin : req.headers.has("cookie")) return failure(403);
      if (req.headers.get("content-type")?.split(";")[0] !== "application/json") return failure(415);
      const body = await req.json().catch(() => null);
      if (!body || typeof body !== "object") return failure(400);
      if (pathname === "/auth/start") {
        if ((body.native === true) !== (origin === null)) return failure(403);
        if (body.back !== undefined && (body.native === true || typeof body.back !== "string" || !GAME.test(body.back))) return failure(400);
        return this.start(body.native === true, this.client(req), body.back, readCookie(req, pending));
      }
      if (pathname === "/auth/finish") return await this.finish(req, body.claim, body.code);
      if (pathname === "/auth/logout") {
        const auth = this.lookup(req);
        if (auth) {
          this.end(auth.id);
          await this.call("/revoke", { method: "POST", headers: { Authorization: "Bearer " + auth.info.token } })
            .catch(() => undefined);
        }
        return json({}, 200, origin ? cookie(session, "", 0) : undefined);
      }
      return failure(404);
    } catch { return failure(502); }
  };
}
