// Kan: damla parçacıkları, yere düşen lekeler ve cesedin altında büyüyen
// kan gölü. Hepsi havuzlu InstancedMesh (üç çizim çağrısı).
import * as THREE from "three";

const _m = new THREE.Matrix4(), _q = new THREE.Quaternion(), _s = new THREE.Vector3(), _p = new THREE.Vector3();
const UP = new THREE.Vector3(0, 1, 0);

class Pool {
  constructor(scene, geo, material, max) {
    this.im = new THREE.InstancedMesh(geo, material, max);
    this.im.count = 0;
    this.im.frustumCulled = false;
    this.max = max;
    this.items = [];
    this.next = 0;
    scene.add(this.im);
  }
  add(item) {
    if (this.items.length < this.max) this.items.push(item);
    else { this.items[this.next] = item; this.next = (this.next + 1) % this.max; }
    return item;
  }
}

export class Blood {
  constructor(scene, groundAt, { mobile = false } = {}) {
    this.groundAt = groundAt;
    this.drops = new Pool(scene, new THREE.BoxGeometry(1, 1, 1), new THREE.MeshStandardMaterial({ color: "#7a0a0a", roughness: 0.4 }), mobile ? 200 : 360);
    const decal = (color, opacity) => new THREE.MeshBasicMaterial({ color, transparent: true, opacity, depthWrite: false,
      polygonOffset: true, polygonOffsetFactor: -2, polygonOffsetUnits: -2 });
    this.splats = new Pool(scene, new THREE.CircleGeometry(0.5, 10).rotateX(-Math.PI / 2), decal("#4a0606", 0.88), mobile ? 80 : 140);
    this.pools = new Pool(scene, new THREE.CircleGeometry(0.5, 20).rotateX(-Math.PI / 2), decal("#3d0404", 0.92), 40);
  }

  /** Fışkırma: dir birim yön, power 1 ≈ orta darbe */
  burst(x, y, z, dir, n = 14, power = 1) {
    for (let i = 0; i < n; i++) {
      const s = 2 + Math.random() * 3.5 * power;
      this.drops.add({
        x, y, z,
        vx: dir.x * s * 0.6 + (Math.random() - 0.5) * 2.2,
        vy: dir.y * s * 0.5 + Math.random() * 2.4,
        vz: dir.z * s * 0.6 + (Math.random() - 0.5) * 2.2,
        size: 0.025 + Math.random() * 0.04, life: 1.4, splat: Math.random() < 0.4,
      });
    }
  }

  splat(x, z, size) {
    this.splats.add({ x, y: this.groundAt(x, z) + 0.012, z, size, rot: Math.random() * 6 });
  }

  /** Gövde (Body) durunca altında yavaşça büyüyen kan gölü */
  pool(body) {
    return this.pools.add({ body, size: 0.1, max: 0.9 + Math.random() * 0.5, y: null });
  }

  /** Gövde silinince kan gölü yerinde kalır: bağlantıyı kopar */
  forget(body) {
    for (const p of this.pools.items) if (p.body === body) { p.body = null; if (p.y === null) p.dead = true; }
  }

  clear() {
    for (const p of [this.drops, this.splats, this.pools]) {
      p.items.length = 0;
      p.next = 0;
      p.im.count = 0;
    }
  }

  update(dt) {
    const out = [];
    for (const p of this.drops.items) {
      p.life -= dt;
      if (p.life <= 0) continue;
      p.vy -= 9.8 * dt;
      p.x += p.vx * dt; p.y += p.vy * dt; p.z += p.vz * dt;
      if (p.y < this.groundAt(p.x, p.z) + 0.01) {
        if (p.splat) this.splat(p.x, p.z, 0.12 + Math.random() * 0.22);
        continue;
      }
      out.push(p);
    }
    const D = this.drops;
    D.items = out;
    D.next = 0;
    out.forEach((p, i) => {
      const s = p.size * Math.min(1, p.life * 3);
      D.im.setMatrixAt(i, _m.makeScale(s, s, s).setPosition(p.x, p.y, p.z));
    });
    D.im.count = out.length;
    D.im.instanceMatrix.needsUpdate = true;

    const S = this.splats;
    S.items.forEach((p, i) => {
      _q.setFromAxisAngle(UP, p.rot);
      _s.set(p.size, 1, p.size);
      S.im.setMatrixAt(i, _m.compose(_p.set(p.x, p.y, p.z), _q, _s));
    });
    S.im.count = S.items.length;
    S.im.instanceMatrix.needsUpdate = true;

    const P = this.pools;
    P.items = P.items.filter((p) => !p.dead);
    let k = 0;
    for (const p of P.items) {
      if (p.y === null) {
        if (!p.body || !p.body.sleeping) continue;
        const pel = p.body.joint(2);
        p.x = pel.x; p.z = pel.z;
        p.y = this.groundAt(p.x, p.z) + 0.014;
      }
      if (p.body) p.size = Math.min(p.max, p.size + 0.004);
      _s.set(p.size * 2, 1, p.size * 1.6);
      P.im.setMatrixAt(k++, _m.compose(_p.set(p.x, p.y, p.z), _q.identity(), _s));
    }
    P.im.count = k;
    P.im.instanceMatrix.needsUpdate = true;
  }
}
