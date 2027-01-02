// Makes tiles of land, beside the page and others like this.
import init, { make_tile } from "../pkg/lohko_sightline.js";

const ready = init();
onmessage = async ({ data: [seed, level, x, z] }) => {
  await ready;
  const start = performance.now();
  const tile = make_tile(seed, level, x, z);
  postMessage({ key: [level, x, z], tile, took: performance.now() - start }, [tile.buffer]);
};
