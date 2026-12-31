// Short, local replies. No transcript is sent to a language model.
export function answer(text: string, name: string, detected?: string) {
  const fi = detected ? detected === "fi" : /[äö]|\b(hei|moi|terve|kuka|olet|nimi|nimesi|on|kuuletko|miten|kiitos|vuotta)\b/i.test(text);
  const say = (a: string, b: string) => ({ language: fi ? "fi" : "en", text: fi ? a : b });
  if (/nimi|nimesi|name|who are you|kuka/i.test(text))
    return say("Olen " + name + ", metsän henki.", "I'm " + name + ", a forest spirit.");
  if (/hear|kuulet/i.test(text)) return say("Kuulen sinut hyvin!", "I can hear you!");
  if (/vuotta|year/i.test(text)) return say("Hyvää uutta vuotta!", "Happy New Year!");
  if (/how are|kuuluu/i.test(text)) return say("Hyvää, kiitos! Entä sinulle?", "I'm well, thanks! How are you?");
  if (/hello|hi\b|hei|moi|terve/i.test(text)) return say("Hei! Mitä kuuluu?", "Hello! How are you?");
  return say("Voitko sanoa sen toisin?", "Could you say that another way?");
}
