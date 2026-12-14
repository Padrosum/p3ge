// Motorun kirlenmesi ve yıkanması. Her köşe noktasında üç değer (aDirt):
//   x kir (0 temiz .. 1 çamur), y köpük, z ıslaklık.
// Gölgelendirici kiri gürültüyle lekeli çamur rengine, köpüğü beyaz kabarcığa
// çevirir; kir pürüzlülüğü artırır ve cilayı (clearcoat) söndürür, ıslaklık
// parlatır. Sürüşte kir hızla birikir: alçak parçalar (tekerlek, egzoz, alt
// gövde) ve arka taraf daha çok. Yıkamada köpük sıkılan yer, su ile
// durulanınca temizlenir (köpüksüz su az temizler).
import * as THREE from "three";

const SKIP = /^(Rider|Lamp|Screen|Dash|Vent)/;
const MUD = "vec3(0.20, 0.15, 0.10)";

function patchMaterial(m) {
  if (m.userData.dirtPatched) return;
  m.userData.dirtPatched = true;
  m.onBeforeCompile = (sh) => {
    sh.vertexShader = sh.vertexShader
      .replace("#include <common>", "#include <common>\nattribute vec3 aDirt;\nvarying vec3 vDirt;\nvarying vec3 vObj;")
      .replace("#include <begin_vertex>", "#include <begin_vertex>\nvDirt = aDirt;\nvObj = position;");
    sh.fragmentShader = sh.fragmentShader
      .replace("#include <common>", `#include <common>
varying vec3 vDirt;
varying vec3 vObj;
float dHash(vec3 p) { p = fract(p * 0.3183099 + 0.1); p *= 17.0; return fract(p.x * p.y * p.z * (p.x + p.y + p.z)); }
float dNoise(vec3 x) {
  vec3 i = floor(x), f = fract(x); f = f * f * (3.0 - 2.0 * f);
  return mix(mix(mix(dHash(i), dHash(i + vec3(1,0,0)), f.x), mix(dHash(i + vec3(0,1,0)), dHash(i + vec3(1,1,0)), f.x), f.y),
             mix(mix(dHash(i + vec3(0,0,1)), dHash(i + vec3(1,0,1)), f.x), mix(dHash(i + vec3(0,1,1)), dHash(i + vec3(1,1,1)), f.x), f.y), f.z);
}`)
      .replace("#include <color_fragment>", `#include <color_fragment>
float dn = dNoise(vObj * 9.0) * 0.6 + dNoise(vObj * 31.0) * 0.4;
float mud = smoothstep(0.18, 0.62, vDirt.x * 1.35 - dn * 0.45);
diffuseColor.rgb = mix(diffuseColor.rgb, ${MUD} * (0.75 + 0.5 * dn), mud * 0.88);
float fn = dNoise(vObj * 24.0);
float foam = smoothstep(0.08, 0.45, vDirt.y - fn * 0.25);
diffuseColor.rgb = mix(diffuseColor.rgb, vec3(0.93, 0.95, 0.97) * (0.85 + 0.15 * fn), foam);
float wet = vDirt.z;`)
      .replace("#include <roughnessmap_fragment>", `#include <roughnessmap_fragment>
roughnessFactor = mix(roughnessFactor, 0.97, max(mud, foam * 0.8));
roughnessFactor *= 1.0 - 0.55 * wet * (1.0 - foam);`)
      .replace("#include <metalnessmap_fragment>", `#include <metalnessmap_fragment>
metalnessFactor *= 1.0 - max(mud, foam);`)
      .replace("#include <lights_physical_fragment>", `#include <lights_physical_fragment>
#ifdef USE_CLEARCOAT
material.clearcoat *= 1.0 - max(mud, foam);
#endif`);
  };
  m.needsUpdate = true;
}

export class Dirt {
  constructor(bike) {
    this.bike = bike;
    this.parts = [];
    const model = bike.model;
    model.updateMatrixWorld(true);
    const inv = new THREE.Matrix4().copy(model.matrixWorld).invert();
    const v = new THREE.Vector3();
    model.traverse((o) => {
      if (!o.isMesh || o.isSkinnedMesh) return;
      const mats = Array.isArray(o.material) ? o.material : [o.material];
      if (mats.every((m) => SKIP.test(m.name || "") || m.transparent)) return;
      mats.forEach((m) => { if (!SKIP.test(m.name || "") && !m.transparent) patchMaterial(m); });
      const g = o.geometry;
      const pos = g.attributes.position;
      let attr = g.getAttribute("aDirt");
      if (!attr) {
        attr = new THREE.BufferAttribute(new Float32Array(pos.count * 3), 3);
        attr.setUsage(THREE.DynamicDrawUsage);
        g.setAttribute("aDirt", attr);
      }
      // Birikme ağırlığı: modelde alçak ve arkada olan nokta daha çok kirlenir
      const M = new THREE.Matrix4().multiplyMatrices(inv, o.matrixWorld);
      const w = new Float32Array(pos.count);
      const tire = (mats[0].name || "") === "Rubber";
      for (let i = 0; i < pos.count; i++) {
        v.fromBufferAttribute(pos, i).applyMatrix4(M);
        const low = Math.max(0, Math.min(1, 1 - v.y / 1.0));
        const rear = Math.max(0, Math.min(1, 0.5 + v.z * 0.4)); // three: +Z geri
        w[i] = (0.15 + 0.85 * low * low) * (0.7 + 0.6 * rear) * (tire ? 1.6 : 1);
      }
      this.parts.push({ mesh: o, attr, w, pos });
    });
    this.timer = 0;
    this.level = 0;
    this.recompute();
  }

  /** Sürüş: hız ve yol mesafesiyle kir birikir (saniyede bir GPU'ya yazılır). */
  ride(dt, speed) {
    this.timer += dt;
    this.acc = (this.acc || 0) + dt * Math.min(1, speed / 14) * 0.006 + dt * 0.0004;
    if (this.timer < 1) return;
    this.timer = 0;
    const k = this.acc;
    this.acc = 0;
    if (k <= 0) return;
    for (const p of this.parts) {
      const a = p.attr.array;
      for (let i = 0; i < p.w.length; i++) {
        const j = i * 3;
        a[j] = Math.min(1, a[j] + k * p.w[i]);
        a[j + 2] *= 0.6; // kuruma
      }
      p.attr.needsUpdate = true;
    }
    this.recompute();
  }

  /** Yıkamada ıslaklığın kuruması (yavaş). */
  dry(dt) {
    this.dryT = (this.dryT || 0) + dt;
    if (this.dryT < 0.5) return;
    for (const p of this.parts) {
      const a = p.attr.array;
      for (let i = 2; i < a.length; i += 3) a[i] = Math.max(0, a[i] - this.dryT * 0.02);
      p.attr.needsUpdate = true;
    }
    this.dryT = 0;
  }

  /**
   * Dünyadaki bir noktaya araç uygula. tool: "foam" | "water".
   * Etki yarıçapı r (m), yoğunluk dt ile ölçekli.
   */
  apply(worldPoint, tool, dt, r = 0.24) {
    const lp = new THREE.Vector3(), inv = new THREE.Matrix4(), q = new THREE.Vector3();
    let touched = false;
    for (const p of this.parts) {
      inv.copy(p.mesh.matrixWorld).invert();
      lp.copy(worldPoint).applyMatrix4(inv);
      const bs = p.mesh.geometry.boundingSphere || (p.mesh.geometry.computeBoundingSphere(), p.mesh.geometry.boundingSphere);
      if (bs.center.distanceTo(lp) > bs.radius + r) continue;
      const a = p.attr.array, pa = p.pos.array, r2 = r * r;
      for (let i = 0, n = p.w.length; i < n; i++) {
        const dx = pa[i * 3] - lp.x, dy = pa[i * 3 + 1] - lp.y, dz = pa[i * 3 + 2] - lp.z;
        const d2 = dx * dx + dy * dy + dz * dz;
        if (d2 > r2) continue;
        const f = 1 - d2 / r2;
        const j = i * 3;
        if (tool === "foam") {
          a[j + 1] = Math.min(1, a[j + 1] + 3.0 * dt * f);
        } else {
          const foam = a[j + 1];
          a[j] = Math.max(0, a[j] - dt * f * (0.4 + 4.0 * foam));
          a[j + 1] = Math.max(0, foam - 1.7 * dt * f);
          a[j + 2] = 1;
        }
        touched = true;
      }
      if (touched) p.attr.needsUpdate = true;
    }
    q.set(0, 0, 0);
    return touched;
  }

  /** Ortalama kir ve köpük (gösterge için). */
  recompute() {
    let s = 0, f = 0, n = 0, clean = 0;
    for (const p of this.parts) {
      const a = p.attr.array;
      for (let i = 0; i < a.length; i += 3) {
        s += a[i]; f += a[i + 1]; n++;
        if (a[i] < 0.2 && a[i + 1] < 0.15) clean++;
      }
    }
    this.level = n ? s / n : 0;
    this.foam = n ? f / n : 0;
    this.clean = n ? clean / n : 1; // temiz nokta oranı
    return this.level;
  }

  /** Görsel kir oranı (gölgelendiricideki eşiklere yakın, 0..1). */
  get visible() { return Math.min(1, Math.max(0, (this.level * 1.35 - 0.1) / 0.6)); }

  meshes() { return this.parts.map((p) => p.mesh); }
}
