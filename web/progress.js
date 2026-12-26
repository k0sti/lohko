// The bar that tells how much of the engine, or of anything else, has come. It brings its own look,
// so that every page can have it: `app.js` shows it by itself while the engine loads.

const LOOK = `
.wait { width: min(400px, 100%); margin: 0 0 18px; padding: 14px 18px 16px; background: var(--panel, #eef2f5); color: var(--ink, #18222c); border-radius: 4px; display: grid; grid-template-columns: 1fr auto; gap: 8px 16px; align-items: baseline; }
.wait p { margin: 0; color: inherit; font-weight: 600; } .wait small { color: var(--soft, inherit); font-size: 15px; font-variant-numeric: tabular-nums; }
.wait progress { grid-column: 1 / -1; appearance: none; width: 100%; height: 10px; border: 0; border-radius: 2px; overflow: hidden; background: var(--hair, #c5d0d9); }
.wait progress::-webkit-progress-bar { background: var(--hair, #c5d0d9); } .wait progress::-webkit-progress-value { background: var(--accent, #0b7f8c); transition: width .15s; } .wait progress::-moz-progress-bar { background: var(--accent, #0b7f8c); }
.wait.all progress, .wait progress:indeterminate { animation: wait 1.2s ease-in-out infinite alternate; } @keyframes wait { to { opacity: .45; } }
@media (prefers-reduced-motion: reduce) { .wait progress { animation: none !important; } }`;

const mb = (n) => (n / 1e6).toFixed(1);

/** Shows in `place` how much of `total` bytes has come. What it returns is told of each part. */
export function progress(place, total) {
  const bar = place.querySelector("progress"), words = place.querySelector("small"), status = place.querySelector("[role=status]");
  let got = 0;
  const add = (n) => {
    got = total ? Math.min(got + n, total) : got + n;
    if (total) bar.value = got / total;
    const all = got > total - 1;
    place.classList.toggle("all", all);
    words.textContent = all ? "Starting …" : total ? `${mb(got)} of ${mb(total)} MB` : `${mb(got)} MB`;
  };
  status.textContent = place.dataset.what;
  add(0);
  return add;
}

/** A bar of its own, for a page that has none. */
export function waiting(what) {
  const place = document.createElement("div"), style = document.createElement("style");
  const status = document.createElement("p"), words = document.createElement("small"), bar = document.createElement("progress");
  place.className = "wait";
  place.dataset.what = what;
  style.textContent = LOOK;
  status.setAttribute("role", "status");
  status.textContent = what;
  words.ariaHidden = "true";
  bar.ariaLabel = what;
  place.append(style, status, words, bar);
  return place;
}

/** Fetches, and shows it in `place`. The answer can be used while it still comes. */
export async function fetched(url, place) {
  const answer = await fetch(url);
  if (!answer.ok) throw new Error(`${url}: ${answer.status}`);
  // What comes packed is unpacked here already, and nobody tells how long that is.
  const add = progress(place, answer.headers.has("content-encoding") ? 0 : Number(answer.headers.get("content-length")));
  const parts = new TransformStream({ transform(part, to) { add(part.length); to.enqueue(part); } });
  return new Response(answer.body.pipeThrough(parts), { headers: answer.headers });
}
