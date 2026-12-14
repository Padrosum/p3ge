// Adrian Padros, Ablası için canını bile verir.
import { pt, rect } from "../platform/orient.js";
// Harita çizimi, ilgi noktası (POI) simgeleri ve yakınlaştırılabilir büyük harita.
// Büyük haritada bir noktaya dokununca hedef seçilir.

export const WASH = "#3fa9ff";
export const VIEW = "#5fcf72";
export const SHOP = "#f2ae2e";
export const TARGET = "#ff8a2a";
export const OFFROAD = "#c9782e";

const shopLogo = new Image();
let shopLogoUrl = "";
const logoListeners = [];
shopLogo.onload = () => { for (const fn of logoListeners) fn(); };
export function setShopLogo(url) {
  shopLogoUrl = url || "";
  if (shopLogoUrl) shopLogo.src = shopLogoUrl;
}
export function onShopLogo(fn) {
  if (shopLogo.complete && shopLogo.naturalWidth > 0) fn();
  else logoListeners.push(fn);
}

function badge(g, x, y, r, color) {
  g.fillStyle = color;
  g.strokeStyle = "rgba(10,8,16,.85)";
  g.lineWidth = Math.max(1.5, r * 0.16);
  g.beginPath();
  g.arc(x, y, r, 0, Math.PI * 2);
  g.fill();
  g.stroke();
}

function label(g, x, y, r, text) {
  if (!text) return;
  g.font = `600 ${Math.round(r * 0.9)}px "Barlow Condensed", system-ui, sans-serif`;
  g.textAlign = "center";
  g.textBaseline = "top";
  g.lineWidth = 3;
  g.strokeStyle = "rgba(10,8,16,.85)";
  g.fillStyle = "#fff";
  g.strokeText(text, x, y + r + 3);
  g.fillText(text, x, y + r + 3);
}

/** Yuvarlak rozet içinde su damlası. */
export function washIcon(g, x, y, r, color = WASH, text = "") {
  badge(g, x, y, r, color);
  const d = r * 0.62;
  g.save();
  g.translate(x, y);
  g.fillStyle = "#fff";
  g.beginPath();
  g.moveTo(0, -d);
  g.bezierCurveTo(d * 0.35, -d * 0.35, d * 0.7, d * 0.05, d * 0.7, d * 0.3);
  g.arc(0, d * 0.3, d * 0.7, 0, Math.PI);
  g.bezierCurveTo(-d * 0.7, d * 0.05, -d * 0.35, -d * 0.35, 0, -d);
  g.fill();
  g.restore();
  label(g, x, y, r, text);
}

/** Yuvarlak rozet içinde iki tepeli dağ. */
export function viewIcon(g, x, y, r, color = VIEW, text = "") {
  badge(g, x, y, r, color);
  const d = r * 0.62;
  g.save();
  g.translate(x, y);
  g.fillStyle = "#fff";
  g.beginPath();
  g.moveTo(-d, d * 0.55);
  g.lineTo(-d * 0.3, -d * 0.55);
  g.lineTo(0.05 * d, 0.0);
  g.lineTo(d * 0.35, -d * 0.3);
  g.lineTo(d, d * 0.55);
  g.closePath();
  g.fill();
  g.restore();
  label(g, x, y, r, text);
}

/** Kara Panter Tekel rozeti: logo hazırsa PNG, değilse yedek simge. */
export function shopIcon(g, x, y, r, color = SHOP, text = "") {
  badge(g, x, y, r, color);
  if (shopLogo.complete && shopLogo.naturalWidth > 0) {
    const d = r * 0.9;
    g.save();
    g.beginPath();
    g.arc(x, y, d, 0, Math.PI * 2);
    g.clip();
    g.drawImage(shopLogo, x - d, y - d, d * 2, d * 2);
    g.restore();
  } else {
    g.save();
    g.translate(x, y);
    g.fillStyle = "#111";
    g.beginPath();
    g.arc(0, r * 0.06, r * 0.56, 0, Math.PI * 2);
    g.arc(-r * 0.34, -r * 0.34, r * 0.2, 0, Math.PI * 2);
    g.arc(r * 0.34, -r * 0.34, r * 0.2, 0, Math.PI * 2);
    g.fill();
    g.fillStyle = "#32e832";
    g.beginPath();
    g.arc(-r * 0.2, 0, r * 0.1, 0, Math.PI * 2);
    g.arc(r * 0.2, 0, r * 0.1, 0, Math.PI * 2);
    g.fill();
    g.restore();
  }
  label(g, x, y, r, text);
}

/** Yuvarlak rozet içinde tırnaklı lastik (açık arazi). */
export function offroadIcon(g, x, y, r, color = OFFROAD, text = "") {
  badge(g, x, y, r, color);
  g.save();
  g.translate(x, y);
  g.fillStyle = "#fff";
  const R = r * 0.58;
  for (let k = 0; k < 10; k++) { // tırnaklar
    g.save();
    g.rotate((k / 10) * Math.PI * 2);
    g.fillRect(-R * 0.16, -R * 1.08, R * 0.32, R * 0.3);
    g.restore();
  }
  g.beginPath();
  g.arc(0, 0, R * 0.86, 0, Math.PI * 2);
  g.arc(0, 0, R * 0.42, 0, Math.PI * 2, true);
  g.fill();
  g.restore();
  label(g, x, y, r, text);
}

export function poiIcon(g, p, x, y, r, target = false, text = "") {
  if (p.kind === "wash") washIcon(g, x, y, r, target ? TARGET : WASH, text);
  else if (p.kind === "offroad") offroadIcon(g, x, y, r, target ? TARGET : OFFROAD, text);
  else if (p.kind === "shop") shopIcon(g, x, y, r, target ? TARGET : SHOP, text);
  else viewIcon(g, x, y, r, target ? TARGET : VIEW, text);
}

export const washName = (lot) => lot.name || `Alan ${lot.id + 1}`;

/** Dünya verisindeki arsalar, seyir noktaları, özel noktalar ve açık arazi bölgeleri. */
export function makePois(world) {
  const data = world?.data || {};
  const list = [
    ...(world?.lots || []).map((L) => ({ kind: L.kind || "wash", id: L.id, name: washName(L), sub: L.sub || "Alan", short: String(L.id + 1),
      center: L.center, rect: L.rect, src: L })),
    ...(data.views || []).map((v) => ({ kind: "view", id: v.id, name: v.name, sub: v.sub || "Seyir noktası",
      short: "", center: v.center, rect: v.rect, y: v.y || 0, src: v })),
    ...(data.pois || []),
  ];
  (world?.ground?.offroad || []).forEach((r, i) => {
    const cx = (r[0] + r[2]) / 2, cz = (r[1] + r[3]) / 2;
    list.push({ kind: "offroad", id: i, name: "Açık Arazi", sub: "Yol dışı serbest", short: "",
      center: [cx, cz], rect: r, y: world.ground.terrainAt(cx, cz), src: r });
  });
  return list;
}

export function fmtDist(m) {
  return m < 1000 ? `${Math.round(m / 10) * 10} m` : `${(m / 1000).toFixed(1).replace(".", ",")} km`;
}

/** Arazi rengi (yükseklik): göl, kıyı, çayır, kaya, kar. */
function terrainColor(h, water) {
  if (h < water) return [24, 52, 72];
  if (h < water + 2) return [70, 66, 50];
  if (h < 60) return [36 + h * 0.2, 58 + h * 0.15, 30];
  if (h < 170) { const t = (h - 60) / 110; return [48 + 30 * t, 70 - 5 * t, 34 + 30 * t]; }
  if (h < 230) return [92, 86, 82];
  return [200, 202, 210];
}

/**
 * Arazi + yollar + teraslar + göl, dünya koordinatından tuvale `m(x,z)`
 * dönüşümüyle; s: piksel/metre.
 */
export function drawCityBase(g, city, track, m, s, { solids = false, buildings = true, trees = false, contours = true } = {}) {
  const T = city.data.terrain;
  if (T) {
    const cw = T.dx * s + 0.8, ch = T.dz * s + 0.8, n = T.n, H = (i, j) => T.h[Math.min(n - 1, j) * n + Math.min(n - 1, i)];
    for (let j = 0; j < n; j++) {
      for (let i = 0; i < n; i++) {
        const h = H(i, j);
        // kuzeybatıdan ışık: iki yönlü eğimle gölgelendirme
        const hx = H(i + 1, j) - H(Math.max(0, i - 1), j), hz = H(i, j + 1) - H(i, Math.max(0, j - 1));
        const shade = Math.max(0.55, Math.min(1.35, 1 - (hx + hz) * 0.007));
        const c = terrainColor(h, T.water);
        g.fillStyle = `rgb(${c[0] * shade | 0},${c[1] * shade | 0},${c[2] * shade | 0})`;
        const [x, y] = m(T.x0 + i * T.dx - T.dx / 2, T.z0 + j * T.dz - T.dz / 2);
        g.fillRect(x, y, cw, ch);
      }
    }
    if (contours) {
      // eş yükselti eğrileri: 10 m ince, 50 m kalın (hücre sınırlarında)
      for (const [step, col, lw] of [[10, "rgba(20,16,10,.16)", 0.8], [50, "rgba(20,16,10,.34)", 1.3]]) {
        g.strokeStyle = col;
        g.lineWidth = lw;
        g.beginPath();
        for (let j = 0; j < n; j++) {
          for (let i = 0; i < n; i++) {
            const h = H(i, j);
            if (h < T.water) continue;
            const l = Math.floor(h / step);
            const x = T.x0 + i * T.dx + T.dx / 2, z = T.z0 + j * T.dz + T.dz / 2;
            if (i < n - 1 && Math.floor(H(i + 1, j) / step) !== l) { g.moveTo(...m(x, z - T.dz)); g.lineTo(...m(x, z)); }
            if (j < n - 1 && Math.floor(H(i, j + 1) / step) !== l) { g.moveTo(...m(x - T.dx, z)); g.lineTo(...m(x, z)); }
          }
        }
        g.stroke();
      }
    }
  }
  // Açık arazi: taralı, kahverengi çerçeve
  for (const r of city.ground?.offroad || []) {
    const [a, b] = m(r[0], r[1]), [c, d] = m(r[2], r[3]);
    g.save();
    g.beginPath();
    g.rect(a, b, c - a, d - b);
    g.clip();
    g.fillStyle = "rgba(201,120,46,.12)";
    g.fillRect(a, b, c - a, d - b);
    g.strokeStyle = "rgba(201,120,46,.35)";
    g.lineWidth = 1.2;
    g.beginPath();
    for (let k = -(d - b); k < c - a; k += 9) { g.moveTo(a + k, d); g.lineTo(a + k + (d - b), b); }
    g.stroke();
    g.restore();
    g.strokeStyle = "rgba(230,150,70,.85)";
    g.setLineDash([7, 4]);
    g.lineWidth = 1.6;
    g.strokeRect(a, b, c - a, d - b);
    g.setLineDash([]);
  }
  // Şehir zemini (dış halka dahil)
  if (city.bounds) {
    const [bx0, bz0, bx1, bz1] = city.bounds;
    const [a0, b0] = m(bx0 - 70, bz0 - 70), [a1, b1] = m(bx1 + 70, bz1 + 70);
    g.fillStyle = "rgba(22,20,28,.92)";
    g.fillRect(a0, b0, a1 - a0, b1 - b0);
  }
  if (solids) {
    g.fillStyle = "rgba(255,255,255,.05)";
    for (const r of city.data.solids || []) {
      const [a, b] = m(r[0], r[1]), [c, d] = m(r[2], r[3]);
      g.fillRect(a, b, c - a, d - b);
    }
  }
  for (const r of city.data.parks || []) {
    const [a, b] = m(r[0], r[1]), [c, d] = m(r[2], r[3]);
    g.fillStyle = "rgba(78,140,60,.55)";
    g.fillRect(a, b, c - a, d - b);
  }
  g.lineCap = "square";
  const road = (a, b, hw, col) => {
    g.strokeStyle = col;
    g.lineWidth = Math.max(2, hw * 2 * s);
    g.beginPath();
    g.moveTo(...m(...a));
    g.lineTo(...m(...b));
    g.stroke();
  };
  for (const r of city.data.roads || []) road(r.a, r.b, r.hw, r.boulevard ? "rgba(226,218,210,.62)" : "rgba(200,192,186,.42)");
  // Dış yollar (kordon, tepe yolu, iskele, toprak yol) ve meydanlar
  const SC = { asphalt: "rgba(200,192,186,.42)", bridge: "rgba(200,192,186,.5)", cobble: "rgba(214,186,140,.5)",
    dirt: "rgba(170,130,85,.5)", wood: "rgba(190,140,90,.6)" };
  for (const r of city.data.ribbons || []) {
    g.lineWidth = Math.max(2, r.hw * 2 * s);
    g.lineCap = "round";
    for (let i = 0; i < r.pts.length - 1; i++) {
      g.strokeStyle = SC[r.surf[i]] || SC.asphalt;
      g.beginPath();
      g.moveTo(...m(r.pts[i][0], r.pts[i][1]));
      g.lineTo(...m(r.pts[i + 1][0], r.pts[i + 1][1]));
      g.stroke();
    }
    g.lineCap = "square";
  }
  for (const p of city.data.pads || []) {
    const [cx, cy] = m(p.c[0], p.c[1]);
    g.fillStyle = p.kind === "pasture" ? "rgba(120,170,80,.45)" : "rgba(200,192,186,.45)";
    g.beginPath();
    g.arc(cx, cy, Math.max(3, p.r * s), 0, Math.PI * 2);
    g.fill();
  }
  for (const v of city.data.views || []) {
    road(v.road.a, v.road.b, 5, "rgba(200,192,186,.42)");
    const [a, b] = m(v.rect[0], v.rect[1]), [c, d] = m(v.rect[2], v.rect[3]);
    g.fillStyle = "rgba(95,207,114,.28)";
    g.fillRect(a, b, c - a, d - b);
  }
  for (const L of city.lots) {
    const [a, b] = m(L.rect[0], L.rect[1]), [c, d] = m(L.rect[2], L.rect[3]);
    g.fillStyle = "rgba(63,169,255,.25)";
    g.fillRect(a, b, c - a, d - b);
  }
  if (buildings && city.data.walls?.length) {
    // Binalar: gölge + çatı (şehirde ve tepe mahallesinde)
    const off = Math.max(1, s * 1.6);
    g.fillStyle = "rgba(0,0,0,.35)";
    for (const r of city.data.walls) {
      const [a, b] = m(r[0], r[1]), [c, d] = m(r[2], r[3]);
      g.fillRect(a + off, b + off, c - a, d - b);
    }
    g.fillStyle = "rgba(92,86,104,.95)";
    for (const r of city.data.walls) {
      const [a, b] = m(r[0], r[1]), [c, d] = m(r[2], r[3]);
      g.fillRect(a, b, c - a, d - b);
    }
    if (s > 1.2) {
      g.strokeStyle = "rgba(160,150,175,.5)";
      g.lineWidth = 1;
      for (const r of city.data.walls) {
        const [a, b] = m(r[0], r[1]), [c, d] = m(r[2], r[3]);
        g.strokeRect(a + 0.5, b + 0.5, c - a - 1, d - b - 1);
      }
    }
  }
  if (trees) {
    g.fillStyle = "rgba(70,130,55,.85)";
    for (const t of city.data.trees || []) {
      const [x, y] = m(t[0], t[1]);
      g.beginPath();
      g.arc(x, y, Math.max(1.2, 1.6 * s), 0, Math.PI * 2);
      g.fill();
    }
  }
  // Tur rotası
  if (track?.pts?.length) {
    g.beginPath();
    track.pts.forEach((p, i) => (i ? g.lineTo(...m(p[0], p[1])) : g.moveTo(...m(p[0], p[1]))));
    g.closePath();
    g.strokeStyle = "rgba(255,160,70,.6)";
    g.lineWidth = 2;
    g.setLineDash([6, 5]);
    g.stroke();
    g.setLineDash([]);
  }
}

export class BigMap {
  constructor(root, city, track, { onTarget = () => {}, pois } = {}) {
    this.root = root;
    this.city = city;
    this.track = track;
    this.onTarget = onTarget;
    this.pois = pois ?? makePois(city);
    this.canvas = root.querySelector("canvas");
    this.list = root.querySelector(".poi-list, .wash-list");
    this.target = null;
    this.bike = { x: 0, z: 0, yaw: 0 };
    this.zoom = 1; // 1 = haritanın tamamı
    this.center = null; // dünya [x, z]; null = harita ortası
    this.ptrs = new Map();
    this.labels = this.#areaLabels();
    const c = this.canvas;
    c.addEventListener("pointerdown", (e) => this.#down(e));
    c.addEventListener("pointermove", (e) => this.#move(e));
    c.addEventListener("pointerup", (e) => this.#up(e));
    c.addEventListener("pointercancel", (e) => this.ptrs.delete(e.pointerId));
    c.addEventListener("wheel", (e) => {
      e.preventDefault();
      const rc = rect(c), q = pt(e);
      this.#zoomAt(Math.exp(-e.deltaY * 0.0016), q.x - rc.left, q.y - rc.top);
    }, { passive: false });
    root.querySelector(".map-zoom-in")?.addEventListener("click", () => this.#zoomAt(1.6));
    root.querySelector(".map-zoom-out")?.addEventListener("click", () => this.#zoomAt(1 / 1.6));
    root.querySelector(".map-me")?.addEventListener("click", () => {
      this.zoom = Math.max(this.zoom, 4);
      this.center = [this.bike.x, this.bike.z];
      this.draw();
    });
    root.querySelector(".map-all")?.addEventListener("click", () => { this.zoom = 1; this.center = null; this.draw(); });
    addEventListener("resize", () => { if (!root.hidden) this.draw(); });
    onShopLogo(() => { if (!root.hidden) this.draw(); });
  }

  open(x, z, yaw) {
    this.bike = { x, z, yaw };
    this.root.hidden = false;
    this.draw();
    this.#renderList();
  }

  close() { this.root.hidden = true; }

  zoomBy(f) { this.#zoomAt(f); }

  /** Bölge adları: şehir, göl, mahalle, meydanlar, açık arazi */
  #areaLabels() {
    const d = this.city.data, out = [];
    const [bx0, bz0, bx1, bz1] = this.city.bounds;
    out.push({ t: "ALTAY", x: (bx0 + bx1) / 2, z: (bz0 + bz1) / 2, big: true });
    if (d.lake) out.push({ t: "Göl", x: d.lake.c[0], z: d.lake.c[1], water: true });
    for (const p of d.pads || []) out.push({ t: p.name, x: p.c[0], z: p.c[1] - p.r - 8 });
    for (const r of this.city.ground?.offroad || []) out.push({ t: "AÇIK ARAZİ", x: (r[0] + r[2]) / 2 - 150, z: (r[1] + r[3]) / 2 + 20, off: true });
    // Tepe mahallesi: şehir dışındaki binaların ortası
    const fl = d.flat || [-1e9, -1e9, 1e9, 1e9];
    const vil = d.villages || [];
    const hs = d.walls.filter((w) => (w[0] < fl[0] || w[2] > fl[2] || w[1] < fl[1] || w[3] > fl[3])
      && vil.every((v) => Math.hypot((w[0] + w[2]) / 2 - v.c[0], (w[1] + w[3]) / 2 - v.c[1]) > 70));
    if (hs.length > 4) {
      const cx = hs.reduce((a, w) => a + w[0] + w[2], 0) / (2 * hs.length), cz = hs.reduce((a, w) => a + w[1] + w[3], 0) / (2 * hs.length);
      out.push({ t: "Tepe Mahallesi", x: cx + 30, z: cz });
    }
    return out;
  }

  /** Dünya -> tuval: zoom 1'de harita sığar, kuzey yukarı. */
  #fit() {
    const c = this.canvas, dpr = Math.min(2, devicePixelRatio || 1);
    const W = c.clientWidth, H = c.clientHeight;
    if (c.width !== Math.round(W * dpr) || c.height !== Math.round(H * dpr)) { c.width = Math.round(W * dpr); c.height = Math.round(H * dpr); }
    const [x0, z0, x1, z1] = this.city.data.map_bounds || this.city.bounds;
    const s0 = Math.min(W / (x1 - x0 + 30), H / (z1 - z0 + 30));
    this.zoom = Math.max(1, Math.min(14, this.zoom));
    const s = s0 * this.zoom;
    let [cx, cz] = this.center || [(x0 + x1) / 2, (z0 + z1) / 2];
    // harita dışına kaçmasın
    const hw = W / 2 / s, hh = H / 2 / s;
    cx = hw * 2 >= x1 - x0 ? (x0 + x1) / 2 : Math.max(x0 + hw, Math.min(x1 - hw, cx));
    cz = hh * 2 >= z1 - z0 ? (z0 + z1) / 2 : Math.max(z0 + hh, Math.min(z1 - hh, cz));
    if (this.center) this.center = [cx, cz];
    this.k = { s, dpr, W, H, ox: W / 2 - cx * s, oz: H / 2 - cz * s };
  }

  #p(x, z) { return [this.k.ox + x * this.k.s, this.k.oz + z * this.k.s]; }
  #w(px, py) { return [(px - this.k.ox) / this.k.s, (py - this.k.oz) / this.k.s]; }

  /** Ekran noktası (px, py) yerinde kalarak yakınlaş */
  #zoomAt(f, px, py) {
    if (!this.k) this.#fit();
    px ??= this.k.W / 2;
    py ??= this.k.H / 2;
    const [wx, wz] = this.#w(px, py);
    const z1 = Math.max(1, Math.min(14, this.zoom * f));
    const s1 = (this.k.s / this.zoom) * z1;
    this.zoom = z1;
    this.center = [wx - (px - this.k.W / 2) / s1, wz - (py - this.k.H / 2) / s1];
    this.#queue();
  }

  #queue() {
    if (this.raf) return;
    this.raf = requestAnimationFrame(() => { this.raf = 0; this.draw(); });
  }

  #local(e) {
    const rc = rect(this.canvas), q = pt(e);
    return [q.x - rc.left, q.y - rc.top];
  }

  #down(e) {
    this.canvas.setPointerCapture?.(e.pointerId);
    const [x, y] = this.#local(e);
    this.ptrs.set(e.pointerId, { x, y, x0: x, y0: y });
    this.moved = this.ptrs.size > 1 ? true : false;
    if (this.ptrs.size === 2) {
      const [a, b] = [...this.ptrs.values()];
      this.pinch = { d: Math.hypot(a.x - b.x, a.y - b.y), zoom: this.zoom };
    }
  }

  #move(e) {
    const P = this.ptrs.get(e.pointerId);
    if (!P) return;
    const [x, y] = this.#local(e);
    const dx = x - P.x, dy = y - P.y;
    P.x = x; P.y = y;
    if (Math.hypot(x - P.x0, y - P.y0) > 6) this.moved = true;
    if (this.ptrs.size === 2 && this.pinch) {
      const [a, b] = [...this.ptrs.values()];
      const d = Math.hypot(a.x - b.x, a.y - b.y);
      this.#zoomAt((this.pinch.zoom * d) / this.pinch.d / this.zoom, (a.x + b.x) / 2, (a.y + b.y) / 2);
      return;
    }
    if (!this.moved || this.ptrs.size !== 1) return;
    const [cx, cz] = this.center || this.#w(this.k.W / 2, this.k.H / 2);
    this.center = [cx - dx / this.k.s, cz - dy / this.k.s];
    this.#queue();
  }

  #up(e) {
    const P = this.ptrs.get(e.pointerId);
    this.ptrs.delete(e.pointerId);
    if (this.ptrs.size < 2) this.pinch = null;
    if (P && !this.moved && this.ptrs.size === 0) this.#tap(P.x, P.y);
  }

  draw() {
    this.#fit();
    const g = this.canvas.getContext("2d"), { s, dpr, W, H } = this.k;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, W, H);
    g.save();
    g.beginPath();
    g.roundRect(0, 0, W, H, 12);
    g.clip();
    g.fillStyle = "#16131c";
    g.fillRect(0, 0, W, H);
    drawCityBase(g, this.city, this.track, (x, z) => this.#p(x, z), s, { solids: true, trees: s > 1.6 });
    this.#drawLabels(g);
    g.restore();
    const { x, z, yaw } = this.bike;
    if (this.target) {
      g.strokeStyle = TARGET;
      g.lineWidth = 2;
      g.setLineDash([3, 4]);
      g.beginPath();
      g.moveTo(...this.#p(x, z));
      g.lineTo(...this.#p(...this.target.center));
      g.stroke();
      g.setLineDash([]);
    }
    const r = Math.max(11, Math.min(18, s * 14));
    for (const P of this.pois) poiIcon(g, P, ...this.#p(...P.center), r, P === this.target, P.short);
    // Motor
    const [bx, bz] = this.#p(x, z);
    g.save();
    g.translate(bx, bz);
    g.rotate(-yaw);
    g.fillStyle = "#fff";
    g.strokeStyle = "rgba(10,8,16,.9)";
    g.lineWidth = 2;
    g.beginPath();
    g.moveTo(0, -11);
    g.lineTo(7, 8);
    g.lineTo(0, 4);
    g.lineTo(-7, 8);
    g.closePath();
    g.fill();
    g.stroke();
    g.restore();
    this.#drawScale(g);
  }

  #drawLabels(g) {
    const { s } = this.k;
    g.textAlign = "center";
    g.textBaseline = "middle";
    for (const L of this.labels) {
      if (L.big && (s * 300 < 60 || s > 2)) continue;
      const [x, y] = this.#p(L.x, L.z);
      const size = L.big ? Math.min(54, Math.max(18, s * 40)) : Math.min(22, Math.max(13, s * 9));
      g.font = `${L.big ? 800 : 600} ${Math.round(size)}px "Barlow Condensed", system-ui, sans-serif`;
      g.lineWidth = 3;
      g.strokeStyle = "rgba(10,8,16,.7)";
      g.fillStyle = L.big ? "rgba(255,255,255,.16)" : L.water ? "#9fd3ef" : L.off ? "#f0b070" : "rgba(255,255,255,.85)";
      if (!L.big) g.strokeText(L.t, x, y);
      g.fillText(L.t, x, y);
    }
  }

  /** Ölçek çubuğu ve kuzey oku */
  #drawScale(g) {
    const { s, H, W } = this.k;
    const nice = [10, 20, 50, 100, 200, 500, 1000];
    const m = nice.find((v) => v * s > 70) || 1000;
    const L = m * s, x = 16, y = H - 18;
    g.strokeStyle = "rgba(10,8,16,.8)";
    g.lineWidth = 5;
    g.beginPath(); g.moveTo(x, y); g.lineTo(x + L, y); g.stroke();
    g.strokeStyle = "#fff";
    g.lineWidth = 2;
    g.beginPath(); g.moveTo(x, y - 5); g.lineTo(x, y); g.lineTo(x + L, y); g.lineTo(x + L, y - 5); g.stroke();
    g.font = '600 15px "Barlow Condensed", system-ui, sans-serif';
    g.textAlign = "left";
    g.textBaseline = "bottom";
    g.fillStyle = "#fff";
    g.fillText(m >= 1000 ? `${m / 1000} km` : `${m} m`, x + L + 6, y + 4);
    // kuzey
    const nx = W - 26, ny = 30;
    g.fillStyle = "rgba(10,8,16,.6)";
    g.beginPath(); g.arc(nx, ny, 16, 0, Math.PI * 2); g.fill();
    g.fillStyle = "#ff6a2a";
    g.beginPath(); g.moveTo(nx, ny - 12); g.lineTo(nx + 6, ny + 2); g.lineTo(nx - 6, ny + 2); g.closePath(); g.fill();
    g.fillStyle = "#fff";
    g.font = '700 12px "Barlow Condensed", system-ui, sans-serif';
    g.textAlign = "center";
    g.textBaseline = "middle";
    g.fillText("K", nx, ny + 8);
  }

  #renderList() {
    if (!this.list) return;
    const { x, z } = this.bike;
    const pois = [...this.pois].sort((a, b) => this.#dist(a, x, z) - this.#dist(b, x, z));
    this.list.innerHTML = "";
    for (const P of pois) {
      const b = document.createElement("button");
      b.className = `wash-item ${P.kind}` + (P === this.target ? " on" : "");
      const dot = P.kind === "wash" ? P.short : P.kind === "shop" && shopLogoUrl ? `<img src="${shopLogoUrl}" alt="${P.short || ""}">` : P.kind === "offroad" ? "◎" : "▲";
      b.innerHTML = `<span class="dot">${dot}</span><span class="nm">${P.name}<small>${P.sub}</small></span><span class="ds">${fmtDist(this.#dist(P, x, z))}</span>`;
      b.addEventListener("click", () => this.setTarget(P === this.target ? null : P));
      this.list.append(b);
    }
  }

  #dist(P, x, z) { return Math.hypot(P.center[0] - x, P.center[1] - z); }

  nearest(x, z, kind = "wash") {
    return this.pois.filter((p) => p.kind === kind)
      .reduce((a, b) => (this.#dist(a, x, z) <= this.#dist(b, x, z) ? a : b));
  }

  setTarget(P) {
    this.target = P;
    this.onTarget(P);
    if (!this.root.hidden) { this.draw(); this.#renderList(); }
  }

  #tap(px, py) {
    let best = null, bd = 28 * 28;
    for (const P of this.pois) {
      const [a, b] = this.#p(...P.center);
      const d = (a - px) ** 2 + (b - py) ** 2;
      if (d < bd) { bd = d; best = P; }
    }
    if (best) this.setTarget(best === this.target ? null : best);
  }

}
