// Adrian Padros, Ablası için canını bile verir.
// Akan trafik: araçlar şerit grafiğinde ilerler (city.json segs), kavşakta
// rastgele yön seçer. Takip: IDM (akıllı sürücü modeli); öndeki araç, kırmızı
// ışık ve yoldaki motor engel sayılır. Işıklar her kavşakta kolları sırayla
// yeşile alır: aynı anda tek kol geçtiği için kavşakta kesişme olmaz.
// Çizim: her araç türü ve malzemesi için tek InstancedMesh (az çizim çağrısı).
import * as THREE from "three";

const TYPES = [["sedan", 0.32], ["hatch", 0.25], ["suv", 0.18], ["taxi", 0.15], ["van", 0.1]];
const PAINTS = ["#e9e9e6", "#b9bcc0", "#151618", "#3b3f45", "#6e0f14", "#14284f", "#1f3b2c", "#c9b99a", "#8a8f96"];
const PAINT_OF = { taxi: ["#f2b705"], van: ["#e9e9e6", "#d8d2c2", "#b9bcc0"] };
const GREEN = 8, YELLOW = 2.5, ALLRED = 1.5, PHASE = GREEN + YELLOW + ALLRED;
const IDM = { a: 1.8, b: 3.0, s0: 2.2, T: 1.25 };
// Maganda: sert kalkış, yakın takip, sarıda geçer, hız sınırının üstünde
const IDM_M = { a: 3.0, b: 4.0, s0: 1.2, T: 0.6 };
const GLOW = ["#b026ff", "#00e5ff", "#39ff14", "#ff2bd6"];
const LOOK = 55;

function pick(rng, list) { return list[Math.floor(rng() * list.length)]; }
function mulberry(seed) {
  return () => {
    seed |= 0; seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const TAIL_ON = new THREE.Color(2.4, 0.1, 0.05), TAIL_OFF = new THREE.Color(0.8, 0.03, 0.02);

export class Traffic {
  constructor(data, carsGltf, scene, count, { shadows = true, camera = null, lodDist = 90, farDist = 900, aggressiveRatio = 0.2 } = {}) {
    this.camera = camera;
    this.lodDist = lodDist;
    this.farDist = farDist;
    this.shadows = shadows;
    this.aggressiveRatio = aggressiveRatio;
    this.segs = (data.segs || []).map((s) => {
      const cum = [0];
      for (let i = 1; i < s.pts.length; i++)
        cum.push(cum[i - 1] + Math.hypot(s.pts[i][0] - s.pts[i - 1][0], s.pts[i][1] - s.pts[i - 1][1]));
      return { ...s, cum, len: cum[cum.length - 1] };
    });
    this.nodes = data.nodes;
    this.t = 0;
    this.rng = mulberry(42);
    this.#buildMeshes(carsGltf, scene, count);
    this.events = [];
    // Maganda alt neonu: aracın altında yere düşen renkli ışık
    const gc = document.createElement("canvas");
    gc.width = gc.height = 64;
    const gg = gc.getContext("2d");
    const rg = gg.createRadialGradient(32, 32, 4, 32, 32, 32);
    rg.addColorStop(0, "rgba(255,255,255,1)");
    rg.addColorStop(1, "rgba(255,255,255,0)");
    gg.fillStyle = rg;
    gg.fillRect(0, 0, 64, 64);
    this.glow = new THREE.InstancedMesh(new THREE.PlaneGeometry(3.4, 6.2).rotateX(-Math.PI / 2),
      new THREE.MeshBasicMaterial({ map: new THREE.CanvasTexture(gc), transparent: true, opacity: 0.75,
        blending: THREE.AdditiveBlending, depthWrite: false, toneMapped: false }), Math.max(1, count));
    this.glow.count = 0;
    this.glow.frustumCulled = false;
    this.glow.renderOrder = 2;
    for (let i = 0; i < Math.max(1, count); i++) this.glow.setColorAt(i, new THREE.Color());
    scene.add(this.glow);
    this.#buildSignals(data.signals, scene);
    this.cars = [];
    this.spawnAll(count);
  }

  // ---------- Işıklar ----------
  /** 0 kırmızı, 1 sarı, 2 yeşil */
  light(nodeId, approach) {
    const n = this.nodes[nodeId];
    if (!n.lit) return 2;
    const k = n.approaches.length;
    const t = (this.t + n.offset) % (k * PHASE);
    const idx = Math.floor(t / PHASE), u = t - idx * PHASE;
    if (n.approaches[idx] !== approach) return 0;
    return u < GREEN ? 2 : u < GREEN + YELLOW ? 1 : 0;
  }

  #buildSignals(signals, scene) {
    this.signals = signals;
    const geo = new THREE.CircleGeometry(0.12, 14);
    const mat = new THREE.MeshBasicMaterial({ color: "#fff", toneMapped: true });
    this.lamps = new THREE.InstancedMesh(geo, mat, signals.length * 3);
    const m = new THREE.Matrix4(), q = new THREE.Quaternion(), e = new THREE.Euler();
    signals.forEach((s, i) => {
      q.setFromEuler(e.set(0, s.yaw, 0));
      for (let k = 0; k < 3; k++) {
        m.compose(new THREE.Vector3(s.p[0], s.p[1] + 0.32 - k * 0.32, s.p[2]), q, new THREE.Vector3(1, 1, 1));
        this.lamps.setMatrixAt(i * 3 + k, m);
        this.lamps.setColorAt(i * 3 + k, new THREE.Color(0.05, 0.05, 0.05));
      }
    });
    this.lamps.frustumCulled = false;
    scene.add(this.lamps);
    this.sigState = new Int8Array(signals.length).fill(-1);
    this.LAMP_ON = [new THREE.Color(2.2, 0.12, 0.06), new THREE.Color(2.2, 1.15, 0.1), new THREE.Color(0.12, 2.0, 0.65)];
    this.LAMP_OFF = [new THREE.Color(0.12, 0.02, 0.02), new THREE.Color(0.12, 0.08, 0.01), new THREE.Color(0.02, 0.1, 0.04)];
  }

  #updateSignals() {
    let dirty = false;
    this.signals.forEach((s, i) => {
      const st = this.light(s.node, s.approach);
      if (st === this.sigState[i]) return;
      this.sigState[i] = st;
      dirty = true;
      // üst kırmızı (0), orta sarı (1), alt yeşil (2)
      for (let k = 0; k < 3; k++) this.lamps.setColorAt(i * 3 + k, k === st ? this.LAMP_ON[k] : this.LAMP_OFF[k]);
    });
    if (dirty) this.lamps.instanceColor.needsUpdate = true;
  }

  // ---------- Araç ağları ----------
  #buildMeshes(gltf, scene, count) {
    this.kinds = {};
    for (const [name] of TYPES) {
      const root = gltf.scene.getObjectByName(`Car_${name}`);
      const lod = gltf.scene.getObjectByName(`CarLOD_${name}`);
      const ud = root.userData || {};
      this.kinds[name] = {
        hi: this.#buildSet(root, scene, count, this.shadows),
        lo: lod ? this.#buildSet(lod, scene, count, false) : null,
        n: 0, length: ud.length ?? 4.5, width: ud.width ?? 1.9,
      };
    }
  }

  #buildSet(root, scene, count, shadows) {
    root.updateMatrixWorld(true);
    const inv = new THREE.Matrix4().copy(root.matrixWorld).invert();
    const meshes = [];
    const head = new THREE.Color(1.5, 1.4, 1.2), sign = new THREE.Color(1.4, 1.1, 0.5), white = new THREE.Color(1, 1, 1);
    root.traverse((o) => {
      if (!o.isMesh) return;
      const g = o.geometry.clone().applyMatrix4(new THREE.Matrix4().multiplyMatrices(inv, o.matrixWorld));
      let material = o.material;
      let role = "plain";
      const mn = material.name || "";
      if (mn.startsWith("Car_Paint")) role = "paint";
      else if (mn.startsWith("Car_Head")) role = "head";
      else if (mn.startsWith("Car_Tail")) role = "tail";
      else if (mn.startsWith("Taxi_Sign")) role = "sign";
      if (role !== "plain" && role !== "paint") material = new THREE.MeshBasicMaterial({ color: "#fff" });
      const im = new THREE.InstancedMesh(g, material, Math.max(1, count));
      im.count = 0;
      im.castShadow = shadows && (role === "paint" || role === "plain");
      im.receiveShadow = role === "paint";
      im.frustumCulled = false;
      if (role !== "plain") {
        const c0 = role === "head" ? head : role === "sign" ? sign : white;
        for (let k = 0; k < Math.max(1, count); k++) im.setColorAt(k, c0);
      }
      scene.add(im);
      meshes.push({ im, role });
    });
    return meshes;
  }

  // ---------- Yerleştirme ----------
  spawnAll(count, avoid = null) {
    for (const k of Object.values(this.kinds)) k.n = 0;
    this.cars.length = 0;
    const lanes = this.segs.map((s, i) => i).filter((i) => this.segs[i].node !== undefined && this.segs[i].len > 20);
    let guard = 0;
    while (this.cars.length < count && guard++ < count * 40) {
      const si = pick(this.rng, lanes);
      const seg = this.segs[si];
      const s = 6 + this.rng() * (seg.len - 12);
      if (this.cars.some((c) => c.seg === si && Math.abs(c.s - s) < 14)) continue;
      const [x, z] = this.posAt(seg, s);
      if (avoid && Math.hypot(x - avoid[0], z - avoid[1]) < 35) continue;
      let r = this.rng(), type = TYPES[0][0];
      for (const [n, w] of TYPES) { if ((r -= w) <= 0) { type = n; break; } }
      const kind = this.kinds[type];
      const color = new THREE.Color(pick(this.rng, PAINT_OF[type] || PAINTS));
      const maganda = type !== "van" && this.rng() < this.aggressiveRatio;
      if (maganda) color.set(pick(this.rng, ["#0d0d0f", "#f2f2f2", "#b30000", "#101830"]));
      const car = { type, slot: kind.n++, seg: si, s, v: seg.speed * (0.5 + this.rng() * 0.4), next: -1,
        len: kind.length, width: kind.width, x, z, yaw: 0, brake: false, color,
        cautious: maganda ? 1.25 + this.rng() * 0.2 : 0.85 + this.rng() * 0.3,
        maganda, glow: new THREE.Color(pick(this.rng, GLOW)), hornCool: this.rng() * 4, blocked: 0 };
      car.next = this.chooseNext(si);
      this.cars.push(car);
    }
  }

  chooseNext(si) {
    const nx = this.segs[si].next;
    if (!nx.length) return -1;
    if (nx.length === 1) return nx[0];
    // Düz gitme biraz daha olası
    const weights = nx.map((id) => (this.segs[id].turn === 0 ? 2 : 1));
    let r = this.rng() * weights.reduce((a, b) => a + b, 0);
    for (let i = 0; i < nx.length; i++) if ((r -= weights[i]) <= 0) return nx[i];
    return nx[nx.length - 1];
  }

  posAt(seg, s) {
    const { pts, cum } = seg;
    let i = 1;
    while (i < cum.length - 1 && cum[i] < s) i++;
    const a = pts[i - 1], b = pts[i];
    const t = Math.min(1, Math.max(0, (s - cum[i - 1]) / (cum[i] - cum[i - 1] || 1)));
    return [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, b[0] - a[0], b[1] - a[1]];
  }

  // ---------- Benzetim ----------
  update(dt, bike, rideActive) {
    this.t += dt;
    this.events.length = 0;
    this.#updateSignals();
    const bySeg = new Map();
    for (const c of this.cars) {
      if (!bySeg.has(c.seg)) bySeg.set(c.seg, []);
      bySeg.get(c.seg).push(c);
    }
    const bx = bike.object.position.x, bz = bike.object.position.z;
    for (const c of this.cars) {
      const seg = this.segs[c.seg];
      // Önündeki en yakın engel (yol boyu mesafe) ve hızı
      let gap = Infinity, lv = 0, byBike = false;
      const consider = (list, offset) => {
        for (const o of list) {
          if (o === c) continue;
          const d = offset + o.s - c.s - (o.len + c.len) / 2;
          if (offset === 0 && o.s <= c.s) continue;
          if (d < gap) { gap = d; lv = o.v; }
        }
      };
      consider(bySeg.get(c.seg) || [], 0);
      let rest = seg.len - c.s;
      if (c.next >= 0) {
        consider(bySeg.get(c.next) || [], seg.len);
        const n2 = this.segs[c.next].next;
        if (n2.length === 1) consider(bySeg.get(n2[0]) || [], seg.len + this.segs[c.next].len);
      }
      // Kırmızı ışık: kavşağa varan şeritte dur çizgisi (maganda sarıda durmaz)
      let st = 2;
      if (seg.node !== undefined) {
        st = this.light(seg.node, seg.approach);
        const toLine = rest - c.len / 2 - 0.3;
        // maganda sarıda gaza basar ama yalnız hızlıysa ve çizgiye yakınsa (kavşağı boşaltabilecekse)
        const rush = c.maganda && c.v > 8 && toLine < c.v * 1.2;
        if (st === 0 || (st === 1 && !rush && c.v * c.v / (2 * 3.5) < toLine + 1)) {
          if (toLine < gap) { gap = Math.max(0.01, toLine); lv = 0; }
        }
      }
      // Motor yoldaysa (oyun sırasında) yol boyu engel
      if (rideActive && Math.abs(bx - c.x) < LOOK && Math.abs(bz - c.z) < LOOK) {
        // Doğrudan önünde mi (aracın ekseni boyunca) ya da önündeki yolun üstünde mi
        const fx = -Math.sin(c.yaw), fz = -Math.cos(c.yaw);
        const dx = bx - c.x, dz = bz - c.z;
        const along = dx * fx + dz * fz, lat = Math.abs(dx * fz - dz * fx);
        let d = along > 0 && along < 45 && lat < 1.9 ? Math.max(0.01, along - c.len / 2 - 1.2) : Infinity;
        d = Math.min(d, this.#bikeOnPath(c, bx, bz));
        if (d < gap) {
          gap = d;
          lv = Math.max(0, bike.speed * Math.cos(bike.yaw - c.yaw));
          byBike = d < 14;
        }
      }
      // İstenen hız: şerit sınırı; dönüşe yaklaşırken bağlantının sınırı
      let v0 = seg.speed * c.cautious;
      if (c.next >= 0) {
        const vn = this.segs[c.next].speed * c.cautious;
        v0 = Math.min(v0, Math.sqrt(vn * vn + 2 * 2.2 * Math.max(0, rest - 2)));
      }
      const P = c.maganda ? IDM_M : IDM;
      const sStar = P.s0 + Math.max(0, c.v * P.T + (c.v * (c.v - lv)) / (2 * Math.sqrt(P.a * P.b)));
      let acc = P.a * (1 - (c.v / Math.max(v0, 0.1)) ** 4 - (gap < 200 ? (sStar / Math.max(gap, 0.1)) ** 2 : 0));
      acc = Math.max(-9, Math.min(P.a, acc));
      // Korna: motor önünü kesiyorsa sabırsızlanır; maganda yeşilde de çalar
      c.hornCool -= dt;
      c.blocked = byBike && c.v < 3 ? c.blocked + dt : 0;
      if (c.hornCool <= 0 && (c.blocked > (c.maganda ? 0.7 : 2.2) ||
          (c.maganda && st === 2 && c.v < 1 && Math.random() < dt * 0.5))) {
        this.events.push({ x: c.x, z: c.z, maganda: c.maganda });
        c.hornCool = c.maganda ? 2.5 : 5;
      }
      c.brake = acc < -0.6 || c.v < 0.3;
      c.v = Math.max(0, c.v + acc * dt);
      c.s += c.v * dt;
      while (c.s > this.segs[c.seg].len) {
        if (c.next < 0) { c.s = this.segs[c.seg].len; c.v = 0; break; }
        c.s -= this.segs[c.seg].len;
        c.seg = c.next;
        c.next = this.chooseNext(c.seg);
      }
      const [x, z, tx, tz] = this.posAt(this.segs[c.seg], c.s);
      c.x = x; c.z = z;
      const yaw = Math.atan2(-tx, -tz);
      let d = yaw - c.yaw;
      d = Math.atan2(Math.sin(d), Math.cos(d));
      c.yaw += d * Math.min(1, dt * 10);
    }
    this.#draw();
  }

  /** Motor aracın önündeki yolun üstündeyse yol boyu uzaklık. */
  #bikeOnPath(c, bx, bz) {
    let seg = this.segs[c.seg], s = c.s, off = 0, next = c.next;
    for (let d = 1; d < 40; d += 1.5) {
      let ss = s + d - off;
      if (ss > seg.len) {
        if (next < 0) break;
        off += seg.len - s;
        s = 0;
        seg = this.segs[next];
        next = seg.next.length === 1 ? seg.next[0] : -1;
        ss = d - off;
        if (ss > seg.len) break;
      }
      const [x, z] = this.posAt(seg, ss);
      if ((x - bx) ** 2 + (z - bz) ** 2 < 1.9 * 1.9) return Math.max(0.01, d - c.len / 2 - 1.2);
    }
    return Infinity;
  }

  /** Örnekleri yeniden diz: görüş dışı ve çok uzak araçlar çizilmez, uzaktakiler LOD. */
  #draw() {
    const m = this.#m, q = this.#q, p = this.#p, one = this.#one, up = this.#up;
    const cam = this.camera;
    if (cam) this.#frustum.setFromProjectionMatrix(m.multiplyMatrices(cam.projectionMatrix, cam.matrixWorldInverse));
    const lod2 = this.lodDist ** 2, far2 = this.farDist ** 2;
    for (const k of Object.values(this.kinds)) { k.nHi = 0; k.nLo = 0; }
    let ng = 0;
    for (const c of this.cars) {
      const k = this.kinds[c.type];
      let set = k.hi, idx;
      if (cam) {
        const d2 = (c.x - cam.position.x) ** 2 + (c.z - cam.position.z) ** 2;
        if (d2 > far2) continue;
        this.#sphere.center.set(c.x, 0.8, c.z);
        if (d2 > 36 && !this.#frustum.intersectsSphere(this.#sphere)) continue;
        if (d2 > lod2 && k.lo) set = k.lo;
      }
      idx = set === k.hi ? k.nHi++ : k.nLo++;
      q.setFromAxisAngle(up, c.yaw);
      p.set(c.x, 0, c.z);
      if (c.maganda) {
        m.compose(p.set(c.x, 0.04, c.z), q, one);
        this.glow.setMatrixAt(ng, m);
        this.glow.setColorAt(ng++, c.glow);
        p.set(c.x, 0, c.z);
      }
      m.compose(p, q, one);
      for (const mm of set) {
        mm.im.setMatrixAt(idx, m);
        if (mm.role === "paint") mm.im.setColorAt(idx, c.color);
        else if (mm.role === "tail") mm.im.setColorAt(idx, c.brake ? TAIL_ON : TAIL_OFF);
      }
    }
    this.glow.count = ng;
    this.glow.instanceMatrix.needsUpdate = true;
    this.glow.instanceColor.needsUpdate = true;
    for (const k of Object.values(this.kinds)) {
      for (const [set, n] of [[k.hi, k.nHi], [k.lo, k.nLo]]) {
        if (!set) continue;
        for (const mm of set) {
          mm.im.count = n;
          mm.im.instanceMatrix.needsUpdate = true;
          if (mm.im.instanceColor && (mm.role === "paint" || mm.role === "tail")) mm.im.instanceColor.needsUpdate = true;
        }
      }
    }
  }
  #m = new THREE.Matrix4();
  #q = new THREE.Quaternion();
  #p = new THREE.Vector3();
  #one = new THREE.Vector3(1, 1, 1);
  #up = new THREE.Vector3(0, 1, 0);
  #frustum = new THREE.Frustum();
  #sphere = new THREE.Sphere(new THREE.Vector3(), 3.2);

  // ---------- Motorla etkileşim ----------
  /** Motorun (x, z) önünde, yönü boyunca en yakın araca uzaklık (otopilot). */
  obstacleAhead(x, z, yaw, range = 60) {
    const fx = -Math.sin(yaw), fz = -Math.cos(yaw);
    let best = Infinity, v = 0;
    for (const c of this.cars) {
      const dx = c.x - x, dz = c.z - z;
      const along = dx * fx + dz * fz;
      if (along < 0 || along > range) continue;
      const lat = Math.abs(dx * fz - dz * fx);
      if (lat < 1.7 && along - c.len / 2 < best) { best = along - c.len / 2; v = c.v; }
    }
    return { dist: best, speed: v };
  }

  /**
   * Motorun gittiği yönde, aynı doğrultudaki bir kavşak şeridinin dur
   * çizgisi kırmızı/sarı ise oraya uzaklık (otopilot ışığa uyar).
   */
  stopAhead(x, z, yaw, range = 90) {
    const fx = -Math.sin(yaw), fz = -Math.cos(yaw);
    let best = Infinity;
    for (const s of this.segs) {
      if (s.node === undefined) continue;
      const a = s.pts[s.pts.length - 2], e = s.pts[s.pts.length - 1];
      const tl = Math.hypot(e[0] - a[0], e[1] - a[1]) || 1;
      const lx = (e[0] - a[0]) / tl, lz = (e[1] - a[1]) / tl; // şerit yönü
      if (lx * fx + lz * fz < 0.8) continue;
      // Uzaklıklar şeridin doğrultusunda: motorun yalpası sonucu bozmasın
      const dx = e[0] - x, dz = e[1] - z;
      const along = dx * lx + dz * lz;
      if (along < 1 || along > range || along > best) continue;
      if (Math.abs(dx * lz - dz * lx) > 2.6) continue;
      const st = this.light(s.node, s.approach);
      if (st === 2) continue;
      best = along;
    }
    return best;
  }

  /** Motor bir araca girdiyse dışarı it; dönüş: {x, z, nx, nz, carSpeed} ya da null. */
  collide(x, z, r = 0.4) {
    for (const c of this.cars) {
      const dx = x - c.x, dz = z - c.z;
      if (dx * dx + dz * dz > 16) continue;
      const fx = -Math.sin(c.yaw), fz = -Math.cos(c.yaw); // aracın ileri yönü
      const lz = dx * fx + dz * fz; // ileri
      const lx = dx * -fz + dz * fx; // sağ
      const hl = c.len / 2 + r, hw = c.width / 2 + r;
      if (Math.abs(lz) > hl || Math.abs(lx) > hw) continue;
      const pl = hl - Math.abs(lz), pw = hw - Math.abs(lx);
      let nx, nz;
      if (pw < pl) {
        const s = Math.sign(lx) || 1;
        nx = -fz * s; nz = fx * s;
        x += nx * pw; z += nz * pw;
      } else {
        const s = Math.sign(lz) || 1;
        nx = fx * s; nz = fz * s;
        x += nx * pl; z += nz * pl;
      }
      return { x, z, nx, nz, car: [fx * c.v, fz * c.v] };
    }
    return null;
  }
}
