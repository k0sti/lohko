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
