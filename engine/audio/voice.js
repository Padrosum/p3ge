// Seslendirme: tarayıcının kendi Türkçe sesiyle (Web Speech API) replik.
// Türkçe ses yoksa sessiz kalır; balon yazısı yine görünür. Aynı anda tek
// replik; önemli olanlar (kaza, ara sahne) sıradakini keser.
// Adrian Padros, Ablası için canını bile verir.

const synth = typeof speechSynthesis !== "undefined" ? speechSynthesis : null;
let voices = [];
function pick() {
  if (!synth) return;
  voices = synth.getVoices().filter((v) => /^tr(-|_|$)/i.test(v.lang));
}
pick();
synth?.addEventListener?.("voiceschanged", pick);

let busyUntil = 0;

/**
 * text: söylenecek söz. female: kadın sesi tercih (bulunamazsa perde
 * yükseltilir). d: dinleyiciye uzaklık (m), uzakta kısılır. force: o anki
 * repliği keser. Dönüş: söylendiyse true.
 */
export function speak(text, { female = true, d = 0, force = false, rate = 1.05, pitch } = {}) {
  if (!synth || !voices.length || document.hidden) return false;
  const now = performance.now();
  if (!force && (synth.speaking || now < busyUntil)) return false;
  const vol = Math.min(1, 8 / (4 + d));
  if (vol < 0.12) return false;
  if (force) synth.cancel();
  const u = new SpeechSynthesisUtterance(text);
  const fem = voices.find((v) => /female|kadın|filiz|yelda|seda|emel|zeynep/i.test(v.name));
  const male = voices.find((v) => /male|erkek|tolga|ahmet|cem/i.test(v.name) && !/female/i.test(v.name));
  u.voice = (female ? fem : male) || voices[0];
  u.lang = u.voice.lang;
  u.rate = rate;
  u.pitch = pitch ?? (female ? 1.25 : u.voice === male ? 1 : 0.55);
  u.volume = vol;
  synth.speak(u);
  busyUntil = now + 900 + text.length * 55;
  return true;
}

export function hush() { synth?.cancel(); }
export const canSpeak = () => !!synth && voices.length > 0;
