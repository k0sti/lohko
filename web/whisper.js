// Turns a voice into a whisper while it is heard: the shape of the mouth stays and the tone of the throat
// goes, as noise takes its place. For an AudioWorklet, and by itself for the tests. It is late by SIZE samples.
export const SIZE = 1024;
const HOP = SIZE / 4, HALF = SIZE / 2;

const cos = Float32Array.from({ length: HALF }, (_, i) => Math.cos(2 * Math.PI * i / SIZE));
const sin = Float32Array.from({ length: HALF }, (_, i) => Math.sin(2 * Math.PI * i / SIZE));
const hann = Float32Array.from({ length: SIZE }, (_, i) => 0.5 - 0.5 * Math.cos(2 * Math.PI * i / SIZE));

/** In place. The other way (`back`) isn't scaled. */
function fourier(re, im, back) {
  for (let i = 1, j = 0; i < SIZE; i++) {
    let bit = HALF;
    for (; j & bit; bit >>= 1) j ^= bit;
    j ^= bit;
    if (i < j) { let t = re[i]; re[i] = re[j]; re[j] = t; t = im[i]; im[i] = im[j]; im[j] = t; }
  }
  for (let span = 1; span < SIZE; span *= 2) for (let k = 0; k < span; k++) {
    const c = cos[k * HALF / span], s = back ? sin[k * HALF / span] : -sin[k * HALF / span];
    for (let i = k; i < SIZE; i += 2 * span) {
      const j = i + span, x = re[j] * c - im[j] * s, y = re[j] * s + im[j] * c;
      re[j] = re[i] - x; im[j] = im[i] - y; re[i] += x; im[i] += y;
    }
  }
}

export function whisper(rate) {
  const past = new Float32Array(SIZE), sum = new Float32Array(SIZE), out = new Float32Array(HOP);
  const re = new Float32Array(SIZE), im = new Float32Array(SIZE), power = new Float32Array(HALF + 1);
  // The harmonics of a voice are up to some 300 Hz apart: over this many places they are no longer told apart.
  const wide = Math.max(2, Math.round(170 * SIZE / rate));
  let at = 0, heard = 0, made = 0;

  function frame(amount) {
    for (let i = 0; i < SIZE; i++) { re[i] = past[i] * hann[i]; im[i] = 0; }
    fourier(re, im);
    for (let k = 0; k <= HALF; k++) power[k] = re[k] * re[k] + im[k] * im[k];
    re.fill(0); im.fill(0);
    let first = 0, last = -1, all = 0;
    for (let k = 0; k <= HALF; k++) {
      while (last < Math.min(HALF, k + wide)) all += power[++last];
      while (first < k - wide) all -= power[first++];
      if (!k || k === HALF) continue;
      // A whisper has little below, where the throat would sound.
      const tilt = Math.min(1.6, Math.max(0.12, k * rate / SIZE / 900));
      const size = Math.sqrt(Math.max(0, all) / (last - first + 1)) * tilt, turn = Math.random() * 2 * Math.PI;
      re[k] = re[SIZE - k] = size * Math.cos(turn);
      im[k] = size * Math.sin(turn);
      im[SIZE - k] = -im[k];
    }
    fourier(re, im, true);
    let before = 0, after = 0;
    for (let i = 0; i < SIZE; i++) {
      re[i] *= hann[i] / SIZE;
      before += (past[i] * hann[i]) ** 2;
      after += re[i] ** 2;
    }
    // About as loud as the voice was over the last second or so. Silence changes nothing.
    heard = heard * 0.995 + before; made = made * 0.995 + after;
    const loud = made > 1e-9 ? Math.min(4, 0.8 * Math.sqrt(heard / made) / 1.22) : 0;
    for (let i = 0; i < SIZE; i++) sum[i] += re[i] * loud;
    const noise = Math.sin(amount * Math.PI / 2), voice = Math.cos(amount * Math.PI / 2);
    for (let i = 0; i < HOP; i++) out[i] = amount <= 0 ? past[i] : past[i] * voice + sum[i] * noise;
    sum.copyWithin(0, HOP);
    sum.fill(0, SIZE - HOP);
    past.copyWithin(0, HOP);
  }

  /** Writes into `into` what comes of `from`, which are as long. `amount` is from 0, the voice as it is, to 1. */
  return (from, into, amount) => {
    for (let i = 0; i < into.length; i++) {
      into[i] = out[at];
      past[SIZE - HOP + at] = from?.[i] ?? 0;
      if (++at === HOP) { at = 0; frame(amount); }
    }
  };
}

if (typeof registerProcessor === "function") registerProcessor("whisper", class extends AudioWorkletProcessor {
  static get parameterDescriptors() { return [{ name: "amount", defaultValue: 0, minValue: 0, maxValue: 1, automationRate: "k-rate" }]; }
  make = whisper(sampleRate);
  process([[from]], [[into]], { amount }) {
    this.make(from, into, amount[0]);
    return true;
  }
});
