// What both renderers are asked to do. Cameras are x, y, z, yaw, pitch in metres and
// radians; `show` draws one at once, `settle` until nothing is left to load.
export const VIEWS = {
  "Outside": [12, 20, 75, -0.5, -0.3],
  "From above": [32, 60, 32, 0, -1.5],
  "Across the yard": [18, 8.5, 56, -0.4, 0.05],
  "Inside": [28, 8.2, 42, 2.6, 0],
};
const FLIGHT_S = 6;

const at = (sorted, part) => sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * part))];

// Around the house and closer, looking at its middle.
function flight(t) {
  const turn = t * 2 * Math.PI;
  const away = 34 - 12 * Math.sin(t * Math.PI);
  const [x, y, z] = [32 + Math.sin(turn) * away, 18, 32 + Math.cos(turn) * away];
  return [x, y, z, turn, -Math.atan2(y - 9, away)];
}

export async function measure(gl, show, picture, { frames, settle }) {
  const pixel = new Uint8Array(4);
  // Reading a pixel back waits for the GPU.
  const drawn = (view) => {
    const start = performance.now();
    show(view);
    const cpu = performance.now() - start;
    gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
    return [cpu, performance.now() - start];
  };
  const views = {};
  for (const [name, view] of Object.entries(VIEWS)) {
    await settle?.(view);
    for (let i = 0; i < 5; i++) drawn(view);
    const times = Array.from({ length: frames }, () => drawn(view));
    const [cpu, all] = [0, 1].map((i) => at(times.map((t) => t[i]).sort((a, b) => a - b), 0.5));
    drawn(view);
    views[name] = { cpu, all, picture: await picture() };
    await new Promise((done) => setTimeout(done, 50));
  }
  // Then as people see it: a frame each time that the screen asks for one.
  const gaps = [];
  await new Promise((done) => {
    let start, last;
    const step = (now) => {
      start ??= now;
      if (last !== undefined) gaps.push(now - last);
      last = now;
      const t = (now - start) / 1000 / FLIGHT_S;
      if (t >= 1) return done();
      show(flight(t));
      requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
  });
  gaps.sort((a, b) => a - b);
  return { views, flight: { frames: gaps.length, median: at(gaps, 0.5), slow: at(gaps, 0.95), worst: at(gaps, 1) } };
}
