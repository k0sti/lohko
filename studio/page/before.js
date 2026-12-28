// Before the player in the frame: its picture can be read at any time, and nothing in it moves by
// itself, so that a view is the same whenever it is seen.
const context = HTMLCanvasElement.prototype.getContext;
HTMLCanvasElement.prototype.getContext = function (kind, how) {
  return context.call(this, kind, kind === "webgl2" ? { ...how, preserveDrawingBuffer: true } : how);
};
const media = window.matchMedia.bind(window);
window.matchMedia = (query) => query.includes("prefers-reduced-motion") ? { matches: true, addEventListener() {} } : media(query);
