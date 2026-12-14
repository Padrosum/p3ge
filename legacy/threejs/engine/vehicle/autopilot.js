// Otopilot: testte ve ?auto=1 ile motoru pistte sürer.
// Yön: "pure pursuit" (ileri bakış noktasına yay) -> gereken yatış -> girdi.
// Hız: önündeki her virajın izin verdiği hız, fren mesafesiyle geriye taşınır.
const G = 9.81;

export class Autopilot {
  constructor(track, traffic = null) {
    this.track = track;
    this.traffic = traffic;
    this.margin = 0.82; // yatışın ne kadarını kullansın
  }

  /** i noktasında yerel yarıçap (m), 4 nokta = 8 m kiriş. */
  radius(i) {
    const t = this.track;
    const a = t.frame(i), b = t.frame(i + 4);
    const ang = Math.abs(Math.atan2(a.tx * b.tz - a.tz * b.tx, a.tx * b.tx + a.tz * b.tz));
    return 8 / Math.max(ang, 1e-4);
  }

  drive(bike, input, dt) {
    const t = this.track;
    const P = bike.phys;
    const p = bike.object.position;
    const v = bike.speed;
    const i = t.idx;

    // --- Yön ---
    const lookPts = Math.round(2.5 + v * 0.26);
    const q = t.pts[(i + lookPts) % t.n];
    const dx = q[0] - p.x, dz = q[1] - p.z;
    const Ld = Math.max(3, Math.hypot(dx, dz));
    let alpha = Math.atan2(-dx, -dz) - bike.yaw;
    alpha = Math.atan2(Math.sin(alpha), Math.cos(alpha));
    const kappa = (2 * Math.sin(alpha)) / Ld;
    const leanMax = bike.maxLean * Math.max(0.05, Math.min(1, (v - 1.5) / 7.5));
    const sHigh = Math.atan((v * v * kappa) / G) / Math.max(leanMax, 0.05);
    const sLow = Math.atan(kappa * bike.wheelbase) / bike.steerMax;
    const k = Math.max(0, Math.min(1, (v - 2) / 5));
    const steer = Math.max(-1, Math.min(1, sLow * (1 - k) + sHigh * k));
    input.steer += (steer - input.steer) * Math.min(1, 10 * dt);

    // --- Hız ---
    const latMax = G * Math.tan(bike.maxLean * this.margin);
    const brk = P.brake * 0.7;
    let vAllow = P.top;
    for (let d = 0; d < 90 + v * 2.2; d += 2) {
      const r = this.radius(i + Math.round(d / 2));
      const vc = Math.sqrt(latMax * r);
      vAllow = Math.min(vAllow, Math.sqrt(vc * vc + 2 * brk * d));
    }
    // Öndeki araç: onun hızına, güvenli mesafede inecek biçimde
    if (this.traffic) {
      const ob = this.traffic.obstacleAhead(p.x, p.z, bike.yaw, 80);
      // Virajda burun araca bakmaz: rotanın üstündeki araçlara da bak
      const near = this.traffic.cars.filter((c) => Math.abs(c.x - p.x) < 90 && Math.abs(c.z - p.z) < 90);
      if (near.length) {
        for (let k = 1; k <= 42 && k * 2 < ob.dist; k++) {
          const rp = t.pts[(i + k) % t.n];
          const c = near.find((c) => (c.x - rp[0]) ** 2 + (c.z - rp[1]) ** 2 < 2.0 * 2.0);
          if (c) { ob.dist = Math.max(0, k * 2 - c.len / 2); ob.speed = c.v; break; }
        }
      }
      if (ob.dist < 80) {
        vAllow = Math.min(vAllow, Math.sqrt(ob.speed ** 2 + 2 * brk * Math.max(0, ob.dist - 7)));
        // Çok yakınsa aradaki boşluğu aç: öndekinden yavaş git, 3 m'de dur
        if (ob.dist < 7) vAllow = Math.min(vAllow, ob.speed * Math.max(0, Math.min(1, (ob.dist - 3) / 4)));
      }
      // Kırmızı/sarı ışık: dur çizgisinde duracak kadar fren mesafesi varsa dur
      const sd = this.traffic.stopAhead(p.x, p.z, bike.yaw, 40 + v * 3);
      const need = (v * v) / (2 * brk);
      if (sd < 200 && (need < sd + 2 || this.stopping)) {
        this.stopping = true;
        vAllow = Math.min(vAllow, Math.sqrt(2 * brk * Math.max(0, sd - 2.5)));
      } else this.stopping = false;
    }
    input.gas = v < vAllow - 0.5 ? Math.min(1, (vAllow - v) / 4 + (this.radius(i + 3) > 60 ? 1 : 0.15)) : 0;
    input.brake = v > vAllow + 1.5 ? Math.min(1, (v - vAllow) / 4) : 0;
    input.lift = 0;
  }
}
