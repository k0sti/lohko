// Plays what the page sends, and tells how much of it has been played.
class Speaker extends AudioWorkletProcessor {
  parts = [];
  at = 0;
  played = 0;
  blocks = 0;
  constructor() {
    super();
    this.port.onmessage = (e) => this.parts.push(e.data);
  }
  process(_, [[left, right]]) {
    for (let i = 0; i < left.length && this.parts.length; i++) {
      const part = this.parts[0];
      left[i] = part[this.at++];
      right[i] = part[this.at++];
      this.played++;
      if (this.at >= part.length) { this.parts.shift(); this.at = 0; }
    }
    if (++this.blocks % 4 === 0) this.port.postMessage(this.played);
    return true;
  }
}
registerProcessor("speaker", Speaker);

// Gives the page what a microphone hears, or what comes of someone else, as one channel.
class Ear extends AudioWorkletProcessor {
  part = new Float32Array(480);
  at = 0;
  process([inputs]) {
    const [first, ...others] = inputs;
    for (let i = 0; i < (first?.length ?? 0); i++) {
      let sum = first[i];
      for (const other of others) sum += other[i];
      this.part[this.at++] = sum / inputs.length;
      if (this.at === this.part.length) { this.port.postMessage(this.part.slice()); this.at = 0; }
    }
    return true;
  }
}
registerProcessor("ear", Ear);
