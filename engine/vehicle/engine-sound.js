// Motor sesi WebAudio ile sentezlenir (dosya yok). Her motor tipinin ateşleme
// düzeni bir "çevrim" (iki devir, 720°) dalgasına darbeler olarak yazılır:
//   vtwin: 0°, 315° (patates)   twin: 0°, 180° (paralel ikili, 180° krank)
//   i4: 0, 180, 360, 540 (düzgün çığlık)   v4: 0, 90, 290, 380 (big-bang)
// Rüzgâr: süzülmüş beyaz gürültü, hızın karesiyle.

const FIRING = {
  vtwin: [0, 315],
  single: [0], // tek silindir (ATV): tok, seyrek patlama
  twin: [0, 180],
  i4: [0, 180, 360, 540],
  v4: [0, 90, 290, 380],
};

export class EngineSound {
  constructor() {
    this.ctx = null;
    this.type = "vtwin";
  }

  start() {
    if (this.ctx) return;
    const ctx = (this.ctx = new (window.AudioContext || window.webkitAudioContext)());
    this.master = ctx.createGain();
    this.master.gain.value = 0.9;
    this.master.connect(ctx.destination);

    this.lp = ctx.createBiquadFilter();
    this.lp.type = "lowpass";
    this.lp.Q.value = 2.5;
    this.gain = ctx.createGain();
    this.gain.gain.value = 0;
    this.lp.connect(this.gain).connect(this.master);

    // Rüzgâr
    const n = ctx.sampleRate * 2;
    const nb = ctx.createBuffer(1, n, ctx.sampleRate);
    const d = nb.getChannelData(0);
    for (let i = 0; i < n; i++) d[i] = Math.random() * 2 - 1;
    this.noiseBuf = nb;
    const wind = ctx.createBufferSource();
    wind.buffer = nb;
    wind.loop = true;
    this.windF = ctx.createBiquadFilter();
    this.windF.type = "bandpass";
    this.windF.Q.value = 0.6;
    this.windG = ctx.createGain();
    this.windG.gain.value = 0;
    wind.connect(this.windF).connect(this.windG).connect(this.master);
    wind.start();
    this.#makeSource();
  }

  setEngine(type) {
    if (type === this.type && this.src) return;
    this.type = type;
    if (this.ctx) this.#makeSource();
  }

  #makeSource() {
    const ctx = this.ctx;
    const len = 2048;
    const buf = ctx.createBuffer(1, len, ctx.sampleRate);
    const d = buf.getChannelData(0);
    const pulses = FIRING[this.type] ?? FIRING.vtwin;
    const width = this.type === "vtwin" || this.type === "single" ? 0.0025 : this.type === "twin" ? 0.0018 : 0.0009;
    for (let i = 0; i < len; i++) {
      const ph = i / len;
      let v = -0.25;
      pulses.forEach((deg, k) => {
        let x = ph - deg / 720;
        x -= Math.round(x); // döngüsel
        v += Math.exp(-(x * x) / width) * (k % 2 ? 0.8 : 0.95);
      });
      d[i] = v + (Math.random() - 0.5) * 0.06;
    }
    if (this.src) { try { this.src.stop(); } catch {} this.src.disconnect(); }
    this.src = ctx.createBufferSource();
    this.src.buffer = buf;
    this.src.loop = true;
    this.src.connect(this.lp);
    this.src.start();
    this.baseRate = ctx.sampleRate / len;
  }

  /** rpm: devir, load: 0..1 gaz, speed: m/s */
  update(rpm, load, speed = 0) {
    if (!this.ctx) return;
    const t = this.ctx.currentTime;
    const cyclesPerSec = rpm / 60 / 2; // dört zamanlı: çevrim = iki devir
    this.src.playbackRate.setTargetAtTime(cyclesPerSec / this.baseRate, t, 0.04);
    const bright = this.type === "vtwin" ? 0.15 : 0.32;
    this.lp.frequency.setTargetAtTime(420 + load * 1500 + rpm * bright, t, 0.06);
    this.gain.gain.setTargetAtTime(0.13 + load * 0.13, t, 0.08);
    const w = Math.min(1, speed / 75);
    this.windG.gain.setTargetAtTime(w * w * 0.35, t, 0.2);
    this.windF.frequency.setTargetAtTime(300 + w * 1400, t, 0.2);
  }

  /** Vites geçişi: kısa güç kesintisi */
  shift() {
    if (!this.ctx) return;
    const t = this.ctx.currentTime;
    this.gain.gain.cancelScheduledValues(t);
    this.gain.gain.setValueAtTime(0.06, t);
  }

  /** Darbe: yere inme, çarpma, devrilme */
  thump(strength = 0.5) {
    if (!this.ctx) return;
    const ctx = this.ctx, t = ctx.currentTime;
    const s = ctx.createBufferSource();
    s.buffer = this.noiseBuf;
    const f = ctx.createBiquadFilter();
    f.type = "lowpass";
    f.frequency.value = 180 + strength * 300;
    const g = ctx.createGain();
    g.gain.setValueAtTime(0.5 * strength, t);
    g.gain.exponentialRampToValueAtTime(0.001, t + 0.25 + strength * 0.4);
    s.connect(f).connect(g).connect(this.master);
    s.start(t, Math.random());
    s.stop(t + 0.8);
  }

  /** Motor ve rüzgârı kıs (yıkamada); efekt veri yolu çalmaya devam eder */
  mute(on) {
    if (!this.ctx) return;
    this.master.gain.setTargetAtTime(on ? 0 : 0.9, this.ctx.currentTime, 0.08);
  }

  suspend(on) {
    if (!this.ctx) return;
    if (on) this.ctx.suspend();
    else this.ctx.resume();
  }
}
