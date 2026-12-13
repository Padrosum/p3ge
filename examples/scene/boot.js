import init, { start_p3ge_scene } from "./pkg/p3ge_web.js";

const el = (id) => document.getElementById(id);

function showError(err) {
  const state = el("stat-state");
  state.textContent = "ERROR";
  state.className = "state error";
  const banner = el("error-banner");
  banner.hidden = false;
  banner.textContent = `P3GE runtime failed to initialize: ${String(err)}`;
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
  el("stat-surface").textContent = s.surfaceFormat;
  el("stat-res").textContent = `${s.width}x${s.height} (${s.dpr.toFixed(2)}x)`;
  el("stat-fps").textContent = `${s.fps.toFixed(1)}`;
  el("stat-ms").textContent = `${s.frameTimeMs.toFixed(2)} / ${s.simTimeMs.toFixed(2)} ms`;
  el("stat-steps").textContent = `${s.fixedSteps} (${s.fixedHz.toFixed(0)} Hz)`;
  el("stat-geom").textContent = `${s.drawCalls} / ${s.triangles}`;
  el("stat-mem").textContent = `${(s.wasmMemoryBytes / (1024 * 1024)).toFixed(2)} MiB`;
  el("btn-pause").textContent = s.paused ? "Resume" : "Pause";
}

async function main() {
  try {
    await init();
    await start_p3ge_scene("p3ge-canvas");
    updateHud();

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
