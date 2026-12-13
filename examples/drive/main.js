// P3GE sürüş örneği: prosedürel oval pist + çimen + 2 Blender aracı
// (Chopper ve ATV 450), takip/serbest/vitrin kamerası, WebAudio motor sesi,
// parçacık efektleri, otopilot, küçük harita, mobil dokunmatik kontroller,
// sentez radyo ve ragdoll'lu çarpışma mankenleri (kanlı).
import * as THREE from "three";
import {
  createApp, ChaseCamera, Input, mountTouchControls,
  Vehicle, EngineSound, Autopilot, World, Track,
  Fx, Grass, detailWorld, Sfx, Minimap, Radio, Body, BodyJoint, Blood,
} from "p3ge";

const $ = (id) => document.getElementById(id);

// 1. Motor çekirdeği
const app = createApp({
  canvas: $("view"),
  root: $("app"),
  dracoPath: "../../vendor/three/addons/libs/draco/",
  storagePrefix: "p3ge.drive",
});

// Mobilde dokunmatik kontrolleri oluştur (Input'tan önce)
const touchEl = mountTouchControls(app.root);
if (!app.mobile) touchEl.hidden = true;
const input = new Input();

// 2. Prosedürel test pisti (oval döngü + zemin + bariyer direkleri)
function buildCircuit() {
  const N = 240;
  const rx = 125, rz = 78; // yarı eksenler (m)
  const hw = 7.5; // yol yarı genişliği
  const pts = [];
  for (let i = 0; i < N; i++) {
    const a = (i / N) * Math.PI * 2;
    pts.push([Math.cos(a) * rx, Math.sin(a) * rz]);
  }
  let length = 0;
  for (let i = 0; i < N; i++) {
    const a = pts[i], b = pts[(i + 1) % N];
    length += Math.hypot(b[0] - a[0], b[1] - a[1]);
  }

  // Yol şeridi ağı (Road + çimen zemin Grass -> detailWorld ve Grass otomatik işler)
  const group = new THREE.Group();
  group.name = "DemoWorld";

  const groundGeo = new THREE.PlaneGeometry(600, 600, 24, 24);
  groundGeo.rotateX(-Math.PI / 2);
  const groundMat = new THREE.MeshStandardMaterial({ name: "Grass", color: "#3d5e31", roughness: 0.92 });
  const groundMesh = new THREE.Mesh(groundGeo, groundMat);
  groundMesh.name = "Grass";
  groundMesh.position.y = -0.02;
  groundMesh.receiveShadow = true;
  group.add(groundMesh);

  // Asfalt halka geometrisi
  const pos = [], uvs = [], idx = [];
  let acc = 0;
  for (let i = 0; i <= N; i++) {
    const a = pts[i % N];
    const prev = pts[(i - 1 + N) % N];
    const next = pts[(i + 1) % N];
    if (i > 0) acc += Math.hypot(a[0] - prev[0], a[1] - prev[1]);
    let tx = next[0] - prev[0], tz = next[1] - prev[1];
    const L = Math.hypot(tx, tz) || 1;
    tx /= L; tz /= L;
    const nx = tz, nz = -tx;
    pos.push(a[0] - nx * hw, 0.01, a[1] - nz * hw);
    pos.push(a[0] + nx * hw, 0.01, a[1] + nz * hw);
    uvs.push(0, acc * 0.1, 1, acc * 0.1);
    if (i < N) {
      const k = i * 2;
      idx.push(k, k + 2, k + 1, k + 1, k + 2, k + 3);
    }
  }
  const roadGeo = new THREE.BufferGeometry();
  roadGeo.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
  roadGeo.setAttribute("uv", new THREE.Float32BufferAttribute(uvs, 2));
  roadGeo.setIndex(idx);
  roadGeo.computeVertexNormals();
  const roadMat = new THREE.MeshStandardMaterial({ name: "Asphalt", color: "#2b2c32", roughness: 0.85 });
  const roadMesh = new THREE.Mesh(roadGeo, roadMat);
  roadMesh.name = "Road";
  roadMesh.receiveShadow = true;
  group.add(roadMesh);

  // Başlangıç çizgisi ve pist kenarı işaret direkleri
  const startMat = new THREE.MeshStandardMaterial({ color: "#eef0f6", roughness: 0.6 });
  const startLine = new THREE.Mesh(new THREE.BoxGeometry(hw * 2, 0.025, 1.4), startMat);
  startLine.position.set(pts[0][0], 0.02, pts[0][1]);
  startLine.receiveShadow = true;
  group.add(startLine);

  const postGeo = new THREE.CylinderGeometry(0.14, 0.14, 1.1, 8);
  const postMat = new THREE.MeshStandardMaterial({ color: "#e67e22", roughness: 0.5 });
  const posts = new THREE.InstancedMesh(postGeo, postMat, N / 2);
  posts.castShadow = !app.mobile;
  const dummy = new THREE.Object3D();
  const trees = [];
  let pi = 0;
  for (let i = 0; i < N; i += 4) {
    const a = pts[i], prev = pts[(i - 1 + N) % N], next = pts[(i + 1) % N];
    let tx = next[0] - prev[0], tz = next[1] - prev[1];
    const L = Math.hypot(tx, tz) || 1;
    const nx = tz / L, nz = -tx / L;
    for (const s of [-1, 1]) {
      const px = a[0] + nx * (hw + 1.4) * s;
      const pz = a[1] + nz * (hw + 1.4) * s;
      dummy.position.set(px, 0.55, pz);
      dummy.updateMatrix();
      posts.setMatrixAt(pi++, dummy.matrix);
      trees.push([px, pz, 0.35]);
    }
  }
  posts.count = pi;
  group.add(posts);

  // İlk nokta teğetinden başlangıç yönü (three.js: yaw=0 -> -Z)
  const p0 = pts[0], p1 = pts[1];
  const yaw = Math.atan2(-(p1[0] - p0[0]), -(p1[1] - p0[1]));
  const trackData = {
    points: pts,
    half_width: hw,
    asphalt: hw + 1.0,
    barrier: hw + 1.5,
    length,
    spawn: { position: [p0[0], 0, p0[1]], yaw },
  };
  const worldData = {
    bounds: [-160, -110, 160, 110],
    flat: [-300, -300, 300, 300],
    solids: [],
    walls: [],
    lots: [],
    roads: [],
    trees,
    ribbons: [{ pts: [...pts, pts[0]].map(([x, z]) => [x, z, 0]), hw, surf: Array(N).fill("asphalt"), cap: [0, 0] }],
  };
  return { group, trackData, worldData };
}

const { group: worldScene, trackData, worldData } = buildCircuit();
app.scene.add(worldScene);
const world = new World(worldData);
const track = new Track(trackData);

// Prosedürel PBR dokular ve çimen sapları
const texReady = app.params.has("notex")
  ? Promise.resolve(null)
  : detailWorld(worldScene, { mobile: app.mobile, anisotropy: app.renderer.capabilities.getMaxAnisotropy() });
const grass = app.params.has("nograss") ? null : new Grass(app.scene, worldScene, world, { mobile: app.mobile, shadows: !app.mobile });
app.onQuality((q) => grass?.setQuality(q.detail));

// 3. Araç tanımları (blender/examples/chopper.py ve atv.py çıktıları)
const SPECS = {
  chopper: {
    id: "chopper", name: "Chopper", url: "./assets/chopper.glb",
    phys: { top: 47, accel: 6.2, brake: 10, agility: 4.6, maxLean: 34, cgB: 0.8, cgH: 0.6, redline: 5600, idle: 850, engine: "vtwin" },
  },
  atv: {
    id: "atv", name: "ATV 450", url: "./assets/atv.glb", quad: true,
    phys: { top: 36, accel: 6.4, brake: 10.5, agility: 6.0, maxLean: 38, cgB: 0.65, cgH: 0.55, redline: 8200, idle: 1100, engine: "single" },
  },
};

const engine = new EngineSound();
const sfx = new Sfx(engine);
const fx = app.params.has("nofx") ? null : new Fx(app.scene, { groundAt: (x, z) => world.groundAt(x, z), sfx, mobile: app.mobile, root: app.root, canvas: app.canvas });
const pilot = new Autopilot(track);
const minimap = new Minimap($("minimap"), track, world, { pois: [], view: 150 });
const cam = new ChaseCamera(app.camera, app.canvas, {
  mobile: app.mobile,
  groundAt: (x, z) => world.groundAt(x, z),
  clampRay: (ax, az, bx, bz, y) => world.clampCamera(ax, az, bx, bz, y),
});

const radio = new Radio(engine);
const blood = app.params.has("nogore") ? null : new Blood(app.scene, (x, z) => world.groundAt(x, z), { mobile: app.mobile });

// Çarpışma mankenleri: ayakta durur, araç çarpınca ragdoll olur ve kanar
const dummies = [];
function spawnDummy(ahead = 14) {
  if (!vehicle) return null;
  const p = vehicle.object.position;
  const fx_ = -Math.sin(vehicle.yaw), fz = -Math.cos(vehicle.yaw);
  const x = p.x + fx_ * ahead, z = p.z + fz * ahead;
  const body = new Body(app.scene, { shirt: "#f0b020", pants: "#2a2a30" }, { shadows: !app.mobile });
  body.pose({ amp: 0 });
  body.place(x, world.groundAt(x, z), z, vehicle.yaw + Math.PI);
  body.render();
  const d = { body, x, z, hit: false };
  dummies.push(d);
  if (dummies.length > 6) {
    const old = dummies.shift();
    blood?.forget(old.body);
    old.body.dispose(app.scene);
  }
  return d;
}
function updateDummies(dt) {
  const p = vehicle.object.position;
  for (const d of dummies) {
    if (!d.hit && vehicle.speed > 3 && Math.hypot(d.x - p.x, d.z - p.z) < 1.3) {
      d.hit = true;
      const vx = -Math.sin(vehicle.yaw) * vehicle.speed, vz = -Math.cos(vehicle.yaw) * vehicle.speed;
      d.body.toRagdoll({ x: vx * 0.8, y: 2.5 + vehicle.speed * 0.12, z: vz * 0.8 });
      const n = Math.hypot(vx, vz) || 1;
      const dir = { x: vx / n, y: 0.35, z: vz / n };
      d.body.impulse(BodyJoint.pelvis, dir, vehicle.speed * 0.35);
      if (blood) {
        const pel = d.body.joint(BodyJoint.pelvis);
        blood.burst(pel.x, pel.y + 0.2, pel.z, dir, Math.round(12 + vehicle.speed * 1.4), 0.6 + vehicle.speed / 20);
        blood.pool(d.body);
      }
      sfx.carCrash(0.25 + Math.min(0.5, vehicle.speed / 40));
      cam.kick(0.5);
    }
    if (d.hit) {
      d.body.step(dt, world);
      d.body.render();
    }
  }
  blood?.update(dt);
}

input.firstGesture = () => {
  engine.start();
  if (vehicle) engine.setEngine(vehicle.phys.engine);
};

const cache = new Map();
const loadVehicle = (id) => {
  if (!cache.has(id)) cache.set(id, app.loadGLTF(SPECS[id].url));
  return cache.get(id);
};

let currentId = app.params.get("vehicle") === "atv" ? "atv" : "chopper";
let auto = app.params.has("auto");
let vehicle = null;

async function switchVehicle(id) {
  currentId = SPECS[id] ? id : "chopper";
  const gltf = await loadVehicle(currentId);
  const prevPos = vehicle ? vehicle.object.position.clone() : null;
  const prevYaw = vehicle ? vehicle.yaw : trackData.spawn.yaw;
  if (vehicle) app.scene.remove(vehicle.object);
  vehicle = new Vehicle(gltf, SPECS[currentId]);
  app.scene.add(vehicle.object);
  if (prevPos) vehicle.place(prevPos.x, prevPos.z, prevYaw);
  else resetVehicle();
  engine.setEngine(vehicle.phys.engine);
  $("veh-label").textContent = SPECS[currentId].name;
  cam.update(0, vehicle, true);
}

function resetVehicle() {
  if (!vehicle) return;
  fx?.clear();
  const sp = trackData.spawn;
  vehicle.place(sp.position[0], sp.position[2], sp.yaw);
  track.reset(sp.position[0], sp.position[2]);
  cam.resetFree(true);
  cam.update(0, vehicle, true);
}

// Düğmeler ve kısayollar
const syncButtons = () => {
  $("btn-auto").classList.toggle("on", auto);
  $("btn-cam").textContent = cam.mode === "orbit" ? "Vitrin" : "Takip";
  $("btn-cam").classList.toggle("on", cam.mode === "orbit");
};
$("btn-veh").addEventListener("click", () => switchVehicle(currentId === "chopper" ? "atv" : "chopper"));
$("btn-cam").addEventListener("click", () => { cam.mode = cam.mode === "chase" ? "orbit" : "chase"; syncButtons(); });
$("btn-auto").addEventListener("click", () => { auto = !auto; syncButtons(); });
$("btn-reset").addEventListener("click", resetVehicle);
addEventListener("keydown", (e) => {
  if (e.code === "KeyV") switchVehicle(currentId === "chopper" ? "atv" : "chopper");
  if (e.code === "KeyC") { cam.mode = cam.mode === "chase" ? "orbit" : "chase"; syncButtons(); }
  if (e.code === "KeyP") { auto = !auto; syncButtons(); }
  if (e.code === "KeyR") resetVehicle();
  if (e.code === "KeyB") spawnDummy();
  if (e.code === "KeyQ") cycleRadio();
});
function cycleRadio() {
  engine.start();
  const s = radio.cycle();
  $("btn-radio").textContent = s ? s.name : "Radyo";
  $("btn-radio").classList.toggle("on", !!s);
  return s?.name ?? null;
}
$("btn-dummy").addEventListener("click", () => spawnDummy());
$("btn-radio").addEventListener("click", cycleRadio);

// İlk yükleme
await switchVehicle(currentId);
// Diğer aracı arka planda hazırla
loadVehicle(currentId === "chopper" ? "atv" : "chopper").catch(() => {});
syncButtons();
$("loading").classList.add("done");

// 4. Ana adım ve çizim döngüsü
function step(dt, t = 0) {
  if (!vehicle) return;
  if (auto) pilot.drive(vehicle, input, dt);
  else input.update(dt);
  vehicle.update(dt, input);

  const p = vehicle.object.position;
  const hit = world.collideBike(p.x, p.z, vehicle.radius);
  if (hit) {
    p.x = hit.x;
    p.z = hit.z;
    if (vehicle.speed > 2) {
      vehicle.hitWall(-hit.nz, hit.nx);
      cam.kick(0.6);
    }
  }
  const loc = track.locate(p.x, p.z);
  const surf = Math.abs(loc.lateral) <= track.asphalt ? "asphalt" : "grass";
  vehicle.rough = surf === "grass" ? 0.65 : 0;
  p.y = world.groundAt(p.x, p.z) + 0.02;

  updateDummies(dt);
  radio.setLevel(1);
  fx?.update(dt, vehicle, input, surf, true);
  fx?.setViewport(app.view.h, app.renderer.getPixelRatio());
  fx?.draw(dt, vehicle.speed * 3.6, true);
  grass?.update(t, app.camera.position, p);
  engine.update(vehicle.rpm, vehicle.throttle, vehicle.speed);
  app.setSunTarget(p.x, p.y, p.z);
  cam.update(dt, vehicle);

  // HUD
  const kmh = Math.round(vehicle.speed * 3.6);
  $("kmh").textContent = String(kmh);
  $("gear").textContent = vehicle.reverse ? "R" : kmh < 1 && vehicle.throttle < 0.05 ? "N" : String(vehicle.gear);
  const rev = Math.min(1, Math.max(0, (vehicle.rpm - vehicle.phys.idle) / (vehicle.phys.redline - vehicle.phys.idle)));
  const bar = $("revbar");
  bar.firstElementChild.style.width = `${(rev * 100).toFixed(1)}%`;
  bar.classList.toggle("red", rev > 0.88);
  minimap.draw(p.x, p.z, vehicle.yaw);
}

app.start(step, {
  onStats: (s) => { $("fps").textContent = `${Math.round(s.fps)} fps`; },
});

// Başsız test ve hata ayıklama köprüsü
window.p3ge = {
  app, world, track, cam, input, fx, grass, texReady,
  get vehicle() { return vehicle; },
  radio, blood, dummies, spawnDummy, cycleRadio,
  switchVehicle,
  resetVehicle,
  setAuto(v) { auto = !!v; syncButtons(); },
  setCamMode(m) { cam.mode = m; syncButtons(); },
  simulate(sec) {
    let maxKmh = 0;
    app.simulate(sec, (dt, t) => {
      step(dt, t);
      maxKmh = Math.max(maxKmh, vehicle.speed * 3.6);
    });
    return {
      vehicle: currentId,
      kmh: Math.round(vehicle.speed * 3.6),
      maxKmh: Math.round(maxKmh),
      idx: track.idx,
      pos: [vehicle.object.position.x, vehicle.object.position.z].map((v) => +v.toFixed(1)),
    };
  },
};
