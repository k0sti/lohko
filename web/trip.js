// A bar for someone who is brought far away. First the world may have to be made there, which the app
// says with `input.waits`, and then this computer needs a moment for the land around them.
const FAR = 60, MOST = 8000, LEAST = 500, ENOUGH = 0.12;

/** What to show, or nothing: { words, part }, without a `part` as long as nobody knows. `at` is where
    the camera is, `waits` what the app says and `pending` how many pieces of land are still to come. */
export function trips() {
  let was, trip;
  return (now, at, waits, pending) => {
    const far = !!was && !!at.length && Math.hypot(...[0, 1, 2].map((i) => at[i] - was[i])) > FAR;
    if (at.length) was = at.slice(0, 3);
    if (waits) trip = { words: waits, begun: trip?.begun ?? now };
    else if (far || trip?.there === undefined && trip) trip = { words: "The land around you is coming", begun: trip?.begun ?? now, there: now, most: 0 };
    if (!trip) return;
    if (waits) return { words: trip.words };
    trip.most = Math.max(trip.most, pending, 1);
    const part = 1 - pending / trip.most, long = now - trip.there;
    // One can already play before the last pieces far away are there.
    if (long > MOST || (pending <= trip.most * ENOUGH && long > LEAST / 2 && now - trip.begun > LEAST)) return void (trip = undefined);
    return { words: trip.words, part: Math.min(1, part / (1 - ENOUGH)) };
  };
}

/** Draws that on the page. */
export function trip_bar() {
  let box, status, bar, shown = "";
  return (what) => {
    if (!box) {
      if (!what) return;
      box = Object.assign(document.createElement("div"), { id: "trip" });
      box.style.cssText = "position:fixed;left:50%;top:24%;transform:translateX(-50%);z-index:43;pointer-events:none;padding:14px 20px;border-radius:14px;background:#16211ef2;color:#e2dfd4;box-shadow:0 0 0 1px #3c4b45;font:600 16px/1.4 system-ui,sans-serif;text-align:center;min-width:min(300px,80vw)";
      status = document.createElement("div");
      status.setAttribute("role", "status");
      bar = document.createElement("progress");
      bar.ariaLabel = "How much is there";
      bar.style.cssText = "display:block;width:100%;height:8px;margin-top:8px;accent-color:#a4d64a";
      box.append(status, bar);
      document.body.append(box);
    }
    box.style.display = what ? "" : "none";
    if (!what) return void (shown = status.textContent = "");
    if (what.words !== shown) status.textContent = shown = what.words;
    if (what.part === undefined) bar.removeAttribute("value"); else bar.value = what.part;
  };
}
