// Adrian Padros, Ablası için canını bile verir.
// Motor radyosu: üç istasyon, üç şarkı. Hepsi bu dosyada bestelendi ve
// WebAudio ile anında sentezlenir (ses dosyası yok, telif yok; MIT).
//   Rock FM  · "Kordon'da Gaz"  (rock, 138 bpm, Mi minör)
//   Soft FM  · "Gün Batımı"     (soft, 84 bpm, Do majör)
//   Gece FM  · "Gece Yolu"      (synthwave, 100 bpm, La minör)
// Kendi istasyonlarını `new Radio(engineSound, [...])` ile ver: her biri
// { name, song, bpm, length, loopFrom, play(S, bar, step, t, d16) }.
// engineSound: WebAudio bağlamını (`ctx`) taşıyan herhangi bir nesne.
// Zamanlayıcı 16'lık nota adımlarını ~0,15 sn önden planlar.

const mtof = (n) => 440 * Math.pow(2, (n - 69) / 12);
const H = "-", R = ".";

/** Ezgi satırları: bir ölçü = 8 sekizlik; sayı nota, "-" uzat, "." sus */
function melodyAt(bars, bar, step) {
  if (step % 2) return null;
  const row = bars[bar % bars.length], i = step / 2, n = row[i];
  if (typeof n !== "number") return null;
  let len = 1;
  for (let k = i + 1; k < row.length && row[k] === H; k++) len++;
  return { n, len };
}

// ---------- Şarkılar ----------
// Her şarkı: bpm, length (ölçü), loopFrom, play(S, bar, step, t, d16)

const ROCK_LEAD = [
  [71, H, 74, H, 76, H, 74, 71],
  [74, H, H, H, 71, 69, 67, H],
  [69, H, 71, H, 74, H, 71, 69],
  [67, H, H, H, 64, H, H, H],
  [71, H, 74, H, 76, H, 79, H],
  [78, H, 76, H, 74, H, 71, H],
  [74, 71, 69, 67, 69, H, 71, H],
  [64, H, H, H, R, R, R, R],
];
const ROCK = {
  name: "Rock FM", song: "Kordon'da Gaz", bpm: 138, length: 30, loopFrom: 2,
  play(S, bar, s, t, d) {
    // bölümler: 0-1 giriş, 2-9 kıta, 10-17 nakarat, 18-21 köprü, 22-29 nakarat
    const sec = bar < 2 ? "intro" : bar < 10 ? "verse" : bar < 18 ? "chorus" : bar < 22 ? "bridge" : "chorus";
    const b = sec === "chorus" ? (bar - (bar < 18 ? 10 : 22)) : bar - 2;
    const roots = sec === "chorus" ? [36, 43, 38, 40] : sec === "bridge" ? [33, 36, 38, 35] : [40, 40, 36, 38];
    const root = sec === "intro" ? 40 : roots[b % 4];
    const pc = [root + 12, root + 19, root + 24];
    // davul
    if (sec === "intro") {
      if (bar === 0 && s === 0) S.crash(t, 0.5);
      if (bar === 1 && s >= 8) S.snare(t, 0.35 + (s - 8) * 0.06); // tam-tam dolgu
      if (s % 4 === 0 && bar === 0) S.hat(t, 0.25, false);
    } else if (sec === "bridge") {
      if (s === 0) S.kick(t, 1);
      if (s === 8) S.snare(t, 0.9);
      if (s % 4 === 0) S.hat(t, 0.3, s === 12);
      if (bar === 21 && s >= 12) S.snare(t, 0.6);
    } else {
      if (s === 0 && b === 0) S.crash(t, 0.7);
      const kicks = sec === "chorus" ? [0, 3, 8, 10] : [0, 6, 8, 11];
      if (kicks.includes(s)) S.kick(t, 1);
      if (s === 4 || s === 12) S.snare(t, 0.95);
      if (s % 2 === 0) S.hat(t, sec === "chorus" ? 0.32 : 0.24, sec === "chorus" && s === 14);
      if (b % 8 === 7 && s >= 12) S.snare(t, 0.5 + (s - 12) * 0.1);
    }
    // gitar ve bas
    if (sec === "intro") {
      if (s === 0) S.guitar(t, pc, d * 16 * (bar === 0 ? 1 : 0.5), false, 0.9);
    } else if (sec === "verse") {
      if (s % 2 === 0) S.guitar(t, s === 0 || s === 8 ? pc : [root + 12, root + 19], d * 1.6, true, s % 4 === 0 ? 0.9 : 0.6);
      if (s % 2 === 0) S.bass(t, mtof(root), d * 1.8, 0.8);
    } else if (sec === "chorus") {
      if (s === 0 || s === 6 || s === 8) S.guitar(t, pc, d * (s === 8 ? 8 : 5.5), false, 0.85);
      if (s % 2 === 0) S.bass(t, mtof(root), d * 1.8, 0.85);
      const m = melodyAt(ROCK_LEAD, b, s);
      if (m) S.lead(t, mtof(m.n), d * 2 * m.len, "sawtooth", 0.42, 2600, true);
    } else {
      if (s === 0) S.guitar(t, pc, d * 15, false, 0.7);
      if (s === 0 || s === 8) S.bass(t, mtof(root), d * 7, 0.8);
    }
  },
};

const SOFT_MEL = [
  [72, H, H, 71, 69, H, H, H],
  [67, H, H, H, R, R, 64, 67],
  [69, H, H, 67, 65, H, 64, H],
  [64, H, H, H, R, R, R, R],
  [72, H, 74, H, 76, H, 74, 72],
  [71, H, H, H, 67, H, 69, 71],
  [72, H, 69, H, 65, H, 62, H],
  [67, H, H, H, R, R, R, R],
];
const SOFT_CH = [
  [41, [53, 57, 60, 64]], [40, [52, 55, 59, 62]], [38, [50, 53, 57, 60]], [36, [48, 52, 55, 59]],
  [41, [53, 57, 60, 64]], [40, [52, 55, 59, 62]], [38, [50, 53, 57, 60]], [43, [55, 59, 62, 65]],
];
const SOFT = {
  name: "Soft FM", song: "Gün Batımı", bpm: 84, length: 36, loopFrom: 4,
  play(S, bar, s, t, d) {
    // 0-3 giriş (yalnız piyano), 4-11 A, 12-19 B (ezgi), 20-27 A, 28-35 B
    const intro = bar < 4;
    const melody = (bar >= 12 && bar < 20) || bar >= 28;
    const [root, ch] = SOFT_CH[bar % 8];
    if (s === 0) S.epiano(t, ch, d * 10, 0.5);
    if (s === 6 || s === 10) S.epiano(t, ch.slice(1), d * 3.5, 0.26);
    if (s === 14 && bar % 2) S.epiano(t, [ch[3] + 12], d * 2, 0.2);
    if (intro) return;
    if (s === 0) S.bass(t, mtof(root), d * 6, 0.7, "sine");
    if (s === 8) S.bass(t, mtof(root + 7), d * 5, 0.55, "sine");
    if (s === 14) S.bass(t, mtof(root + 12), d * 1.5, 0.4, "sine");
    if (s === 0 || s === 10) S.kick(t, 0.55, true);
    if (s === 4 || s === 12) S.rim(t, 0.45);
    if (s % 2 === 0) S.shaker(t, s % 4 ? 0.12 : 0.2);
    if (melody) {
      const m = melodyAt(SOFT_MEL, bar, s);
      if (m) S.lead(t, mtof(m.n), d * 2 * m.len, "triangle", 0.5, 3000, false);
    }
  },
};

const NIGHT_LEAD = [
  [76, H, H, H, 74, H, 72, H],
  [72, H, H, H, 69, H, H, H],
  [67, H, 69, H, 72, H, 74, H],
  [74, H, H, H, H, H, R, R],
  [76, H, H, H, 79, H, 76, H],
  [77, H, H, H, 76, H, 72, H],
  [74, H, H, H, 72, H, 71, H],
  [71, H, H, H, H, H, H, H],
];
const NIGHT_CH = [[45, [57, 60, 64]], [41, [53, 57, 60]], [48, [55, 60, 64]], [43, [55, 59, 62]]];
const NIGHT = {
  name: "Gece FM", song: "Gece Yolu", bpm: 100, length: 34, loopFrom: 2,
  play(S, bar, s, t, d) {
    // 0-1 giriş (pad), 2-9 arp + davul, 10-17 ezgi, 18-25 arp, 26-33 ezgi
    const [root, ch] = NIGHT_CH[bar % 4];
    if (s === 0) S.pad(t, ch.map((n) => n + 12), d * 16, bar < 2 ? 0.5 : 0.32);
    if (bar < 2) return;
    const arp = [0, 1, 2, 1, 0, 1, 2, 3];
    const note = (ch[arp[s % 8] % 3] + (arp[s % 8] === 3 ? 12 : 0)) + 12;
    S.pluck(t, mtof(note), d * 0.9, s % 4 === 0 ? 0.4 : 0.28);
    if (s % 2 === 0) S.bass(t, mtof(root + (s % 4 ? 12 : 0)), d * 1.7, 0.65, "sawtooth", 420);
    if (s % 4 === 0) S.kick(t, 0.9);
    if (s === 4 || s === 12) S.snare(t, 0.7, true);
    if (s % 4 === 2) S.hat(t, 0.2, false);
    if (s === 0 && bar % 8 === 2) S.crash(t, 0.4);
    if ((bar >= 10 && bar < 18) || bar >= 26) {
      const m = melodyAt(NIGHT_LEAD, bar, s);
      if (m) S.lead(t, mtof(m.n), d * 2 * m.len, "square", 0.3, 2200, true);
    }
  },
};

export const STATIONS = [ROCK, SOFT, NIGHT];

// ---------- Sentez ----------
export class Radio {
  constructor(engine, stations = STATIONS) {
    this.engine = engine;
    this.stations = stations;
    this.station = -1;
    this.vol = 1;
    this.ctx = null;
  }

  #init() {
    if (this.ctx) return true;
    const ctx = this.engine.ctx;
    if (!ctx) return false;
    this.ctx = ctx;
    // ana çıkış: sıkıştırıcı + ses düzeyi (sahneye göre kısılır)
    this.out = ctx.createGain();
    this.out.gain.value = 0;
    const comp = ctx.createDynamicsCompressor();
    comp.threshold.value = -16;
    comp.ratio.value = 4;
    comp.attack.value = 0.005;
    comp.release.value = 0.2;
    // radyo hoparlörü: çok alçak ve çok tizi kırp
    const hp = ctx.createBiquadFilter();
    hp.type = "highpass";
    hp.frequency.value = 55;
    comp.connect(hp).connect(this.out).connect(ctx.destination);
    this.mix = comp;
    // yankı (üretilmiş dürtü yanıtı) ve gecikme
    const len = Math.floor(ctx.sampleRate * 2.2);
    const ir = ctx.createBuffer(2, len, ctx.sampleRate);
    for (let c = 0; c < 2; c++) {
      const d = ir.getChannelData(c);
      for (let i = 0; i < len; i++) d[i] = (Math.random() * 2 - 1) * Math.pow(1 - i / len, 3.2);
    }
    this.verb = ctx.createConvolver();
    this.verb.buffer = ir;
    const vg = ctx.createGain();
    vg.gain.value = 0.35;
    this.verb.connect(vg).connect(comp);
    this.delay = ctx.createDelay(1);
    const fb = ctx.createGain();
    fb.gain.value = 0.32;
    const dl = ctx.createGain();
    dl.gain.value = 0.3;
    this.delay.connect(fb).connect(this.delay);
    this.delay.connect(dl).connect(comp);
    // gürültü ve distorsiyon eğrisi
    const nb = ctx.createBuffer(1, ctx.sampleRate, ctx.sampleRate);
    const nd = nb.getChannelData(0);
    for (let i = 0; i < nd.length; i++) nd[i] = Math.random() * 2 - 1;
    this.noise = nb;
    const curve = new Float32Array(1024);
    for (let i = 0; i < 1024; i++) { const x = (i / 1023) * 2 - 1; curve[i] = Math.tanh(x * 7) * 0.8; }
    this.curve = curve;
    return true;
  }

  get playing() { return this.station >= 0; }
  get info() { return this.station >= 0 ? this.stations[this.station] : null; }

  /** İstasyon değiştir: -1 kapalı */
  tune(i) {
    if (!this.#init()) { this.station = i; return; }
    if (this.bus) {
      const old = this.bus, t = this.ctx.currentTime;
      old.gain.setTargetAtTime(0, t, 0.08);
      setTimeout(() => old.disconnect(), 600);
      this.bus = null;
    }
    clearInterval(this.timer);
    this.station = i;
    if (i < 0) return;
    const ctx = this.ctx;
    this.song = this.stations[i];
    this.bus = ctx.createGain();
    this.bus.gain.value = 0.55;
    this.bus.connect(this.mix);
    this.delay.delayTime.setValueAtTime((60 / this.song.bpm) * 0.75, ctx.currentTime); // noktalı sekizlik
    this.next = ctx.currentTime + 0.08;
    this.step = 0;
    this.bar = 0;
    this.timer = setInterval(() => this.#schedule(), 30);
    this.#schedule();
  }

  /** Bir sonraki istasyon; son istasyondan sonra kapanır */
  cycle() {
    const n = this.station + 1;
    this.tune(n >= this.stations.length ? -1 : n);
    return this.info;
  }

  /** Sahneye göre ses düzeyi (sürüş 1, yürürken uzaktan, ara sahnede sessiz) */
  setLevel(v) {
    if (!this.#init() || v === this.vol) return;
    this.vol = v;
    this.out.gain.setTargetAtTime(v * 0.9, this.ctx.currentTime, 0.25);
  }

  /** Dışa aktarım/test: OfflineAudioContext'te `sec` saniyelik notayı önden planla */
  prime(sec) {
    clearInterval(this.timer);
    this.#schedule(sec);
  }

  #schedule(ahead = 0.16) {
    const ctx = this.ctx, S = this.song;
    if (!S || !this.bus) return;
    if (this.out.gain.value === 0 && this.vol > 0) this.out.gain.setTargetAtTime(this.vol * 0.9, ctx.currentTime, 0.25);
    const d = 60 / S.bpm / 4;
    // sekme arka plandaysa birikmiş adımları atla
    if (this.next < ctx.currentTime - 0.3) this.next = ctx.currentTime + 0.05;
    while (this.next < ctx.currentTime + ahead) {
      // hafif sallantı (swing) yalnız soft şarkıda
      const swing = S === SOFT && this.step % 2 ? d * 0.12 : 0;
      S.play(this, this.bar, this.step, this.next + swing, d);
      this.next += d;
      if (++this.step === 16) {
        this.step = 0;
        if (++this.bar >= S.length) this.bar = S.loopFrom;
      }
    }
  }

  // ---------- çalgılar ----------
  #env(g, t, a, peak, dec, end) {
    g.gain.setValueAtTime(0, t);
    g.gain.linearRampToValueAtTime(peak, t + a);
    g.gain.setTargetAtTime(0, t + a, dec);
    return end;
  }

  #noiseSrc(t, dur) {
    const s = this.ctx.createBufferSource();
    s.buffer = this.noise;
    s.start(t, Math.random() * 0.5, dur + 0.05);
    return s;
  }

  kick(t, v = 1, soft = false) {
    const ctx = this.ctx, o = ctx.createOscillator(), g = ctx.createGain();
    o.frequency.setValueAtTime(soft ? 110 : 150, t);
    o.frequency.exponentialRampToValueAtTime(42, t + 0.12);
    g.gain.setValueAtTime(v * 0.95, t);
    g.gain.exponentialRampToValueAtTime(0.001, t + (soft ? 0.3 : 0.38));
    o.connect(g).connect(this.bus);
    o.start(t);
    o.stop(t + 0.42);
    if (!soft) {
      const n = this.#noiseSrc(t, 0.02), f = ctx.createBiquadFilter(), ng = ctx.createGain();
      f.type = "highpass"; f.frequency.value = 2500;
      ng.gain.setValueAtTime(v * 0.25, t);
      ng.gain.exponentialRampToValueAtTime(0.001, t + 0.02);
      n.connect(f).connect(ng).connect(this.bus);
    }
  }

  snare(t, v = 1, big = false) {
    const ctx = this.ctx, n = this.#noiseSrc(t, 0.3), f = ctx.createBiquadFilter(), g = ctx.createGain();
    f.type = "bandpass"; f.frequency.value = 2200; f.Q.value = 0.6;
    g.gain.setValueAtTime(v * 0.7, t);
    g.gain.exponentialRampToValueAtTime(0.001, t + (big ? 0.32 : 0.2));
    n.connect(f).connect(g).connect(this.bus);
    if (big) g.connect(this.verb);
    const o = ctx.createOscillator(), og = ctx.createGain();
    o.type = "triangle";
    o.frequency.setValueAtTime(220, t);
    o.frequency.exponentialRampToValueAtTime(160, t + 0.08);
    og.gain.setValueAtTime(v * 0.45, t);
    og.gain.exponentialRampToValueAtTime(0.001, t + 0.1);
    o.connect(og).connect(this.bus);
    o.start(t);
    o.stop(t + 0.12);
  }

  rim(t, v = 1) {
    const ctx = this.ctx, o = ctx.createOscillator(), g = ctx.createGain(), f = ctx.createBiquadFilter();
    o.type = "square";
    o.frequency.value = 1700;
    f.type = "bandpass"; f.frequency.value = 1700; f.Q.value = 4;
    g.gain.setValueAtTime(v * 0.35, t);
    g.gain.exponentialRampToValueAtTime(0.001, t + 0.05);
    o.connect(f).connect(g).connect(this.bus);
    g.connect(this.verb);
    o.start(t);
    o.stop(t + 0.06);
  }

  hat(t, v = 0.3, open = false) {
    const ctx = this.ctx, n = this.#noiseSrc(t, open ? 0.3 : 0.05), f = ctx.createBiquadFilter(), g = ctx.createGain();
    f.type = "highpass"; f.frequency.value = 7500;
    g.gain.setValueAtTime(v * 0.6, t);
    g.gain.exponentialRampToValueAtTime(0.001, t + (open ? 0.28 : 0.045));
    n.connect(f).connect(g).connect(this.bus);
  }

  shaker(t, v = 0.15) {
    const ctx = this.ctx, n = this.#noiseSrc(t, 0.08), f = ctx.createBiquadFilter(), g = ctx.createGain();
    f.type = "bandpass"; f.frequency.value = 6000; f.Q.value = 1.2;
    g.gain.setValueAtTime(0, t);
    g.gain.linearRampToValueAtTime(v * 0.6, t + 0.02);
    g.gain.exponentialRampToValueAtTime(0.001, t + 0.08);
    n.connect(f).connect(g).connect(this.bus);
  }

  crash(t, v = 0.6) {
    const ctx = this.ctx, n = this.#noiseSrc(t, 1.6), f = ctx.createBiquadFilter(), g = ctx.createGain();
    f.type = "highpass"; f.frequency.value = 4500;
    g.gain.setValueAtTime(v * 0.5, t);
    g.gain.exponentialRampToValueAtTime(0.001, t + 1.5);
    n.connect(f).connect(g).connect(this.bus);
    g.connect(this.verb);
  }

  bass(t, freq, dur, v = 0.8, type = "sawtooth", cut = 650) {
    const ctx = this.ctx, o = ctx.createOscillator(), f = ctx.createBiquadFilter(), g = ctx.createGain();
    o.type = type;
    o.frequency.value = freq;
    f.type = "lowpass"; f.frequency.value = cut; f.Q.value = 2;
    g.gain.setValueAtTime(0, t);
    g.gain.linearRampToValueAtTime(v * 0.5, t + 0.008);
    g.gain.setValueAtTime(v * 0.42, t + dur * 0.7);
    g.gain.linearRampToValueAtTime(0, t + dur);
    o.connect(f).connect(g).connect(this.bus);
    o.start(t);
    o.stop(t + dur + 0.02);
  }

  /** Distorsiyonlu elektro gitar: her nota iki ayarı kaçık testere */
  guitar(t, notes, dur, mute, v = 0.8) {
    const ctx = this.ctx, sh = ctx.createWaveShaper(), f = ctx.createBiquadFilter(), g = ctx.createGain(), pre = ctx.createGain();
    sh.curve = this.curve;
    pre.gain.value = 0.5;
    f.type = "lowpass"; f.frequency.value = mute ? 1100 : 2600; f.Q.value = 0.7;
    g.gain.setValueAtTime(0, t);
    g.gain.linearRampToValueAtTime(v * 0.22, t + 0.006);
    if (mute) g.gain.setTargetAtTime(0, t + 0.01, dur * 0.3);
    else { g.gain.setTargetAtTime(v * 0.15, t + 0.01, 0.15); g.gain.setTargetAtTime(0, t + dur, 0.05); }
    pre.connect(sh).connect(f).connect(g).connect(this.bus);
    if (!mute) g.connect(this.verb);
    for (const n of notes) for (const det of [-7, 7]) {
      const o = ctx.createOscillator();
      o.type = "sawtooth";
      o.frequency.value = mtof(n);
      o.detune.value = det;
      o.connect(pre);
      o.start(t);
      o.stop(t + dur + 0.3);
    }
  }

  /** Elektrik piyano: FM çan + sinüs gövde */
  epiano(t, notes, dur, v = 0.5) {
    const ctx = this.ctx;
    for (const n of notes) {
      const fr = mtof(n), c = ctx.createOscillator(), m = ctx.createOscillator(), mg = ctx.createGain(), g = ctx.createGain();
      c.frequency.value = fr;
      m.frequency.value = fr * 1.0;
      mg.gain.setValueAtTime(fr * 1.4, t);
      mg.gain.setTargetAtTime(fr * 0.15, t, 0.12);
      m.connect(mg).connect(c.frequency);
      g.gain.setValueAtTime(0, t);
      g.gain.linearRampToValueAtTime(v * 0.16, t + 0.005);
      g.gain.setTargetAtTime(v * 0.05, t + 0.01, 0.5);
      g.gain.setTargetAtTime(0, t + dur, 0.12);
      c.connect(g).connect(this.bus);
      g.connect(this.verb);
      c.start(t); m.start(t);
      c.stop(t + dur + 0.6); m.stop(t + dur + 0.6);
    }
  }

  pad(t, notes, dur, v = 0.4) {
    const ctx = this.ctx, f = ctx.createBiquadFilter(), g = ctx.createGain();
    f.type = "lowpass"; f.frequency.setValueAtTime(700, t); f.frequency.linearRampToValueAtTime(1500, t + dur * 0.5); f.frequency.linearRampToValueAtTime(800, t + dur);
    g.gain.setValueAtTime(0, t);
    g.gain.linearRampToValueAtTime(v * 0.09, t + dur * 0.25);
    g.gain.setValueAtTime(v * 0.09, t + dur * 0.8);
    g.gain.linearRampToValueAtTime(0, t + dur * 1.05);
    f.connect(g).connect(this.bus);
    g.connect(this.verb);
    for (const n of notes) for (const det of [-10, 10]) {
      const o = ctx.createOscillator();
      o.type = "sawtooth";
      o.frequency.value = mtof(n);
      o.detune.value = det;
      o.connect(f);
      o.start(t);
      o.stop(t + dur * 1.1);
    }
  }

  pluck(t, freq, dur, v = 0.3) {
    const ctx = this.ctx, o = ctx.createOscillator(), f = ctx.createBiquadFilter(), g = ctx.createGain();
    o.type = "sawtooth";
    o.frequency.value = freq;
    f.type = "lowpass"; f.Q.value = 6;
    f.frequency.setValueAtTime(3200, t);
    f.frequency.exponentialRampToValueAtTime(500, t + 0.18);
    g.gain.setValueAtTime(v * 0.25, t);
    g.gain.exponentialRampToValueAtTime(0.001, t + dur + 0.1);
    o.connect(f).connect(g).connect(this.bus);
    g.connect(this.delay);
    o.start(t);
    o.stop(t + dur + 0.12);
  }

  /** Ezgi sesi: vibratolu, gecikme ve yankıya gönderilir */
  lead(t, freq, dur, type, v, cut, vib) {
    const ctx = this.ctx, o = ctx.createOscillator(), f = ctx.createBiquadFilter(), g = ctx.createGain();
    o.type = type;
    o.frequency.value = freq;
    if (vib && dur > 0.25) {
      const l = ctx.createOscillator(), lg = ctx.createGain();
      l.frequency.value = 5.5;
      lg.gain.setValueAtTime(0, t);
      lg.gain.linearRampToValueAtTime(freq * 0.012, t + Math.min(0.5, dur * 0.6));
      l.connect(lg).connect(o.frequency);
      l.start(t); l.stop(t + dur + 0.2);
    }
    f.type = "lowpass"; f.frequency.value = cut;
    g.gain.setValueAtTime(0, t);
    g.gain.linearRampToValueAtTime(v * 0.28, t + 0.015);
    g.gain.setValueAtTime(v * 0.24, t + Math.max(0.02, dur - 0.05));
    g.gain.linearRampToValueAtTime(0, t + dur + 0.06);
    o.connect(f).connect(g).connect(this.bus);
    g.connect(this.delay);
    g.connect(this.verb);
    o.start(t);
    o.stop(t + dur + 0.1);
  }
}
