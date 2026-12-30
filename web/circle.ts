export const sentences = {
  fi: ["Kokoonnutaan torilla.", "Kello on kolme.", "Lumi peittää kadut.", "Missä on sauna?", "Tule sillalle.",
    "Näen kaksi tähteä.", "Ovi on auki.", "Juhlat alkavat illalla.", "Etsi punainen talo.", "Hyvää uutta vuotta!"],
  en: ["Meet at the square.", "It is three o'clock.", "Snow covers the streets.", "Where is the sauna?", "Come to the bridge.",
    "I see two stars.", "The door is open.", "The party starts tonight.", "Find the red house.", "Happy New Year!"],
};
export function same(a: string, b: string) {
  const words = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
  return !!words(a) && words(a) === words(b);
}

export class Circle {
  remaining = 3;
  answer(heard: string, human: boolean, lang: string) {
    if (!heard.trim()) return;
    if (human) this.remaining = 3;
    if (!this.remaining) return;
    this.remaining--;
    const fi = lang === "fi";
    if (human) return fi ? "Kuulin sinut! Hyvää uutta vuotta!" : "I heard you! Happy New Year!";
    if (/torilla|square/i.test(heard)) return fi ? "Nähdään siellä!" : "See you there!";
    if (/vuotta|year/i.test(heard)) return fi ? "Samoin sinulle!" : "You too!";
    return fi ? "Juhlitaan torilla!" : "Let's celebrate on the square!";
  }
}
