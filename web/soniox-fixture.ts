// A loopback service for both halves of the Soniox protocol. It has no
// credentials or network fallback. Transcripts are scripted, never scores.
import { writeFileSync } from "node:fs";

export function tone(index = 0) {
  const pcm = new Int16Array(36000);
  for (let i = 0; i < pcm.length; i++) pcm[i] = Math.sin(i * (index ? .08 : .05)) * 10000;
  return Buffer.from(pcm.buffer);
}

export function fixture(folder: string, language = "en") {
  const keyFile = folder + "/mock";
  writeFileSync(keyFile, "fixture");
  const server = Bun.serve<{ started: boolean; bytes: number; language?: string }>({
    hostname: "127.0.0.1", port: 0,
    async fetch(req, server) {
      if (req.headers.get("authorization") !== "Bearer fixture") return new Response(null, { status: 401 });
      if (req.method === "POST" && new URL(req.url).pathname === "/tts") {
        const c = await req.json();
        if (c.model !== "tts-rt-v2" || !["fi","en"].includes(c.language) || !c.voice || !c.text ||
            c.audio_format !== "pcm_s16le" || c.sample_rate !== 48000) return new Response(null, { status: 400 });
        return new Response(tone(Number(c.voice === "second")));
      }
      if (!server.upgrade(req, { data: { started: false, bytes: 0 } })) return new Response(null, { status: 400 });
    },
    websocket: { message(socket, data) {
      if (!socket.data.started) {
        const c = JSON.parse(String(data));
        if (c.sample_rate !== 16000 || c.num_channels !== 1 || c.audio_format !== "pcm_s16le") return socket.close();
        socket.data.language = c.language_hints?.length === 1 ? c.language_hints[0] : language;
        socket.data.started = true;
      } else if (typeof data !== "string") socket.data.bytes += data.byteLength;
      else if (!data) {
        const text = (socket.data.language ?? language) === "fi" ? "Kuka sinä olet?" : "What is your name?";
        socket.send(JSON.stringify({ finished: true, tokens: socket.data.bytes > 9000 ? [{ text, is_final: true }] : [] }));
      }
    } },
  });
  const origin = server.url.origin;
  return { hear: { keyFile, address: origin.replace("http:", "ws:") + "/stt" },
    speak: { keyFile, address: origin + "/tts", voices: ["first", "second"], ledger: folder + "/db", dailyCents: 50 } };
}
