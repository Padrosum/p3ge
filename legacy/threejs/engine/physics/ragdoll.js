// Sürücü ragdoll'u: kaza anında iskelet motordan kopar, Verlet parçacıkları
// (her kemiğin başı + uç noktalar) yerçekimi, zemin sürtünmesi ve mesafe
// kısıtlarıyla düşer; kemik yönleri her karede parçacıklardan yeniden kurulur.
import * as THREE from "three";

const H = 1 / 120; // alt adım
const G = -9.81;
const key = (n) => n.replace(/[.\s]/g, "");
// Uç kemiklerin boyu (çocuğu yok): baş, el, ayak
const TIP = { head: 0.22, handL: 0.1, handR: 0.1, footL: 0.16, footR: 0.16 };
// Gövde birbirine sıkı bağlı sayılır (katı gövde)
const TORSO = ["hips", "spine", "chest", "neck", "shoulderL", "shoulderR", "upper_armL", "upper_armR", "thighL", "thighR"];
// Diz ve dirsek ters bükülüp tamamen katlanmasın: alt sınırlı mesafeler
const MIN = [["thighL", "footL", 0.55], ["thighR", "footR", 0.55], ["upper_armL", "handL", 0.3], ["upper_armR", "handR", 0.3],
  ["headTip", "chest", 0.3]];
const TWIST = { hips: ["thighL", "thighR"], spine: ["upper_armL", "upper_armR"], chest: ["upper_armL", "upper_armR"] };

const _v = new THREE.Vector3(), _w = new THREE.Vector3(), _q = new THREE.Quaternion(), _qi = new THREE.Quaternion();
const Y = new THREE.Vector3(0, 1, 0), X = new THREE.Vector3(1, 0, 0);

export class Ragdoll {
  /** collide(x, z, r) → {x, z} | null : şehir bordürleri/binalar */
  constructor(scene, collide, ground = () => 0) {
    this.ground = ground;
    this.scene = scene;
    this.collide = collide;
    this.active = false;
    this.time = 0;
    this.rest = 0;
  }

  /** model: motor modeli; vel: fırlatma hızı (dünya, m/s) */
  start(model, vel, spin = 0) {
    if (this.active) this.stop();
    const arm = model.getObjectByName("Rider_Armature");
    const meshes = [];
    model.getObjectByName("Rider")?.traverse((o) => { if (o.isSkinnedMesh) meshes.push(o); });
    if (!arm || !meshes.length || !arm.visible) return false;
    model.updateMatrixWorld(true);
    this.arm = arm;
    this.meshes = meshes;
    this.saved = { parent: arm.parent, p: arm.position.clone(), q: arm.quaternion.clone(), s: arm.scale.clone() };
    this.bones = meshes[0].skeleton.bones;
    this.boneSaved = this.bones.map((b) => [b.position.clone(), b.quaternion.clone()]);
    this.scene.attach(arm);
    arm.updateMatrixWorld(true);
    for (const m of meshes) m.frustumCulled = false;

    // Parçacıklar
    this.by = {};
    const P = [];
    const add = (name, pos, r) => {
      const i = P.length;
      P.push({ p: pos.clone(), o: pos.clone(), r });
      this.by[name] = i;
      return i;
    };
    this.chain = []; // [bone, headIdx, tailIdx, twist]
    for (const b of this.bones) add(key(b.name), b.getWorldPosition(_v), key(b.name) === "head" ? 0.13 : 0.09);
    for (const b of this.bones) {
      const k = key(b.name);
      let tail = null;
      if (TIP[k]) tail = add(k === "head" ? "headTip" : k + "Tip", b.localToWorld(_v.set(0, TIP[k], 0)), k === "head" ? 0.13 : 0.06);
      else {
        let best = null;
        for (const c of b.children) if (c.isBone && (!best || c.position.y > best.position.y)) best = c;
        if (best) tail = this.by[key(best.name)];
      }
      this.chain.push({ b, k, head: this.by[k], tail, q: b.getWorldQuaternion(new THREE.Quaternion()) });
    }
    // Kısıtlar
    const C = [];
    const link = (a, b, min = false) => {
      const ia = typeof a === "number" ? a : this.by[a], ib = typeof b === "number" ? b : this.by[b];
      if (ia == null || ib == null) return;
      C.push([ia, ib, P[ia].p.distanceTo(P[ib].p), min]);
    };
    for (const c of this.chain) {
      for (const ch of c.b.children) if (ch.isBone) link(c.head, this.by[key(ch.name)]);
      if (TIP[c.k]) link(c.head, c.tail);
    }
    for (let i = 0; i < TORSO.length; i++) for (let j = i + 1; j < TORSO.length; j++) link(TORSO[i], TORSO[j]);
    link("headTip", "neck"); link("head", "shoulderL"); link("head", "shoulderR");
    link("footLTip", "shinL"); link("footRTip", "shinR");
    for (const [a, b, f] of MIN) {
      const ia = this.by[a], ib = this.by[b];
      if (ia != null && ib != null) C.push([ia, ib, P[ia].p.distanceTo(P[ib].p) * f, true]);
    }
    this.P = P;
    this.C = C;

    // Başlangıç hızı: üst gövde daha hızlı (öne takla), biraz yukarı
    const up = this.by.head;
    for (const [i, pt] of P.entries()) {
      const h = Math.max(0, pt.p.y - 0.4);
      _v.copy(vel).multiplyScalar(1 + h * 0.25 * spin);
      _v.y += 1.4 + (i === up ? 0.6 : 0);
      pt.o.copy(pt.p).addScaledVector(_v, -H);
    }
    this.active = true;
    this.time = 0;
    this.rest = 0;
    this.acc = 0;
    return true;
  }

  get hips() {
    return this.P[this.by.hips].p;
  }

  /** Yerde hareketsiz yatıyor mu (kalkılabilir) */
  get settled() {
    return this.active && (this.rest > 0.5 || this.time > 4);
  }

  update(dt) {
    if (!this.active) return;
    this.time += dt;
    this.acc = Math.min(this.acc + dt, 0.1);
    let moved = 0;
    while (this.acc >= H) {
      this.acc -= H;
      moved = Math.max(moved, this.#sub());
    }
    this.rest = moved < 0.004 ? this.rest + dt : 0;
    this.#pose();
  }

  #sub() {
    let maxd = 0;
    for (const pt of this.P) {
      const { p, o } = pt;
      const vx = (p.x - o.x) * 0.998, vy = (p.y - o.y) * 0.998, vz = (p.z - o.z) * 0.998;
      o.copy(p);
      p.x += vx; p.y += vy + G * H * H; p.z += vz;
      maxd = Math.max(maxd, Math.abs(vx) + Math.abs(vy) + Math.abs(vz));
    }
    for (let it = 0; it < 10; it++) {
      for (const [a, b, d, min] of this.C) {
        const pa = this.P[a].p, pb = this.P[b].p;
        _v.subVectors(pb, pa);
        const L = _v.length() || 1e-6;
        if (min && L >= d) continue;
        _v.multiplyScalar(((L - d) / L) * 0.5);
        pa.add(_v);
        pb.sub(_v);
      }
      for (const pt of this.P) {
        const { p, o, r } = pt;
        const gy = this.ground(p.x, p.z);
        if (p.y < gy + r) {
          p.y = gy + r;
          // Zemin sürtünmesi: yatay kayma sönümlenir
          o.x = p.x - (p.x - o.x) * 0.9;
          o.z = p.z - (p.z - o.z) * 0.9;
          if (o.y < p.y) o.y = p.y - (o.y - p.y) * 0; // sekme yok
        }
        if (p.y < gy + 1.6) {
          const c = this.collide(p.x, p.z, r, p.y - gy);
          if (c) { p.x = c.x; p.z = c.z; o.x = p.x - (p.x - o.x) * 0.3; o.z = p.z - (p.z - o.z) * 0.3; }
        }
      }
    }
    return maxd;
  }

  /** Kemik yönlerini parçacıklardan kur */
  #pose() {
    const armQ = this.arm.getWorldQuaternion(new THREE.Quaternion());
    const qOf = new Map();
    for (const c of this.chain) {
      const parentQ = c.b.parent?.isBone ? qOf.get(c.b.parent) : armQ;
      if (c.tail != null) {
        const dir = _w.subVectors(this.P[c.tail].p, this.P[c.head].p).normalize();
        const cur = _v.copy(Y).applyQuaternion(c.q);
        c.q.premultiply(_q.setFromUnitVectors(cur, dir));
        const tw = TWIST[c.k];
        if (tw && this.by[tw[0]] != null) {
          const lat = _w.subVectors(this.P[this.by[tw[1]]].p, this.P[this.by[tw[0]]].p);
          const yAx = _v.copy(Y).applyQuaternion(c.q);
          lat.addScaledVector(yAx, -lat.dot(yAx)).normalize();
          const xAx = X.clone().applyQuaternion(c.q);
          let ang = Math.acos(Math.max(-1, Math.min(1, xAx.dot(lat))));
          if (xAx.cross(lat).dot(yAx) < 0) ang = -ang;
          c.q.premultiply(_q.setFromAxisAngle(yAx, ang));
        }
        c.q.normalize();
      }
      qOf.set(c.b, c.q);
      c.b.quaternion.copy(_qi.copy(parentQ).invert().multiply(c.q));
      if (c.k === "hips") c.b.position.copy(this.arm.worldToLocal(_v.copy(this.P[c.head].p)));
    }
    this.arm.updateMatrixWorld(true);
  }

  /** Sürücüyü motora geri tak */
  stop() {
    if (!this.active) return;
    const { parent, p, q, s } = this.saved;
    parent.add(this.arm);
    this.arm.position.copy(p);
    this.arm.quaternion.copy(q);
    this.arm.scale.copy(s);
    this.bones.forEach((b, i) => { b.position.copy(this.boneSaved[i][0]); b.quaternion.copy(this.boneSaved[i][1]); });
    for (const m of this.meshes) m.frustumCulled = true;
    this.active = false;
  }
}
