// Fixed vocabulary only. Never pass a request through to a model.
export function wish(text) {
  const clean = text.normalize("NFC").toLowerCase().replaceAll("’", "'").trim()
    .replace(/^(camera|kamera)[,!: ]+/, "").replace(/[.!?]+$/, "").trim();
  // Polite or colloquial refusals are safe to accept. Keep permission phrases exact.
  const refusal = clean.replace(/\s+/g, " ").replace(/^(please|ole hyvä)[, ]+/, "").replace(/[, ]+(please|kiitos)$/, "");
  if (/^(don'?t film me|do not film me|stop filming me)$/.test(refusal)) return {action:"hide", fi:false};
  if (/^älä kuvaa (minua|mua)$/.test(refusal)) return {action:"hide", fi:true};
  const options = [
    ["show", /^(you can film me|film me again)$/, /^(saat kuvata minua|kuvaa minua taas)$/],
    ["closer", /^closer$/, /^lähemmäs$/],
    ["higher", /^higher$/, /^ylemmäs$/],
    ["stay", /^stay$/, /^(pysy|paikallaan)$/],
    ["find", /^find something fun$/, /^(etsi jotain hauskaa|etsi jotakin hauskaa)$/],
    ["follow", /^follow ([\p{L}\p{N} _-]{1,30})$/u, /^seuraa ([\p{L}\p{N} _-]{1,30})$/u],
    ["place", /^show ([\p{L}\p{N} _-]{1,30})$/u, /^näytä ([\p{L}\p{N} _-]{1,30})$/u],
  ];
  for (const [action,en,fi] of options) {
    const finnish = fi.exec(clean);
    const match = finnish || en.exec(clean);
    if (match) return { action, fi:!!finnish, target:match[1] };
  }
}

export class Wishes {
  next = new Map();

  take(id, ai, text, now) {
    const request = wish(text);
    if (!request) return;
    const {action,fi}=request;
    if (action==="hide" || action==="show") {
      this.current=undefined;
      return action==="hide" ? (fi?"Emme kuvaa sinua.":"We won't film you.") :
        (fi?"Voimme taas kuvata sinua.":"We can film you again.");
    }
    if (now<(this.next.get(id)||0) || (ai && this.current && !this.current.ai && now<this.current.until)) return;
    this.next.set(id,now+(ai?120:10));
    this.current={...request,ai,until:now+60};
    return fi?"Katsotaan, mitä löydämme.":"We'll take a look.";
  }
}
