// Ara sahne oynatıcısı: Blender'dan dışa aktarılmış, sahne animasyonlu ve
// kameralı bir GLB'yi oynatır. Tüm klipler bir kez oynar, GLB'deki ilk kamera
// oyun kamerasına kopyalanır, zamanlı altyazılar `onLine` ile verilir.
//
//   const cut = new Cutscene({ scene, camera, load: app.loadGLTF });
//   await cut.play({
//     url: "./assets/cutscene.glb",
//     lines: [[0.4, "Başkan", "Hoş geldin!"], [3.2, "Başkan", "..."]],
//     place: (root) => root.position.set(10, 0, -4),
//     onLine: (who, text) => { sub.textContent = `${who}: ${text}`; speak(text); },
//     onEnd: () => { ... },
//   });
//   // ana döngüde: if (cut.active) cut.update(dt);   atlamak için: cut.stop()
//
// Blender tarafı (README, "Ara sahneler"): kök boş nesne, TRACK_TO kamera
// `nla.bake` ile pişirilir, export_animation_mode="SCENE", export_cameras=True.
import * as THREE from "three";

const _s = new THREE.Vector3();

export class Cutscene {
  /** load: url -> Promise<gltf> (ör. createApp().loadGLTF) */
  constructor({ scene, camera, load }) {
    this.scene = scene;
    this.camera = camera;
    this.load = load;
    this.cur = null;
    this.loading = false;
    this.skipAsked = false;
  }

  get active() { return !!this.cur || this.loading; }
  get time() { return this.cur?.t ?? 0; }
  get duration() { return this.cur?.dur ?? 0; }

  async play({ url, lines = [], place, onLine, onEnd, shadows = true, tail = 0.8 }) {
    if (this.active) return false;
    this.loading = true;
    this.skipAsked = false;
    let gltf;
    try {
      gltf = await this.load(url);
    } finally {
      this.loading = false;
    }
    const root = gltf.scene;
    place?.(root);
    if (shadows) root.traverse((o) => { if (o.isMesh) { o.castShadow = true; o.receiveShadow = true; } });
    this.scene.add(root);
    const mixer = new THREE.AnimationMixer(root);
    let dur = 0;
    for (const clip of gltf.animations) {
      const a = mixer.clipAction(clip);
      a.setLoop(THREE.LoopOnce, 1);
      a.clampWhenFinished = true;
      a.play();
      dur = Math.max(dur, clip.duration);
    }
    let camObj = null;
    root.traverse((o) => { if (o.isCamera && !camObj) camObj = o; });
    const fov0 = this.camera.fov;
    if (camObj) {
      this.camera.fov = camObj.fov;
      this.camera.updateProjectionMatrix();
    }
    this.cur = { root, mixer, camObj, fov0, dur, tail, t: 0, line: -1, lines, onLine, onEnd };
    if (this.skipAsked) this.stop();
    else this.update(0);
    return true;
  }

  /** Zamanı ilerlet; bitince kendiliğinden kapanır. Biterse false döner. */
  update(dt) {
    const c = this.cur;
    if (!c) return false;
    c.t += dt;
    c.mixer.update(dt);
    c.root.updateMatrixWorld(true);
    if (c.camObj) c.camObj.matrixWorld.decompose(this.camera.position, this.camera.quaternion, _s);
    const i = c.lines.findLastIndex((l) => c.t >= l[0]);
    if (i !== c.line) {
      c.line = i;
      const l = c.lines[i];
      if (l) c.onLine?.(l[1], l[2], i);
    }
    if (c.t > c.dur + c.tail) { this.stop(); return false; }
    return true;
  }

  /** Sahneyi bitir (atla): kamera alanı geri gelir, onEnd çağrılır */
  stop() {
    const c = this.cur;
    if (!c) { this.skipAsked = this.loading; return; }
    this.cur = null;
    c.mixer.stopAllAction();
    this.scene.remove(c.root);
    this.camera.fov = c.fov0;
    this.camera.updateProjectionMatrix();
    c.onEnd?.();
  }
}
