// P3GE (Padros' 3D Game Engine) uygulama çekirdeği.
// WebGL çizici, gökyüzü + PMREM yansıma ortamı, güneş/gölge, isteğe bağlı
// son işlem (GTAO + yarı çözünürlüklü Bloom + ACES ton eşleme), otomatik
// grafik kademesi, Draco'lu GLTF yükleyici ve ana döngüyü tek yerde kurar.
import * as THREE from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { DRACOLoader } from "three/addons/loaders/DRACOLoader.js";
import { EffectComposer } from "three/addons/postprocessing/EffectComposer.js";
import { RenderPass } from "three/addons/postprocessing/RenderPass.js";
import { UnrealBloomPass } from "three/addons/postprocessing/UnrealBloomPass.js";
import { GTAOPass } from "three/addons/postprocessing/GTAOPass.js";
import { OutputPass } from "three/addons/postprocessing/OutputPass.js";
import { initOrient, onView, view } from "../platform/orient.js";

const DEFAULT_SKY = {
  top: "#1d2452",
  mid: "#7c4f86",
  horizon: "#e0916a",
  fogMix: "#5b4a6e",
  fogDensity: 0.0011,
  sunDir: [-0.55, 0.16, 0.82],
  sunColor: "#ffb27c",
  sunIntensity: 2.6,
  hemiSky: "#a0a8e6",
  hemiGround: "#3a2520",
  hemiIntensity: 0.7,
};

const TIERS = ["low", "med", "high"];

function buildSky(cfg) {
  const sunDir = new THREE.Vector3(...cfg.sunDir).normalize();
  const horizon = new THREE.Color(cfg.horizon);
  const sky = new THREE.Mesh(
    new THREE.SphereGeometry(1500, 32, 16),
    new THREE.ShaderMaterial({
      side: THREE.BackSide,
      depthWrite: false,
      depthTest: false,
      fog: false,
      uniforms: {
        top: { value: new THREE.Color(cfg.top) },
        mid: { value: new THREE.Color(cfg.mid) },
        horizon: { value: horizon },
        sunDir: { value: sunDir },
      },
      vertexShader: `varying vec3 vDir; void main(){ vDir = normalize(position);
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position,1.0); gl_Position.z = gl_Position.w; }`,
      fragmentShader: `uniform vec3 top, mid, horizon, sunDir; varying vec3 vDir;
        void main(){ vec3 d = normalize(vDir); float h = clamp(d.y, -0.1, 1.0);
          vec3 c = mix(horizon, mid, smoothstep(0.0, 0.2, h)); c = mix(c, top, smoothstep(0.2, 0.75, h));
          float s = max(dot(d, sunDir), 0.0);
          c += vec3(1.0, 0.6, 0.32) * (pow(s, 900.0) * 5.0 + pow(s, 10.0) * 0.4);
          gl_FragColor = vec4(c, 1.0);
          #include <tonemapping_fragment>
          #include <colorspace_fragment>
        }`,
    }),
  );
  sky.frustumCulled = false;
  sky.renderOrder = -10;
  return { sky, sunDir, horizon };
}

function buildEnv(renderer, sky) {
  const env = new THREE.Scene();
  const s2 = sky.clone();
  s2.geometry = new THREE.SphereGeometry(50, 32, 16);
  env.add(s2);
  const ground = new THREE.Mesh(
    new THREE.CircleGeometry(49, 32),
    new THREE.MeshBasicMaterial({ color: "#1b1719" }),
  );
  ground.rotation.x = -Math.PI / 2;
  ground.position.y = -1.5;
  env.add(ground);
  const glow = new THREE.MeshBasicMaterial({ color: new THREE.Color(6, 3.4, 1.6) });
  for (let i = 0; i < 6; i++) {
    const a = (i / 6) * Math.PI * 2 + 0.4;
    const m = new THREE.Mesh(new THREE.PlaneGeometry(1.2, 0.5), glow);
    m.position.set(Math.cos(a) * 30, 9, Math.sin(a) * 30);
    m.lookAt(0, 0, 0);
    env.add(m);
  }
  const pmrem = new THREE.PMREMGenerator(renderer);
  const tex = pmrem.fromScene(env, 0.02).texture;
  pmrem.dispose();
  return tex;
}

/**
 * Bir P3GE uygulaması oluşturur.
 * @param {object} [opts]
 * @param {HTMLCanvasElement} [opts.canvas]   WebGL tuvali (yoksa #view ya da yeni tuval)
 * @param {HTMLElement}       [opts.root]     Yatay döndürülen kapsayıcı (varsayılan #app veya body)
 * @param {boolean}           [opts.forceLandscape=true] Mobilde dik tutuşta 90° döndür
 * @param {boolean}           [opts.post]     Son işlem (varsayılan: masaüstünde açık, mobilde kapalı)
 * @param {boolean}           [opts.ao]       GTAO temas gölgesi (varsayılan: post && !mobile)
 * @param {string}            [opts.dracoPath] Draco çözücü klasörü
 * @param {object}            [opts.sky]      Gökyüzü ve ışık renk/yön ayarları
 * @param {number}            [opts.exposure=1.25] Ton eşleme pozlaması
 * @param {number}            [opts.shadowRange=8] Güneş gölge kutusu yarı genişliği (m)
 * @param {string}            [opts.storagePrefix="p3ge"] localStorage ön eki
 */
export function createApp(opts = {}) {
  const params = new URLSearchParams(location.search);
  const mobile = opts.mobile ?? matchMedia("(pointer: coarse)").matches;
  const prefix = opts.storagePrefix ?? "p3ge";
  const store = {
    get: (k, d = null) => { try { return localStorage.getItem(`${prefix}.${k}`) ?? d; } catch { return d; } },
    set: (k, v) => { try { localStorage.setItem(`${prefix}.${k}`, String(v)); } catch {} },
  };

  let root = opts.root ?? document.getElementById("app");
  if (!root) {
    root = document.createElement("div");
    root.id = "app";
    document.body.prepend(root);
  }
  let canvas = opts.canvas ?? root.querySelector("canvas") ?? document.getElementById("view");
  if (!canvas) {
    canvas = document.createElement("canvas");
    canvas.id = "view";
    canvas.className = "p3-view";
    root.prepend(canvas);
  }

  initOrient({ root, storageKey: `${prefix}.flip`, force: opts.forceLandscape ?? true });

  const post = opts.post ?? (params.has("post") || (!mobile && !params.has("nopost")));
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: !post, powerPreference: "high-performance" });
  const maxPR = Math.min(devicePixelRatio || 1, mobile ? 1.5 : 2);
  let pixelRatio = maxPR;
  renderer.setPixelRatio(pixelRatio);
  renderer.toneMapping = THREE.ACESFilmicToneMapping;
  renderer.toneMappingExposure = opts.exposure ?? 1.25;
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = THREE.PCFShadowMap;
  renderer.info.autoReset = false;

  const scene = new THREE.Scene();
  const skyCfg = { ...DEFAULT_SKY, ...(opts.sky || {}) };
  const { sky, sunDir, horizon } = buildSky(skyCfg);
  scene.fog = new THREE.FogExp2(horizon.clone().lerp(new THREE.Color(skyCfg.fogMix), 0.45), skyCfg.fogDensity);
  scene.add(sky);
  scene.environment = buildEnv(renderer, sky);
  scene.environmentIntensity = opts.envIntensity ?? 0.85;

  const hemi = new THREE.HemisphereLight(skyCfg.hemiSky, skyCfg.hemiGround, skyCfg.hemiIntensity);
  scene.add(hemi);

  const sun = new THREE.DirectionalLight(skyCfg.sunColor, skyCfg.sunIntensity);
  sun.castShadow = true;
  const sm = mobile ? 1024 : 2048;
  sun.shadow.mapSize.set(sm, sm);
  const sr = opts.shadowRange ?? 14;
  Object.assign(sun.shadow.camera, { left: -sr, bottom: -sr, right: sr, top: sr, near: 1, far: 140 });
  sun.shadow.radius = 3;
  sun.shadow.bias = -0.0003;
  sun.shadow.normalBias = 0.02;
  scene.add(sun, sun.target);

  const camera = new THREE.PerspectiveCamera(opts.fov ?? 62, 1, 0.1, opts.far ?? 4500);
  scene.add(camera);

  let composer = null, gtao = null, bloom = null;
  if (post) {
    const rt = new THREE.WebGLRenderTarget(1, 1, { type: THREE.HalfFloatType, samples: mobile ? 2 : 4 });
    composer = new EffectComposer(renderer, rt);
    composer.addPass(new RenderPass(scene, camera));
    const useAO = opts.ao ?? (!mobile && !params.has("noao"));
    if (useAO) {
      gtao = new GTAOPass(scene, camera, 1, 1);
      gtao.output = GTAOPass.OUTPUT.Default;
      gtao.blendIntensity = 0.85;
      gtao.updateGtaoMaterial({ radius: 0.35, distanceExponent: 1.5, thickness: 1.5, scale: 1.0, samples: 8 });
      gtao.updatePdMaterial({ lumaPhi: 10, depthPhi: 2, normalPhi: 3, radius: 6, rings: 2, samples: 8 });
      composer.addPass(gtao);
    }
    bloom = new UnrealBloomPass(new THREE.Vector2(1, 1), opts.bloomStrength ?? 0.16, 0.45, 0.95);
    const bloomSize = bloom.setSize.bind(bloom);
    bloom.setSize = (w, h) => bloomSize(Math.max(64, Math.round(w * 0.5)), Math.max(64, Math.round(h * 0.5)));
    composer.addPass(bloom);
    composer.addPass(new OutputPass());
  }

  const setPR = (pr) => {
    pixelRatio = pr;
    renderer.setPixelRatio(pr);
    if (composer) composer.setPixelRatio(pr);
  };
  setPR(pixelRatio);

  function resize() {
    renderer.setSize(view.w, view.h, false);
    if (composer) composer.setSize(view.w, view.h);
    camera.aspect = view.w / Math.max(1, view.h);
    camera.updateProjectionMatrix();
  }
  onView(resize);
  resize();

  // Masaüstü grafik kademeleri + otomatik uyarlama
  const dpr = devicePixelRatio || 1;
  const GFX = {
    high: { pr: Math.min(dpr, 2), ao: true, bloom: true, shadow: 2048, detail: 1 },
    med: { pr: Math.min(dpr, 1), ao: false, bloom: true, shadow: 2048, detail: 0.7 },
    low: { pr: Math.min(dpr, 1) * 0.8, ao: false, bloom: false, shadow: 1024, detail: 0.45 },
  };
  const qualityListeners = [];
  let gfxPref = GFX[params.get("gfx")] ? params.get("gfx") : store.get("gfx", "auto");
  let gfxTier = gfxPref === "auto" ? (GFX[store.get("gfx.auto")] ? store.get("gfx.auto") : "high") : gfxPref;
  let gfxDropped = false, gfxSlow = 0, gfxFast = 0;

  function applyGfx(tier) {
    if (mobile || !GFX[tier]) return;
    gfxTier = tier;
    const g = GFX[tier];
    setPR(g.pr);
    if (gtao) gtao.enabled = g.ao;
    if (bloom) bloom.enabled = g.bloom;
    if (sun.shadow.mapSize.x !== g.shadow) {
      sun.shadow.mapSize.set(g.shadow, g.shadow);
      sun.shadow.map?.dispose();
      sun.shadow.map = null;
    }
    for (const fn of qualityListeners) fn(g, tier);
  }
  applyGfx(gfxTier);

  // Draco destekli GLTF yükleyici
  const gltfLoader = new GLTFLoader();
  if (opts.dracoPath) {
    const draco = new DRACOLoader().setDecoderPath(opts.dracoPath);
    gltfLoader.setDRACOLoader(draco);
  }
  const loadGLTF = (url, onProgress) =>
    new Promise((resolve, reject) => gltfLoader.load(url, resolve, onProgress, reject));

  const sunTarget = new THREE.Vector3();
  const stats = { fps: 60, calls: 0, tris: 0, pr: pixelRatio, tier: gfxTier };
  let last = performance.now(), frames = 0, frameTime = 0, statAt = 0, lowFpsFor = 0;
  let stepFn = null;

  function render(dt = 0) {
    sun.position.copy(sunTarget).addScaledVector(sunDir, 60);
    sun.target.position.copy(sunTarget);
    sky.position.copy(camera.position);
    renderer.info.reset();
    if (composer) composer.render(dt);
    else renderer.render(scene, camera);
  }

  function start(onFrame, { onStats, autoQuality = true } = {}) {
    stepFn = onFrame;
    last = performance.now();
    renderer.setAnimationLoop((now) => {
      // Mobilde 120 Hz ekranlarda 60 fps sınırı pil ve GPU korur
      if (mobile && now - last < 15.5) return;
      const dt = Math.min(0.05, Math.max(0, (now - last) / 1000));
      last = now;
      if (stepFn) stepFn(dt, now / 1000);
      render(dt);
      frames++;
      frameTime += dt;
      if (now - statAt > 2000 && frameTime > 0) {
        const fps = frames / frameTime;
        if (autoQuality) {
          if (mobile) {
            lowFpsFor = fps < 45 ? lowFpsFor + 1 : 0;
            if (lowFpsFor >= 2 && pixelRatio > 0.75) { setPR(Math.max(0.75, pixelRatio - 0.25)); lowFpsFor = 0; }
            else if (fps > 58 && pixelRatio < maxPR) setPR(Math.min(maxPR, pixelRatio + 0.25));
          } else if (gfxPref === "auto") {
            gfxSlow = fps < 48 ? gfxSlow + 1 : 0;
            gfxFast = fps > 57 ? gfxFast + 1 : 0;
            const i = TIERS.indexOf(gfxTier);
            if (gfxSlow >= 2 && i > 0) {
              gfxDropped = true;
              store.set("gfx.auto", TIERS[i - 1]);
              applyGfx(TIERS[i - 1]);
              gfxSlow = 0;
            } else if (gfxFast >= 15 && !gfxDropped && i < TIERS.length - 1) {
              store.set("gfx.auto", TIERS[i + 1]);
              applyGfx(TIERS[i + 1]);
              gfxFast = 0;
            }
          }
        }
        const info = renderer.info.render;
        stats.fps = +fps.toFixed(1);
        stats.calls = info.calls;
        stats.tris = info.triangles;
        stats.pr = pixelRatio;
        stats.tier = gfxTier;
        onStats?.(stats);
        frames = 0;
        frameTime = 0;
        statAt = now;
      }
    });
  }

  function stop() {
    renderer.setAnimationLoop(null);
  }

  /** Başsız testler için çizmeden 60 Hz simülasyon adımları atar. */
  function simulate(sec, fn = stepFn, hz = 60) {
    const n = Math.round(sec * hz);
    const dt = 1 / hz;
    for (let i = 0; i < n; i++) fn?.(dt, i * dt);
    render(dt);
  }

  return {
    root, canvas, mobile, view, params, store,
    renderer, scene, camera, sky, sun, hemi, sunDir, sunTarget,
    composer, gtao, bloom, post, stats,
    gltfLoader, loadGLTF,
    render, start, stop, simulate, resize,
    setSunTarget(x, y, z) { sunTarget.set(x, y, z); },
    onQuality(fn) { qualityListeners.push(fn); fn(GFX[gfxTier], gfxTier); },
    setQuality(pref) {
      gfxPref = pref;
      store.set("gfx", pref);
      gfxSlow = gfxFast = 0;
      applyGfx(pref === "auto" ? (GFX[store.get("gfx.auto")] ? store.get("gfx.auto") : "high") : pref);
    },
    get quality() { return { pref: gfxPref, tier: gfxTier, pr: pixelRatio }; },
  };
}
