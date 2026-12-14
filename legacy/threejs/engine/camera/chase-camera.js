// Takip ve serbest bakış kamerası.
// - "chase": aracı arkadan izler; hızla uzaklaşır ve görüş açısı açılır,
//   ön kaldırmada (wheelie) hafif yana kayar, binalara ve zemine girmez.
// - Serbest bakış: fare/dokunma sürüklemesiyle çevreye bakar, tekerlek veya
//   iki parmakla yakınlaşır, hareket hâlindeyken yavaşça arkaya döner.
// - "orbit": vitrin/garaj dönüş kamerası.
// - "target": düşen sürücü (ragdoll) veya sabit bir hedef çevresinde yavaş dönüş.
import * as THREE from "three";
import { pt, view } from "../platform/orient.js";

const clamp = (x, [a, b]) => Math.max(a, Math.min(b, x));
const FC_PITCH = [-0.28, 0.95];
const FC_ZOOM = [0.55, 2.2];

export class ChaseCamera {
  constructor(camera, canvas, {
    mobile = false,
    groundAt = () => 0,
    clampRay = null,
    fov = 62,
    portraitFov = 80,
  } = {}) {
    this.camera = camera;
    this.canvas = canvas;
    this.mobile = mobile;
    this.groundAt = groundAt;
    this.clampRay = clampRay;
    this.fov = fov;
    this.portraitFov = portraitFov;

    this.pos = new THREE.Vector3();
    this.look = new THREE.Vector3();
    this.yaw = 0;
    this.orbit = 0.6;
    this.shake = 0;
    this.kickAmount = 0;
    this.wheelieCam = 0;

    this.free = { yaw: 0, pitch: 0, zoom: 1, idle: 99, ptrs: new Map(), pinch: 0, tapEnd: 0, down: null };
    this._tmp = new THREE.Vector3();
    this._tmp2 = new THREE.Vector3();
    this.enabled = true;
    this.mode = "chase"; // "chase" | "orbit" | "target"

    if (canvas) this.#bindEvents(canvas);
  }

  get baseFov() {
    return view.w < view.h ? this.portraitFov : this.fov;
  }

  kick(amount) {
    this.kickAmount = Math.max(this.kickAmount, amount);
  }

  resetFree(zoom = false) {
    this.free.yaw = 0;
    this.free.pitch = 0;
    if (zoom) this.free.zoom = 1;
  }

  #bindEvents(canvas) {
    const fc = this.free;
    const pinchDist = () => {
      const [a, b] = [...fc.ptrs.values()];
      return Math.hypot(a.x - b.x, a.y - b.y);
    };
    canvas.addEventListener("pointerdown", (e) => {
      if (!this.enabled) return;
      if (e.pointerType === "mouse" && e.button !== 0) return;
      const now = performance.now();
      if (fc.ptrs.size === 0 && e.pointerType !== "mouse" && now - fc.tapEnd < 300) this.resetFree(true);
      if (fc.ptrs.size === 0) fc.down = { t: now, ...pt(e) };
      else fc.down = null;
      fc.ptrs.set(e.pointerId, pt(e));
      try { canvas.setPointerCapture(e.pointerId); } catch {}
      if (fc.ptrs.size === 2) fc.pinch = pinchDist();
      fc.idle = 0;
    });
    canvas.addEventListener("pointermove", (e) => {
      const prev = fc.ptrs.get(e.pointerId);
      if (!prev) return;
      const cur = pt(e);
      fc.ptrs.set(e.pointerId, cur);
      fc.idle = 0;
      if (fc.ptrs.size === 1) {
        if (this.mode === "orbit") {
          this.orbit -= (cur.x - prev.x) * 0.008;
        } else {
          const k = 2.6 / Math.min(view.w, view.h);
          fc.yaw -= (cur.x - prev.x) * k;
          fc.yaw = Math.atan2(Math.sin(fc.yaw), Math.cos(fc.yaw));
          fc.pitch = clamp(fc.pitch + (cur.y - prev.y) * k * 0.8, FC_PITCH);
        }
      } else if (fc.ptrs.size === 2) {
        const d = pinchDist();
        if (fc.pinch > 0 && d > 0) fc.zoom = clamp(fc.zoom * (fc.pinch / d), FC_ZOOM);
        fc.pinch = d;
      }
    });
    const end = (e) => {
      if (!fc.ptrs.has(e.pointerId)) return;
      const d = fc.down, q = pt(e);
      fc.tapEnd = d && fc.ptrs.size === 1 && performance.now() - d.t < 250 && Math.hypot(q.x - d.x, q.y - d.y) < 12
        ? performance.now() : 0;
      fc.ptrs.delete(e.pointerId);
      fc.pinch = fc.ptrs.size === 2 ? pinchDist() : 0;
    };
    canvas.addEventListener("pointerup", end);
    canvas.addEventListener("pointercancel", end);
    canvas.addEventListener("dblclick", () => { if (this.enabled) this.resetFree(true); });
    canvas.addEventListener("wheel", (e) => {
      if (!this.enabled) return;
      e.preventDefault();
      fc.zoom = clamp(fc.zoom * Math.exp(e.deltaY * 0.0012), FC_ZOOM);
      fc.idle = 0;
    }, { passive: false });
  }

  /**
   * Kamerayı bir araç (Vehicle) veya hedef nokta ({ x, y, z }) için günceller.
   */
  update(dt, target, snap = false) {
    const cam = this.camera;
    const tmp = this._tmp;
    const tmp2 = this._tmp2;
    const fc = this.free;

    if (this.mode === "target") {
      this.yaw += dt * 0.25;
      const hg = this.groundAt(target.x, target.z);
      tmp.set(target.x + Math.sin(this.yaw) * 5.5, Math.max(hg + 1.4, target.y + 2.2), target.z + Math.cos(this.yaw) * 5.5);
      if (this.clampRay) {
        const kc = this.clampRay(target.x, target.z, tmp.x, tmp.z, tmp.y);
        if (kc < 1) { tmp.x = target.x + (tmp.x - target.x) * kc; tmp.z = target.z + (tmp.z - target.z) * kc; }
      }
      this.pos.lerp(tmp, snap ? 1 : 1 - Math.exp(-dt * 3));
      this.look.lerp(tmp.set(target.x, target.y + 0.2, target.z), snap ? 1 : 1 - Math.exp(-dt * 6));
      this.kickAmount *= Math.exp(-dt * 6);
      cam.position.copy(this.pos);
      cam.position.y += Math.sin((this.shake += dt * 30) * 1.3) * this.kickAmount * 0.08;
      cam.lookAt(this.look);
      cam.fov += (this.baseFov - cam.fov) * Math.min(1, dt * 3);
      cam.updateProjectionMatrix();
      return;
    }

    const p = target.object ? target.object.position : target;
    const yaw = target.yaw ?? 0;
    const speed = target.speed ?? 0;
    const pitch = target.pitch ?? 0;
    const car = !!target.car;
    const gy = this.groundAt(p.x, p.z);

    if (this.mode === "orbit") {
      this.orbit += dt * (fc.ptrs.size ? 0 : 0.18);
      const r = (this.mobile ? 3.9 : 4.4) * (car ? 1.75 : 1) * fc.zoom;
      tmp.set(p.x + Math.sin(this.orbit + yaw) * r, gy + 1.25 + (car ? 0.6 : 0), p.z + Math.cos(this.orbit + yaw) * r);
      this.pos.lerp(tmp, snap ? 1 : 1 - Math.exp(-dt * 4));
      cam.position.copy(this.pos);
      const right = tmp2.subVectors(p, this.pos).setY(0).normalize().cross(THREE.Object3D.DEFAULT_UP);
      cam.lookAt(tmp.set(p.x, gy + 0.75, p.z).addScaledVector(right, -0.4));
      cam.fov = this.baseFov - 8;
      cam.updateProjectionMatrix();
      return;
    }

    // "chase"
    let d = yaw - this.yaw;
    d = Math.atan2(Math.sin(d), Math.cos(d));
    this.yaw = snap ? yaw : this.yaw + d * (1 - Math.exp(-dt * 5.5));
    const s01 = Math.min(1, speed / 45);

    fc.idle += dt;
    if (fc.ptrs.size === 0 && fc.idle > 2.5 && speed > 2) {
      const k = 1 - Math.exp(-dt * 1.8);
      fc.yaw -= fc.yaw * k;
      fc.pitch -= fc.pitch * k;
    }
    const fcw = Math.min(1, (Math.abs(fc.yaw) + Math.abs(fc.pitch)) * 2.5);
    const oy = this.yaw + fc.yaw;
    const ofx = -Math.sin(oy), ofz = -Math.cos(oy);
    const cpi = Math.cos(fc.pitch), spi = Math.sin(fc.pitch);
    const back = (4.6 + s01 * 1.6) * fc.zoom * (car ? 1.55 : 1);
    const lift = pitch * 0.9;
    this.wheelieCam += ((pitch > 0.08 ? 1 : 0) - this.wheelieCam) * (snap ? 1 : 1 - Math.exp(-dt * 2.5));
    const side = this.wheelieCam * 1.6;
    const hb = back * cpi * (1 - this.wheelieCam * 0.2);
    const cx = p.x - ofx * hb - ofz * side;
    const cz = p.z - ofz * hb + ofx * side;
    const cgc = this.groundAt(cx, cz);
    const cg = Math.max(gy, cgc);
    tmp.set(cx, Math.max(cg + 1.7 + (car ? 0.7 : 0) + s01 * 0.35 - this.wheelieCam * 0.55 + spi * back, cgc + 0.45), cz);
    if (this.clampRay) {
      const kc = this.clampRay(p.x, p.z, tmp.x, tmp.z, tmp.y);
      if (kc < 1) { tmp.x = p.x + (tmp.x - p.x) * kc; tmp.z = p.z + (tmp.z - p.z) * kc; }
    }
    this.pos.lerp(tmp, snap ? 1 : 1 - Math.exp(-dt * (fc.ptrs.size ? 14 : 8)));

    const ahead = (2.6 + s01 * 2) * (1 - fcw * 0.85);
    tmp2.set(p.x + ofx * ahead, gy + 1.05 + (car ? 0.3 : 0) + lift * 0.5, p.z + ofz * ahead);
    this.look.lerp(tmp2, snap ? 1 : 1 - Math.exp(-dt * 12));

    this.kickAmount *= Math.exp(-dt * 8);
    cam.position.copy(this.pos);
    cam.position.y += Math.sin((this.shake += dt * 38) * 1.3) * this.kickAmount * 0.08;
    cam.lookAt(this.look);
    const targetFov = this.baseFov + s01 * 13;
    cam.fov += (targetFov - cam.fov) * (snap ? 1 : Math.min(1, dt * 6));
    cam.updateProjectionMatrix();
  }
}
