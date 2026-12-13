import init, { start_p3ge_scene } from "./pkg/p3ge_web.js";

const el = (id) => document.getElementById(id);

const ASSETS = {
  chopper: "../drive/assets/chopper.glb",
  atv: "../drive/assets/atv.glb",
};

function showError(err) {
  const state = el("stat-state");
  state.textContent = "ERROR";
  state.className = "state error";
  const banner = el("error-banner");
  banner.hidden = false;
  banner.textContent = `P3GE runtime error: ${String(err)}`;
}

function syncButtons(s) {
  el("btn-chopper").classList.toggle("active", s.assetName.includes("chopper"));
  el("btn-atv").classList.toggle("active", s.assetName.includes("atv"));
  el("btn-cam-orbit").classList.toggle("active", s.cameraMode === "orbit");
  el("btn-cam-chase").classList.toggle("active", s.cameraMode === "chase");
  el("btn-cam-target").classList.toggle("active", s.cameraMode === "target");
  el("btn-pause").textContent = s.paused ? "Resume" : "Pause";
}

function updateHud() {
  if (!window.p3geRust) return;
  const s = window.p3geRust.status();
  const state = el("stat-state");
  if (s.paused) {
    state.textContent = "PAUSED";
    state.className = "state paused";
  } else if (s.ready) {
    state.textContent = "RUNNING";
    state.className = "state ready";
  }
  el("stat-backend").textContent = s.backend;
  el("stat-adapter").textContent = s.adapter;
  el("stat-adapter").title = s.adapter;
  const badge = s.assetValid ? "PASS" : "WARN";
  el("stat-asset").textContent = `${s.assetName} · ${badge} (${s.boneCount}b/${s.clipCount}c)`;
  el("stat-cam").textContent = s.cameraMode.toUpperCase();
  el("stat-res").textContent = `${s.width}x${s.height} (${s.dpr.toFixed(2)}x)`;
  el("stat-fps").textContent = `${s.fps.toFixed(1)}`;
  el("stat-ms").textContent = `${s.frameTimeMs.toFixed(2)} / ${s.simTimeMs.toFixed(2)} ms`;
  el("stat-steps").textContent = `${s.fixedSteps} (${s.fixedHz.toFixed(0)} Hz)`;
  el("stat-geom").textContent = `${s.drawCalls} / ${s.culledDraws} / ${s.triangles}`;
  el("stat-mem").textContent = `${(s.wasmMemoryBytes / (1024 * 1024)).toFixed(2)} MiB`;
  syncButtons(s);
}

async function switchAsset(key) {
  if (!window.p3geRust) return;
  try {
    await window.p3geRust.loadAsset(ASSETS[key]);
    updateHud();
  } catch (err) {
    console.error(err);
    showError(err);
  }
}

async function main() {
  try {
    await init();
    const params = new URLSearchParams(location.search);
    const startKey = params.get("asset") === "atv" ? "atv" : "chopper";
    await start_p3ge_scene("p3ge-canvas", ASSETS[startKey]);
    updateHud();

    el("btn-chopper").addEventListener("click", () => switchAsset("chopper"));
    el("btn-atv").addEventListener("click", () => switchAsset("atv"));
    el("btn-cam-orbit").addEventListener("click", () => {
      window.p3geRust.setCameraMode("orbit");
      updateHud();
    });
    el("btn-cam-chase").addEventListener("click", () => {
      window.p3geRust.setCameraMode("chase");
      updateHud();
    });
    el("btn-cam-target").addEventListener("click", () => {
      window.p3geRust.setCameraMode("target");
      updateHud();
    });
    el("btn-pause").addEventListener("click", () => {
      const s = window.p3geRust.status();
      window.p3geRust.setPaused(!s.paused);
      updateHud();
    });
    el("btn-step").addEventListener("click", () => {
      window.p3geRust.setPaused(true);
      window.p3geRust.stepFixed(1);
      updateHud();
    });
    el("btn-reset").addEventListener("click", () => {
      window.p3geRust.resetCamera();
    });

    setInterval(updateHud, 120);
  } catch (err) {
    console.error(err);
    showError(err);
  }
}

main();
