import { createHmac, randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";

export type LiveKit = { address: string; keyFile: string; secretFile: string };

export function liveKit({ address, keyFile, secretFile }: LiveKit) {
  const url = new URL(address);
  if (address !== url.origin || !(url.protocol === "wss:" || (url.protocol === "ws:" && url.hostname === "127.0.0.1")))
    throw Error("LiveKit needs a wss origin or local ws://127.0.0.1");
  const iss = readFileSync(keyFile, "utf8").trim(), secret = readFileSync(secretFile, "utf8").trim();
  if (!iss || !secret) throw Error("Missing LiveKit credentials");
  const encode = (value: object) => Buffer.from(JSON.stringify(value)).toString("base64url");
  return {
    sources: address + " " + address.replace(/^ws/, "http"),
    room() {
      const room = "lohko-game-" + randomUUID();
      return (id: number, speaker = false) => {
        const video = { room, roomJoin: true, canSubscribe: !speaker, canPublish: true, canPublishSources: ["microphone"], canPublishData: false };
        const claims = { iss, sub: String(id), exp: Math.floor(Date.now() / 1000) + 300, video };
        const body = encode({ alg: "HS256", typ: "JWT" }) + "." + encode(claims);
        return { address, token: body + "." + createHmac("sha256", secret).update(body).digest("base64url") };
      };
    },
  };
}
