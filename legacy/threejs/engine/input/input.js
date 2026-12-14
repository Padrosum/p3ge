import { pt, rect, screenAngle } from "../platform/orient.js";
// Girdi. Çıkış değerleri: steer [-1 sağ .. +1 sol], gas, brake, lift [0..1].
//
// Dokunmatik direksiyon üç biçimde: "drag" (sol yarıda yatay kaydır),
// "buttons" (sol başparmakta iki düğme), "tilt" (telefonu eğ).
// Sağda FREN ve GAZ; GAZ'a basılıyken başparmağı yukarı kaydırmak ön kaldırır.
// Klavye: ← → / A D dön, ↑ / W gaz, ↓ / S fren, boşluk ön kaldır.
//
// Dokunmatik öğeler `ids` ile bulunur (varsayılanlar aşağıda);
// ui/touch-controls.js bunları hazır üretir. Bulunamayan öğe atlanır,
// yalnız klavyeyle de çalışır.

const clamp = (x, a = -1, b = 1) => Math.max(a, Math.min(b, x));

export const INPUT_IDS = {
  zone: "steer-zone", knob: "steer-knob", left: "steer-left", right: "steer-right", brake: "brake", gas: "gas",
};

export class Input {
  constructor({ ids = {} } = {}) {
    ids = { ...INPUT_IDS, ...ids };
    this.steer = 0;
    this.gas = 0;
    this.brake = 0;
    this.lift = 0;
    this.mode = "drag";
    this.keys = new Set();
    this.drag = null; // { id, x0 }
    this.dragValue = 0;
    this.btn = { left: false, right: false };
    this.gasTouch = null; // { id, y0 }
    this.touchLift = 0;
    this.gasHeld = false;
    this.brakeHeld = false;
    this.firstGesture = null;
    this.tilt = null;

    addEventListener("keydown", (e) => {
      if (e.code === "Space" || e.code.startsWith("Arrow")) e.preventDefault();
      this.keys.add(e.code);
      this.#gesture();
    });
    addEventListener("keyup", (e) => this.keys.delete(e.code));
    addEventListener("blur", () => this.release());

    const $ = (id) => document.getElementById(id);
    const capture = (el, e) => { try { el.setPointerCapture(e.pointerId); } catch {} };

    // --- Kaydırarak direksiyon ---
    const zone = $(ids.zone), knob = $(ids.knob);
    const RANGE = 64;
    if (zone && knob) {
    zone.addEventListener("pointerdown", (e) => {
      this.#gesture();
      capture(zone, e);
      const r = rect(zone), p = pt(e);
      this.drag = { id: e.pointerId, x0: p.x };
      zone.classList.add("active");
      knob.style.left = `${p.x - r.left}px`;
      knob.style.top = `${p.y - r.top}px`;
      knob.style.setProperty("--dx", "0px");
    });
    zone.addEventListener("pointermove", (e) => {
      if (!this.drag || e.pointerId !== this.drag.id) return;
      let dx = pt(e).x - this.drag.x0;
      // Başparmak menzili aşınca başlangıç noktası onu izler (yeniden ortalama gerekmez)
      if (Math.abs(dx) > RANGE) { this.drag.x0 += dx - Math.sign(dx) * RANGE; dx = Math.sign(dx) * RANGE; }
      this.dragValue = clamp(-dx / RANGE);
      knob.style.setProperty("--dx", `${dx}px`);
    });
    const dragEnd = (e) => {
      if (!this.drag || e.pointerId !== this.drag.id) return;
      this.drag = null;
      this.dragValue = 0;
      zone.classList.remove("active");
    };
    zone.addEventListener("pointerup", dragEnd);
    zone.addEventListener("pointercancel", dragEnd);
    }

    // --- Basılı tutulan düğmeler ---
    const hold = (el, on, off) => {
      if (!el) return;
      const down = (e) => { this.#gesture(); capture(el, e); on(e); el.classList.add("on"); };
      const up = (e) => { off(e); el.classList.remove("on"); };
      el.addEventListener("pointerdown", down);
      el.addEventListener("pointerup", up);
      el.addEventListener("pointercancel", up);
      el.addEventListener("contextmenu", (e) => e.preventDefault());
    };
    hold($(ids.left), () => (this.btn.left = true), () => (this.btn.left = false));
    hold($(ids.right), () => (this.btn.right = true), () => (this.btn.right = false));
    hold($(ids.brake), () => (this.brakeHeld = true), () => (this.brakeHeld = false));
    const gasEl = $(ids.gas);
    if (!gasEl) return;
    hold(gasEl, (e) => { this.gasHeld = true; this.gasTouch = { id: e.pointerId, y0: pt(e).y }; },
      () => { this.gasHeld = false; this.gasTouch = null; this.touchLift = 0; gasEl.style.setProperty("--lift", 0); });
    gasEl.addEventListener("pointermove", (e) => {
      if (!this.gasTouch || e.pointerId !== this.gasTouch.id) return;
      const up = this.gasTouch.y0 - pt(e).y;
      this.touchLift = clamp((up - 10) / 60, 0, 1);
      gasEl.style.setProperty("--lift", this.touchLift.toFixed(2));
    });
  }

  #gesture() {
    if (this.firstGesture) { this.firstGesture(); this.firstGesture = null; }
  }

  release() {
    this.keys.clear();
    this.gasHeld = this.brakeHeld = false;
    this.btn.left = this.btn.right = false;
    this.drag = this.gasTouch = null;
    this.dragValue = this.touchLift = 0;
  }

  setMode(mode) {
    this.mode = mode;
    document.body.dataset.steer = mode;
  }

  /** Telefon eğimiyle direksiyon (iOS'ta izin ister; dokunuş içinde çağrılmalı). */
  async enableTilt() {
    const DOE = window.DeviceOrientationEvent;
    if (!DOE) return false;
    if (typeof DOE.requestPermission === "function") {
      try {
        if ((await DOE.requestPermission()) !== "granted") return false;
      } catch {
        return false;
      }
    }
    if (this.tilt) return true;
    this.tilt = { beta0: null, value: 0 };
    addEventListener("deviceorientation", (e) => {
      if (!this.tilt || e.beta == null) return;
      // Yatay tutuşta direksiyon gibi çevirmek beta'yı değiştirir; yön ekran açısına bağlı.
      const ang = screenAngle(); // döndürülmüş oyunda tutuş yönü dahil
      const sign = ang === 270 || ang === -90 ? 1 : -1;
      if (this.tilt.beta0 === null) this.tilt.beta0 = e.beta;
      const d = e.beta - this.tilt.beta0;
      const x = (sign * d) / 24;
      // Küçük ölü bölge, sonra yumuşak eğri
      this.tilt.value = clamp(Math.sign(x) * Math.max(0, Math.abs(x) - 0.06) * 1.06);
    });
    return true;
  }

  recenterTilt() {
    if (this.tilt) this.tilt.beta0 = null;
  }

  update(dt) {
    const k = this.keys;
    const kbL = k.has("ArrowLeft") || k.has("KeyA");
    const kbR = k.has("ArrowRight") || k.has("KeyD");
    let target = 0, rate = 6;
    if (kbL || kbR) {
      target = (kbL ? 1 : 0) - (kbR ? 1 : 0);
      rate = 4.5;
    } else if (this.mode === "drag" && this.drag) {
      target = this.dragValue;
      rate = 16;
    } else if (this.mode === "buttons" && (this.btn.left || this.btn.right)) {
      target = (this.btn.left ? 1 : 0) - (this.btn.right ? 1 : 0);
      rate = 5;
    } else if (this.mode === "tilt" && this.tilt) {
      target = this.tilt.value;
      rate = 12;
    }
    // Merkeze dönüş girişten biraz hızlı: motor doğrulur
    if (Math.abs(target) < Math.abs(this.steer)) rate *= 1.4;
    this.steer += (target - this.steer) * Math.min(1, rate * dt);

    this.gas = this.gasHeld || k.has("ArrowUp") || k.has("KeyW") ? 1 : 0;
    this.brake = this.brakeHeld || k.has("ArrowDown") || k.has("KeyS") ? 1 : 0;
    const kbLift = k.has("Space") || k.has("ShiftLeft") ? 1 : 0;
    const liftT = Math.max(kbLift, this.touchLift);
    this.lift += (liftT - this.lift) * Math.min(1, (liftT > this.lift ? 6 : 10) * dt);
  }
}
