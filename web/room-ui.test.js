import { test, expect } from "bun:test";
import { roomLink, socketRoom, request } from "./room-ui.js";

test("room invitations bind the admin panel only to this server", () => {
  const base = "https://play.test:8443";
  const socket = "wss://play.test:8443/rooms/abc_9/socket#xYz";
  const invite = base + "/app.html#visit=" + encodeURIComponent(socket);
  expect(roomLink(invite, base)).toBe(socket);
  expect(socketRoom(socket, base)).toBe("abc_9");
  for (const other of ["ws://play.test:8443", "wss://play.test", "wss://away.test", "wss://name@play.test:8443"]) {
    expect(socketRoom(other + "/rooms/abc_9/socket#xYz", base)).toBeUndefined();
  }
  expect(roomLink(invite.replace("https://play", "https://away"), base)).toBeUndefined();
  expect(socketRoom(socket.split("#")[0], base)).toBeUndefined();
});

test("requests use same-origin credentials, never follow redirects, and distinguish pending from denial", async () => {
  const saved = globalThis.fetch;
  try {
    globalThis.fetch = async (path, options) => {
      expect(options.credentials).toBe("same-origin");
      expect(options.redirect).toBe("error");
      expect(options.cache).toBe("no-store");
      if (path === "/auth/finish") {
        expect(options.method).toBe("POST");
        expect(options.body).toBe('{"claim":"x"}');
        return new Response(null, {status:202});
      }
      expect(options.method).toBe("GET");
      return new Response(null, {status:403});
    };
    expect(await request("/auth/finish", {claim:"x"})).toBeNull();
    await expect(request("/rooms/not-mine")).rejects.toMatchObject({status:403});
  } finally { globalThis.fetch = saved; }
});
