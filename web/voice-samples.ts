// Sounds to choose the voice of the Kodamas from: bun web/voice-samples.ts KEYFILE FOLDER VOICE...
// Each voice says the same in Finnish and English, plain, softly and in a whisper.
import { mkdirSync } from "node:fs";
import { synthesis } from "./kodama";

const [keyFile, folder, ...voices] = process.argv.slice(2);
if (!voices.length) throw Error("KEYFILE FOLDER VOICE...");
mkdirSync(folder, { recursive: true });
const lines = { fi: "Hei. Me olemme metsän henkiä. Kuunnellaanko hetki yhdessä?", en: "Hello. We are spirits of the trees. Shall we listen for a while?" };
const styles = { plain: "", soft: "[softly]", whisper: "[softly] [whispering]" };

for (const voice of voices) for (const [name, style] of Object.entries(styles)) {
  const say = synthesis({ voices: [voice], keyFile, ledger: folder + "/spent.sqlite", dailyCents: 100, style });
  for (const [language, text] of Object.entries(lines)) {
    const began = performance.now();
    const pcm = await say(0, language, text);
    const head = Buffer.alloc(44);
    head.write("RIFF", 0); head.writeUInt32LE(36 + pcm.length, 4); head.write("WAVEfmt ", 8);
    head.writeUInt32LE(16, 16); head.writeUInt16LE(1, 20); head.writeUInt16LE(1, 22);
    head.writeUInt32LE(48000, 24); head.writeUInt32LE(96000, 28); head.writeUInt16LE(2, 32); head.writeUInt16LE(16, 34);
    head.write("data", 36); head.writeUInt32LE(pcm.length, 40);
    await Bun.write(`${folder}/${voice} ${name} ${language}.wav`, Buffer.concat([head, pcm]));
    console.log(voice, name, language, Math.round(performance.now() - began) + " ms");
  }
}
