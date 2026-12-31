// Only synthesised Web Audio in disposable browsers. The private Pulse server
// loads no hardware modules. Neither client can fall back to a desktop socket.
import { strict as assert } from "node:assert";
import { mkdtempSync, rmSync, existsSync } from "node:fs";
import { chromium, type Browser } from "playwright-core";

const home = mkdtempSync("/tmp/camera-audio-");
const socket = home + "/native";
const env = { PATH: process.env.PATH, HOME: home, XDG_RUNTIME_DIR: home,
  DBUS_SYSTEM_BUS_ADDRESS: "unix:path=" + home + "/no-bus",
  DBUS_SESSION_BUS_ADDRESS: "unix:path=" + home + "/no-bus",
  FONTCONFIG_FILE: process.env.FONTCONFIG_FILE, PULSE_SERVER: "unix:" + socket };
const pulse = Bun.spawn(["pulseaudio", "--exit-idle-time=-1", "-n",
  "-L", "module-native-protocol-unix socket=" + socket,
  "-L", "module-null-sink sink_name=game", "-L", "module-null-sink sink_name=guest"],
  {env, stderr:"inherit"});
const browsers: Browser[] = [];

async function tone(sink: string, frequency: number) {
  const browser = await chromium.launch({executablePath:Bun.which("chromium")!,
    env:{...env, PULSE_SINK:sink}, ignoreDefaultArgs:["--mute-audio"],
    args:["--disable-background-networking", "--autoplay-policy=no-user-gesture-required"]});
  browsers.push(browser);
  const page = await browser.newPage({offline:true});
  await page.evaluate(async hz => {
    const ctx = new AudioContext(), oscillator = ctx.createOscillator(), gain = ctx.createGain();
    oscillator.frequency.value = hz;
    gain.gain.value = 0.2;
    oscillator.connect(gain).connect(ctx.destination);
    oscillator.start();
    await ctx.resume();
    (window as any).tone = oscillator;
  }, frequency);
}

function check(sink: string, wanted: number, excluded: number) {
  function ffmpeg(args: string[], input?: Uint8Array) {
    const r = Bun.spawnSync(["timeout", "10", "ffmpeg", "-nostdin", "-loglevel", "error", ...args],
      {env, stdin: input ?? "ignore", stdout:"pipe", stderr:"pipe"});
    assert.equal(r.exitCode, 0, r.stderr.toString());
    return r.stdout;
  }
  const aac = ffmpeg(["-f", "pulse", "-i", sink + ".monitor", "-t", "2",
    "-c:a", "aac", "-b:a", "128k", "-ar", "48000", "-f", "adts", "pipe:1"]);
  const pcm = ffmpeg(["-f", "aac", "-i", "pipe:0", "-ac", "1", "-ar", "48000", "-f", "f32le", "pipe:1"], aac);
  // Inspect successive 100 ms windows after startup, including the guest
  // monitor as a positive control for the signal that must stay out of game.
  const n = 4800;
  assert(pcm.length >= 16*n*4);
  function amplitude(start: number, hz: number) {
    let x = 0, y = 0;
    for (let i=0; i<n; i++) {
      const sample = pcm.readFloatLE(4*(start+i)), angle = 2*Math.PI*hz*i/48000;
      x += sample*Math.cos(angle);
      y += sample*Math.sin(angle);
    }
    return 2*Math.hypot(x,y)/n;
  }
  let peak = 0, leakage = 0;
  for (let start=5*n; start<15*n; start+=n) {
    peak = Math.max(peak, amplitude(start,wanted));
    leakage = Math.max(leakage, amplitude(start,excluded));
  }
  console.log(sink, {wanted, peak, excluded, leakage});
  assert(peak > 0.05, "missing " + sink + " tone");
  assert(leakage < peak/100, "other sink audible in " + sink);
}

try {
  for (let i=0; i<100 && !existsSync(socket); i++) await Bun.sleep(20);
  assert(existsSync(socket), "no private audio socket");
  await tone("game", 440);
  await tone("guest", 1190);
  await Bun.sleep(500);
  check("guest", 1190, 440);
  check("game", 440, 1190);
} finally {
  for (const browser of browsers) await browser.close();
  pulse.kill();
  await pulse.exited;
  rmSync(home, {recursive:true,force:true});
}
