// Grows forms of trees in a worker: see `ahead` in app.js.
import start, { grow_tree, ChunkMaker, ModelMaker } from "./pkg/lohko_app.js?0";

let started, land, maker;
onmessage = async ({ data: { module, number, recipe, hardTrees, job, models, model } }) => {
  if (module) { started = start({ module_or_path: module }); return; }
  // Out of here, so that the page hears of it.
  try { await started; } catch (error) { setTimeout(() => { throw error; }); return; }
  if (models || model) {
    try {
      if (models) { maker = new ModelMaker(models); return; }
      const bytes = maker.make(model) ?? new Uint8Array();
      postMessage({ model, bytes }, [model.buffer, bytes.buffer]);
    } catch (error) { setTimeout(() => { throw error; }); }
    return;
  }
  if (recipe || job) {
    try {
      if (recipe) { land?.free(); land = new ChunkMaker(recipe); if (hardTrees) land.hard_trees(); return; }
      const bytes = land.make(job);
      postMessage({ job, bytes }, [bytes.buffer]);
    } catch (error) { setTimeout(() => { throw error; }); }
    return;
  }
  const packed = grow_tree(number);
  postMessage({ number, packed }, packed ? [packed.buffer] : []);
};
