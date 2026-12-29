// Grows forms of trees in a worker: see `ahead` in app.js.
import start, { grow_tree } from "./pkg/lohko_app.js?0";

let started;
onmessage = async ({ data: { module, number } }) => {
  if (module) { started = start({ module_or_path: module }); return; }
  // Out of here, so that the page hears of it.
  try { await started; } catch (error) { setTimeout(() => { throw error; }); return; }
  const packed = grow_tree(number);
  postMessage({ number, packed }, packed ? [packed.buffer] : []);
};
