// Adrian Padros, Ablası için canını bile verir.
// Araç (motosiklet, ATV, araba): arcade ama fiziğe dayalı sürüş + görsel bağlantı.
//
// Direksiyon girdisi hedef YATIŞ açısını verir; yatış sönümlü bir yayla
// hedefe gider (akıcı), dönüş hızı yatıştan çıkar: ω = g·tan(φ)/v. Düşük
// hızda gidon geometrisine (ω = v·tan(δ)/L) geçilir.
// Ön kaldırma: arka aks çevresinde yunuslama; itiş torku (a·h) ile yerçekimi
// torku (g·b) yarışır. Sürücü geri yüklenince (lift) b kısalır. Denge
// açısını (atan(b/h)) aşan motor devrilir.
// ATV (userData.quad): yatış yok; dönüş gidon geometrisinden (ω = v·tan(δ)/L),
// yanal tutunmayla sınırlı; gövde viraj dışına hafif yatar, sürücü içe yaslanır.
// Geri vites: dururken fren basılı tutulunca geri gidilir (motor ayakla,
// ATV vitesle); gaz verince ileri.
// Model hiyerarşisi ve adlandırma: docs/VARLIKLAR.md, örnekler blender/examples/.
import * as THREE from "three";

const G = 9.81;
const DEG = Math.PI / 180;
const GEAR_TOP = [0.36, 0.52, 0.66, 0.79, 0.9, 1.0]; // vites başına son hız oranı
const smooth = (a, b, x) => { const t = Math.max(0, Math.min(1, (x - a) / (b - a))); return t * t * (3 - 2 * t); };
const tq = (r) => 0.74 + 0.26 * Math.sin(Math.PI * Math.min(1, Math.max(0, r)) * 0.95);

const _q = new THREE.Quaternion();
const Y = new THREE.Vector3(0, 1, 0);

export class Vehicle {
  constructor(gltf, spec) {
    this.spec = spec;
    const P = (this.phys = spec.phys);
    this.object = new THREE.Group(); // konum + yön
    this.leanNode = new THREE.Group(); // yatış
    this.pitchNode = new THREE.Group(); // ön kaldırma (arka aks teması çevresinde)
    this.object.add(this.leanNode);
    this.leanNode.add(this.pitchNode);
    this.model = gltf.scene;
    this.pitchNode.add(this.model);

    const find = (n) => {
      const o = this.model.getObjectByName(n);
      if (!o) throw new Error(`modelde ${n} yok`);
      return o;
    };
    let root = null;
    // Kök nesne: Blender'da `root["p3ge"] = 1` (eski PMG varlıklarında `pmg`)
    this.model.traverse((o) => { if (!root && (o.userData?.p3ge || o.userData?.pmg)) root = o; });
    const ud = root?.userData || {};
    this.quad = !!ud.quad;
    if (this.quad) {
      this.knuckles = [find("Knuckle_L"), find("Knuckle_R")];
      this.wheelsF = [find("Wheel_FL"), find("Wheel_FR")];
      this.wheelF = this.wheelsF[0];
    } else {
      this.wheelF = find("Wheel_Front");
      this.wheelsF = [this.wheelF];
    }
    this.wheelR = find("Wheel_Rear");
    this.steerNode = find("Steer");
    this.steerQ0 = this.steerNode.quaternion.clone();
    this.car = !!ud.car; // araba: devrilmez, uzun gövde üç çemberle çarpışır
    this.damage = 0; // araba hasarı %0–100
    this.wrecked = false; // %100: motor stop eder
    this.radius = ud.collide_r ?? (this.quad ? 0.62 : 0.45); // çarpışma yarıçapı
    this.wheelbase = ud.wheelbase ?? 1.4;
    this.rF = ud.wheel_radius_front ?? 0.3;
    this.rR = ud.wheel_radius_rear ?? 0.32;
    this.steerMax = (ud.steer_max_deg ?? 28) * DEG;
    // Ön kaldırma ekseni: arka lastiğin yere değdiği nokta (three: +Z geride)
    this.pitchNode.position.set(0, 0, this.wheelbase / 2);
    this.model.position.set(0, 0, -this.wheelbase / 2);

    this.model.traverse((o) => {
      if (o.isMesh) {
        // Farlar göz almasın
        if (/^Lamp_/.test(o.material.name || "") && !o.material.userData.dimmed) {
          o.material.emissiveIntensity *= 0.45;
          o.material.userData.dimmed = true;
        }
        o.castShadow = !o.material.transparent;
        o.receiveShadow = true;
        o.frustumCulled = !o.isSkinnedMesh;
      }
    });

    this.mixer = new THREE.AnimationMixer(this.model);
    const clips = Object.fromEntries(gltf.animations.map((c) => [c.name, c]));
    const ride = clips.Ride;
    this.mixer.clipAction(ride).play();
    this.layers = {};
    for (const name of ["Steer_L", "Steer_R", "Lean_L", "Lean_R", "Tuck", "FootDown_L", "Wheelie"]) {
      if (!clips[name]) continue;
      const a = this.mixer.clipAction(THREE.AnimationUtils.makeClipAdditive(clips[name].clone(), 0, ride));
      a.setEffectiveWeight(0);
      a.play();
      this.layers[name] = a;
    }

    this.maxLean = P.maxLean * DEG;
    this.assist = true; // ön kaldırma desteği
    this.gearTop = GEAR_TOP.map((f) => f * P.top);
    // Hava direnci: son viteste devir sınırına yakın itiş = direnç olacak biçimde.
    const topDrive = P.accel * tq(0.97) * (this.gearTop[0] / this.gearTop[5]) ** 0.75;
    this.drag = (topDrive - 0.25) / (P.top * P.top);
    this.reset();
  }

  reset() {
    this.speed = 0;
    this.yawRate = 0;
    this.steer = 0;
    this.lean = 0;
    this.leanVel = 0;
    this.pitch = 0; // ön kaldırma (rad, + burun yukarı)
    this.pitchVel = 0;
    this.susp = 0; // süspansiyon yunuslaması (görsel)
    this.footDown = 1;
    this.gearIdx = 0;
    this.gear = 1;
    this.shiftT = 0;
    this.rpm = this.phys.idle;
    this.throttle = 0;
    this.accel = 0;
    this.crashed = 0; // >0: devrilme süresi (sn)
    this.wheelie = { time: 0, dist: 0 };
    this.events = [];
    this.thB = this.balanceAngle;
    this.grade = 0;
    this.rough = 0; // yüzey: 0 asfalt, 1 toprak/çim (VehicleDriver verir)
    this.reverse = false;
    this.revHold = 0;
    this.latG = 0;
  }

  /** İlerleme yönü: geri giderken -1 */
  get dir() {
    return this.reverse ? -1 : 1;
  }

  place(x, z, yaw) {
    this.reset();
    this.object.position.set(x, 0.02, z);
    this.yaw = yaw;
    this.object.rotation.order = "YXZ"; // önce yön, sonra yokuş eğimi (rotation.x)
    this.object.rotation.set(0, yaw, 0);
    this.leanNode.rotation.set(0, 0, 0);
    this.pitchNode.rotation.set(0, 0, 0);
  }

  get balanceAngle() {
    return Math.atan(this.phys.cgB / this.phys.cgH);
  }

  update(dt, input) {
    const P = this.phys;
    this.events.length = 0;
    if (this.crashed > 0) return this.#crashStep(dt);
    if (this.reverse) return this.#reverseStep(dt, input);
    // Dururken fren basılı (gaz yok) 0,45 sn: geri vites
    if (this.speed < 0.3 && input.brake > 0.5 && input.gas < 0.1 && !input.noReverse) {
      this.revHold += dt;
      if (this.revHold > 0.45) {
        this.reverse = true;
        this.speed = 0;
        this.events.push("reverse");
        return this.#reverseStep(dt, input);
      }
    } else this.revHold = 0;

    // ---------------- Boylamsal ----------------
    const v = this.speed;
    const gas = input.gas, brake = input.brake;
    let g = this.gearIdx;
    if (this.shiftT > 0) this.shiftT -= dt;
    // Otomatik vites
    let r = v / this.gearTop[g];
    if (r > 0.97 && g < 5 && gas > 0.2 && this.shiftT <= 0) {
      g++;
      this.shiftT = 0.14;
      this.events.push("shift");
    } else if (g > 0 && v < this.gearTop[g - 1] * 0.62) {
      g--;
      this.events.push("downshift");
    }
    this.gearIdx = g;
    this.gear = g + 1;
    r = v / this.gearTop[g];

    let drive = 0;
    if (this.shiftT <= 0 && r < 1.0) drive = gas * P.accel * tq(r) * (this.gearTop[0] / this.gearTop[g]) ** 0.75;
    // Ön havadayken yalnız arka fren: yarısı kadar etkili
    const brakeA = brake * P.brake * (this.pitch > 0.05 ? 0.5 : 1);

    // ---------------- Ön kaldırma (yunuslama) ----------------
    // Torklar arka aks çevresinde, kütle başına (m²/s²).
    const lift = input.lift ?? 0;
    const h = P.cgH;
    const b = P.cgB * (1 - 0.12 * lift); // sürücü geri yüklenir
    const thB = Math.atan(b / h); // denge açısı
    const c = Math.cos(this.pitch), sn = Math.sin(this.pitch);
    const hT = b * sn + h * c;
    const bT = b * c - h * sn;
    const aEq = hT > 0.05 ? (G * bT) / hT : 0; // havada tutan itiş
    // Gidonu çekip debriyajı bırakma: yalnız kalkışta, gazla birlikte
    const pop = gas > 0.3 ? 4.2 * lift * Math.max(0, 1 - this.pitch / 0.35) : 0;
    let aPitch = drive;
    if (this.assist && (lift > 0.1 || this.pitch > 0)) {
      // Ön kaldırma desteği: gücü keserek motoru seçilen açıda tutar,
      // kaldırma bırakılınca yumuşakça indirir.
      const hold = lift > 0.1 ? (thB - 0.2) * (0.55 + 0.45 * lift) : 0;
      aPitch = Math.max(0, Math.min(drive, aEq + 16 * (hold - this.pitch) - 5 * this.pitchVel));
    } else if (lift < 0.1 && this.pitch <= 0) {
      aPitch = Math.min(drive, 0.9 * aEq); // fabrika ön kaldırma kontrolü
    }
    drive = aPitch;
    const inertia = (b * b + h * h) * 1.15;
    let alpha = (aPitch * hT + pop - G * bT - brakeA * 0.6 * hT) / inertia;
    if (this.pitch <= 0 && alpha < 0) alpha = 0;
    this.pitchVel += alpha * dt;
    this.pitchVel *= 1 - Math.min(1, 1.2 * dt);
    this.pitch += this.pitchVel * dt;
    if (this.pitch <= 0) {
      if (this.pitchVel < -1.4) this.events.push("land");
      this.pitch = 0;
      this.pitchVel = Math.max(0, this.pitchVel);
    }
    this.thB = thB;
    if (this.pitch > thB + 0.1) return this.#crash("loop");
    const air = this.pitch > 0.06;
    if (air) {
      this.wheelie.time += dt;
      this.wheelie.dist += this.speed * dt;
    } else if (this.wheelie.time > 0) {
      if (this.wheelie.time > 0.4) this.events.push({ wheelie: { ...this.wheelie } });
      this.wheelie = { time: 0, dist: 0 };
    }

    const engineBrake = gas < 0.05 && v > 1 ? 0.5 + 1.4 * Math.min(1, r) : 0;
    // Toprak ve çimde motor zorlanır (balon lastikli ATV pek etkilenmez)
    const roughR = this.rough * (this.quad ? 0.25 + 0.001 * v * v : 0.8 + 0.006 * v * v);
    const resist = this.drag * v * v + (v > 0.1 ? 0.25 : 0) + engineBrake + roughR;
    // yokuş: yerçekiminin yol boyu payı (grade = eğim, + yokuş yukarı)
    this.accel = drive - resist - brakeA - G * this.grade;
    this.speed = Math.max(0, v + this.accel * dt);
    if (this.speed < 0.05 && gas < 0.05) this.speed = 0;

    // Devir: debriyaj kayması kalkışta devri yukarıda tutar
    const idle = P.idle, red = P.redline;
    let rpm = idle + (red - idle) * Math.min(1.02, r);
    if (g === 0 && r < 0.35) rpm = Math.max(rpm, idle + gas * (red - idle) * 0.42);
    if (r >= 1.0 && gas > 0.2) rpm = red * (0.97 + 0.03 * Math.random()); // devir kesici
    this.rpm += (rpm - this.rpm) * Math.min(1, 12 * dt);
    this.throttle += (gas - this.throttle) * Math.min(1, 8 * dt);

    // ---------------- Yatış ve dönüş ----------------
    const vs = this.speed;
    if (this.quad) {
      this.#quadTurn(dt, input, vs, air);
      this.#move(dt);
      this.#visuals(dt, input);
      return;
    }
    const leanAuth = smooth(1.5, 9, vs);
    let target = input.steer * this.maxLean * leanAuth;
    if (air) target *= 0.35;
    const w = P.agility * (1 - 0.25 * smooth(30, 80, vs)); // çok hızlıyken daha ağır
    const leanAcc = w * w * (target - this.lean) - 2 * 0.95 * w * this.leanVel;
    this.leanVel += leanAcc * dt;
    this.lean += this.leanVel * dt;

    const v1 = Math.max(vs, 0.5);
    const yawLean = (G * Math.tan(this.lean)) / v1;
    const yawKin = (vs * Math.tan(input.steer * this.steerMax)) / this.wheelbase;
    let yawRate = THREE.MathUtils.lerp(yawKin, yawLean, smooth(2, 7, vs));
    if (air) yawRate *= 0.4;
    yawRate = Math.max(-2.4, Math.min(2.4, yawRate));
    this.yawRate = yawRate;
    this.yaw += yawRate * dt;

    // Gidon görseli: hızda küçük ve dönüşten türer, yavaşta doğrudan girdi
    const dHigh = Math.atan((yawRate * this.wheelbase) / v1) - this.leanVel * 0.05;
    const dLow = input.steer * this.steerMax;
    const dVis = THREE.MathUtils.lerp(dLow, dHigh, smooth(1, 6, vs));
    this.steer += (Math.max(-this.steerMax, Math.min(this.steerMax, dVis)) - this.steer) * Math.min(1, 12 * dt);

    // Süspansiyon: gazda arka çöker (burun kalkar), frende ön dalar
    const suspT = Math.max(-0.05, Math.min(0.03, this.accel * 0.0035));
    this.susp += (suspT - this.susp) * Math.min(1, 6 * dt);

    this.#move(dt);
    this.#visuals(dt, input);
  }

  /** ATV dönüşü: gidon geometrisi, yanal tutunma sınırı, gövde yuvarlanması */
  #quadTurn(dt, input, vs, air) {
    const dEff = (input.steer * this.steerMax) / (1 + vs / 16); // hızda gidon hassaslaşır
    let yawRate = (vs * Math.tan(dEff)) / this.wheelbase;
    const latMax = 0.78 * G;
    if (vs > 0.5) yawRate = Math.max(-latMax / vs, Math.min(latMax / vs, yawRate));
    if (air) yawRate *= 0.4;
    this.yawRate = yawRate;
    this.yaw += yawRate * dt;
    const lat = (vs * yawRate) / G; // yanal ivme (g)
    this.latG += (lat - this.latG) * Math.min(1, 6 * dt);
    this.lean += (-this.latG * 0.08 - this.lean) * Math.min(1, 6 * dt); // gövde dışa yatar
    this.leanVel = 0;
    const dVis = input.steer * this.steerMax;
    this.steer += (dVis - this.steer) * Math.min(1, 12 * dt);
    const suspT = Math.max(-0.04, Math.min(0.025, this.accel * 0.003));
    this.susp += (suspT - this.susp) * Math.min(1, 6 * dt);
  }

  /** Geri: fren geri götürür, gaz durdurur; durunca gazla ileri vitese geçer */
  #reverseStep(dt, input) {
    const P = this.phys;
    const vmax = this.quad ? 4.5 : 2.0;
    const push = input.brake * (this.quad ? 3.2 : 1.6);
    let a = (this.speed < vmax ? push : 0) - input.gas * P.brake * 0.6 - (this.speed > 0.05 ? 0.8 : 0);
    // ileri yön yokuş yukarıysa (grade > 0) geri giderken yokuş aşağıdır: hızlanır
    if (this.speed > 0.05 || input.brake > 0.5) a += G * this.grade;
    this.accel = -a;
    this.speed = Math.max(0, Math.min(vmax * 1.6, this.speed + a * dt));
    if (input.gas > 0.2 && this.speed < 0.15) {
      this.reverse = false;
      this.speed = 0;
      this.revHold = 0;
    }
    if (this.speed < 0.05 && input.brake < 0.1) this.speed = 0;
    const steer = input.steer * this.steerMax;
    this.yawRate = (-this.speed * Math.tan(steer)) / this.wheelbase;
    this.yaw += this.yawRate * dt;
    this.steer += (steer - this.steer) * Math.min(1, 12 * dt);
    this.lean -= this.lean * Math.min(1, 6 * dt);
    this.leanVel = 0;
    this.latG = 0;
    this.pitch = Math.max(0, this.pitch - dt);
    this.pitchVel = 0;
    this.gearIdx = 0;
    this.gear = 1;
    const rpmT = this.phys.idle * (1.1 + input.brake * (this.quad ? 0.9 : 0.1));
    this.rpm += (rpmT - this.rpm) * Math.min(1, 8 * dt);
    this.throttle += ((this.quad ? input.brake * 0.4 : 0) - this.throttle) * Math.min(1, 8 * dt);
    this.#move(dt);
    this.#visuals(dt, input);
    return this;
  }

  #move(dt) {
    const o = this.object;
    const v = this.speed * this.dir;
    o.rotation.y = this.yaw;
    o.position.x += -Math.sin(this.yaw) * v * dt;
    o.position.z += -Math.cos(this.yaw) * v * dt;
  }

  #visuals(dt, input) {
    // Dururken hafif sola yaslanır (sol ayak yerde)
    const stop = this.quad ? 0 : this.reverse ? 1 : Math.max(0, 1 - this.speed / 2.5);
    this.leanNode.rotation.z = this.lean * (1 - stop) + 5 * DEG * stop;
    this.pitchNode.rotation.x = this.pitch;
    this.model.rotation.x = this.pitch > 0.02 ? 0 : this.susp;
    const sv = this.speed * this.dir;
    const spinR = sv / this.rR + (this.pitch > 0.02 ? this.throttle * 4 : 0);
    for (const w of this.wheelsF) w.rotation.x -= (sv / this.rF) * dt;
    this.wheelR.rotation.x -= spinR * dt;
    this.steerNode.quaternion.copy(this.steerQ0).multiply(_q.setFromAxisAngle(Y, this.steer));
    if (this.quad) for (const k of this.knuckles) k.rotation.y = this.steer * 0.9;

    const s = this.steer / this.steerMax;
    // ATV: sürücü yanal ivmeye göre içe yaslanır; motor: yatış oranı
    const l = this.quad ? Math.max(-1, Math.min(1, this.latG * 1.3)) : this.lean / this.maxLean;
    const footT = this.quad ? 0 : this.reverse || this.speed < 0.8 ? 1 : 0;
    this.footDown += (footT - this.footDown) * Math.min(1, 5 * dt);
    const w = this.layers, ride = 1 - this.footDown;
    w.Steer_L?.setEffectiveWeight(Math.max(0, s) * (1 - Math.abs(l)));
    w.Steer_R?.setEffectiveWeight(Math.max(0, -s) * (1 - Math.abs(l)));
    w.Lean_L?.setEffectiveWeight(Math.max(0, l) * ride);
    w.Lean_R?.setEffectiveWeight(Math.max(0, -l) * ride);
    const wh = Math.min(1, this.pitch / 0.35);
    w.Tuck?.setEffectiveWeight(this.throttle * Math.min(1, this.speed / 25) * ride * (1 - wh));
    w.FootDown_L?.setEffectiveWeight(this.footDown);
    w.Wheelie?.setEffectiveWeight(wh);
    this.mixer.update(dt * (0.6 + Math.min(1, this.speed / 30)));
  }

  /** Dış çarpma (bordür, araç): motor yere yatar, kayarak durur. */
  crash(reason) {
    if (this.crashed > 0) return;
    this.#crash(reason);
    this.speed *= 0.35;
    this.yawRate = 0;
  }

  #crash(reason) {
    this.crashed = 1e-3;
    this.reverse = false;
    this.crashReason = reason;
    this.events.push("crash");
    return this;
  }

  /** Devrilme: motor arkaya/yana yatar, kayarak durur. */
  #crashStep(dt) {
    this.crashed += dt;
    this.speed *= Math.exp(-2.2 * dt);
    if (this.crashReason === "loop") {
      this.pitchVel += 6 * dt;
      this.pitch = Math.min(1.75, this.pitch + this.pitchVel * dt);
    }
    this.lean += ((this.lean >= 0 ? 1 : -1) * 80 * DEG - this.lean) * Math.min(1, 4 * dt);
    this.#move(dt);
    this.leanNode.rotation.z = this.lean;
    this.pitchNode.rotation.x = this.pitch;
    this.mixer.update(0);
    return this;
  }

  /** Araba hasarı: çarpma noktasının çevresindeki sac içeri göçer.
   *  hit: dünya koordinatında temas noktası, n: içeri doğru birim yön (dünya), depth: m */
  dent(hit, n, depth) {
    this.model.updateMatrixWorld(true);
    this.model.traverse((o) => {
      if (!o.isMesh || !o.geometry?.attributes.position) return;
      const nm = o.name.split(/[._]/)[0];
      if (nm !== "Body") return;
      const g = o.geometry, P = g.attributes.position;
      if (!g.userData.orig) { g.userData.orig = P.array.slice(); g.userData.origN = g.attributes.normal?.array.slice(); } // onarım için ilk hâl
      const inv = o.matrixWorld.clone().invert();
      const lh = hit.clone().applyMatrix4(inv);
      const ln = n.clone().transformDirection(inv);
      const R = 0.8;
      for (let i = 0; i < P.count; i++) {
        const dx = P.getX(i) - lh.x, dy = P.getY(i) - lh.y, dz = P.getZ(i) - lh.z;
        const d = Math.hypot(dx, dy, dz);
        if (d > R) continue;
        const k = (1 - d / R) ** 2 * depth * (0.8 + Math.random() * 0.4);
        P.setXYZ(i, P.getX(i) + ln.x * k, P.getY(i) + ln.y * k, P.getZ(i) + ln.z * k);
      }
      P.needsUpdate = true;
      g.computeVertexNormals();
    });
  }

  /** Göçükleri düzelt (onarım, yeni sürüş) */
  repair() {
    this.damage = 0;
    this.wrecked = false;
    this.model.traverse((o) => {
      const g = o.geometry;
      if (!o.isMesh || !g?.userData.orig) return;
      g.attributes.position.array.set(g.userData.orig);
      g.attributes.position.needsUpdate = true;
      if (g.userData.origN) { g.attributes.normal.array.set(g.userData.origN); g.attributes.normal.needsUpdate = true; }
    });
  }

  /** Bariyer teması: duvara dik hız kaybolur, motor duvar boyunca kayar. */
  hitWall(tx, tz) {
    const trackYaw = Math.atan2(-tx, -tz);
    let d = trackYaw - this.yaw;
    d = Math.atan2(Math.sin(d), Math.cos(d));
    if (Math.abs(d) > Math.PI / 2) d -= Math.sign(d) * Math.PI;
    const impact = Math.abs(Math.sin(d));
    this.speed *= Math.max(0.3, 1 - impact * 1.4);
    this.yaw += d * 0.85;
    this.yawRate *= 0.3;
    this.leanVel *= 0.4;
    this.events.push("hit");
  }
}
export { Vehicle as Bike }; // PMG uyumluluğu
