// Adrian Padros, Ablası için canını bile verir.
// Dünya: bordürlü adalara çarpışma, kameranın binalara girmemesi, arsalar,
// dış yollar (şerit) ve arazi yüksekliği. Veri biçimi docs/BICIMLER.md'de
// (world.json; three.js koordinatları, dikdörtgenler [x0, z0, x1, z1]).
// Bütün alanlar isteğe bağlıdır: boş {} düz, sınırsız bir zemin verir.

const CELL = 24;
const CURB = 0.15; // kaldırım yüksekliği (city.py CURB)

/** Yuvarlatılmış köşeli dikdörtgenin (rect[4..7] köşe yarıçapları) içinde mi */
function inRounded(r, x, z) {
  if (!(x > r[0] && x < r[2] && z > r[1] && z < r[3])) return false;
  const cs = [[r[0], r[1], 1, 1], [r[2], r[1], -1, 1], [r[2], r[3], -1, -1], [r[0], r[3], 1, -1]];
  for (let k = 0; k < 4; k++) {
    const rc = r[4 + k] || 0;
    if (rc <= 0) continue;
    const [cx, cz, sx, sz] = cs[k];
    const ox = cx + sx * rc, oz = cz + sz * rc;
    if ((x - ox) * sx < 0 && (z - oz) * sz < 0) return Math.hypot(x - ox, z - oz) < rc;
  }
  return true;
}

/** r yarıçaplı noktayı dikdörtgenden (köşeleri yuvarlatılmış olabilir) dışarı iter */
function pushOut(rect, x, z, r) {
  const [x0, z0, x1, z1] = rect;
  let corner = null;
  const cs = [[x0, z0, 1, 1], [x1, z0, -1, 1], [x1, z1, -1, -1], [x0, z1, 1, -1]];
  for (let k = 0; k < 4; k++) {
    const rc = rect[4 + k] || 0;
    if (rc <= 0) continue;
    const [cx, cz, sx, sz] = cs[k];
    const ox = cx + sx * rc, oz = cz + sz * rc;
    if ((x - ox) * sx < 0 && (z - oz) * sz < 0) { corner = [ox, oz, rc]; break; }
  }
  let nx = 0, nz = 0;
  if (corner) {
    const [ox, oz, rc] = corner;
    const dx = x - ox, dz = z - oz, d = Math.hypot(dx, dz) || 1e-6;
    if (d >= rc + r) return null; // köşenin dışındaki boşluk
    nx = dx / d; nz = dz / d;
    x = ox + nx * (rc + r);
    z = oz + nz * (rc + r);
  } else {
    const dl = x - (x0 - r), dr = x1 + r - x, dt = z - (z0 - r), db = z1 + r - z;
    const m = Math.min(dl, dr, dt, db);
    if (m === dl) { x = x0 - r; nx = -1; }
    else if (m === dr) { x = x1 + r; nx = 1; }
    else if (m === dt) { z = z0 - r; nz = -1; }
    else { z = z1 + r; nz = 1; }
  }
  return { x, z, nx, nz };
}

class RectGrid {
  constructor(rects) {
    this.rects = rects;
    this.cells = new Map();
    rects.forEach((r, i) => {
      for (let gx = Math.floor(r[0] / CELL); gx <= Math.floor(r[2] / CELL); gx++)
        for (let gz = Math.floor(r[1] / CELL); gz <= Math.floor(r[3] / CELL); gz++) {
          const k = gx * 73856 + gz;
          if (!this.cells.has(k)) this.cells.set(k, []);
          this.cells.get(k).push(i);
        }
    });
  }

  near(x, z) {
    return this.cells.get(Math.floor(x / CELL) * 73856 + Math.floor(z / CELL)) || [];
  }

  inside(x, z, pad = 0) {
    for (const i of this.near(x, z)) {
      const r = this.rects[i];
      if (x > r[0] - pad && x < r[2] + pad && z > r[1] - pad && z < r[3] + pad) return r;
    }
    return null;
  }
}

export class World {
  constructor(data = {}) {
    data = { solids: [], walls: [], lots: [], ...data };
    this.data = data;
    this.solids = new RectGrid(data.solids);
    this.walls = new RectGrid(data.walls);
    // Kaldırım ve refüjler motorla çıkılabilir; kioska, bank, saman gibi eşyalar katı
    const cf = data.solid_curb || [];
    this.curbs = new RectGrid(data.solids.filter((_, i) => cf[i]));
    this.hard = new RectGrid(data.solids.filter((_, i) => !cf[i]));
    this.parks = new RectGrid(data.parks || []);
    this.trees = new RectGrid((data.trees || []).map(([x, z, r]) => [x - r, z - r, x + r, z + r, x, z, r]));
    this.lots = data.lots;
    this.bounds = data.bounds;
    this.ground = new Ground(data);
  }

  /** Zemin yüksekliği (m) */
  groundAt(x, z) {
    const y = this.ground.at(x, z);
    if (!this.curbAt(x, z)) return y;
    this.ground.surf = this.parks.inside(x, z) ? "grass" : "sidewalk";
    return y + CURB;
  }

  /** Kaldırım / refüj / park üstü mü */
  curbAt(x, z) {
    for (const i of this.curbs.near(x, z)) if (inRounded(this.curbs.rects[i], x, z)) return true;
    return false;
  }

  /**
   * Motor ve düşen sürücü için: kaldırıma çıkılır; binalar, katı eşyalar ve
   * ağaçlar engeldir. Dönüş: null ya da {x, z, nx, nz, kind}.
   */
  collideBike(x, z, r = 0.45) {
    let hit = null;
    for (let pass = 0; pass < 2; pass++) {
      let h = null, kind = null;
      const w = this.walls.inside(x, z, r);
      if (w) { h = pushOut(w, x, z, r); kind = "building"; }
      if (!h) {
        const s = this.hard.inside(x, z, r);
        if (s) { h = pushOut(s, x, z, r); kind = "prop"; }
      }
      if (!h) {
        for (const i of this.trees.near(x, z)) {
          const t = this.trees.rects[i], dx = x - t[4], dz = z - t[5], d = Math.hypot(dx, dz), rr = t[6] + r;
          if (d < rr) {
            const nx = d > 1e-6 ? dx / d : 1, nz = d > 1e-6 ? dz / d : 0;
            h = { x: t[4] + nx * rr, z: t[5] + nz * rr, nx, nz };
            kind = "tree";
            break;
          }
        }
      }
      if (!h) break;
      x = h.x; z = h.z;
      hit = { ...h, kind };
    }
    if (hit) return hit;
    const e = this.ground.contain(x, z, r);
    return e ? { ...e, kind: "edge" } : null;
  }

  /**
   * r yarıçaplı nokta bordürlü bir alana girdiyse en kısa yoldan dışarı
   * iter. Dönüş: null ya da {x, z, nx, nz} (yeni konum ve dışa normal).
   */
  collide(x, z, r = 0.45) {
    let hit = null;
    for (let pass = 0; pass < 2; pass++) {
      const rect = this.solids.inside(x, z, r);
      if (!rect) break;
      const h = pushOut(rect, x, z, r);
      if (!h) break;
      x = h.x; z = h.z;
      hit = h;
    }
    if (hit) return hit;
    return this.ground.contain(x, z, r);
  }

  /** (ax, az)'den (bx, bz)'ye giden kamera, ilk binada durur. */
  clampCamera(ax, az, bx, bz, y) {
    const steps = 12;
    let t = 1;
    for (let i = 1; i <= steps; i++) {
      const k = i / steps;
      const x = ax + (bx - ax) * k, z = az + (bz - az) * k;
      if (this.walls.inside(x, z, 0.6) || (y < 0.6 && this.solids.inside(x, z, 0.2))) { t = (i - 1) / steps; break; }
    }
    return t;
  }

  /** Konum bir arsanın içinde mi (motor yıkama vb. için). */
  lotAt(x, z) {
    for (const L of this.lots) {
      const r = L.rect;
      if (x > r[0] && x < r[2] && z > r[1] && z < r[3]) return L;
    }
    return null;
  }
}

// ---------- Dış yollar ve zemin yüksekliği ----------
// Şehir (flat dikdörtgeni) ve teraslar düz (y = 0, hız kesiciler hariç).
// Dışarıda kordon, tepe yolu, iskele, toprak yol: ribbons [{pts:[[x,z,y]..], hw, surf, cap}]
// ve meydanlar pads [{c, r, y}]. Motor yalnız bunların üstünde gidebilir.
const RC = 20;
// Açık arazi: yol dışına çıkılabilen bölgeler [[x0, z0, x1, z1], ...]
// (world.json "offroad"; yoksa hiç yok). offroad_open_side: bölgenin hangi
// kenarı serbest bırakılır ("z0" varsayılan: PMG'de şehir tarafı).
const STEEP = 0.8; // bundan dik yamaç (tan) duvar gibi kaydırır

export class Ground {
  constructor(data) {
    this.flat = data.flat || [-1e9, -1e9, 1e9, 1e9];
    this.views = (data.views || []).filter((v) => !v.y);
    this.pads = data.pads || [];
    this.bumps = data.bumps || [];
    this.surfaces = data.surfaces || [];
    this.ribbons = data.ribbons || [];
    this.cells = new Map();
    this.ribbons.forEach((r, ri) => {
      const P = r.pts;
      for (let i = 0; i < P.length - 1; i++) {
        const pad = r.hw + 6;
        const x0 = Math.min(P[i][0], P[i + 1][0]) - pad, x1 = Math.max(P[i][0], P[i + 1][0]) + pad;
        const z0 = Math.min(P[i][1], P[i + 1][1]) - pad, z1 = Math.max(P[i][1], P[i + 1][1]) + pad;
        for (let gx = Math.floor(x0 / RC); gx <= Math.floor(x1 / RC); gx++)
          for (let gz = Math.floor(z0 / RC); gz <= Math.floor(z1 / RC); gz++) {
            const k = gx * 73856 + gz;
            if (!this.cells.has(k)) this.cells.set(k, []);
            this.cells.get(k).push(ri, i);
          }
      }
    });
    this.surf = "asphalt";
    this.tg = data.tgrid || null;
    this.offroad = data.offroad || [];
    this.openSide = data.offroad_open_side ?? "z0";
    this.railSide = new Map(); // yarıçap -> korkuluğun hangi yanında (-1 yol, 1 arazi)
  }

  /**
   * Açık arazide yol kenarı korkuluğu (bariyer ya da taş duvar) iki yönlü
   * duvardır: yoldan araziye, araziden yola geçilmez. Hangi yanda olunduğu
   * hatırlanır; hızlı karede korkuluğun öbür yanına sıçrasa da geri itilir.
   */
  #rail(x, z, r) {
    const q = this.nearest(x, z);
    if (!q || q.capN) return null;
    const cob = q.r.surf[q.i] === "cobble";
    const w = cob ? 0.5 : 0.4, t = cob ? 0.42 : 0.12; // korkuluk ekseni ve yarı kalınlık
    const lo = w - t - r, hi = w + t + r;
    let side = this.railSide.get(r);
    if (side === undefined || q.out < lo - 3 || q.out > hi + 3) side = q.out < w ? -1 : 1;
    this.railSide.set(r, side);
    if (side < 0 ? q.out <= lo : q.out >= hi) return null;
    const dx = x - q.px, dz = z - q.pz, d = Math.hypot(dx, dz) || 1e-6, ux = dx / d, uz = dz / d;
    const push = (side < 0 ? lo : hi) - q.out;
    return { x: x + ux * push, z: z + uz * push, nx: ux * Math.sign(push), nz: uz * Math.sign(push) };
  }

  /** Açık arazideki dikdörtgen (pad: kenardan içeri pay) ya da null */
  offroadAt(x, z, pad = 0) {
    for (const r of this.offroad) if (x > r[0] + pad && x < r[2] - pad && z > r[1] + pad && z < r[3] - pad) return r;
    return null;
  }

  /** Görünen arazinin yüksekliği (glb ağının düğümleri ve üçgenleri). */
  terrainAt(x, z) {
    const g = this.tg;
    if (!g) return 0;
    const find = (a, v) => {
      if (v <= a[0]) return [0, 0];
      const n = a.length - 1;
      if (v >= a[n]) return [n - 1, 1];
      let lo = 0, hi = n;
      while (hi - lo > 1) { const m = (lo + hi) >> 1; if (a[m] <= v) lo = m; else hi = m; }
      return [lo, (v - a[lo]) / (a[lo + 1] - a[lo])];
    };
    const [i, u] = find(g.x, x), [j, v] = find(g.z, z), W = g.x.length, h = g.h;
    const h00 = h[j * W + i], h10 = h[j * W + i + 1], h01 = h[(j + 1) * W + i], h11 = h[(j + 1) * W + i + 1];
    // glb ağı kareleri (i+1, j)-(i, j+1) köşegeninden üçgenler (ölçüldü)
    return u + v < 1 ? h00 + (h10 - h00) * u + (h01 - h00) * v : h11 + (h01 - h11) * (1 - u) + (h10 - h11) * (1 - v);
  }

  inFlat(x, z) {
    const f = this.flat;
    if (x > f[0] && x < f[2] && z > f[1] && z < f[3]) return true;
    for (const v of this.views) {
      const r = v.rect;
      if (x > r[0] - 0.5 && x < r[2] + 0.5 && z > r[1] - 0.5 && z < r[3] + 0.5) return true;
    }
    return false;
  }

  /** En yakın şerit parçası: out = kenardan dışarı uzaklık (içerideyse negatif) */
  nearest(x, z) {
    const list = this.cells.get(Math.floor(x / RC) * 73856 + Math.floor(z / RC));
    if (!list) return null;
    let best = null;
    for (let k = 0; k < list.length; k += 2) {
      const r = this.ribbons[list[k]], i = list[k + 1], P = r.pts;
      const ax = P[i][0], az = P[i][1], dx = P[i + 1][0] - ax, dz = P[i + 1][1] - az;
      const L2 = dx * dx + dz * dz || 1e-6, L = Math.sqrt(L2);
      const tr = ((x - ax) * dx + (z - az) * dz) / L2;
      const t = Math.min(1, Math.max(0, tr));
      const px = ax + dx * t, pz = az + dz * t;
      let out = Math.hypot(x - px, z - pz) - r.hw;
      let capN = null;
      const last = i === P.length - 2, first = i === 0;
      if ((last && r.cap[1] && tr > 1) || (first && r.cap[0] && tr < 0)) {
        // uçta duvar: boyuna taşma
        const lat = Math.abs(((x - ax) * dz - (z - az) * dx) / L) - r.hw;
        const over = (tr > 1 ? tr - 1 : -tr) * L;
        out = Math.max(lat, over);
        if (over >= lat) capN = tr > 1 ? [-dx / L, -dz / L] : [dx / L, dz / L];
      }
      if (!best || out < best.out) best = { r, i, t, out, px, pz, capN };
    }
    return best;
  }

  bumpAt(x, z) {
    for (const b of this.bumps) {
      const ox = x - b.p[0], oz = z - b.p[1];
      if (Math.abs(ox) > 8 || Math.abs(oz) > 8) continue;
      const u = ox * b.d[0] + oz * b.d[1], v = -ox * b.d[1] + oz * b.d[0];
      if (Math.abs(u) < 0.45 && Math.abs(v) < b.hw) { const c = Math.cos((Math.PI * u) / 0.9); return 0.075 * c * c; }
    }
    return 0;
  }

  /** Zemin yüksekliği; this.surf yüzeyi verir (asphalt, cobble, dirt, wood, bridge) */
  at(x, z) {
    if (this.inFlat(x, z)) {
      this.surf = "asphalt";
      for (const s of this.surfaces) {
        const r = s.rect;
        if (x > r[0] && x < r[2] && z > r[1] && z < r[3]) { this.surf = s.kind; break; }
      }
      return this.bumpAt(x, z);
    }
    for (const p of this.pads) {
      if (Math.hypot(x - p.c[0], z - p.c[1]) < p.r) { this.surf = p.kind === "pasture" ? "dirt" : p.kind === "village" ? "cobble" : "asphalt"; return p.y; }
    }
    const q = this.nearest(x, z);
    // yol dışı: görünen arazi (eskiden 0'dı: dağda her şey dağın içine düşüyordu)
    if (!q || q.out > 1.5) { this.surf = "dirt"; return this.terrainAt(x, z); }
    const P = q.r.pts, i = q.i;
    this.surf = q.r.surf[i];
    const ry = P[i][2] + (P[i + 1][2] - P[i][2]) * q.t;
    // kenar ile 1,5 m arası: yoldan araziye yumuşak geçiş, köprü/kıyı altına inmez
    return q.out > 0 ? ry + (Math.max(this.terrainAt(x, z), ry - 3) - ry) * (q.out / 1.5) : ry;
  }

  /**
   * Şehir dışında yol/meydan sınırı: dışarı taşan noktayı içeri iter.
   * Dönüş null ya da {x, z, nx, nz} (n: duvardan içeri).
   */
  contain(x, z, r = 0.45) {
    if (this.inFlat(x, z)) return null;
    // Açık arazi: serbest; yalnız çok dik yamaç ve bölge sınırı kaydırır
    const oz = this.offroadAt(x, z, -6);
    if (oz) {
      const inside = this.offroadAt(x, z, r);
      if (!inside) {
        // yola çıkıyorsa (tepe yolu) sınır yok
        const q = this.nearest(x, z);
        if (q && q.out < 0) return this.#rail(x, z, r);
        const cx = Math.max(oz[0] + r, Math.min(oz[2] - r, x)), cz = Math.max(oz[1] + r, Math.min(oz[3] - r, z));
        const dx = cx - x, dz = cz - z, d = Math.hypot(dx, dz) || 1;
        if (this.openSide === "z0" && z < oz[1] + r) return null; // açık kenar (PMG: şehir tarafı)
        return { x: cx, z: cz, nx: dx / d, nz: dz / d };
      }
      const rail = this.#rail(x, z, r);
      if (rail) return rail;
      const e = 0.6, h0 = this.terrainAt(x, z);
      const gx = (this.terrainAt(x + e, z) - h0) / e, gz = (this.terrainAt(x, z + e) - h0) / e;
      const sl = Math.hypot(gx, gz);
      if (sl > STEEP) {
        const q = this.nearest(x, z);
        if (q && q.out < 0) return null;
        const nx = -gx / sl, nz = -gz / sl; // yokuş aşağı
        return { x: x + nx * 0.25, z: z + nz * 0.25, nx, nz };
      }
      return null;
    }
    let best = null;
    for (const p of this.pads) {
      const dx = x - p.c[0], dz = z - p.c[1], d = Math.hypot(dx, dz) || 1e-6;
      const o = d - p.r + r;
      if (o <= 0) return null;
      if (!best || o < best.o) best = { o, x: p.c[0] + (dx / d) * (p.r - r), z: p.c[1] + (dz / d) * (p.r - r), nx: -dx / d, nz: -dz / d };
    }
    const q = this.nearest(x, z);
    if (q) {
      const o = q.out + r;
      if (o <= 0) return null;
      if (!best || o < best.o) {
        if (q.capN) best = { o, x: x + q.capN[0] * o, z: z + q.capN[1] * o, nx: q.capN[0], nz: q.capN[1] };
        else {
          const dx = x - q.px, dz = z - q.pz, d = Math.hypot(dx, dz) || 1e-6;
          best = { o, x: x - (dx / d) * o, z: z - (dz / d) * o, nx: -dx / d, nz: -dz / d };
        }
      }
    }
    if (!best || best.o > 30) return null;
    return { x: best.x, z: best.z, nx: best.nx, nz: best.nz };
  }
}
export { World as City }; // PMG uyumluluğu
