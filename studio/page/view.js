// In the frame with the player: opens the land, and tells the page around it what is seen.
import { running, say, start } from "./player/app.js";

const canvas = document.getElementById("picture");
const style = document.createElement("style");
style.textContent = `body { overflow: hidden; } main { max-width: none; padding: 0; }
  main > :not(#running, #faults), #running > :not(#stage) { display: none !important; }
  canvas { width: 100vw; height: 100vh; margin: 0; border: 0; }`;
document.head.append(style);
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
const eye = () => JSON.parse(running().tree()).down.find((node) => node.name === "eye").properties;

/** A small copy of the picture, to see whether it still changes. */
function small() {
  const copy = document.createElement("canvas");
  Object.assign(copy, { width: 160, height: 90 });
  const drawn = copy.getContext("2d", { willReadFrequently: true });
  drawn.drawImage(canvas, 0, 0, 160, 90);
  return drawn.getImageData(0, 0, 160, 90).data;
}
/** Until all of the land is there, but not forever. */
async function settled() {
  let old = small(), calm = 0;
  for (let i = 0; i < 60 && calm < 3; i++) {
    await wait(300);
    const now = small();
    let other = 0;
    for (let at = 0; at < now.length; at += 4) if (Math.abs(now[at] - old[at]) > 6) other++;
    calm = other < 12 ? calm + 1 : 0;
    old = now;
  }
}

window.studio = {
  async open(files) {
    if (!await start(files, [])) throw new Error(document.getElementById("faults").innerText || "It could not be opened");
    canvas.focus();
  },
  /** The picture as it is, once it rests. */
  async picture() {
    await settled();
    return canvas.toDataURL("image/png");
  },
  /** Where the eye is, and how far all is that it sees. */
  async view() {
    const app = running();
    app.press("shoot", true);
    app.press("shoot", false);
    say(null);
    for (let i = 0; i < 100; i++) {
      await wait(100);
      const { depths, around, tilt, "node.place": place, "camera.fov": fov } = eye();
      if (depths.length === 32 * 18) return { eye: { place, around, tilt }, fov, depths };
    }
    throw new Error("The depths could not be measured");
  },
};
parent.dispatchEvent(new Event("studio-ready"));
