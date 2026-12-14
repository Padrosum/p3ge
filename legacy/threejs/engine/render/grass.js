// Çimen sapları: parklarda, çimen alanlarda ve tepelerin otlu yamaçlarında.
// Kameranın çevresindeki 12 m'lik parçalara örneklenir (önbellekli), uzakta
// seyrelir ve kenarda boyu sıfıra iner (patlama yok). Rüzgârda sallanır;
// motor ve yürüyen sürücü içinden geçince yana yatar.
import * as THREE from "three";

const CHUNK = 12;
const SOURCES = { Grass: 0, Terrain_Grass: 0, Terrain_Dry: 1 }; // ad → tür (0 yeşil, 1 kuru)

function rng(seed) {
  return () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Bir öbek: n sap, her sap 5 köşe (iki kademe + uç); y 0..1 boy oranı */
function clumpGeometry(blades, r) {
  const pos = [], idx = [];
  for (let b = 0; b < blades; b++) {
    const a = r() * Math.PI, ox = (r() - 0.5) * 0.22, oz = (r() - 0.5) * 0.22;
    const w = 0.011 + r() * 0.009, h = 0.6 + r() * 0.4, lean = (r() - 0.5) * 0.25;
    const ca = Math.cos(a), sa = Math.sin(a), lx = Math.cos(a + 1.57) * lean, lz = Math.sin(a + 1.57) * lean;
    const v0 = pos.length / 3;
    const ring = [[-w, 0], [w, 0], [-w * 0.6, 0.5], [w * 0.6, 0.5], [0, 1]];
    for (const [s, t] of ring) pos.push(ox + ca * s + lx * t * t, t * h, oz + sa * s + lz * t * t);
    idx.push(v0, v0 + 1, v0 + 2, v0 + 2, v0 + 1, v0 + 3, v0 + 2, v0 + 3, v0 + 4);
  }
  const g = new THREE.InstancedBufferGeometry();
  g.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
  g.setIndex(idx);
  return g;
}

export class Grass {
  /**
   * city: glTF sahnesi (dünya matrisleri güncel), map: City (yer/yüzey),
   * opts: { mobile, shadows }
   */
  constructor(scene, city, map, { mobile = false, shadows = false } = {}) {
    this.map = map;
    this.R = mobile ? 30 : 50; // görünür yarıçap
    this.near = mobile ? 14 : 22; // tam yoğunluk yarıçapı
    this.density = mobile ? 4 : 7; // öbek / m² (yakın)
    this.far = 0.25; // uzak halka oranı
    this.max = mobile ? 8000 : 34000;
    this.base = { R: this.R, near: this.near, density: this.density };
    this.pending = false;
    this.tris = new Map(); // parça → [üçgen]
    this.cache = new Map(); // parça → Float32Array(8n)
    this.last = new THREE.Vector3(1e9, 0, 0);
    this.collect(city);

    const geo = clumpGeometry(mobile ? 4 : 5, rng(5));
    this.iA = new THREE.InstancedBufferAttribute(new Float32Array(this.max * 4), 4).setUsage(THREE.DynamicDrawUsage);
    this.iB = new THREE.InstancedBufferAttribute(new Float32Array(this.max * 4), 4).setUsage(THREE.DynamicDrawUsage);
    geo.setAttribute("iA", this.iA);
    geo.setAttribute("iB", this.iB);
    geo.instanceCount = 0;
    this.geo = geo;

    this.uni = {
      uTime: { value: 0 },
      uCam: { value: new THREE.Vector3() },
      uPush: { value: new THREE.Vector4(0, -1e4, 0, 1.4) },
      uR: { value: this.R },
    };
    const mat = new THREE.MeshLambertMaterial({ side: THREE.DoubleSide });
    mat.onBeforeCompile = (sh) => {
      Object.assign(sh.uniforms, this.uni);
      sh.vertexShader = sh.vertexShader
        .replace("#include <common>", `#include <common>
attribute vec4 iA; // x y z dönüş
attribute vec4 iB; // boy, tür, rastgele, -
uniform float uTime, uR;
uniform vec3 uCam;
uniform vec4 uPush;
varying vec3 vGC;`)
        .replace("#include <beginnormal_vertex>", "vec3 objectNormal = vec3(0.0, 1.0, 0.0);")
        .replace("#include <begin_vertex>", `
float hh = position.y;
float co = cos(iA.w), si = sin(iA.w);
float dc = distance(iA.xz, uCam.xz);
float sc = iB.x * (1.0 - smoothstep(uR * 0.72, uR, dc));
vec3 lp = vec3(position.x * co - position.z * si, position.y * sc, position.x * si + position.z * co);

vec3 transformed = iA.xyz + lp;
float t = uTime;
float gust = sin(t * 0.55 + iA.x * 0.045 + iA.z * 0.03) * 0.5 + 0.5;
float sway = sin(t * 1.9 + iA.x * 0.37 + iA.z * 0.23 + iB.z * 6.0) * (0.35 + gust * 0.65)
           + sin(t * 3.7 + iA.x * 0.9 - iA.z * 0.7) * 0.18;
vec2 wind = normalize(vec2(0.85, 0.5)) * (sway * 0.11 + gust * 0.08);
vec2 pd = iA.xz - uPush.xz;
float pl = length(pd);
float pf = (1.0 - smoothstep(uPush.w * 0.4, uPush.w, pl)) * step(abs(iA.y - uPush.y), 2.5);
vec2 push = pd / max(pl, 0.05) * pf * 0.5;
float bend = hh * hh;
transformed.xz += (wind + push) * bend * sc;
transformed.y -= pf * bend * sc * 0.45;
// renk: dipte koyu, uçta açık; tür ve öbeğe göre ton
vec3 base = mix(vec3(0.035, 0.075, 0.02), vec3(0.1, 0.085, 0.035), iB.y);
vec3 tip = mix(vec3(0.12, 0.23, 0.055), vec3(0.34, 0.27, 0.11), iB.y);
tip *= 0.75 + iB.z * 0.5;
tip = mix(tip, vec3(0.25, 0.22, 0.08), step(0.93, iB.z) * (1.0 - iB.y) * 0.6);
vGC = mix(base, tip, hh);
if (iB.w > 0.5 && hh > 0.9) vGC = mix(vec3(0.9, 0.85, 0.75), vec3(0.95, 0.75, 0.1), step(0.5, fract(iB.z * 7.0)));`);
      sh.fragmentShader = sh.fragmentShader
        .replace("#include <common>", "#include <common>\nvarying vec3 vGC;")
        .replace("#include <color_fragment>", "diffuseColor.rgb = vGC;");
    };
    mat.customProgramCacheKey = () => "grass";
    const mesh = new THREE.Mesh(geo, mat);
    mesh.frustumCulled = false;
    mesh.receiveShadow = shadows;
    mesh.castShadow = false;
    mesh.name = "GrassBlades";
    this.mesh = mesh;
    scene.add(mesh);
  }

  /** Çimen malzemeli, yukarı bakan üçgenleri parçalara dağıt */
  collect(city) {
    const a = new THREE.Vector3(), b = new THREE.Vector3(), c = new THREE.Vector3();
    const e1 = new THREE.Vector3(), e2 = new THREE.Vector3(), n = new THREE.Vector3();
    city.traverse((o) => {
      if (!o.isMesh) return;
      const kind = SOURCES[o.material?.name?.replace(/\.\d+$/, "")];
      if (kind === undefined) return;
      const terrain = o.material.name.startsWith("Terrain");
      const pos = o.geometry.attributes.position, ix = o.geometry.index;
      const cnt = ix ? ix.count : pos.count;
      for (let i = 0; i < cnt; i += 3) {
        const i0 = ix ? ix.getX(i) : i, i1 = ix ? ix.getX(i + 1) : i + 1, i2 = ix ? ix.getX(i + 2) : i + 2;
        a.fromBufferAttribute(pos, i0).applyMatrix4(o.matrixWorld);
        b.fromBufferAttribute(pos, i1).applyMatrix4(o.matrixWorld);
        c.fromBufferAttribute(pos, i2).applyMatrix4(o.matrixWorld);
        n.crossVectors(e1.subVectors(b, a), e2.subVectors(c, a));
        const len = n.length();
        if (len < 1e-6 || Math.abs(n.y) / len < 0.8) continue;
        const t = [a.x, a.y, a.z, b.x, b.y, b.z, c.x, c.y, c.z, kind, terrain ? 1 : 0];
        const x0 = Math.floor(Math.min(a.x, b.x, c.x) / CHUNK), x1 = Math.floor(Math.max(a.x, b.x, c.x) / CHUNK);
        const z0 = Math.floor(Math.min(a.z, b.z, c.z) / CHUNK), z1 = Math.floor(Math.max(a.z, b.z, c.z) / CHUNK);
        for (let zi = z0; zi <= z1; zi++) {
          for (let xi = x0; xi <= x1; xi++) {
            const k = xi * 100003 + zi;
            if (!this.tris.has(k)) this.tris.set(k, []);
            this.tris.get(k).push(t);
          }
        }
      }
    });
  }

  /** Kalite çarpanı (0..1): yarıçap ve yoğunluk */
  setQuality(f) {
    const b = this.base;
    this.R = b.R * (0.6 + 0.4 * f);
    this.near = b.near * (0.6 + 0.4 * f);
    this.density = b.density * f;
    this.uni.uR.value = this.R;
    this.cache.clear();
    this.last.set(1e9, 0, 0);
  }

  /** Parçanın öbekleri (rastgele sırada; ön ek = rastgele alt küme) */
  chunk(xi, zi, budget) {
    const k = xi * 100003 + zi;
    let d = this.cache.get(k);
    if (d) return d;
    if (budget && budget.n-- <= 0) return null; // bu kare için üretim payı bitti
    const list = this.tris.get(k);
    if (!list) { d = new Float32Array(0); this.cache.set(k, d); return d; }
    const r = rng(k * 7919 + 13);
    const tries = Math.round(CHUNK * CHUNK * this.density);
    const out = [];
    const gx = xi * CHUNK, gz = zi * CHUNK;
    for (let s = 0; s < tries; s++) {
      const x = gx + r() * CHUNK, z = gz + r() * CHUNK;
      const rot = r() * Math.PI * 2, rand = r(), sz = r(), fl = r();
      for (const t of list) {
        // 2B barisentrik
        const ax = t[0], az = t[2], bx = t[3], bz = t[5], cx = t[6], cz = t[8];
        const det = (bz - cz) * (ax - cx) + (cx - bx) * (az - cz);
        if (Math.abs(det) < 1e-9) continue;
        const l1 = ((bz - cz) * (x - cx) + (cx - bx) * (z - cz)) / det;
        const l2 = ((cz - az) * (x - cx) + (ax - cx) * (z - cz)) / det;
        const l3 = 1 - l1 - l2;
        if (l1 < 0 || l2 < 0 || l3 < 0) continue;
        const kind = t[9];
        if (kind === 1 && rand > 0.35) break; // kuru yamaçta seyrek
        if (t[10]) { // arazide yol, meydan, iskele üstüne çıkma
          this.map.ground.at(x, z);
          if (this.map.ground.surf !== "dirt") break;
        }
        const y = t[1] * l1 + t[4] * l2 + t[7] * l3;
        const h = (kind ? 0.3 : 0.17) + sz * sz * (kind ? 0.4 : 0.26);
        out.push(x, y - 0.02, z, rot, h, kind, rand, !kind && fl < 0.018 ? 1 : 0);
        break;
      }
    }
    d = new Float32Array(out);
    this.cache.set(k, d);
    if (this.cache.size > 600) this.cache.delete(this.cache.keys().next().value);
    return d;
  }

  rebuild(cam) {
    const A = this.iA.array, B = this.iB.array;
    let n = 0;
    const cx = Math.floor(cam.x / CHUNK), cz = Math.floor(cam.z / CHUNK), rc = Math.ceil(this.R / CHUNK) + 1;
    const order = [];
    for (let dz = -rc; dz <= rc; dz++) {
      for (let dx = -rc; dx <= rc; dx++) {
        const xi = cx + dx, zi = cz + dz;
        const mx = (xi + 0.5) * CHUNK - cam.x, mz = (zi + 0.5) * CHUNK - cam.z;
        const dist = Math.max(0, Math.hypot(mx, mz) - CHUNK * 0.71);
        if (dist > this.R || !this.tris.has(xi * 100003 + zi)) continue;
        order.push([dist, xi, zi]);
      }
    }
    order.sort((p, q) => p[0] - q[0]);
    // Kare başına en çok 6 yeni parça üret (hızlı giderken takılma olmasın)
    const budget = { n: 6 };
    this.pending = false;
    for (const [dist, xi, zi] of order) {
      const d = this.chunk(xi, zi, budget);
      if (!d) { this.pending = true; continue; }
      const total = d.length / 8;
      const f = dist < this.near ? 1 : this.far + (1 - this.far) * Math.max(0, 1 - (dist - this.near) / 8);
      const m = Math.min(Math.ceil(total * f), this.max - n);
      for (let i = 0; i < m; i++) {
        const s = i * 8, o = n * 4;
        A[o] = d[s]; A[o + 1] = d[s + 1]; A[o + 2] = d[s + 2]; A[o + 3] = d[s + 3];
        B[o] = d[s + 4]; B[o + 1] = d[s + 5]; B[o + 2] = d[s + 6]; B[o + 3] = d[s + 7];
        n++;
      }
      if (n >= this.max) break;
    }
    this.geo.instanceCount = n;
    this.iA.clearUpdateRanges(); this.iB.clearUpdateRanges();
    this.iA.addUpdateRange(0, n * 4); this.iB.addUpdateRange(0, n * 4);
    this.iA.needsUpdate = this.iB.needsUpdate = true;
    this.last.copy(cam);
    this.count = n;
  }

  /** cam: kamera konumu; push: çimeni yatıran nokta (motor / yaya) ya da null */
  update(time, cam, push) {
    this.uni.uTime.value = time;
    this.uni.uCam.value.copy(cam);
    if (push) this.uni.uPush.value.set(push.x, push.y, push.z, 1.4);
    else this.uni.uPush.value.y = -1e4;
    const dx = cam.x - this.last.x, dz = cam.z - this.last.z;
    if (this.pending || dx * dx + dz * dz > 16) this.rebuild(cam);
  }
}
