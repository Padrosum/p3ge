// Adrian Padros, Ablası için canını bile verir.
// Yayalar ve 3B konuşma balonları.
// Yayalar kaldırımlarda blok çevresinde yürür; her gövde parçası tek
// InstancedMesh (bütün kalabalık ~7 çizim çağrısı). Replikler `lines`
// seçeneğiyle oyuna göre özelleştirilebilir.
import * as THREE from "three";
import { speak } from "../audio/voice.js";

const CURB = 0.15;
const SKIN = ["#f1c7a5", "#d9a37a", "#b97f56", "#8a5a3c", "#e8b896"];
const HAIR = ["#1d1410", "#3b2416", "#6b4423", "#b8863b", "#111", "#7a2e1c"];
const SHIRT = ["#c0392b", "#2c3e50", "#27ae60", "#f1c40f", "#8e44ad", "#ecf0f1", "#d35400", "#16a085", "#e84393", "#34495e"];
const PANTS = ["#1f2a3a", "#2d2d2d", "#4a3b2a", "#3b4f6b", "#6b6b6b"];
const DEFAULT_LINES = {
  fastMale: ["Yavaş!", "Dikkat et!", "Ne hız!"],
  fastFemale: ["Yavaş!", "Dikkat et!", "Korktum!"],
  idle: ["Güzel gün!", "Harika araç!", "Selam!"],
  honkFemale: ["Korna çalma!", "Sakin ol!"],
  honkMale: ["Ne var?", "Sakin ol!"],
  // biri ezilince/vurulunca çevredekiler (Crowd.scare)
  screamFemale: ["İmdat!", "Ambulans çağırın!"],
  screamMale: ["Ambulans çağırın!", "Kaçma!"],
};
const rnd = (a) => a[Math.floor(Math.random() * a.length)];

// ---------- Konuşma balonu ----------
const bubbleTex = new Map();
function bubbleTexture(text, accent) {
  const key = text + accent;
  if (bubbleTex.has(key)) return bubbleTex.get(key);
  const c = document.createElement("canvas");
  c.width = 512;
  c.height = 160;
  const g = c.getContext("2d");
  g.font = `700 64px "Barlow Condensed", system-ui, sans-serif`;
  const w = Math.min(492, g.measureText(text).width + 56);
  const x0 = (512 - w) / 2;
  g.fillStyle = "#fff";
  g.strokeStyle = accent;
  g.lineWidth = 8;
  g.beginPath();
  g.roundRect(x0, 8, w, 104, 22);
  g.fill();
  g.stroke();
  g.beginPath();
  g.moveTo(240, 108); g.lineTo(256, 150); g.lineTo(276, 108);
  g.fill();
  g.fillStyle = "#15111f";
  g.textAlign = "center";
  g.textBaseline = "middle";
  let s = 64;
  while (g.measureText(text).width > w - 36 && s > 24) { s -= 4; g.font = `700 ${s}px "Barlow Condensed", system-ui, sans-serif`; }
  g.fillText(text, 256, 62);
  const t = new THREE.CanvasTexture(c);
  t.colorSpace = THREE.SRGBColorSpace;
  bubbleTex.set(key, t);
  return t;
}

export class Bubbles {
  constructor(scene, n = 8) {
    this.pool = [];
    for (let i = 0; i < n; i++) {
      const s = new THREE.Sprite(new THREE.SpriteMaterial({ transparent: true, depthWrite: false }));
      s.scale.set(2.6, 0.81, 1);
      s.visible = false;
      s.renderOrder = 5;
      scene.add(s);
      this.pool.push({ s, t: 0, follow: null, dy: 0 });
    }
  }
  say(text, follow, dy, accent = "#ff4fa3", dur = 2.6) {
    let b = this.pool.find((p) => p.follow === follow) || this.pool.find((p) => p.t <= 0);
    if (!b) b = this.pool.reduce((a, p) => (p.t < a.t ? p : a));
    b.s.material.map = bubbleTexture(text, accent);
    b.s.material.needsUpdate = true;
    b.t = dur;
    b.follow = follow;
    b.dy = dy;
    b.s.visible = true;
  }
  update(dt) {
    for (const b of this.pool) {
      if (b.t <= 0) continue;
      b.t -= dt;
      const f = b.follow;
      b.s.position.set(f.x, f.y + b.dy + Math.min(0.15, (2.6 - b.t) * 0.6), f.z);
      b.s.material.opacity = Math.min(1, b.t * 3);
      if (b.t <= 0) { b.s.visible = false; b.follow = null; }
    }
  }
}

// ---------- Yayalar ----------
function topAt(geo, h) { geo.translate(0, -h / 2, 0); return geo; } // menteşe üstte

export class Crowd {
  constructor(scene, world, sfx, { count = 50, shadows = true, far = 160, lines = {}, voice = false } = {}) {
    this.sfx = sfx;
    this.far = far;
    this.voice = voice;
    this.lines = { ...DEFAULT_LINES, ...lines };
    this.bubbles = new Bubbles(scene);
    // yürüyüş yolları: büyük blokların kaldırım ortası (kenardan 1,7 m içeride)
    this.paths = (world?.solids || [])
      .map((r) => [r[0] + 1.7, r[1] + 1.7, r[2] - 1.7, r[3] - 1.7])
      .filter((r) => r[2] - r[0] > 22 && r[3] - r[1] > 22);
    const mk = (geo, n, cast = shadows) => {
      n = Math.max(1, n);
      const m = new THREE.InstancedMesh(geo, new THREE.MeshStandardMaterial({ roughness: 0.8 }), n);
      m.count = 0;
      m.castShadow = cast;
      m.frustumCulled = false;
      for (let i = 0; i < n; i++) m.setColorAt(i, new THREE.Color());
      scene.add(m);
      return m;
    };
    const N = count;
    this.m = {
      leg: mk(topAt(new THREE.BoxGeometry(0.13, 0.8, 0.15), 0.8), N * 2),
      arm: mk(topAt(new THREE.BoxGeometry(0.09, 0.6, 0.1), 0.6), N * 2),
      torso: mk(new THREE.BoxGeometry(0.36, 0.56, 0.21), N),
      head: mk(new THREE.SphereGeometry(0.12, 10, 8), N),
      cap: mk(new THREE.SphereGeometry(0.128, 10, 6, 0, Math.PI * 2, 0, Math.PI * 0.55), N, false),
      long: mk(new THREE.BoxGeometry(0.25, 0.34, 0.1), N, false),
      skirt: mk(new THREE.CylinderGeometry(0.19, 0.33, 0.46, 10, 1, true), N),
    };
    this.m.skirt.material.side = THREE.DoubleSide;
    this.peds = [];
    for (let i = 0; i < N && this.paths.length; i++) {
      const female = Math.random() < 0.5;
      const path = this.paths[Math.floor(Math.random() * this.paths.length)];
      const per = 2 * (path[2] - path[0] + path[3] - path[1]);
      this.peds.push({
        female, diva: female && Math.random() < 0.45, skirt: female && Math.random() < 0.6,
        path, per, s: Math.random() * per, dir: Math.random() < 0.5 ? 1 : -1,
        v: 1.0 + Math.random() * 0.6, phase: Math.random() * 6, h: 0.92 + Math.random() * 0.14 - (female ? 0.05 : 0),
        x: 0, y: CURB, z: 0, yaw: 0, cool: Math.random() * 5, down: false, panic: 0,
        skin: new THREE.Color(rnd(SKIN)), hair: new THREE.Color(rnd(HAIR)),
        shirt: new THREE.Color(rnd(SHIRT)), pants: new THREE.Color(rnd(PANTS)),
      });
    }
    this._m = new THREE.Matrix4();
    this._p = new THREE.Matrix4();
    this._q = new THREE.Quaternion();
    this._e = new THREE.Euler();
    this._v = new THREE.Vector3();
    this._s = new THREE.Vector3(1, 1, 1);
    this.camera = null;
  }

  #pos(p) {
    const [x0, z0, x1, z1] = p.path;
    const w = x1 - x0, h = z1 - z0;
    let s = ((p.s % p.per) + p.per) % p.per;
    let x, z, dx, dz;
    if (s < w) { x = x0 + s; z = z0; dx = 1; dz = 0; }
    else if ((s -= w) < h) { x = x1; z = z0 + s; dx = 0; dz = 1; }
    else if ((s -= h) < w) { x = x1 - s; z = z1; dx = -1; dz = 0; }
    else { s -= w; x = x0; z = z1 - s; dx = 0; dz = -1; }
    p.x = x; p.z = z;
    // three.js: yaw 0 = -Z'ye bakar; yürüyüş yönüne çevir
    p.yaw = Math.atan2(-dx * p.dir, -dz * p.dir);
  }

  /** (x, z) çevresinde r içindeki ayaktaki ilk yaya (çarpma/ezme testi) */
  hitTest(x, z, r) {
    for (const p of this.peds) {
      if (p.down) continue;
      if (Math.abs(p.x - x) < r && Math.abs(p.z - z) < r && Math.hypot(p.x - x, p.z - z) < r) return p;
    }
    return null;
  }

  /** Yaya kalabalıktan çıkar (yerine oyun bir `Body` ragdoll'u çizer) */
  knockDown(p) {
    p.down = true;
  }

  /** Yaya, (ax, az)'den en az 120 m uzaktaki bir kaldırımda yeniden yürür */
  revive(p, ax, az) {
    for (let k = 0; k < 20; k++) {
      const path = this.paths[Math.floor(Math.random() * this.paths.length)];
      const cx = (path[0] + path[2]) / 2, cz = (path[1] + path[3]) / 2;
      if (k < 19 && Math.hypot(cx - ax, cz - az) < 120) continue;
      p.path = path;
      p.per = 2 * (path[2] - path[0] + path[3] - path[1]);
      p.s = Math.random() * p.per;
      break;
    }
    p.down = false;
    p.panic = 0;
  }

  /** Olay yerinin r çevresindekiler çığlık atıp ters yöne koşar */
  scare(x, z, r = 25) {
    let said = 0;
    for (const p of this.peds) {
      if (p.down) continue;
      const d = Math.hypot(p.x - x, p.z - z);
      if (d > r) continue;
      p.panic = 6 + Math.random() * 3;
      const ahead = { ...p };
      ahead.s += 1;
      this.#pos(ahead);
      if (Math.hypot(ahead.x - x, ahead.z - z) < d) p.dir *= -1;
      const L = p.female ? this.lines.screamFemale : this.lines.screamMale;
      if (said < 2 && d < 18 && L?.length) {
        said++;
        const t = rnd(L);
        this.bubbles.say(t, p, 2.05 * p.h, "#e0302a", 2.4);
        if (!(this.voice && speak(t, { female: p.female, d }))) this.sfx?.chatter(d, p.female);
        p.cool = 8;
      }
    }
  }

  /** bike: {x, z, speed}; honk: bu karede korna çalındı mı */
  update(dt, bike, honk = false) {
    const cam = this.camera;
    const far2 = this.far * this.far;
    const M = this.m;
    let nLeg = 0, nArm = 0, n = 0, nLong = 0, nSkirt = 0;
    const { _m: m, _p: P, _q: q, _e: e, _v: v, _s: one } = this;
    const put = (im, idx, x, y, z, rx, color) => {
      m.compose(v.set(x, y, z), q.setFromEuler(e.set(rx, 0, 0)), one);
      im.setMatrixAt(idx, m.premultiply(P));
      im.setColorAt(idx, color);
    };
    for (const p of this.peds) {
      if (p.down) continue;
      const run = p.panic > 0 ? 3.4 : 1;
      p.panic -= dt;
      p.s += p.v * run * p.dir * dt;
      p.phase += p.v * run * dt * 4.4;
      p.cool -= dt;
      this.#pos(p);
      const db = bike ? Math.hypot(p.x - bike.x, p.z - bike.z) : 1e9;
      // tepki / konuşma balonu
      if (bike && p.cool <= 0 && p.panic <= 0) {
        const L = this.lines;
        const talk = (t, accent, dur = 2.6) => {
          this.bubbles.say(t, p, 2.05 * p.h, accent, dur);
          if (!(this.voice && speak(t, { female: p.female, d: db }))) this.sfx?.chatter(db, p.female);
        };
        if (honk && db < 22) {
          talk(rnd(p.female ? L.honkFemale : L.honkMale), p.female ? "#ff4fa3" : "#3fa9ff");
          p.cool = 6;
        } else if (db < 9 && bike.speed > 14) {
          talk(rnd(p.female ? L.fastFemale : L.fastMale), p.female ? "#ff4fa3" : "#3fa9ff");
          p.cool = 8;
        } else if (db < 6 && bike.speed < 1.5 && Math.random() < 0.02 && L.idle?.length) {
          talk(rnd(L.idle), p.female ? "#ff4fa3" : "#3fa9ff", 3.2);
          p.cool = 14 + Math.random() * 10;
        }
      }
      if (cam) {
        const d2 = (p.x - cam.position.x) ** 2 + (p.z - cam.position.z) ** 2;
        if (d2 > far2) continue;
      }
      P.compose(v.set(p.x, CURB, p.z), q.setFromEuler(e.set(0, p.yaw, 0)), one.set(p.h, p.h, p.h));
      one.set(1, 1, 1);
      const sw = Math.sin(p.phase) * 0.5;
      put(M.leg, nLeg++, -0.09, 0.85, 0, sw, p.skirt ? p.skin : p.pants);
      put(M.leg, nLeg++, 0.09, 0.85, 0, -sw, p.skirt ? p.skin : p.pants);
      put(M.arm, nArm++, -0.235, 1.38, 0, -sw * 0.8, p.shirt);
      put(M.arm, nArm++, 0.235, 1.38, 0, sw * 0.8, p.shirt);
      const bob = Math.abs(Math.cos(p.phase)) * 0.025;
      put(M.torso, n, 0, 1.13 + bob, 0, 0, p.shirt);
      put(M.head, n, 0, 1.56 + bob, 0, 0, p.skin);
      put(M.cap, n, 0, 1.585 + bob, 0.01, -0.25, p.hair);
      n++;
      if (p.female) put(M.long, nLong++, 0, 1.47 + bob, 0.085, 0.08, p.hair);
      if (p.skirt) put(M.skirt, nSkirt++, 0, 0.66 + bob, 0, 0, p.shirt);
    }
    const set = (im, c) => {
      im.count = c;
      im.instanceMatrix.needsUpdate = true;
      im.instanceColor.needsUpdate = true;
    };
    set(M.leg, nLeg); set(M.arm, nArm); set(M.torso, n); set(M.head, n); set(M.cap, n);
    set(M.long, nLong); set(M.skirt, nSkirt);
    this.bubbles.update(dt);
  }
}
