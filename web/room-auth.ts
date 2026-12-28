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
const pending = "__Host-lohko-pending";
const session = "__Host-lohko-session";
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

  private start(native: boolean, client: string, back?: string) {
    for (const [claim, login] of this.logins) if (login.expires <= Date.now()) this.logins.delete(claim);
    if (client && [...this.logins.values()].filter(l => l.client === client).length >= LOGINS_EACH) return failure(429);
    // Someone may have many networks of version 6, all beginning alike.
    const wide = (c: string) => c.split(":").slice(0, 3).join(":");
    if (client.includes(":") && [...this.logins.values()].filter(l => wide(l.client) === wide(client)).length >= LOGINS_NEAR)
      return failure(429);
    if (this.logins.size >= LOGINS || this.sessions.size >= SESSIONS) return failure(503);
    const claim = random(), state = random(), verifier = random();
    this.logins.set(claim, { client, native, state, verifier, back, expires: Date.now() + 300_000, attempts: 0 });
    const params = new URLSearchParams({
      response_type: "code", client_id: this.id, redirect_uri: this.callback, state,
      code_challenge_method: "S256",
      code_challenge: createHash("sha256").update(verifier).digest("base64url"),
    });
    return json({ claim, url: this.api + "/authorize?" + params }, 200,
      native ? undefined : cookie(pending, state, 300));
  }

  private goes(back: string) {
    return new Response(null, { status: 303, headers: { ...headers, Location: this.options.origin + back } });
  }

  private receive(req: Request, params: URLSearchParams) {
    const state = params.get("state");
    const entry = [...this.logins.entries()].find(([, login]) => login.state === state);
    if (!entry || params.get("iss") !== this.options.kota) return failure(400);
    const [claim, login] = entry;
    if (login.code || login.expires <= Date.now() ||
        (!login.native && readCookie(req, pending) !== state)) return failure(403);
    const code = params.get("code");
    if (params.has("error") || !code || code.length > 1024) {
      this.logins.delete(claim);
      return login.back ? this.goes(login.back) : failure(403);
    }
    // Exchange only after the initiating client proves possession. A native
    // pairing URL alone must not let its sender sign in as whoever opens it.
    login.code = code;
    login.expires = Math.min(login.expires, Date.now() + 120_000);
    if (login.back) return this.goes(login.back);
    login.pin = login.native ? randomInt(1_000_000).toString().padStart(6, "0") : undefined;
    const message = login.native
      ? "Enter this code only in your own Lohko app. Never share it. <b>" + login.pin + "</b>"
      : "Return to Lohko to finish signing in.<script>window.close()</script>";
    return new Response("<!doctype html><title>Lohko</title><p>" + message + "</p>", {
      headers: { ...headers, "Content-Type": "text/html; charset=utf-8",
        "Content-Security-Policy": "default-src 'none'; script-src 'unsafe-inline'; frame-ancestors 'none'" },
    });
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
    const before = Date.now();
    const response = await this.call("/token", {
      method: "POST", headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ client_id: this.id, redirect_uri: this.callback, code: login.code,
        code_verifier: login.verifier, grant_type: "authorization_code" }),
    });
    if (!response.ok) return failure(401);
    const grant = await response.json();
    if (grant?.token_type !== "Bearer" || typeof grant.access_token !== "string" ||
      !grant.access_token || !Number.isSafeInteger(grant.expires_in) || grant.expires_in <= 0) return failure(502);
    const expires = before + Math.min(grant.expires_in, 3600) * 1000;
    const person = await this.profile(grant.access_token);
    if (!person || expires <= Date.now()) return failure(401);
    const id = random();
    // The oldest are first.
    const own = [...this.sessions].filter(([, s]) => s.key === person.key);
    for (const [old] of own.slice(0, Math.max(0, own.length - SESSIONS_EACH + 1))) this.end(old);
    const timeout = setTimeout(() => this.end(id), expires - Date.now());
    timeout.unref();
    this.sessions.set(id, { ref: random(), timeout, token: grant.access_token, key: person.key, name: person.name, native: login.native, expires });
    if (login.native) return json({ person, session: id });
    this.end(readCookie(req, session));
    const result = json({ person }, 200, cookie(session, id, Math.floor((expires - Date.now()) / 1000)));
    result.headers.append("Set-Cookie", cookie(pending, "", 0));
    return result;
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
    if (!auth) return null;
    const { id, info } = auth;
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

  /** Nobody if they are not signed in. Fails if Kota doesn't answer, as then nobody knows. */
  account = async (req: Request): Promise<string | null> => (await this.current(req))?.key ?? null;

  handle = async (req: Request): Promise<Response | null> => {
    const { pathname, searchParams } = new URL(req.url);
    if (!pathname.startsWith("/auth/")) return null;
    try {
      if (req.method === "GET" && pathname === "/auth/callback") return this.receive(req, searchParams);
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
        // Only the page of a game here, and never another server.
        if (body.back !== undefined && (body.native === true || typeof body.back !== "string" || !/^\/[a-z0-9-]+\/$/.test(body.back))) return failure(400);
        return this.start(body.native === true, this.client(req), body.back);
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
