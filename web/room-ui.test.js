import { test, expect } from "bun:test";
import { minutes, readLink, request, words } from "./room-ui.js";

test("a link leads only to a room of this server", () => {
  const base = "https://play.test:8443", room = "abc_9-abc_9-abc_9-abc9ab", code = "abcdefghjkmnpqrstuvw";
  const link = `${base}/play#${room}.${code}`;
  expect(readLink(link, base)).toEqual({ room, invitation: code, socket: `wss://play.test:8443/rooms/${room}/socket#${code}` });
  for (const wrong of [
    link.replace("play.test", "away.test"), link.replace("https:", "http:"), link.replace(":8443", ""), link.replace("/play", "/other"),
    link.replace("#", "#visit="), link.replace(room, "../../x"), link.replace(code, "short"), `${link}.more`, "not a link", "",
  ]) expect(readLink(wrong, base)).toBeUndefined();
});

test("requests stay on this server, and tell not yet from no", async () => {
  const saved = globalThis.fetch;
  try {
    globalThis.fetch = async (path, options) => {
      expect(options).toMatchObject({ credentials: "same-origin", redirect: "error", cache: "no-store" });
      if (path === "/auth/finish") {
        expect(options).toMatchObject({ method: "POST", body: '{"claim":"x"}' });
        return new Response(null, { status: 202 });
      }
      expect(options.method).toBe("GET");
      return Response.json({ why: "places", free: 2 }, { status: 409 });
    };
    expect(await request("/auth/finish", { claim: "x" })).toBeNull();
    const error = await request("/rooms").catch((e) => e);
    expect(error).toMatchObject({ status: 409, why: "places", free: 2 });
    expect(words(error)).toContain("2 places");
  } finally { globalThis.fetch = saved; }
});

test("times are told in minutes", () => {
  expect([10, 89, 90, 900].map(minutes)).toEqual(["a minute", "a minute", "2 minutes", "15 minutes"]);
});
