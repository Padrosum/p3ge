// Şehir dokuları: açılışta tarayıcıda üretilir (indirme yok).
// - Zemin/ağaç/arazi: tekrarlanan ayrıntı dokusu + normal haritası, dünya
//   koordinatından üç yönlü (triplanar) örneklenir; UV gerekmez. Doku rengi
//   malzemenin kendi rengini çarpar (0,5 = nötr), gece ışığı ayarı bozulmaz.
// - Cepheler: pencere çerçevesi, denizlik, klima, panjur, balkon, tuğla;
//   zemin katta Türkçe tabelalı dükkânlar (ayrı doku, dünya yüksekliğinden).
import * as THREE from "three";

// ---------------- Yardımcılar ----------------
function rng(seed) {
  return () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
const clamp = (v, a, b) => (v < a ? a : v > b ? b : v);
const hex = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
const smooth = (t) => t * t * (3 - 2 * t);

/** Sarmalanan (kenarsız) değer gürültüsü, 0..1 */
function vnoise(S, cells, r) {
  const g = new Float32Array(cells * cells);
  for (let i = 0; i < g.length; i++) g[i] = r();
  const out = new Float32Array(S * S);
  const k = cells / S;
  for (let y = 0; y < S; y++) {
    const fy = y * k, y0 = Math.floor(fy), ty = smooth(fy - y0), y1 = (y0 + 1) % cells;
    for (let x = 0; x < S; x++) {
      const fx = x * k, x0 = Math.floor(fx), tx = smooth(fx - x0), x1 = (x0 + 1) % cells;
      const a = g[y0 * cells + x0], b = g[y0 * cells + x1], c = g[y1 * cells + x0], d = g[y1 * cells + x1];
      out[y * S + x] = (a + (b - a) * tx) * (1 - ty) + (c + (d - c) * tx) * ty;
    }
  }
  return out;
}

function fbm(S, base, oct, r, gain = 0.5) {
  const out = new Float32Array(S * S);
  let amp = 1, sum = 0;
  for (let o = 0, c = base; o < oct && c <= S; o++, c *= 2) {
    const n = vnoise(S, c, r);
    for (let i = 0; i < out.length; i++) out[i] += n[i] * amp;
    sum += amp;
    amp *= gain;
  }
  for (let i = 0; i < out.length; i++) out[i] /= sum;
  return out;
}

/** Sarmalanan Voronoi: f1, f2 (piksel), id */
function voronoi(S, n, r, jitter = 0.85) {
  const cs = S / n;
  const px = new Float32Array(n * n), py = new Float32Array(n * n);
  for (let j = 0; j < n; j++) {
    for (let i = 0; i < n; i++) {
      px[j * n + i] = (i + 0.5 + (r() - 0.5) * jitter) * cs;
      py[j * n + i] = (j + 0.5 + (r() - 0.5) * jitter) * cs;
    }
  }
  const f1 = new Float32Array(S * S), f2 = new Float32Array(S * S), id = new Int32Array(S * S);
  for (let y = 0; y < S; y++) {
    const cy = Math.floor(y / cs);
    for (let x = 0; x < S; x++) {
      const cx = Math.floor(x / cs);
      let d1 = 1e9, d2 = 1e9, best = 0;
      for (let dj = -1; dj <= 1; dj++) {
        const rj = cy + dj, wj = (rj + n) % n, oy = (rj - wj) * cs;
        for (let di = -1; di <= 1; di++) {
          const ri = cx + di, wi = (ri + n) % n, ox = (ri - wi) * cs;
          const k = wj * n + wi;
          const dx = px[k] + ox - x, dy = py[k] + oy - y;
          const d = Math.sqrt(dx * dx + dy * dy);
          if (d < d1) { d2 = d1; d1 = d; best = k; } else if (d < d2) d2 = d;
        }
      }
      const p = y * S + x;
      f1[p] = d1; f2[p] = d2; id[p] = best;
    }
  }
  return { f1, f2, id };
}

/** Katman: renk çarpanı (1 = nötr) ve yükseklik */
function layer(S) {
  const col = new Float32Array(S * S * 3).fill(1);
  return { S, col, h: new Float32Array(S * S) };
}

function normalFromHeight(h, S, strength) {
  const out = new Uint8Array(S * S * 4);
  for (let y = 0; y < S; y++) {
    const yu = ((y - 1 + S) % S) * S, yd = ((y + 1) % S) * S;
    for (let x = 0; x < S; x++) {
      const xl = (x - 1 + S) % S, xr = (x + 1) % S;
      const dx = (h[y * S + xr] - h[y * S + xl]) * strength;
      const dy = (h[yd + x] - h[yu + x]) * strength;
      const il = 1 / Math.sqrt(dx * dx + dy * dy + 1);
      const p = (y * S + x) * 4;
      out[p] = (-dx * il * 0.5 + 0.5) * 255;
      out[p + 1] = (-dy * il * 0.5 + 0.5) * 255;
      out[p + 2] = (il * 0.5 + 0.5) * 255;
      out[p + 3] = 255;
    }
  }
  return out;
}

let ANISO = 4;
function dataTex(u8, S, srgb = false) {
  const t = new THREE.DataTexture(u8, S, S, THREE.RGBAFormat);
  t.wrapS = t.wrapT = THREE.RepeatWrapping;
  t.generateMipmaps = true;
  t.minFilter = THREE.LinearMipmapLinearFilter;
  t.magFilter = THREE.LinearFilter;
  t.anisotropy = ANISO;
  t.colorSpace = srgb ? THREE.SRGBColorSpace : THREE.NoColorSpace;
  t.needsUpdate = true;
  return t;
}

/** Katmanı (renk çarpanı, yükseklik) dokuya çevir */
function bake(L, strength) {
  const { S, col, h } = L;
  const a = new Uint8Array(S * S * 4);
  for (let i = 0; i < S * S; i++) {
    a[i * 4] = clamp(col[i * 3] * 128, 0, 255);
    a[i * 4 + 1] = clamp(col[i * 3 + 1] * 128, 0, 255);
    a[i * 4 + 2] = clamp(col[i * 3 + 2] * 128, 0, 255);
    a[i * 4 + 3] = 255;
  }
  return { alb: dataTex(a, S), nrm: dataTex(normalFromHeight(h, S, strength), S) };
}

const mulRGB = (L, i, r, g, b) => { L.col[i * 3] *= r; L.col[i * 3 + 1] *= g; L.col[i * 3 + 2] *= b; };

/** Rastgele yürüyen çatlak çizgisi (sarmalı) */
function crack(L, r, len, depth = 0.6, dark = 0.55) {
  const S = L.S;
  let x = r() * S, y = r() * S, a = r() * Math.PI * 2;
  for (let s = 0; s < len; s++) {
    a += (r() - 0.5) * 0.7;
    x += Math.cos(a); y += Math.sin(a);
    if (r() < 0.012) crack(L, r, len * 0.35 | 0, depth * 0.8, dark + 0.15); // dal
    const ix = ((Math.round(x) % S) + S) % S, iy = ((Math.round(y) % S) + S) % S;
    const i = iy * S + ix;
    L.h[i] -= depth;
    mulRGB(L, i, dark, dark, dark);
  }
}

// ---------------- Zemin dokuları ----------------
function asphalt(S) {
  const r = rng(11), L = layer(S);
  const big = fbm(S, 4, 4, r), fine = fbm(S, 64, 3, r), grain = vnoise(S, S / 2, r);
  for (let i = 0; i < S * S; i++) {
    const v = 0.82 + big[i] * 0.3 + (fine[i] - 0.5) * 0.25 + (grain[i] - 0.5) * 0.18;
    mulRGB(L, i, v * 0.97, v * 0.98, v * 1.06);
    L.h[i] = fine[i] * 0.6 + grain[i] * 0.5;
  }
  // iri agrega taneleri
  for (let k = 0; k < S * S / 80; k++) {
    const x = (r() * S) | 0, y = (r() * S) | 0, rad = r() < 0.8 ? 1 : 2, lum = 1.12 + r() * 0.3;
    for (let dy = -rad; dy <= rad; dy++) {
      for (let dx = -rad; dx <= rad; dx++) {
        if (dx * dx + dy * dy > rad * rad) continue;
        const i = (((y + dy) % S + S) % S) * S + (((x + dx) % S + S) % S);
        mulRGB(L, i, lum, lum, lum * 0.97);
        L.h[i] += 0.8;
      }
    }
  }
  // yama (dikdörtgen tamir) ve yağ lekeleri
  for (let k = 0; k < 2; k++) {
    const x0 = r() * S | 0, y0 = r() * S | 0, w = S * (0.18 + r() * 0.2) | 0, hgt = S * (0.12 + r() * 0.25) | 0;
    const tone = 0.72 + r() * 0.1;
    for (let y = 0; y < hgt; y++) {
      for (let x = 0; x < w; x++) {
        const i = ((y0 + y) % S) * S + ((x0 + x) % S);
        mulRGB(L, i, tone, tone, tone);
        if (x === 0 || y === 0 || x === w - 1 || y === hgt - 1) { L.h[i] -= 0.8; mulRGB(L, i, 0.7, 0.7, 0.7); }
      }
    }
  }
  for (let k = 0; k < 5; k++) {
    const cx = r() * S, cy = r() * S, rad = S * (0.02 + r() * 0.05);
    for (let y = -rad; y <= rad; y++) {
      for (let x = -rad; x <= rad; x++) {
        const d = Math.hypot(x, y) / rad;
        if (d > 1) continue;
        const i = ((((cy + y) | 0) % S + S) % S) * S + ((((cx + x) | 0) % S + S) % S);
        const f = 1 - 0.35 * smooth(1 - d);
        mulRGB(L, i, f, f, f * 1.03);
      }
    }
  }
  for (let k = 0; k < 7; k++) crack(L, r, S * (0.3 + r() * 0.5) | 0);
  return bake(L, 2.2);
}

/** Parke taşı (kilitli beton): 20×10 cm, sepet örgü; çoğu gri, bazıları kırmızımsı */
function pavers(S) {
  const r = rng(22), L = layer(S);
  const n = 16, cs = S / n; // 16 hücre × 20 cm = 3,2 m
  const noise = fbm(S, 32, 3, r), grain = vnoise(S, S / 2, r);
  const tones = [];
  for (let k = 0; k < n * n * 2; k++) {
    const red = r() < 0.12;
    const t = 0.9 + r() * 0.2;
    tones.push(red ? [t * 1.12, t * 0.93, t * 0.88] : [t, t * 0.99, t * 0.97]);
  }
  for (let y = 0; y < S; y++) {
    const cy = Math.floor(y / cs), fy = y - cy * cs;
    for (let x = 0; x < S; x++) {
      const cx = Math.floor(x / cs), fx = x - cx * cs;
      const horiz = (cx + cy) % 2 === 0;
      const half = horiz ? (fy < cs / 2 ? 0 : 1) : (fx < cs / 2 ? 0 : 1);
      // taşa göre yerel koordinat, kenara uzaklık
      const lx = horiz ? fx : fx - half * cs / 2, ly = horiz ? fy - half * cs / 2 : fy;
      const w = horiz ? cs : cs / 2, hh = horiz ? cs / 2 : cs;
      const e = Math.min(lx, ly, w - 1 - lx, hh - 1 - ly);
      const i = y * S + x;
      const t = tones[(cy * n + cx) * 2 + half];
      const v = 0.9 + (noise[i] - 0.5) * 0.35 + (grain[i] - 0.5) * 0.2;
      if (e < 1.2) { // derz
        mulRGB(L, i, 0.62, 0.61, 0.59);
        L.h[i] = 0;
      } else {
        mulRGB(L, i, t[0] * v, t[1] * v, t[2] * v);
        L.h[i] = 0.6 + Math.min(e, 3.5) * 0.12 + grain[i] * 0.08;
      }
    }
  }
  // sakız/leke noktaları
  for (let k = 0; k < 60; k++) {
    const x = r() * S | 0, y = r() * S | 0, rad = 1 + (r() * 2 | 0);
    for (let dy = -rad; dy <= rad; dy++) {
      for (let dx = -rad; dx <= rad; dx++) {
        if (dx * dx + dy * dy > rad * rad) continue;
        mulRGB(L, (((y + dy) % S + S) % S) * S + (((x + dx) % S + S) % S), 0.62, 0.62, 0.62);
      }
    }
  }
  return bake(L, 3.0);
}

/** Arnavut kaldırımı: düzensiz yuvarlak taşlar */
function cobble(S) {
  const r = rng(33), L = layer(S);
  const v = voronoi(S, 14, r, 0.9);
  const tone = Array.from({ length: 14 * 14 }, () => 0.75 + r() * 0.45);
  const tint = Array.from({ length: 14 * 14 }, () => (r() < 0.25 ? [1.08, 0.98, 0.88] : [1, 1, 1.02]));
  const fine = fbm(S, 64, 2, r);
  for (let i = 0; i < S * S; i++) {
    const edge = v.f2[i] - v.f1[i];
    const k = v.id[i];
    if (edge < 2.2) {
      mulRGB(L, i, 0.35, 0.33, 0.3);
      L.h[i] = 0;
    } else {
      const dome = Math.min(edge, 12) / 12;
      const t = tone[k] * (0.85 + dome * 0.25) * (0.9 + fine[i] * 0.2);
      mulRGB(L, i, t * tint[k][0], t * tint[k][1], t * tint[k][2]);
      L.h[i] = Math.sqrt(dome) * 2.5 + fine[i] * 0.3;
    }
  }
  return bake(L, 1.6);
}

function gravel(S) {
  const r = rng(44), L = layer(S);
  const v = voronoi(S, 48, r, 1.0);
  const fine = fbm(S, 32, 3, r);
  const tone = Array.from({ length: 48 * 48 }, () => [0.7 + r() * 0.7, r()]);
  for (let i = 0; i < S * S; i++) {
    const edge = v.f2[i] - v.f1[i], [t, w] = tone[v.id[i]];
    if (edge < 1.3) { mulRGB(L, i, 0.5, 0.47, 0.44); L.h[i] = 0; continue; }
    const dome = Math.min(edge, 5) / 5;
    const c = t * (0.8 + dome * 0.3) * (0.9 + fine[i] * 0.2);
    mulRGB(L, i, c * (1 + w * 0.12), c, c * (1 - w * 0.1));
    L.h[i] = dome * 1.5;
  }
  return bake(L, 1.8);
}

function concrete(S, seed, joints = 0) {
  const r = rng(seed), L = layer(S);
  const big = fbm(S, 4, 4, r), fine = fbm(S, 64, 3, r), pit = vnoise(S, S / 2, r);
  for (let i = 0; i < S * S; i++) {
    const v = 0.85 + big[i] * 0.22 + (fine[i] - 0.5) * 0.2 - (pit[i] > 0.82 ? 0.15 : 0);
    mulRGB(L, i, v, v, v);
    L.h[i] = fine[i] * 0.5 - (pit[i] > 0.82 ? 0.6 : 0);
  }
  if (joints) {
    for (let y = 0; y < S; y++) {
      for (let x = 0; x < S; x++) {
        if (x % (S / joints) < 1) { const i = y * S + x; L.h[i] -= 0.6; mulRGB(L, i, 0.85, 0.85, 0.85); }
      }
    }
  }
  for (let k = 0; k < 3; k++) crack(L, r, S * 0.3 | 0, 0.5, 0.7);
  return bake(L, 1.6);
}

/** Çim zemini: kısa ot darbeleri, sarımsı/koyu lekeler */
function grassGround(S, dry = 0) {
  const r = rng(55 + dry * 10), L = layer(S);
  const patch = fbm(S, 4, 3, r), fine = fbm(S, 64, 2, r);
  const st = new Float32Array(S * S).fill(1);
  for (let k = 0; k < S * S / 22; k++) {
    const x = r() * S, y = r() * S, a = r() * Math.PI * 2, len = 3 + r() * 7;
    const g = (70 + r() * 150) / 128, dx = Math.cos(a), dy = Math.sin(a), wide = r() < 0.5;
    for (let t = 0; t < len; t += 0.7) {
      const ix = ((x + dx * t) | 0) & (S - 1), iy = ((y + dy * t) | 0) & (S - 1);
      st[iy * S + ix] = g;
      if (wide) st[iy * S + ((ix + 1) & (S - 1))] = g;
    }
  }
  for (let i = 0; i < S * S; i++) {
    const s = st[i], p = patch[i];
    const yel = clamp((p - 0.55) * 3 + dry, 0, 1); // kuru lekeler
    const dk = 0.75 + s * 0.35 + (fine[i] - 0.5) * 0.2;
    mulRGB(L, i, dk * (1 + yel * 0.9), dk * (1 + yel * 0.15), dk * (1 - yel * 0.3));
    L.h[i] = s * 1.2;
  }
  // toprak açıklıkları
  for (let i = 0; i < S * S; i++) {
    if (patch[i] < 0.22 + dry * 0.15) {
      const f = clamp((0.22 + dry * 0.15 - patch[i]) * 8, 0, 1);
      L.col[i * 3] = L.col[i * 3] * (1 - f) + 1.5 * f;
      L.col[i * 3 + 1] = L.col[i * 3 + 1] * (1 - f) + 0.75 * f;
      L.col[i * 3 + 2] = L.col[i * 3 + 2] * (1 - f) + 0.7 * f;
    }
  }
  return bake(L, 2.0);
}

function rock(S) {
  const r = rng(66), L = layer(S);
  const big = fbm(S, 4, 5, r, 0.55), v = voronoi(S, 11, r, 1);
  for (let i = 0; i < S * S; i++) {
    const y = (i / S) | 0;
    const strata = Math.sin((y / S) * Math.PI * 2 * 9 + big[i] * 6) * 0.5 + 0.5;
    const ridge = 1 - Math.abs(big[i] * 2 - 1);
    const crackE = v.f2[i] - v.f1[i];
    let c = 0.72 + ridge * 0.35 + strata * 0.22;
    let h = ridge * 3 + strata * 1.0;
    if (crackE < 1.5) { c *= 0.78; h -= 1; }
    mulRGB(L, i, c * 1.02, c, c * 0.96);
    L.h[i] = h;
  }
  for (let k = 0; k < 6; k++) crack(L, r, S * 0.3 | 0, 1.0, 0.65);
  return bake(L, 1.4);
}

function sand(S) {
  const r = rng(77), L = layer(S);
  const big = fbm(S, 4, 3, r), fine = vnoise(S, S / 2, r);
  for (let i = 0; i < S * S; i++) {
    const x = i % S, y = (i / S) | 0;
    const rip = Math.sin((x * 0.6 + y) / S * Math.PI * 2 * 22 + big[i] * 8) * 0.5 + 0.5;
    const v = 0.85 + rip * 0.12 + (fine[i] - 0.5) * 0.25 + big[i] * 0.15;
    mulRGB(L, i, v, v, v);
    L.h[i] = rip * 0.8 + fine[i] * 0.3;
  }
  return bake(L, 1.6);
}

function snow(S) {
  const r = rng(88), L = layer(S);
  const big = fbm(S, 4, 4, r), fine = vnoise(S, S / 2, r);
  for (let i = 0; i < S * S; i++) {
    const v = 0.92 + big[i] * 0.12 + (fine[i] - 0.5) * 0.06;
    mulRGB(L, i, v, v, v * 1.02);
    L.h[i] = big[i] * 2 + fine[i] * 0.2;
  }
  return bake(L, 1.2);
}

function dirt(S) {
  const r = rng(99), L = layer(S);
  const big = fbm(S, 4, 4, r), v = voronoi(S, 40, r, 1), fine = vnoise(S, S / 2, r);
  for (let i = 0; i < S * S; i++) {
    let c = 0.75 + big[i] * 0.4 + (fine[i] - 0.5) * 0.25;
    let h = big[i] * 1.5 + fine[i] * 0.4;
    const e = v.f2[i] - v.f1[i];
    if (((v.id[i] * 2654435761) >>> 0) % 7 === 0 && e > 1.2) { c *= 1.35; h += Math.min(e, 4) * 0.5; } // çakıl
    mulRGB(L, i, c, c * 0.97, c * 0.92);
    L.h[i] = h;
  }
  return bake(L, 1.6);
}

/** Bitümlü çatı membranı: 1 m'lik şeritler, bindirmeler, çakıl, lekeler */
function roof(S) {
  const r = rng(111), L = layer(S);
  const big = fbm(S, 4, 4, r), grain = vnoise(S, S / 2, r);
  const strip = S / 5;
  for (let i = 0; i < S * S; i++) {
    const y = (i / S) | 0, fy = y % strip;
    let v = 0.8 + big[i] * 0.3 + (grain[i] - 0.5) * 0.3;
    let h = grain[i] * 0.4;
    if (fy < 3) { v *= 1.25; h += 1.2 - fy * 0.3; } // bindirme
    if (grain[i] > 0.85) v *= 1.4;
    mulRGB(L, i, v, v, v);
    L.h[i] = h;
  }
  return bake(L, 2.0);
}

/** Yaprak kümesi: üst üste binen yapraklar, araları koyu */
function leaves(S) {
  const r = rng(122), L = layer(S);
  const lv = new Float32Array(S * S).fill(30 / 255), lh = new Float32Array(S * S);
  for (let k = 0; k < S * S / 90; k++) {
    const x = r() * S, y = r() * S, a = r() * Math.PI, len = 5 + r() * 6, wd = len * 0.45;
    const v = (90 + r() * 165) / 255, hue = r(), ca = Math.cos(a), sa = Math.sin(a), R = Math.ceil(len);
    for (let oy = -R; oy <= R; oy++) {
      for (let ox = -R; ox <= R; ox++) {
        const u = (ox * ca + oy * sa) / len, w = (-ox * sa + oy * ca) / wd;
        const q = u * u + w * w;
        if (q > 1) continue;
        const i = (((y + oy) | 0) & (S - 1)) * S + (((x + ox) | 0) & (S - 1));
        lv[i] = v * (1 - q * 0.35); // ortası parlak, kenarı koyu
        lh[i] = hue;
      }
    }
  }
  for (let i = 0; i < S * S; i++) {
    const v = lv[i], hue = lh[i];
    const c = 0.35 + v * 1.25;
    mulRGB(L, i, c * (0.9 + hue * 0.25), c * (1.0 + hue * 0.08), c * (0.85 - hue * 0.1));
    L.h[i] = v * 2.4;
  }
  return bake(L, 2.4);
}

function bark(S) {
  const r = rng(133), L = layer(S);
  const n = vnoise(S, 16, r), fine = fbm(S, 32, 3, r);
  for (let i = 0; i < S * S; i++) {
    const x = i % S, y = (i / S) | 0;
    // dikey lifler: x boyunca hızlı, y boyunca yavaş değişen gürültü
    const f = Math.sin((x / S) * Math.PI * 2 * 14 + n[(((y >> 3) % S) * S + x)] * 6);
    const fis = f > 0.75 ? (f - 0.75) * 4 : 0;
    const c = 0.85 + fine[i] * 0.35 - fis * 0.5;
    mulRGB(L, i, c, c * 0.96, c * 0.9);
    L.h[i] = fine[i] - fis * 1.5;
  }
  return bake(L, 2.0);
}

function stoneWall(S) {
  const r = rng(144), L = layer(S);
  const v = voronoi(S, 7, r, 0.7), fine = fbm(S, 32, 3, r);
  const tone = Array.from({ length: 49 }, () => 0.7 + r() * 0.55);
  for (let i = 0; i < S * S; i++) {
    const e = v.f2[i] - v.f1[i];
    if (e < 4) { mulRGB(L, i, 0.75, 0.73, 0.7); L.h[i] = 0; continue; }
    const dome = Math.min(e, 20) / 20;
    const c = tone[v.id[i]] * (0.85 + dome * 0.2 + (fine[i] - 0.5) * 0.3);
    mulRGB(L, i, c * 1.03, c, c * 0.95);
    L.h[i] = Math.sqrt(dome) * 3 + fine[i] * 0.5;
  }
  return bake(L, 1.5);
}

function plaster(S, seed) {
  const r = rng(seed), L = layer(S);
  const big = fbm(S, 4, 4, r), fine = vnoise(S, S / 2, r), streak = vnoise(S, 24, r);
  for (let i = 0; i < S * S; i++) {
    const y = (i / S) | 0, x = i % S;
    const st = streak[(((y >> 4) % S) * S + x)] > 0.7 ? 0.9 : 1; // akıntı
    const v = (0.9 + big[i] * 0.18 + (fine[i] - 0.5) * 0.12) * st;
    mulRGB(L, i, v, v, v);
    L.h[i] = fine[i] * 0.5;
  }
  return bake(L, 1.2);
}

function wood(S) {
  const r = rng(155), L = layer(S);
  const n = vnoise(S, 8, r), fine = fbm(S, 64, 2, r);
  const plank = S / 4;
  for (let i = 0; i < S * S; i++) {
    const y = (i / S) | 0;
    const ring = Math.sin((y + n[i] * 40) * 0.35) * 0.5 + 0.5;
    let c = 0.8 + ring * 0.25 + (fine[i] - 0.5) * 0.2;
    let h = ring * 0.4;
    if (y % plank < 2) { c *= 0.45; h -= 1.5; }
    mulRGB(L, i, c, c * 0.95, c * 0.9);
    L.h[i] = h;
  }
  return bake(L, 1.6);
}

// ---------------- Üç yönlü malzeme yaması ----------------
const TP_VERT_COMMON = "#include <common>\nvarying vec3 vTW;\nvarying vec3 vTN;";
const TP_VERT_POS = "#include <worldpos_vertex>\nvTW = (modelMatrix * vec4(transformed, 1.0)).xyz;\nvTN = normalize(mat3(modelMatrix) * objectNormal);";
const TP_FRAG_COMMON = `#include <common>
varying vec3 vTW;
varying vec3 vTN;
uniform sampler2D tpAlb;
uniform sampler2D tpNrm;
uniform vec4 tpP; // ölçek, normal gücü, makro, birikinti
float tpHash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float tpNoise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(tpHash(i), tpHash(i + vec2(1.0, 0.0)), f.x), mix(tpHash(i + vec2(0.0, 1.0)), tpHash(i + 1.0), f.x), f.y);
}
vec3 tpTri(sampler2D t, vec3 p, vec3 bw) {
  return texture2D(t, p.zy).rgb * bw.x + texture2D(t, p.xz).rgb * bw.y + texture2D(t, p.xy).rgb * bw.z;
}`;
const TP_MAP = `
vec3 tpBW = pow(abs(vTN), vec3(4.0));
tpBW /= (tpBW.x + tpBW.y + tpBW.z);
vec3 tpQ = vTW * tpP.x;
vec3 tpA = tpTri(tpAlb, tpQ, tpBW) * 2.0;
#ifdef TP_ANTI
  vec3 tpA2 = tpTri(tpAlb, tpQ * 0.27 + 0.31, tpBW) * 2.0;
  tpA *= mix(vec3(1.0), tpA2, 0.5);
#endif
#ifdef TP_TOP
  // yalnız üst yüz dokulu (parke, çim); yanlar düz beton tonu
  float tpTop = smoothstep(0.5, 0.8, vTN.y);
  tpA = mix(vec3(0.82), tpA, tpTop);
#endif
float tpMac = tpNoise(vTW.xz * 0.035) * 0.6 + tpNoise(vTW.xz * 0.11) * 0.4;
tpA *= 1.0 + (tpMac - 0.5) * tpP.z;
#ifdef TP_TINT
  float tpT = tpHash(floor(vTW.xz / 3.0));
  tpA *= mix(vec3(0.78, 1.0, 0.72), vec3(1.2, 1.08, 0.75), tpT);
#endif
float tpPud = 0.0;
#ifdef TP_PUDDLE
  tpPud = smoothstep(0.66, 0.72, tpNoise(vTW.xz * 0.045 + 7.3) * 0.75 + tpNoise(vTW.xz * 0.3) * 0.25) * tpP.w * smoothstep(0.85, 0.95, vTN.y);
  tpA *= mix(1.0, 0.6, tpPud);
#endif
diffuseColor.rgb *= tpA;`;
const TP_ROUGH = `#include <roughnessmap_fragment>
roughnessFactor = mix(roughnessFactor * (1.08 - tpA.g * 0.12), 0.06, tpPud);`;
const TP_NORMAL = `#include <normal_fragment_maps>
{
  vec3 wN = normalize(vTN);
  vec3 nX = texture2D(tpNrm, tpQ.zy).xyz * 2.0 - 1.0;
  vec3 nY = texture2D(tpNrm, tpQ.xz).xyz * 2.0 - 1.0;
  vec3 nZ = texture2D(tpNrm, tpQ.xy).xyz * 2.0 - 1.0;
  nX.xy *= tpP.y; nY.xy *= tpP.y; nZ.xy *= tpP.y;
#ifdef TP_TOP
  nX.xy *= tpTop; nZ.xy *= tpTop;
#endif
  nX = vec3(nX.xy + wN.zy, wN.x);
  nY = vec3(nY.xy + wN.xz, wN.y);
  nZ = vec3(nZ.xy + wN.xy, wN.z);
  vec3 nW = normalize(nX.zyx * tpBW.x + nY.xzy * tpBW.y + nZ.xyz * tpBW.z);
  nW = normalize(mix(nW, wN, tpPud));
  normal = normalize((viewMatrix * vec4(nW, 0.0)).xyz);
}`;

/** Dokunun ortalama rengi (doğrusal) */
function meanColor(tex) {
  const img = tex.image;
  if (!img) return null;
  const c = document.createElement("canvas");
  c.width = c.height = 16;
  const x = c.getContext("2d", { willReadFrequently: true });
  x.drawImage(img, 0, 0, 16, 16);
  const d = x.getImageData(0, 0, 16, 16).data, s = [0, 0, 0];
  const lin = (v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; };
  for (let i = 0; i < d.length; i += 4) for (let k = 0; k < 3; k++) s[k] += lin(d[i + k]);
  const n = d.length / 4;
  return new THREE.Color(s[0] / n, s[1] / n, s[2] / n);
}

function triplanar(mt, t, { scale, strength = 1, macro = 0.3, puddle = 0, tint = false, anti = true, top = false }) {
  if (mt.userData.tp) return;
  mt.userData.tp = true;
  if (mt.map) { // eski UV dokusunun ortalama rengi malzeme rengine geçer
    const m = meanColor(mt.map);
    if (m) mt.color.multiply(m);
    mt.map = null;
  }
  mt.defines = { ...(mt.defines || {}) };
  if (anti) mt.defines.TP_ANTI = "";
  if (tint) mt.defines.TP_TINT = "";
  if (puddle) mt.defines.TP_PUDDLE = "";
  if (top) mt.defines.TP_TOP = "";
  const uni = { tpAlb: { value: t.alb }, tpNrm: { value: t.nrm }, tpP: { value: new THREE.Vector4(1 / scale, strength, macro, puddle) } };
  const prev = mt.onBeforeCompile;
  mt.onBeforeCompile = (sh, r) => {
    prev?.call(mt, sh, r);
    Object.assign(sh.uniforms, uni);
    sh.vertexShader = sh.vertexShader.replace("#include <common>", TP_VERT_COMMON)
      .replace("#include <worldpos_vertex>", TP_VERT_POS);
    sh.fragmentShader = sh.fragmentShader.replace("#include <common>", TP_FRAG_COMMON)
      .replace("#include <map_fragment>", "#include <map_fragment>\n" + TP_MAP)
      .replace("#include <roughnessmap_fragment>", TP_ROUGH)
      .replace("#include <normal_fragment_maps>", TP_NORMAL);
  };
  mt.customProgramCacheKey = () => "tp" + Object.keys(mt.defines).join(",");
  mt.needsUpdate = true;
}

// ---------------- Cepheler ----------------
// UV: u 12 m'de bir (4 pencere × 3 m), v 12,8 m'de bir (4 kat × 3,2 m), kat
// tabanı v = 1/12,8 + k/4 (Blender). flipY=false: tuval tepesi = v 1.
const FLOOR0 = 1 / 12.8;

const STYLES = {
  Facade_Glass: { wall: "#2a3038", glass: [18, 30, 44], frame: "#20252b", ww: 0.9, wh: 0.78, sill: 0.02, lit: 0.32, office: 0.7, mull: 3, spandrel: "#1a1e24" },
  Facade_Brick: { wall: "#7a3424", glass: [14, 18, 22], frame: "#d8d2c4", ww: 0.42, wh: 0.5, sill: 0.08, lit: 0.38, office: 0.15, mull: 2, brick: true },
  Facade_Concrete: { wall: "#8c8274", glass: [16, 20, 24], frame: "#2c2c2e", ww: 0.6, wh: 0.5, sill: 0.05, lit: 0.34, office: 0.4, mull: 2, panels: true, balcony: 0.35 },
  Facade_Plaster: { wall: "#b39a78", glass: [15, 16, 20], frame: "#e8e4dc", ww: 0.42, wh: 0.5, sill: 0.06, lit: 0.42, office: 0.1, mull: 2, shutter: true, balcony: 0.5 },
};

/** Aynı şekli dört tuvale (renk, ışıma, yükseklik, pürüz) çizen kalem; dikeyde sarar */
function pens(W, H) {
  const mk = (fill) => {
    const c = document.createElement("canvas");
    c.width = W; c.height = H;
    const x = c.getContext("2d", { willReadFrequently: true });
    x.fillStyle = fill; x.fillRect(0, 0, W, H);
    return x;
  };
  const P = { a: mk("#000"), e: mk("#000"), h: mk("rgb(128,128,128)"), r: mk("rgb(0,200,0)"), W, H };
  P.rect = (x, y, w, h, o) => {
    for (const dy of [0, -H, H]) {
      if (y + dy + h < 0 || y + dy > H) continue;
      for (const k of ["a", "e", "h", "r"]) {
        if (o[k] == null) continue;
        P[k].fillStyle = o[k];
        P[k].fillRect(x, y + dy, w, h);
      }
    }
  };
  return P;
}
const gray = (v) => `rgb(${v | 0},${v | 0},${v | 0})`;
const rgb = (c, m = 1) => `rgb(${clamp(c[0] * m, 0, 255) | 0},${clamp(c[1] * m, 0, 255) | 0},${clamp(c[2] * m, 0, 255) | 0})`;

const WARM = [[255, 196, 120], [255, 180, 100], [255, 214, 150]];
const COOL = [[215, 230, 255], [235, 240, 250], [190, 220, 255]];

/** Pencere içi: yanık ya da sönük; perde, jaluzi, tavan lambası */
function drawWindow(P, x, y, w, h, st, r, mull) {
  const lit = r() < st.lit;
  const pal = r() < st.office ? COOL : WARM;
  const c = pal[(r() * pal.length) | 0];
  const lvl = 0.45 + r() * 0.55;
  P.rect(x, y, w, h, { a: rgb(st.glass, 0.9 + r() * 0.4), e: "#000", h: gray(70), r: "rgb(0,30,0)" });
  if (lit) {
    // iç mekân: tavan ışığı yukarıda parlak
    for (let k = 0; k < 6; k++) {
      const yy = y + (h * k) / 6, m = lvl * (1.05 - k * 0.09);
      P.rect(x, yy, w, h / 6 + 1, { a: rgb(c, 0.55 * m), e: rgb(c, m) });
    }
    const kind = r();
    if (kind < 0.3) { // jaluzi
      for (let yy = y; yy < y + h * (0.4 + r() * 0.6); yy += 3) P.rect(x, yy, w, 1.2, { a: rgb(c, 0.3), e: rgb(c, lvl * 0.35) });
    } else if (kind < 0.6) { // perdeler
      const cw = w * (0.18 + r() * 0.2);
      const pc = [[200, 80, 60], [220, 200, 160], [120, 140, 90], [230, 230, 220]][(r() * 4) | 0];
      P.rect(x, y, cw, h, { a: rgb(pc, 0.5), e: rgb(pc, lvl * 0.45) });
      P.rect(x + w - cw, y, cw, h, { a: rgb(pc, 0.5), e: rgb(pc, lvl * 0.45) });
    } else if (kind < 0.72) { // silüet
      const sx = x + w * (0.2 + r() * 0.5), sw = w * 0.13;
      P.rect(sx, y + h * 0.35, sw, h * 0.65, { a: "#111", e: rgb(c, lvl * 0.12) });
      P.rect(sx + sw * 0.15, y + h * 0.2, sw * 0.7, h * 0.16, { a: "#111", e: rgb(c, lvl * 0.12) });
    }
  } else {
    // sönük cam: gökyüzü yansıması (üst açık, alt koyu)
    for (let k = 0; k < 4; k++) P.rect(x, y + (h * k) / 4, w, h / 4 + 1, { a: rgb(st.glass, 1.6 - k * 0.25) });
  }
  // kayıt (doğrama)
  const fw = Math.max(2, w * 0.035);
  for (let m = 1; m < mull; m++) P.rect(x + (w * m) / mull - fw / 2, y, fw, h, { a: st.frame, e: "#000", h: gray(150), r: "rgb(0,160,0)" });
  if (h > 20) P.rect(x, y + h * 0.3, w, fw * 0.8, { a: st.frame, e: "#000", h: gray(150), r: "rgb(0,160,0)" });
  return lit;
}

function brickWall(P, st, r) {
  const { W, H } = P;
  const bw = W / 12 * 0.25, bh = H / 12.8 * 0.075;
  const base = hex(st.wall);
  const A = P.a.getImageData(0, 0, W, H), Hh = P.h.getImageData(0, 0, W, H);
  const rows = Math.ceil(H / bh) + 1, cols = Math.ceil(W / bw) + 2;
  const tone = new Float32Array(rows * cols).map(() => (0.75 + r() * 0.5));
  const dk = new Uint8Array(rows * cols).map(() => (r() < 0.08 ? 1 : 0));
  for (let y = 0; y < H; y++) {
    const row = Math.floor(y / bh), fy = y - row * bh, off = row % 2 ? bw / 2 : 0;
    for (let x = 0; x < W; x++) {
      const col = Math.floor((x + off) / bw), fx = x + off - col * bw;
      const p = (y * W + x) * 4, k = row * cols + col;
      if (fx < 1 || fx > bw - 1 || fy < 1 || fy > bh - 0.5) {
        A.data[p] = 138; A.data[p + 1] = 130; A.data[p + 2] = 120;
        Hh.data[p] = Hh.data[p + 1] = Hh.data[p + 2] = 105;
      } else {
        const t = tone[k], red = dk[k] ? 0.7 : 1;
        A.data[p] = base[0] * t; A.data[p + 1] = base[1] * t * red; A.data[p + 2] = base[2] * t * red;
        Hh.data[p] = Hh.data[p + 1] = Hh.data[p + 2] = 145;
      }
    }
  }
  P.a.putImageData(A, 0, 0);
  P.h.putImageData(Hh, 0, 0);
}

function drawFloor(P, st, y0, fh, r, cellW) {
  const { W } = P;
  const ww = cellW * st.ww, wh = fh * st.wh;
  // kat bandı / döşeme
  if (st.spandrel) P.rect(0, y0 + fh - fh * 0.2, W, fh * 0.2, { a: st.spandrel, h: gray(120), r: "rgb(0,90,0)" });
  if (st.panels) {
    P.rect(0, y0 + fh - 3, W, 3, { a: "#5c564d", h: gray(90) });
    for (let x = 0; x < W; x += cellW / 2) P.rect(x, y0, 2, fh, { a: "#6a6359", h: gray(95) });
  }
  if (st.brick) P.rect(0, y0 + fh - fh * 0.05, W, fh * 0.05, { a: "#a09584", h: gray(170) }); // kat silmesi
  for (let c = 0; c < 4; c++) {
    const cx = c * cellW, x = cx + (cellW - ww) / 2;
    const y = y0 + fh - fh * 0.28 - wh;
    const bal = st.balcony && r() < st.balcony;
    if (st.shutter) P.rect(x - 3, y - fh * 0.09, ww + 6, fh * 0.09, { a: "#d8d4cc", h: gray(175) }); // panjur kutusu
    else if (st.brick) P.rect(x - 4, y - fh * 0.07, ww + 8, fh * 0.07, { a: "#9a8a76", h: gray(165) }); // lento
    P.rect(x - 3, y - 3, ww + 6, wh + 6, { a: st.frame, h: gray(150) }); // çerçeve
    drawWindow(P, x, y, ww, wh, st, r, st.mull);
    if (st.shutter && r() < 0.35) { // panjur yarı inik
      const sh = wh * (0.2 + r() * 0.75);
      for (let yy = y; yy < y + sh; yy += 3) P.rect(x, yy, ww, 3, { a: yy % 6 < 3 ? "#cfc9be" : "#b7b0a3", e: "#000", h: gray(yy % 6 < 3 ? 160 : 140), r: "rgb(0,170,0)" });
    }
    if (st.sill) P.rect(x - 6, y + wh, ww + 12, fh * st.sill, { a: "#cbc4b6", h: gray(200), r: "rgb(0,150,0)" }); // denizlik
    if (bal) { // balkon: döşeme + korkuluk
      const bx = cx + cellW * 0.06, bw = cellW * 0.88, by = y0 + fh - fh * 0.28;
      P.rect(bx, by, bw, fh * 0.06, { a: "#9c968c", h: gray(210) });
      P.rect(bx, by - fh * 0.3, bw, 3, { a: "#2a2a2c", h: gray(200), r: "rgb(0,100,0)" });
      for (let xx = bx; xx < bx + bw; xx += 6) P.rect(xx, by - fh * 0.3, 2, fh * 0.3, { a: "#2a2a2c", h: gray(195), r: "rgb(0,100,0)" });
      if (r() < 0.4) { // çamaşır ipi / saksı
        const pc = [[200, 60, 50], [60, 120, 200], [230, 220, 200], [80, 150, 80]];
        for (let k = 0; k < 3; k++) P.rect(bx + bw * (0.15 + k * 0.25), by - fh * 0.42, bw * 0.12, fh * 0.14, { a: rgb(pc[(r() * 4) | 0], 0.7), h: gray(185) });
      }
    }
    if (r() < 0.22) { // klima dış ünitesi
      const ax = r() < 0.5 ? x + ww + 8 : x - cellW * 0.22 - 8, aw = cellW * 0.2, ah = fh * 0.16, ay = y + wh * 0.45;
      if (ax > cx && ax + aw < cx + cellW) {
        P.rect(ax, ay, aw, ah, { a: "#d9d9d4", h: gray(230), r: "rgb(0,110,0)" });
        P.rect(ax + aw * 0.1, ay + ah * 0.15, aw * 0.55, ah * 0.7, { a: "#3a3a3a", h: gray(205) });
        P.rect(ax + aw * 0.35, ay + ah, 2, fh * 0.25, { a: "rgba(30,30,30,0.6)" }); // su izi
      }
    }
    if (st.shutter && r() < 0.06) { // çanak anten
      P.a.fillStyle = "#e4e4e0";
      P.a.beginPath(); P.a.arc(cx + cellW * 0.12, y + wh * 0.2, cellW * 0.06, 0, 7); P.a.fill();
    }
  }
}

/** Kir ve akıntı: pencere altlarından süzülen lekeler, zemine yakın koyulaşma */
function grime(P, r, amount) {
  const { W, H } = P;
  const img = P.a.getImageData(0, 0, W, H), d = img.data;
  const n = vnoise(W, 16, r), streak = vnoise(W, 48, r);
  for (let y = 0; y < H; y++) {
    for (let x = 0; x < W; x++) {
      const i = y * W + x, s = streak[((y >> 3) % W) * W + x];
      const f = 1 - amount * (0.5 * n[(y % W) * W + x] + (s > 0.62 ? (s - 0.62) * 1.6 : 0));
      d[i * 4] *= f; d[i * 4 + 1] *= f; d[i * 4 + 2] *= f;
    }
  }
  P.a.putImageData(img, 0, 0);
}

function canvasTex(cv, srgb) {
  const t = new THREE.CanvasTexture(cv);
  t.flipY = false;
  t.wrapS = t.wrapT = THREE.RepeatWrapping;
  t.anisotropy = ANISO;
  t.colorSpace = srgb ? THREE.SRGBColorSpace : THREE.NoColorSpace;
  return t;
}

function heightToNormalTex(ctx, strength) {
  const { width: W, height: H } = ctx.canvas;
  const d = ctx.getImageData(0, 0, W, H).data;
  const h = new Float32Array(W * H);
  for (let i = 0; i < W * H; i++) h[i] = d[i * 4] / 255;
  // normalFromHeight kare ister; dikdörtgen için ayrı döngü
  const out = new Uint8ClampedArray(W * H * 4);
  for (let y = 0; y < H; y++) {
    const yu = ((y - 1 + H) % H) * W, yd = ((y + 1) % H) * W;
    for (let x = 0; x < W; x++) {
      const xl = (x - 1 + W) % W, xr = (x + 1) % W;
      const dx = (h[y * W + xr] - h[y * W + xl]) * strength, dy = (h[yd + x] - h[yu + x]) * strength;
      const il = 1 / Math.sqrt(dx * dx + dy * dy + 1), p = (y * W + x) * 4;
      out[p] = (-dx * il * 0.5 + 0.5) * 255;
      out[p + 1] = (-dy * il * 0.5 + 0.5) * 255;
      out[p + 2] = (il * 0.5 + 0.5) * 255;
      out[p + 3] = 255;
    }
  }
  const c = document.createElement("canvas");
  c.width = W; c.height = H;
  c.getContext("2d").putImageData(new ImageData(out, W, H), 0, 0);
  return canvasTex(c, false);
}

function facadeTex(name, S, seed) {
  const st = STYLES[name], r = rng(seed);
  const P = pens(S, S);
  P.a.fillStyle = st.wall; P.a.fillRect(0, 0, S, S);
  if (st.brick) brickWall(P, st, r);
  const cellW = S / 4, fh = S / 4;
  // kat k: tuvalde üst kenar y = S*(1 - FLOOR0) - (k+1)*fh; k=3 tepeden taşar → sarar
  for (let k = 0; k < 4; k++) drawFloor(P, st, S * (1 - FLOOR0) - (k + 1) * fh, fh, rng(seed * 31 + k), cellW);
  grime(P, r, st.brick ? 0.18 : 0.25);
  const rough = P.r;
  return {
    map: canvasTex(P.a.canvas, true),
    emissive: canvasTex(P.e.canvas, true),
    normal: heightToNormalTex(P.h, 5),
    rough: canvasTex(rough.canvas, false),
  };
}

// ---------------- Zemin kat dükkânları ----------------
const SHOPS = [
  { t: "BAKKAL", bg: "#c4271e", fg: "#ffe9a8" }, { t: "ECZANE", bg: "#d81b2a", fg: "#ffffff" },
  { t: "BERBER", bg: "#1b3f8c", fg: "#ffffff" }, { t: "KEBAP", bg: "#f2b01e", fg: "#8a1206" },
  { t: "FIRIN", bg: "#7a3d12", fg: "#ffd890" }, { t: "ÇAY OCAĞI", bg: "#0f6b3a", fg: "#ffffff" },
  { t: "KUAFÖR", bg: "#c2307a", fg: "#ffffff" }, { t: "EMLAK", bg: "#1d1d1f", fg: "#f2c230" },
  { t: "TERZİ", bg: "#4b2f6b", fg: "#f0e0ff" }, { t: "LOKANTA", bg: "#a3161c", fg: "#fff3d0" },
  { t: "KIRTASİYE", bg: "#1f75b8", fg: "#ffffff" }, { t: "OTO YEDEK", bg: "#222222", fg: "#ff6a1a" },
  { t: "BÜFE", bg: "#e0e0d8", fg: "#c4271e" }, { t: "DÖNER", bg: "#d2541a", fg: "#ffffff" },
  { t: "TELEFONCU", bg: "#13a1c4", fg: "#ffffff" }, { t: "MANAV", bg: "#3d8b2c", fg: "#fff5c0" },
];

function storefrontTex(S, seed) {
  const r = rng(seed);
  const W = S * 2, H = S / 4; // 24 m × 3,2 m, 8 dükkân
  const P = pens(W, H);
  const cw = W / 8, px = W / 24; // metre başına piksel
  const order = SHOPS.map((s) => [r(), s]).sort((a, b) => a[0] - b[0]).map((a) => a[1]);
  P.rect(0, 0, W, H, { a: "#5a554e", h: gray(128), r: "rgb(0,210,0)" });
  for (let k = 0; k < 8; k++) {
    const x0 = k * cw, shop = order[k];
    const signH = H * 0.2, top = signH + H * 0.05;
    P.rect(x0, 0, 4, H, { a: "#3e3a35", h: gray(170) }); // ayırıcı ayak
    // tabela
    P.rect(x0 + 6, H * 0.03, cw - 12, signH, { a: shop.bg, e: rgb(hex(shop.bg), 0.35), h: gray(190), r: "rgb(0,90,0)" });
    for (const k2 of ["a", "e"]) {
      const ctx = P[k2];
      ctx.save();
      ctx.fillStyle = k2 === "a" ? shop.fg : rgb(hex(shop.fg), 1.2);
      const fs = signH * 0.66;
      ctx.font = `900 ${fs}px "Arial Black", "Helvetica Neue", Arial, sans-serif`;
      ctx.textAlign = "center"; ctx.textBaseline = "middle";
      const tw = ctx.measureText(shop.t).width, sx = Math.min(1, (cw - 30) / tw);
      ctx.translate(x0 + cw / 2, H * 0.03 + signH / 2 + 1);
      ctx.scale(sx, 1);
      ctx.fillText(shop.t, 0, 0);
      ctx.restore();
    }
    const closed = r() < 0.25;
    const wx = x0 + 10, ww = cw - 20, wy = top, wh = H - top - 4;
    if (closed) { // kepenk
      for (let y = wy; y < wy + wh; y += 4) P.rect(wx, y, ww, 4, { a: y % 8 < 4 ? "#8d8f92" : "#6e7073", e: "#000", h: gray(y % 8 < 4 ? 150 : 115), r: "rgb(0,110,0)" });
      for (let g = 0; g < 4; g++) { // grafiti karalaması
        const gc = [[230, 60, 120], [60, 200, 230], [250, 220, 60], [40, 40, 40]][(r() * 4) | 0];
        P.a.strokeStyle = rgb(gc); P.a.lineWidth = 2 + r() * 3;
        P.a.beginPath();
        let gx = wx + r() * ww, gy = wy + wh * (0.3 + r() * 0.5);
        P.a.moveTo(gx, gy);
        for (let s = 0; s < 6; s++) { gx += (r() - 0.3) * 20; gy += (r() - 0.5) * 16; P.a.lineTo(gx, gy); }
        P.a.stroke();
      }
    } else {
      const c = r() < 0.5 ? WARM[(r() * 3) | 0] : COOL[(r() * 3) | 0];
      const glow = r() < 0.35 ? 0.35 : 0.6 + r() * 0.15; // bazıları loş
      const doorW = px * 1.0, doorX = r() < 0.5 ? wx + 4 : wx + ww - doorW - 4;
      for (let s = 0; s < 6; s++) {
        const yy = wy + (wh * s) / 6, m = glow * (1 - s * 0.09);
        P.rect(wx, yy, ww, wh / 6 + 1, { a: rgb(c, 0.6 * m), e: rgb(c, m), h: gray(60), r: "rgb(0,25,0)" });
      }
      // raflar ve ürünler
      for (let sy = wy + wh * 0.3; sy < wy + wh * 0.95; sy += wh * 0.17) {
        P.rect(wx + 4, sy, ww - 8, 2, { a: "#3a2a1a", e: rgb(c, 0.1) });
        for (let bx = wx + 6; bx < wx + ww - 10; bx += 5 + r() * 6) {
          const pc = [[200, 40, 40], [240, 200, 60], [60, 140, 220], [240, 240, 230], [70, 170, 80], [220, 120, 40]][(r() * 6) | 0];
          const bh2 = wh * (0.06 + r() * 0.07);
          P.rect(bx, sy - bh2, 3 + r() * 3, bh2, { a: rgb(pc, 0.7), e: rgb(pc, glow * 0.45) });
        }
      }
      P.rect(doorX, wy, doorW, wh, { a: rgb(c, 0.4), e: rgb(c, glow * 0.6) }); // kapı
      P.rect(doorX - 2, wy, 3, wh, { a: "#2b2b2b", e: "#000", h: gray(160) });
      P.rect(doorX + doorW - 1, wy, 3, wh, { a: "#2b2b2b", e: "#000", h: gray(160) });
      P.rect(wx, wy, ww, 4, { a: "#2b2b2b", e: "#000", h: gray(170) });
      if (r() < 0.45) { // tente
        const ac = [[180, 30, 30], [30, 90, 160], [40, 120, 60], [200, 150, 30]][(r() * 4) | 0];
        for (let s = 0; s < ww; s += 14) P.rect(wx + s, wy, 7, H * 0.09, { a: rgb(ac), h: gray(200) });
        for (let s = 7; s < ww; s += 14) P.rect(wx + s, wy, 7, H * 0.09, { a: "#eeeae0", h: gray(200) });
      }
    }
  }
  return {
    map: canvasTex(P.a.canvas, true),
    emissive: canvasTex(P.e.canvas, true),
    normal: heightToNormalTex(P.h, 4),
    rough: canvasTex(P.r.canvas, false),
  };
}

/** Cephe malzemesi: üst katlar yeni cephe, zemin kat (y < 3,35) dükkân dokusu */
function facadeMaterial(mt, F, shop) {
  mt.map = F.map;
  mt.emissiveMap = F.emissive;
  mt.emissive.set(0xffffff);
  mt.emissiveIntensity = 1.05;
  mt.normalMap = F.normal;
  mt.normalScale.set(1, 1);
  mt.roughnessMap = F.rough;
  mt.roughness = 1;
  mt.metalness = 0;
  mt.color.set(0xffffff);
  const uni = { tShopA: { value: shop.map }, tShopE: { value: shop.emissive }, tShopN: { value: shop.normal }, tShopR: { value: shop.rough } };
  const pick = (sampler, uv, shopS) =>
    `mix(texture2D(${sampler}, ${uv}), texture2D(${shopS}, vec2(${uv}.x * 0.5, 1.0 - (vTW.y - 0.15) / 3.2)), shopF)`;
  mt.onBeforeCompile = (sh) => {
    Object.assign(sh.uniforms, uni);
    sh.vertexShader = sh.vertexShader.replace("#include <common>", "#include <common>\nvarying vec3 vTW;")
      .replace("#include <worldpos_vertex>", "#include <worldpos_vertex>\nvTW = (modelMatrix * vec4(transformed, 1.0)).xyz;");
    const C = THREE.ShaderChunk;
    sh.fragmentShader = sh.fragmentShader
      .replace("#include <common>", "#include <common>\nvarying vec3 vTW;\nuniform sampler2D tShopA, tShopE, tShopN, tShopR;")
      .replace("#include <map_fragment>", "float shopF = step(vTW.y, 3.35);\n" +
        C.map_fragment.replace("texture2D( map, vMapUv )", pick("map", "vMapUv", "tShopA")))
      .replace("#include <emissivemap_fragment>", C.emissivemap_fragment.replace("texture2D( emissiveMap, vEmissiveMapUv )", pick("emissiveMap", "vEmissiveMapUv", "tShopE")))
      .replace("#include <roughnessmap_fragment>", C.roughnessmap_fragment.replace("texture2D( roughnessMap, vRoughnessMapUv )", pick("roughnessMap", "vRoughnessMapUv", "tShopR")))
      .replace("#include <normal_fragment_maps>", C.normal_fragment_maps.replace("texture2D( normalMap, vNormalMapUv )", pick("normalMap", "vNormalMapUv", "tShopN")));
  };
  mt.customProgramCacheKey = () => "facade";
  mt.needsUpdate = true;
}

// ---------------- Uygulama ----------------
/**
 * city (glTF sahnesi) malzemelerini adlarına göre zenginleştirir.
 * opts: { mobile, anisotropy }
 */
export async function detailCity(city, { mobile = false, anisotropy = 4 } = {}) {
  ANISO = Math.min(anisotropy, mobile ? 4 : 8);
  const t0 = performance.now();
  const G = mobile ? 256 : 512, F = mobile ? 512 : 1024;
  const T = {};
  const TM = {};
  const get = (k, fn) => { if (!T[k]) { const a = performance.now(); T[k] = fn(); TM[k] = Math.round(performance.now() - a); } return T[k]; };
  const anti = !mobile;
  // ad → [doku, ayarlar]
  const RULES = {
    Asphalt: () => [get("asphalt", () => asphalt(G)), { scale: 5, strength: 1.2, macro: 0.45, puddle: 1, anti }],
    Sidewalk: () => [get("pavers", () => pavers(G)), { scale: 3.2, strength: 1.4, macro: 0.3, anti: false, top: true }],
    Curb: () => [get("curb", () => concrete(G / 2, 7, 2)), { scale: 2, strength: 1, macro: 0.2, anti: false }],
    Cobble: () => [get("cobble", () => cobble(G)), { scale: 2.4, strength: 1.5, macro: 0.3, anti: false }],
    Lot_Gravel: () => [get("gravel", () => gravel(G)), { scale: 3, strength: 1.3, macro: 0.4, anti }],
    Grass: () => [get("grass", () => grassGround(G)), { scale: 2.5, strength: 1.2, macro: 0.5, anti, top: true }],
    Terrain_Grass: () => [get("grass", () => grassGround(G)), { scale: 2.5, strength: 1.2, macro: 0.6, anti }],
    Terrain_Dry: () => [get("dry", () => grassGround(G, 0.6)), { scale: 3, strength: 1.2, macro: 0.6, anti }],
    Terrain_Rock: () => [get("rock", () => rock(G)), { scale: 7, strength: 1.2, macro: 0.5, anti }],
    Terrain_Snow: () => [get("snow", () => snow(G / 2)), { scale: 8, strength: 1, macro: 0.25, anti: false }],
    Terrain_Shore: () => [get("sand", () => sand(G)), { scale: 4, strength: 1.2, macro: 0.4, anti }],
    Dirt_Road: () => [get("dirt", () => dirt(G)), { scale: 3, strength: 1.3, macro: 0.5, anti }],
    Roof: () => [get("roof", () => roof(G)), { scale: 6, strength: 1, macro: 0.5, anti: false }],
    Tree_Leaf: () => [get("leaves", () => leaves(G)), { scale: 1.4, strength: 1.6, macro: 0.2, tint: true, anti: false }],
    Tree_Trunk: () => [get("bark", () => bark(G / 2)), { scale: 1.2, strength: 1.3, macro: 0.1, anti: false }],
    Stone_Wall: () => [get("stone", () => stoneWall(G)), { scale: 3, strength: 1.3, macro: 0.3, anti: false }],
    Bridge_Concrete: () => [get("concrete", () => concrete(G / 2, 8, 0)), { scale: 4, strength: 1, macro: 0.3, anti: false }],
    Wash_Pad: () => [get("concrete", () => concrete(G / 2, 8, 0)), { scale: 4, strength: 1, macro: 0.3, anti: false }],
    Pier_Wood: () => [get("wood", () => wood(G / 2)), { scale: 2, strength: 1.2, macro: 0.2, anti: false }],
    Bench_Wood: () => [get("wood", () => wood(G / 2)), { scale: 2, strength: 1.2, macro: 0.2, anti: false }],
    Kiosk_Wall: () => [get("plaster", () => plaster(G / 2, 9)), { scale: 3, strength: 1, macro: 0.2, anti: false }],
  };
  const facades = {};
  let shop = null;
  const seen = new Set(), jobs = [];
  city.traverse((o) => {
    if (!o.isMesh) return;
    for (const mt of Array.isArray(o.material) ? o.material : [o.material]) {
      if (!mt || seen.has(mt)) continue;
      seen.add(mt);
      const nm = mt.name.replace(/\.\d+$/, "");
      if (STYLES[nm]) {
        jobs.push(() => {
          if (!shop) { const a = performance.now(); shop = storefrontTex(F, 7); TM.shop = Math.round(performance.now() - a); }
          if (!facades[nm]) { const a = performance.now(); facades[nm] = facadeTex(nm, F, Object.keys(STYLES).indexOf(nm) + 3); TM[nm] = Math.round(performance.now() - a); }
          facadeMaterial(mt, facades[nm], shop);
        });
      } else if (RULES[nm]) {
        jobs.push(() => { const [t, opt] = RULES[nm](); triplanar(mt, t, opt); });
      } else if (/^House_\d$/.test(nm)) {
        jobs.push(() => triplanar(mt, get("plaster", () => plaster(G / 2, 9)), { scale: 3, strength: 1, macro: 0.25, anti: false }));
      }
    }
  });
  // Her doku ayrı görev: ana iş parçacığı kilitlenmez (garaj ekranı akar)
  let busy = 0;
  for (const job of jobs) {
    const a = performance.now();
    job();
    busy += performance.now() - a;
    await new Promise((r) => setTimeout(r, 0));
  }
  return { ms: Math.round(busy), wall: Math.round(performance.now() - t0), TM, textures: Object.keys(T).length + Object.keys(facades).length * 4 + (shop ? 4 : 0) };
}
export { detailCity as detailWorld };
