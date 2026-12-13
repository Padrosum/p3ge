// Telefon dik tutulsa da oyun yatay açılır: dik ekranda bütün arayüz (#app)
// CSS ile 90° döndürülür; kullanıcı telefonu yan çevirince (yön kilidi
// kapalıysa) tarayıcı kendisi döner ve normal yataya geçilir. Dokunma
// koordinatları pt()/rect() ile oyun düzlemine çevrilir.
//
// iPhone'da yön kilidi açıksa tarayıcı telefonun hangi yana çevrildiğini
// söylemez. İki yol var:
//  - Hareket izni (iOS'ta "Sür"e basınca istenir) verilirse yerçekimi
//    yönünden tutuş otomatik bulunur.
//  - İzin yoksa ⟲ düğmesi görüntüyü 180° çevirir; seçim hatırlanır.
//
// Varsayılan (flip=false): oyunun üstü ekranın sağında → telefonun üstü
//   solda (Dynamic Island solda). Ekran: sx = W - gy, sy = gx.
// flip=true: oyunun üstü ekranın solunda → telefonun üstü sağda.
//   Ekran: sx = gy, sy = H - gx.
//
// Kullanım: initOrient({ root }) bir kez çağrılır (createApp bunu yapar).
// root dönen kapsayıcıdır (canvas ve arayüz onun içinde olmalı).
const coarse = matchMedia("(pointer: coarse)").matches;
let app = null;
const listeners = [];
let KEY = "p3ge.flip";
const load = (k) => { try { return localStorage.getItem(k); } catch { return null; } };

export const view = { rot: false, flip: false, sensor: false, w: innerWidth, h: innerHeight };
export const isIOS = /iP(hone|ad|od)/.test(navigator.userAgent) ||
  (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);

/** Olayın oyun düzlemindeki konumu */
export function pt(e) {
  if (!view.rot) return { x: e.clientX, y: e.clientY };
  return view.flip ? { x: innerHeight - e.clientY, y: e.clientX } : { x: e.clientY, y: innerWidth - e.clientX };
}

/** Elemanın oyun düzlemindeki dikdörtgeni (left/top/width/height) */
export function rect(el) {
  const r = el.getBoundingClientRect();
  if (!view.rot) return { left: r.left, top: r.top, width: r.width, height: r.height };
  return view.flip ? { left: innerHeight - r.bottom, top: r.left, width: r.height, height: r.width }
    : { left: r.top, top: innerWidth - r.right, width: r.height, height: r.width };
}

/** Eğim direksiyonu için ekranın cihaza göre açısı (90: üst solda, 270: üst sağda) */
export function screenAngle() {
  if (view.rot) return view.flip ? 270 : 90;
  return screen.orientation?.angle ?? window.orientation ?? 90;
}

export function onView(fn) { listeners.push(fn); }

let lastKey = "";
let forceLandscape = true;
function update() {
  const rot = forceLandscape && coarse && innerHeight > innerWidth;
  view.rot = rot;
  view.w = rot ? innerHeight : innerWidth;
  view.h = rot ? innerWidth : innerHeight;
  const b = document.body.classList;
  b.toggle("rot", rot);
  b.toggle("flip", rot && view.flip);
  b.toggle("narrow", view.w <= 700);
  b.toggle("short", view.h <= 460);
  b.toggle("short5", view.h <= 500);
  document.documentElement.style.setProperty("--vw", `${view.w / 100}px`);
  document.documentElement.style.setProperty("--vh", `${view.h / 100}px`);
  if (app) {
    app.style.width = `${view.w}px`;
    app.style.height = `${view.h}px`;
  }
  // Safari adres çubuğu ve dönüş sırasında aynı boyut birkaç kez gelir
  const key = `${view.w}x${view.h}`;
  if (key === lastKey) return;
  lastKey = key;
  for (const fn of listeners) fn(view);
}

export function setFlip(on, remember = true) {
  if (view.flip === on) return;
  view.flip = on;
  if (remember) try { localStorage.setItem(KEY, on ? "1" : "0"); } catch {}
  document.body.classList.toggle("flip", view.rot && on);
}

// Yerçekiminin cihazın x eksenindeki payı (Euler ZXY): gx = sinγ·cosβ.
// Telefonun üstü solda → sağ kenar yukarıda → gx < 0.
let lean = 0, since = 0;
function onTilt(e) {
  if (e.beta == null || e.gamma == null) return;
  view.sensor = true;
  if (!view.rot) return;
  const r = Math.PI / 180;
  const gx = Math.sin(e.gamma * r) * Math.cos(e.beta * r);
  const want = gx > 0.5 ? 1 : gx < -0.5 ? -1 : 0;
  if (want === 0 || want === lean) { if (want === 0) lean = 0; return; }
  const now = performance.now();
  if (lean !== want * 2) { lean = want * 2; since = now; return; } // bekleyen
  if (now - since > 350) { lean = want; setFlip(want > 0); }
}

/** iOS: hareket sensörü izni (bir dokunuşun içinde çağrılmalı). Diğerlerinde doğrudan dinler. */
let listening = false;
export function askMotion() {
  if (listening) return;
  const DOE = window.DeviceOrientationEvent;
  if (!DOE) return;
  const listen = () => { if (!listening) { listening = true; addEventListener("deviceorientation", onTilt); } };
  if (typeof DOE.requestPermission === "function") {
    DOE.requestPermission().then((s) => { if (s === "granted") listen(); }).catch(() => {});
  } else listen();
}

let started = false;
/**
 * Yatay zorlamayı başlatır. root: döndürülecek kapsayıcı (varsayılan #app),
 * storageKey: ⟲ seçiminin saklandığı localStorage anahtarı, force: dik
 * ekranda döndürme (false verilirse yalnız ölçüler izlenir).
 */
export function initOrient({ root = document.getElementById("app"), storageKey = "p3ge.flip", force = true } = {}) {
  app = root;
  KEY = storageKey;
  view.flip = load(KEY) === "1";
  forceLandscape = force;
  if (!started) {
    started = true;
    addEventListener("resize", update);
    visualViewport?.addEventListener("resize", update);
    addEventListener("orientationchange", () => { setTimeout(update, 120); setTimeout(update, 450); });
  }
  lastKey = "";
  update();
  return view;
}
