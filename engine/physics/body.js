// İnsan gövdesi: eklemli yordamsal poz + Verlet ragdoll (ezilen/vurulan yayalar).
// Eklemli gövde: 15 eklem noktası. Canlıyken yordamsal poz (yürüme, koşma,
// nişan, panik, irkilme), ölünce aynı noktalar Verlet ragdoll'a geçer.
// Çizim tek yoldan: her parça iki eklem arasına yerleşen birim kutu/küre.
import * as THREE from "three";

export const J = {
  head: 0, neck: 1, pelvis: 2, lsh: 3, rsh: 4, lel: 5, rel: 6, lha: 7, rha: 8,
  lhi: 9, rhi: 10, lkn: 11, rkn: 12, lft: 13, rft: 14,
};
const N = 15;
const LEN = { thigh: 0.45, shin: 0.45, upper: 0.29, fore: 0.27 };

export function forward(yaw) {
  return [-Math.sin(yaw), -Math.cos(yaw)];
}

// ---------- paylaşılan geometri ve malzeme ----------
const UNIT_BOX = new THREE.BoxGeometry(1, 1, 1);
const UNIT_BALL = new THREE.SphereGeometry(1, 12, 9);
const mats = new Map();
function mat(color, rough = 0.75) {
  const k = `${color}:${rough}`;
  if (!mats.has(k)) mats.set(k, new THREE.MeshStandardMaterial({ color, roughness: rough }));
  return mats.get(k);
}

// [a, b, kalınlık x, derinlik z, malzeme anahtarı]
const PARTS = [
  [J.pelvis, J.neck, 0.4, 0.23, "shirt"],
  [J.lsh, J.lel, 0.11, 0.11, "shirt"],
  [J.rsh, J.rel, 0.11, 0.11, "shirt"],
  [J.lel, J.lha, 0.09, 0.09, "skin"],
  [J.rel, J.rha, 0.09, 0.09, "skin"],
  [J.lhi, J.lkn, 0.15, 0.15, "pants"],
  [J.rhi, J.rkn, 0.15, 0.15, "pants"],
  [J.lkn, J.lft, 0.12, 0.12, "pants"],
  [J.rkn, J.rft, 0.12, 0.12, "pants"],
];

// Ragdoll çubukları: kemikler + gövdeyi katı tutan çaprazlar
const STICKS = [
  [J.head, J.neck], [J.neck, J.pelvis], [J.neck, J.lsh], [J.neck, J.rsh], [J.lsh, J.rsh],
  [J.pelvis, J.lhi], [J.pelvis, J.rhi], [J.lhi, J.rhi],
  [J.lsh, J.lhi], [J.rsh, J.rhi], [J.lsh, J.rhi], [J.rsh, J.lhi],
  [J.head, J.lsh], [J.head, J.rsh],
  [J.lsh, J.lel], [J.lel, J.lha], [J.rsh, J.rel], [J.rel, J.rha],
  [J.lhi, J.lkn], [J.lkn, J.lft], [J.rhi, J.rkn], [J.rkn, J.rft],
];
// yalnız itme: dizler ve dirsekler tamamen katlanmasın, baş göğse gömülmesin
const MINS = [[J.lhi, J.lft, 0.5], [J.rhi, J.rft, 0.5], [J.lsh, J.lha, 0.22], [J.rsh, J.rha, 0.22], [J.head, J.pelvis, 0.55],
  [J.lft, J.rft, 0.12], [J.lkn, J.rkn, 0.14]];
const RADIUS = new Float32Array(N).fill(0.07);
RADIUS[J.head] = 0.13;
RADIUS[J.pelvis] = 0.12;
RADIUS[J.neck] = 0.1;

const _x = new THREE.Vector3(), _y = new THREE.Vector3(), _z = new THREE.Vector3(), _m = new THREE.Matrix4();

export class Body {
  /** colors: {shirt, pants, skin, hair, hat} */
  constructor(scene, colors = {}, { shadows = true } = {}) {
    this.p = new Float32Array(N * 3);
    this.prev = new Float32Array(N * 3);
    this.local = new Float32Array(N * 3);
    this.group = new THREE.Group();
    this.group.matrixAutoUpdate = false;
    const c = { shirt: "#d4543c", pants: "#243044", skin: "#e0b090", hair: "#2a1d16", ...colors };
    this.meshes = PARTS.map(([, , , , key]) => this.#part(UNIT_BOX, mat(c[key]), shadows));
    this.headMesh = this.#part(UNIT_BALL, mat(c.skin, 0.6), shadows);
    this.hairMesh = this.#part(UNIT_BALL, mat(c.hair, 0.9), false);
    this.hatMesh = c.hat ? this.#part(UNIT_BOX, mat(c.hat, 0.5), false) : null;
    this.shoes = [this.#part(UNIT_BOX, mat("#151515", 0.6), false), this.#part(UNIT_BOX, mat("#151515", 0.6), false)];
    this.gun = null;
    if (colors.gun) {
      this.gun = this.#part(UNIT_BOX, mat("#1a1a1c", 0.4), false);
    }
    scene.add(this.group);
    this.sleeping = false;
    this.still = 0;
    this.ragdoll = false;
    this.age = 0;
  }

  #part(geo, material, shadows) {
    const m = new THREE.Mesh(geo, material);
    m.matrixAutoUpdate = false;
    m.castShadow = shadows;
    this.group.add(m);
    return m;
  }

  dispose(scene) {
    scene.remove(this.group);
  }

  // ---------- canlı poz ----------
  /**
   * s: {phase, amp 0..1, aim 0..1, panic 0..1, lean (rad, + öne), flinch, t}
   * Yerel uzay: ileri -Z, yukarı +Y, sağ +X.
   */
  pose(s) {
    const L = this.local;
    const set = (j, x, y, z) => { L[j * 3] = x; L[j * 3 + 1] = y; L[j * 3 + 2] = z; };
    const get = (j) => [L[j * 3], L[j * 3 + 1], L[j * 3 + 2]];
    const amp = s.amp || 0, ph = s.phase || 0;
    const legs = [];
    let reach = 0;
    for (const [side, off] of [[-1, 0], [1, Math.PI]]) {
      const p = ph + off;
      const a = Math.sin(p) * 0.6 * amp;
      const bend = Math.max(0, Math.cos(p)) * 1.1 * amp + 0.06;
      const kneeY = -LEN.thigh * Math.cos(a), kneeZ = -LEN.thigh * Math.sin(a);
      const footY = kneeY - LEN.shin * Math.cos(a - bend), footZ = kneeZ - LEN.shin * Math.sin(a - bend);
      reach = Math.max(reach, -footY);
      legs.push([side, kneeY, kneeZ, footY, footZ]);
    }
    const bob = Math.abs(Math.sin(ph)) * 0.035 * amp;
    const py = reach + 0.08 - bob * 0.5;
    const lean = (s.lean || 0) + amp * 0.12 - (s.flinch || 0) * 0.5;
    const up = (l) => [0, l * Math.cos(lean), -l * Math.sin(lean)];
    set(J.pelvis, 0, py, 0);
    const n = up(0.52);
    set(J.neck, 0, py + n[1], n[2]);
    const h = up(0.71);
    set(J.head, 0, py + h[1], h[2]);
    const sh = up(0.47);
    set(J.lsh, -0.2, py + sh[1], sh[2]);
    set(J.rsh, 0.2, py + sh[1], sh[2]);
    for (const [side, ky, kz, fy, fz] of legs) {
      const hip = side < 0 ? J.lhi : J.rhi, knee = side < 0 ? J.lkn : J.rkn, foot = side < 0 ? J.lft : J.rft;
      set(hip, side * 0.1, py - 0.03, 0);
      set(knee, side * 0.1, py - 0.03 + ky, kz);
      set(foot, side * 0.1, py - 0.03 + fy, fz);
    }
    // kollar: salınım, nişan ve panik karışımı
    const aim = s.aim || 0, panic = s.panic || 0, t = s.t || 0;
    for (const [side, off] of [[-1, Math.PI], [1, 0]]) {
      const shJ = side < 0 ? J.lsh : J.rsh, elJ = side < 0 ? J.lel : J.rel, haJ = side < 0 ? J.lha : J.rha;
      const [sx, sy, sz] = get(shJ);
      const a = -Math.sin(ph + off) * 0.55 * amp;
      let ex = sx + side * 0.03, ey = sy - LEN.upper * Math.cos(a), ez = sz - LEN.upper * Math.sin(a);
      const fa = a + 0.25 + 0.5 * amp;
      let hx = ex, hy = ey - LEN.fore * Math.cos(fa), hz = ez - LEN.fore * Math.sin(fa);
      if (aim > 0) {
        // iki elle tabanca: eller göğüs hizasında önde
        const ax = side < 0 ? 0.03 : 0.07, ay = sy - 0.02, az = sz - 0.5;
        const bx = sx + side * 0.06, by = sy - 0.16, bz = sz - 0.24;
        hx += (ax - hx) * aim; hy += (ay - hy) * aim; hz += (az - hz) * aim;
        ex += (bx - ex) * aim; ey += (by - ey) * aim; ez += (bz - ez) * aim;
      }
      if (panic > 0) {
        const w = Math.sin(t * 13 + off) * 0.1;
        const ax = sx + side * 0.18 + w, ay = sy + 0.42, az = sz - 0.05;
        const bx = sx + side * 0.22, by = sy + 0.12, bz = sz;
        hx += (ax - hx) * panic; hy += (ay - hy) * panic; hz += (az - hz) * panic;
        ex += (bx - ex) * panic; ey += (by - ey) * panic; ez += (bz - ez) * panic;
      }
      set(elJ, ex, ey, ez);
      set(haJ, hx, hy, hz);
    }
  }

  /** Yerel pozu dünyaya taşı: konum (x, y, z), yön yaw. */
  place(x, y, z, yaw) {
    const c = Math.cos(yaw), s = Math.sin(yaw), L = this.local, P = this.p;
    for (let j = 0; j < N; j++) {
      const lx = L[j * 3], ly = L[j * 3 + 1], lz = L[j * 3 + 2];
      P[j * 3] = x + lx * c + lz * s;
      P[j * 3 + 1] = y + ly;
      P[j * 3 + 2] = z - lx * s + lz * c;
    }
  }

  // ---------- ragdoll ----------
  /** Şu anki pozdan ragdoll'a geç; vel = gövdenin hızı (m/s). */
  toRagdoll(vel = { x: 0, y: 0, z: 0 }, dt = 1 / 60) {
    this.ragdoll = true;
    this.sleeping = false;
    this.still = 0;
    this.age = 0;
    const P = this.p, Q = this.prev;
    for (let j = 0; j < N; j++) {
      Q[j * 3] = P[j * 3] - vel.x * dt;
      Q[j * 3 + 1] = P[j * 3 + 1] - vel.y * dt;
      Q[j * 3 + 2] = P[j * 3 + 2] - vel.z * dt;
    }
    this.rest = STICKS.map(([a, b]) => Math.hypot(P[a * 3] - P[b * 3], P[a * 3 + 1] - P[b * 3 + 1], P[a * 3 + 2] - P[b * 3 + 2]));
  }

  /** j eklemine (ve azalarak bütün gövdeye) itki ver: dir birim, power m/s. */
  impulse(j, dir, power, dt = 1 / 60) {
    if (!this.ragdoll) return;
    this.sleeping = false;
    this.still = 0;
    const P = this.p, Q = this.prev;
    for (let k = 0; k < N; k++) {
      const d = Math.hypot(P[k * 3] - P[j * 3], P[k * 3 + 1] - P[j * 3 + 1], P[k * 3 + 2] - P[j * 3 + 2]);
      const w = k === j ? 1 : Math.max(0.25, 0.75 - d * 0.6);
      Q[k * 3] -= dir.x * power * w * dt;
      Q[k * 3 + 1] -= dir.y * power * w * dt;
      Q[k * 3 + 2] -= dir.z * power * w * dt;
    }
  }

  step(dt, world) {
    if (!this.ragdoll || this.sleeping) return;
    this.age += dt;
    const P = this.p, Q = this.prev, g = -9.8 * dt * dt;
    let motion = 0;
    for (let j = 0; j < N; j++) {
      const i = j * 3;
      const vx = (P[i] - Q[i]) * 0.993, vy = (P[i + 1] - Q[i + 1]) * 0.993, vz = (P[i + 2] - Q[i + 2]) * 0.993;
      Q[i] = P[i]; Q[i + 1] = P[i + 1]; Q[i + 2] = P[i + 2];
      P[i] += vx; P[i + 1] += vy + g; P[i + 2] += vz;
      motion += Math.abs(vx) + Math.abs(vy) + Math.abs(vz);
    }
    for (let it = 0; it < 10; it++) {
      for (let k = 0; k < STICKS.length; k++) {
        const [a, b] = STICKS[k];
        this.#solve(a, b, this.rest[k], 0);
      }
      for (const [a, b, min] of MINS) this.#solve(a, b, min, 1);
      for (let j = 0; j < N; j++) {
        const i = j * 3, r = RADIUS[j];
        const gy = world.groundAt(P[i], P[i + 2]) + r;
        if (P[i + 1] < gy) {
          P[i + 1] = gy;
          // yer sürtünmesi: yatay hız sönümlenir
          Q[i] += (P[i] - Q[i]) * 0.45;
          Q[i + 2] += (P[i + 2] - Q[i + 2]) * 0.45;
          // düşerken çarptıysa küçük sekme
          if (Q[i + 1] > P[i + 1]) Q[i + 1] = P[i + 1] + (P[i + 1] - Q[i + 1]) * 0.2;
        }
        if (P[i + 1] < 4) {
          const hit = world.collideBike(P[i], P[i + 2], r);
          if (hit && hit.kind !== "edge") {
            P[i] = hit.x;
            P[i + 2] = hit.z;
          }
        }
      }
    }
    this.still = motion < 0.004 * N ? this.still + dt : 0;
    if (this.still > 0.8 && this.age > 1) this.sleeping = true;
  }

  #solve(a, b, len, onlyPush) {
    const P = this.p;
    const ia = a * 3, ib = b * 3;
    const dx = P[ib] - P[ia], dy = P[ib + 1] - P[ia + 1], dz = P[ib + 2] - P[ia + 2];
    const d = Math.hypot(dx, dy, dz) || 1e-6;
    if (onlyPush && d >= len) return;
    const k = ((d - len) / d) * 0.5;
    P[ia] += dx * k; P[ia + 1] += dy * k; P[ia + 2] += dz * k;
    P[ib] -= dx * k; P[ib + 1] -= dy * k; P[ib + 2] -= dz * k;
  }

  // ---------- çizim ----------
  render() {
    const P = this.p;
    const v = (j, out) => out.set(P[j * 3], P[j * 3 + 1], P[j * 3 + 2]);
    // gövdenin sağ yönü omuz çizgisinden
    const side = new THREE.Vector3();
    v(J.rsh, side).sub(v(J.lsh, _x));
    if (side.lengthSq() < 1e-6) side.set(1, 0, 0);
    side.normalize();
    const a = new THREE.Vector3(), b = new THREE.Vector3();
    for (let i = 0; i < PARTS.length; i++) {
      const [ja, jb, w, d] = PARTS[i];
      v(ja, a); v(jb, b);
      this.#limb(this.meshes[i], a, b, side, w, d, i === 0 ? 0.05 : 0.03);
    }
    // baş, saç, şapka: gövde ekseniyle
    v(J.head, a);
    v(J.neck, b);
    _y.subVectors(a, b).normalize();
    _x.copy(side).addScaledVector(_y, -side.dot(_y)).normalize();
    _z.crossVectors(_x, _y);
    _m.makeBasis(_x.clone().multiplyScalar(0.12), _y.clone().multiplyScalar(0.14), _z.clone().multiplyScalar(0.13)).setPosition(a);
    this.headMesh.matrix.copy(_m);
    const hairPos = a.clone().addScaledVector(_y, 0.035).addScaledVector(_z, 0.02);
    _m.makeBasis(_x.clone().multiplyScalar(0.128), _y.clone().multiplyScalar(0.12), _z.clone().multiplyScalar(0.13)).setPosition(hairPos);
    this.hairMesh.matrix.copy(_m);
    if (this.hatMesh) {
      const hp = a.clone().addScaledVector(_y, 0.12);
      _m.makeBasis(_x.clone().multiplyScalar(0.3), _y.clone().multiplyScalar(0.08), _z.clone().multiplyScalar(0.32)).setPosition(hp);
      this.hatMesh.matrix.copy(_m);
    }
    // ayakkabı: ayakta, gövdenin ön yönüne
    const fwd = new THREE.Vector3().crossVectors(side, new THREE.Vector3(0, 1, 0)).normalize();
    [J.lft, J.rft].forEach((j, k) => {
      v(j, a);
      a.addScaledVector(fwd, 0.06);
      _m.makeBasis(side.clone().multiplyScalar(0.11), new THREE.Vector3(0, 0.08, 0), fwd.clone().multiplyScalar(0.26)).setPosition(a.x, a.y - 0.02, a.z);
      this.shoes[k].matrix.copy(_m);
    });
    if (this.gun) {
      v(J.rha, a);
      v(J.rel, b);
      _z.subVectors(b, a).normalize();
      _x.copy(side).addScaledVector(_z, -side.dot(_z)).normalize();
      _y.crossVectors(_z, _x);
      const gp = a.clone().addScaledVector(_z, -0.08);
      _m.makeBasis(_x.multiplyScalar(0.05), _y.multiplyScalar(0.11), _z.multiplyScalar(0.24)).setPosition(gp);
      this.gun.matrix.copy(_m);
    }
  }

  #limb(mesh, a, b, side, w, d, pad) {
    _y.subVectors(b, a);
    const len = _y.length() + pad;
    _y.normalize();
    _x.copy(side).addScaledVector(_y, -side.dot(_y));
    if (_x.lengthSq() < 1e-6) _x.set(1, 0, 0);
    _x.normalize();
    _z.crossVectors(_x, _y);
    _m.makeBasis(_x.multiplyScalar(w), _y.multiplyScalar(len), _z.multiplyScalar(d));
    _m.setPosition((a.x + b.x) / 2, (a.y + b.y) / 2, (a.z + b.z) / 2);
    mesh.matrix.copy(_m);
  }

  // ---------- isabet ----------
  /**
   * Işın (o, d birim, maxT) gövdeye değiyor mu. Dönüş: null ya da
   * {t, part: "head"|"torso"|"limb", joint}.
   */
  hit(o, d, maxT) {
    const P = this.p, ip = J.pelvis * 3;
    // kaba ön eleme: pelvise uzaklık
    const px = P[ip] - o.x, py = P[ip + 1] - o.y, pz = P[ip + 2] - o.z;
    const along = px * d.x + py * d.y + pz * d.z;
    if (along < -1.5 || along > maxT + 1.5) return null;
    const perp = Math.hypot(px - d.x * along, py - d.y * along, pz - d.z * along);
    if (perp > 1.4) return null;
    let best = null;
    const test = (a, b, r, part, joint) => {
      const t = rayCapsule(o, d, maxT, P, a, b, r);
      if (t !== null && (!best || t < best.t)) best = { t, part, joint };
    };
    test(J.head, J.head, 0.15, "head", J.head);
    test(J.neck, J.pelvis, 0.2, "torso", J.neck);
    test(J.lsh, J.lel, 0.08, "limb", J.lel);
    test(J.lel, J.lha, 0.07, "limb", J.lha);
    test(J.rsh, J.rel, 0.08, "limb", J.rel);
    test(J.rel, J.rha, 0.07, "limb", J.rha);
    test(J.lhi, J.lkn, 0.09, "limb", J.lkn);
    test(J.lkn, J.lft, 0.08, "limb", J.lft);
    test(J.rhi, J.rkn, 0.09, "limb", J.rkn);
    test(J.rkn, J.rft, 0.08, "limb", J.rft);
    return best;
  }

  joint(j, out = new THREE.Vector3()) {
    return out.set(this.p[j * 3], this.p[j * 3 + 1], this.p[j * 3 + 2]);
  }
}

/** Işın ile kapsül (a-b ekseni, r yarıçap) kesişimi; yaklaşık giriş t'si. */
function rayCapsule(o, d, maxT, P, a, b, r) {
  const ax = P[a * 3], ay = P[a * 3 + 1], az = P[a * 3 + 2];
  const ux = P[b * 3] - ax, uy = P[b * 3 + 1] - ay, uz = P[b * 3 + 2] - az;
  const wx = o.x - ax, wy = o.y - ay, wz = o.z - az;
  const A = 1, B = d.x * ux + d.y * uy + d.z * uz, C = ux * ux + uy * uy + uz * uz;
  const D = d.x * wx + d.y * wy + d.z * wz, E = ux * wx + uy * wy + uz * wz;
  const den = A * C - B * B;
  let s, t;
  if (C < 1e-9) { s = 0; t = -D; } else if (den < 1e-9) { s = 0; t = -D; } else {
    t = (B * E - C * D) / den;
    s = (A * E - B * D) / den;
  }
  s = Math.max(0, Math.min(1, s));
  // s sabitken ışın üstündeki en yakın t
  t = (ux * s - wx) * d.x + (uy * s - wy) * d.y + (uz * s - wz) * d.z;
  if (t < 0 || t > maxT) return null;
  const cx = o.x + d.x * t - (ax + ux * s), cy = o.y + d.y * t - (ay + uy * s), cz = o.z + d.z * t - (az + uz * s);
  const dist2 = cx * cx + cy * cy + cz * cz;
  if (dist2 > r * r) return null;
  return Math.max(0, t - Math.sqrt(r * r - dist2));
}
