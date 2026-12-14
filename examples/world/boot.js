import init, { start_p3ge_world } from "./pkg/p3ge_web.js";

const el = (id) => document.getElementById(id);

function showError(err) {
  const state = el("stat-state");
  state.textContent = "ERROR";
  state.className = "state error";
  const banner = el("error-banner");
  banner.hidden = false;
  banner.textContent = `P3GE world runtime error: ${String(err)}`;
}

function updateHud() {
  if (!window.p3geWorld) return;
  const s = window.p3geWorld.status();

  const state = el("stat-state");
  state.textContent = s.ready ? "RUNNING" : "INIT";
  state.className = s.ready ? "state ready" : "state booting";

  el("hud-kmh").textContent = `${Math.round(s.kmh)}`;
  el("hud-gear").textContent = s.crashed ? "X" : `${s.gear}`;
  const rpmPct = Math.max(0, Math.min(100, (s.rpm / Math.max(1, s.redline)) * 100));
  el("hud-rpm-fill").style.width = `${rpmPct.toFixed(1)}%`;
  el("hud-surf").textContent = String(s.surface || "asphalt").toUpperCase();
  el("hud-track").textContent = `${s.trackIdx} / ${s.trackCount}`;
  el("hud-dummies").textContent = `${s.dummyCount} (${s.dummyHitCount} hit)`;

  const rider = el("hud-rider");
  if (s.riderSettled) {
    rider.textContent = "SETTLED";
    rider.className = "flag warn";
  } else if (s.riderRagdoll) {
    rider.textContent = "RAGDOLL";
    rider.className = "flag danger";
  } else {
    rider.textContent = "RIDING";
    rider.className = "flag";
  }

  el("stat-backend").textContent = s.backend;
  el("stat-fps").textContent = `${s.fps.toFixed(1)}`;
  el("stat-steps").textContent = `${s.fixedSteps} (${s.fixedHz.toFixed(0)} Hz)`;
  el("stat-geom").textContent = `${s.drawCalls} / ${s.culledDraws} / ${s.triangles}`;
  el("stat-p5").textContent = `${s.qualityTier.toUpperCase()} ${s.shadowCascades}×${s.shadowRes} · ${s.grassInstances}g · ${s.activeParticles}fx`;
  el("stat-layers").textContent = `${s.riderLayers} + skin`;
  el("stat-mem").textContent = `${(s.wasmMemoryBytes / (1024 * 1024)).toFixed(2)} MiB`;

  el("btn-q-low").classList.toggle("active", s.qualityTier === "low");
  el("btn-q-med").classList.toggle("active", s.qualityTier === "med");
  el("btn-q-high").classList.toggle("active", s.qualityTier === "high");

  el("btn-chopper").classList.toggle("active", !s.quad);
  el("btn-atv").classList.toggle("active", s.quad);
  el("btn-phys-legacy").classList.toggle("active", s.physicsModel === "legacy");
  el("btn-phys-dynamic").classList.toggle("active", s.physicsModel === "dynamic");
  el("btn-cam-chase").classList.toggle("active", s.cameraMode === "chase");
  el("btn-cam-orbit").classList.toggle("active", s.cameraMode === "orbit");
  el("btn-cam-target").classList.toggle("active", s.cameraMode === "target");
  el("btn-debug").classList.toggle("active", s.debugDraw);
}

async function main() {
  try {
    await init();
    const params = new URLSearchParams(location.search);
    const startVeh = params.get("vehicle") === "atv" ? "atv" : "chopper";
    await start_p3ge_world("p3ge-canvas", startVeh);
    updateHud();

    el("btn-chopper").addEventListener("click", async () => {
      await window.p3geWorld.switchVehicle("chopper");
      updateHud();
    });
    el("btn-atv").addEventListener("click", async () => {
      await window.p3geWorld.switchVehicle("atv");
      updateHud();
    });
    el("btn-phys-legacy").addEventListener("click", () => {
      window.p3geWorld.setPhysicsModel("legacy");
      updateHud();
    });
    el("btn-phys-dynamic").addEventListener("click", () => {
      window.p3geWorld.setPhysicsModel("dynamic");
      updateHud();
    });
    el("btn-cam-chase").addEventListener("click", () => {
      window.p3geWorld.setCameraMode("chase");
      updateHud();
    });
    el("btn-cam-orbit").addEventListener("click", () => {
      window.p3geWorld.setCameraMode("orbit");
      updateHud();
    });
    el("btn-cam-target").addEventListener("click", () => {
      window.p3geWorld.setCameraMode("target");
      updateHud();
    });
    el("btn-q-low").addEventListener("click", () => {
      window.p3geWorld.setQualityTier("low");
      updateHud();
    });
    el("btn-q-med").addEventListener("click", () => {
      window.p3geWorld.setQualityTier("med");
      updateHud();
    });
    el("btn-q-high").addEventListener("click", () => {
      window.p3geWorld.setQualityTier("high");
      updateHud();
    });
    el("btn-dummy").addEventListener("click", () => {
      window.p3geWorld.spawnDummy(14.0);
      updateHud();
    });
    el("btn-crash").addEventListener("click", () => {
      window.p3geWorld.triggerCrash();
      updateHud();
    });
    el("btn-debug").addEventListener("click", () => {
      window.p3geWorld.toggleDebug();
      updateHud();
    });
    el("btn-reset").addEventListener("click", () => {
      window.p3geWorld.reset();
      updateHud();
    });

    setInterval(updateHud, 80);
  } catch (err) {
    console.error(err);
    showError(err);
  }
}

main();
