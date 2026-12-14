// Pist orta çizgisi: en yakın nokta, yanal sapma, tur ilerlemesi.
// track.json three.js koordinatlarındadır ([x, z], 2 m aralıklı, kapalı döngü).

export class Track {
  constructor(data) {
    this.pts = data.points;
    this.n = this.pts.length;
    this.barrier = data.barrier;
    this.halfWidth = data.half_width;
    this.asphalt = data.asphalt ?? data.half_width + 1.2; // bordüre kadar sürülebilir
    this.length = data.length;
    this.spawn = data.spawn;
    this.idx = 0;
  }

  /** i noktasındaki birim teğet (sürüş yönü) ve sol normal. */
  frame(i) {
    const a = this.pts[(i - 1 + this.n) % this.n];
    const b = this.pts[(i + 1) % this.n];
    let tx = b[0] - a[0], tz = b[1] - a[1];
    const l = Math.hypot(tx, tz) || 1;
    tx /= l; tz /= l;
    // three.js'te -Z ileriyken sol -X: sol = (tz, -tx)
    return { tx, tz, nx: tz, nz: -tx };
  }

  /** (x, z) için en yakın noktayı önceki dizinin çevresinde arar. */
  locate(x, z) {
    let best = this.idx, bestD = Infinity;
    for (let k = -25; k <= 25; k++) {
      const i = (this.idx + k + this.n) % this.n;
      const p = this.pts[i];
      const d = (p[0] - x) ** 2 + (p[1] - z) ** 2;
      if (d < bestD) { bestD = d; best = i; }
    }
    // Rotadan uzaklaşıldıysa (şehirde başka sokak) tüm rotada yeniden ara
    if (bestD > 18 * 18) {
      this.pts.forEach((p, i) => {
        const d = (p[0] - x) ** 2 + (p[1] - z) ** 2;
        if (d < bestD) { bestD = d; best = i; }
      });
    }
    const prev = this.idx;
    this.idx = best;
    const p = this.pts[best];
    const f = this.frame(best);
    const dx = x - p[0], dz = z - p[1];
    return {
      i: best,
      prev,
      lateral: dx * f.nx + dz * f.nz, // + sol
      along: dx * f.tx + dz * f.tz,
      ...f,
      px: p[0], pz: p[1],
      dist: Math.sqrt(bestD),
    };
  }

  /** locate gibi, ama motorun izlediği dizini değiştirmez (kamera için). */
  probe(x, z) {
    const keep = this.idx;
    const r = this.locate(x, z);
    this.idx = keep;
    return r;
  }

  /** Dizini ilk konuma göre baştan ayarlar (geniş arama). */
  reset(x, z) {
    let best = 0, bestD = Infinity;
    this.pts.forEach((p, i) => {
      const d = (p[0] - x) ** 2 + (p[1] - z) ** 2;
      if (d < bestD) { bestD = d; best = i; }
    });
    this.idx = best;
  }
}
