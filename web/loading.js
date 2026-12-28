// The bar that shows how much of an app has come: for lohko.app, the page of one app, and games on
// pages of their own. Its look is in loading.css.
//
//   const place = waiting("Loading Marbles", document.querySelector("main"));
//   await init({ module_or_path: engine(place, "pkg/marbles_bg.wasm") });
//   place.remove();

/** A new bar at the end of `parent`. With `cover` it fills that, else it stands among the rest. */
export function waiting(what, parent, cover = false) {
  const place = document.createElement("div"), box = document.createElement("div");
  const status = document.createElement("p"), words = document.createElement("small"), bar = document.createElement("progress");
  place.className = cover ? "wait" : "wait here";
  place.dataset.what = status.textContent = what;
  status.setAttribute("role", "status");
  words.ariaHidden = "true";
  bar.ariaLabel = what;
  box.append(status, words, bar);
  place.append(box);
  parent.append(place);
  return place;
}

/** Shows in `place` how much of `total` bytes has come. Gives what to call with each part's bytes. */
export function progress(place, total) {
  const bar = place.querySelector("progress"), words = place.querySelector("small"), status = place.querySelector("[role=status]");
  const mb = (n) => (n / 1e6).toFixed(1);
  let got = 0;
  const add = (n) => {
    got += n;
    // Nobody knows how much comes, so the bar only moves.
    if (!total) return void (words.textContent = `${mb(got)} MB`);
    got = Math.min(got, total);
    bar.value = got / total;
    const all = got > total - 1;
    place.classList.toggle("all", all);
    words.textContent = all ? "Starting …" : `${mb(got)} of ${mb(total)} MB`;
  };
  status.textContent = place.dataset.what;
  add(0);
  return add;
}

// A server can fail for a moment, and an app needs every one of its files: so it is asked again.
async function asked(url, tries = 5) {
  for (let n = 1; ; n++) {
    const answer = await fetch(url).catch((error) => { if (n === tries) throw error; });
    if (answer && (answer.status < 500 || n === tries)) return answer;
    // Not all at the same moment again.
    await new Promise((done) => setTimeout(done, 250 * 2 ** n * (0.5 + Math.random() / 2)));
  }
}

/** The answer of an address. `hears` gets it first, and gives what to call with each part's bytes. */
export async function fetched(url, hears) {
  const answer = await asked(url);
  if (!answer.ok) throw new Error(`${url}: ${answer.status}`);
  const hear = hears(answer);
  const count = new TransformStream({ transform(part, on) { hear(part.length); on.enqueue(part); } });
  // With its kind, so that a browser can work on the engine while it comes.
  return new Response(answer.body.pipeThrough(count), { headers: { "Content-Type": answer.headers.get("Content-Type") ?? "" } });
}

/** The engine, for a page that waits for nothing else. */
export const engine = (place, url) => fetched(url, ({ headers }) => {
  // The length of what is packed is not that of what is heard here.
  return progress(place, headers.has("Content-Encoding") ? 0 : Number(headers.get("Content-Length")));
});
