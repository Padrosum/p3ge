import init, { start_p3ge_vehicle } from "./pkg/p3ge_web.js";

const el = (id) => document.getElementById(id);

function showError(err) {
  const state = el("stat-state");
  state.textContent = "ERROR";
  state.className = "state error";
  const banner = el("error-banner");
  banner.hidden = false;
  banner.textContent = `P3GE vehicle runtime error: ${String(err)}`;
}

function renderWheels(s) {
  const host = el("hud-wheels");
  const isDyn = s.physicsModel === "dynamic";
  host.hidden = !isDyn;
  if (!isDyn) return;
  const labels = s.quad ? ["FL", "FR", "RL", "RR"] : ["FRONT", "REAR"];
  if (host.childElementCount !== labels.length) {
    host.innerHTML = labels
      .map(
        (lb, i) =>
          `<div class="wheel-bar"><span>${lb}</span><div class="wheel-track"><div id="wf-${i}" class="wheel-fill"></div></div></div>`
      )
      .join("");
  }
  s.wheels.forEach((w, i) => {
    const bar = el(`wf-${i}`);
    if (bar) {
      bar.style.width = `${Math.round(Math.max(0, Math.min(1, w.compression)) * 100)}%`;
      bar.style.background = w.contact ? "#4fa6d9" : "#d9821e";
    }
  });
}

function updateHud() {
  if (!window.p3geVehicle) return;
  const s = window.p3geVehicle.status();

  const state = el("stat-state");
  state.textContent = s.ready ? "RUNNING" : "INIT";
  state.className = s.ready ? "state ready" : "state booting";

  el("hud-kmh").textContent = `${Math.round(s.kmh)}`;
  el("hud-gear").textContent = s.crashed ? "X" : s.reverse ? "R" : `${s.gear}`;
  const rpmPct = Math.max(0, Math.min(100, (s.rpm / Math.max(1, s.redline)) * 100));
  el("hud-rpm-fill").style.width = `${rpmPct.toFixed(1)}%`;
  el("hud-rpm").textContent = `${Math.round(s.rpm)}`;
  el("hud-lean").textContent = `${s.leanDeg.toFixed(1)}°`;
  el("hud-pitch").textContent = `${s.pitchDeg.toFixed(1)}°`;

  const flag = el("hud-flag");
  if (s.crashed) {
    flag.textContent = "CRASHED";
    flag.className = "flag danger";
  } else if (s.airborne) {
    flag.textContent = "AIRBORNE";
    flag.className = "flag warn";
  } else if (s.pitchDeg > 4.0) {
    flag.textContent = "WHEELIE";
    flag.className = "flag warn";
  } else if (s.reverse) {
    flag.textContent = "REVERSE";
    flag.className = "flag warn";
  } else {
    flag.textContent = "GROUND";
    flag.className = "flag";
  }
  renderWheels(s);

  el("stat-backend").textContent = s.backend;
  el("stat-phys").textContent = s.physicsModel === "dynamic" ? "DynamicSim" : "LegacyCompat";
  el("stat-fps").textContent = `${s.fps.toFixed(1)}`;
  el("stat-steps").textContent = `${s.fixedSteps} (${s.fixedHz.toFixed(0)} Hz)`;
  el("stat-geom").textContent = `${s.drawCalls} / ${s.culledDraws} / ${s.triangles}`;
  el("stat-mem").textContent = `${(s.wasmMemoryBytes / (1024 * 1024)).toFixed(2)} MiB`;

  el("btn-chopper").classList.toggle("active", !s.quad);
  el("btn-atv").classList.toggle("active", s.quad);
  el("btn-phys-legacy").classList.toggle("active", s.physicsModel === "legacy");
  el("btn-phys-dynamic").classList.toggle("active", s.physicsModel === "dynamic");
  el("btn-cam-chase").classList.toggle("active", s.cameraMode === "chase");
  el("btn-cam-orbit").classList.toggle("active", s.cameraMode === "orbit");
  el("btn-cam-target").classList.toggle("active", s.cameraMode === "target");
}

async function main() {
  try {
    await init();
    const params = new URLSearchParams(location.search);
    const startVeh = params.get("vehicle") === "atv" ? "atv" : "chopper";
    await start_p3ge_vehicle("p3ge-canvas", startVeh);
    updateHud();

    el("btn-chopper").addEventListener("click", async () => {
      await window.p3geVehicle.switchVehicle("chopper");
      updateHud();
    });
    el("btn-atv").addEventListener("click", async () => {
      await window.p3geVehicle.switchVehicle("atv");
      updateHud();
    });
    el("btn-phys-legacy").addEventListener("click", () => {
      window.p3geVehicle.setPhysicsModel("legacy");
      updateHud();
    });
    el("btn-phys-dynamic").addEventListener("click", () => {
      window.p3geVehicle.setPhysicsModel("dynamic");
      updateHud();
    });
    el("btn-cam-chase").addEventListener("click", () => {
      window.p3geVehicle.setCameraMode("chase");
      updateHud();
    });
    el("btn-cam-orbit").addEventListener("click", () => {
      window.p3geVehicle.setCameraMode("orbit");
      updateHud();
    });
    el("btn-cam-target").addEventListener("click", () => {
      window.p3geVehicle.setCameraMode("target");
      updateHud();
    });
    el("btn-reset").addEventListener("click", () => {
      window.p3geVehicle.reset();
      updateHud();
    });

    setInterval(updateHud, 80);
  } catch (err) {
    console.error(err);
    showError(err);
  }
}

main();
