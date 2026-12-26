// A worker of the search in main.js: grows one seed at a time.
import init, { Tried } from "./pkg/lohko_demo.js";

const SIDE = 160;

await init();
addEventListener("message", ({ data: { like, seed, beat } }) => {
  const tried = new Tried(`${like}:${seed}`);
  const { score } = tried;
  const pixels = score > 0 && score >= beat ? tried.picture(SIDE) : null;
  postMessage({ seed, score, text: tried.text(), pixels, side: SIDE });
  tried.free();
});
postMessage({ ready: true });
