import init, { start_p3ge_traffic } from "./pkg/p3ge_web.js";

const el = (id) => document.getElementById(id);

// Forced-landscape mobile orientation parity (`engine/platform/orient.js`)
const orientState = { rot: false, w: window.innerWidth, h: window.innerHeight, touchVisible: false };
window.p3geOrient = orientState;

const touchState = { mode: "buttons", gas: 0, brake: 0, steer: 0, active: false };
window.p3geTouch = {
  state: touchState,
  setMode(mode) {
    if (!["buttons", "drag", "tilt"].includes(mode)) return false;
    touchState.mode = mode;
    el("btn-tm-buttons").classList.toggle("active", mode === "buttons");
    el("btn-tm-drag").classList.toggle("active", mode === "drag");
    el("btn-tm-tilt").classList.toggle("active", mode === "tilt");
    el("tc-left").hidden = mode !== "buttons";
    el("tc-right").hidden = mode !== "buttons";
    el("tc-drag-pad").hidden = mode !== "drag";
    return true;
  },
};

function updateOrient() {
  const params = new URLSearchParams(location.search);
  const isTouch = ("ontouchstart" in window) || navigator.maxTouchPoints > 0 || window.innerWidth <= 900 || params.get("touch") === "1";
  const portrait = window.innerHeight > window.innerWidth;
  const rot = isTouch && portrait;
  const shell = el("viewport-shell");
  shell.classList.toggle("rot90", rot);
  orientState.rot = rot;
  orientState.w = rot ? window.innerHeight : window.innerWidth;
  orientState.h = rot ? window.innerWidth : window.innerHeight;
  orientState.touchVisible = isTouch;
  el("touch-controls").hidden = !isTouch;
  el("stat-orient").textContent = rot ? `ROT90 (${orientState.w}×${orientState.h})` : `${orientState.w}×${orientState.h}`;
}

function pushTouchInput() {
  if (!window.p3geTraffic) return;
  if (touchState.gas > 0 || touchState.brake > 0 || Math.abs(touchState.steer) > 0.01) {
    touchState.active = true;
    window.p3geTraffic.setInput({ gas: touchState.gas, brake: touchState.brake, steer: touchState.steer, lift: 0 });
  } else if (touchState.active) {
    touchState.active = false;
    window.p3geTraffic.clearInputOverride();
  }
}

function wireTouchControls() {
  const bindHold = (id, onDown, onUp) => {
    const b = el(id);
    b.addEventListener("pointerdown", (e) => { e.preventDefault(); onDown(); pushTouchInput(); });
    b.addEventListener("pointerup", () => { onUp(); pushTouchInput(); });
    b.addEventListener("pointercancel", () => { onUp(); pushTouchInput(); });
    b.addEventListener("pointerleave", () => { onUp(); pushTouchInput(); });
  };
  bindHold("tc-left", () => { touchState.steer = 1; }, () => { touchState.steer = 0; });
  bindHold("tc-right", () => { touchState.steer = -1; }, () => { touchState.steer = 0; });
  bindHold("tc-gas", () => { touchState.gas = 1; }, () => { touchState.gas = 0; });
  bindHold("tc-brake", () => { touchState.brake = 1; }, () => { touchState.brake = 0; });

  const drag = el("tc-drag-pad");
  let startX = 0;
  let dragging = false;
  drag.addEventListener("pointerdown", (e) => { dragging = true; startX = e.clientX; });
  window.addEventListener("pointermove", (e) => {
    if (!dragging || touchState.mode !== "drag") return;
    touchState.steer = Math.max(-1, Math.min(1, (startX - e.clientX) / 55));
    pushTouchInput();
  });
  window.addEventListener("pointerup", () => {
    if (dragging) { dragging = false; touchState.steer = 0; pushTouchInput(); }
  });

  window.addEventListener("deviceorientation", (e) => {
    if (touchState.mode !== "tilt" || e.beta == null) return;
    touchState.steer = Math.max(-1, Math.min(1, -e.beta / 30));
    pushTouchInput();
  });
}

function drawMinimap() {
  if (!window.p3geTraffic) return;
  const snap = window.p3geTraffic.mapSnapshot();
  const c = el("minimap-canvas");
  const ctx = c.getContext("2d");
  const w = c.width, h = c.height;
  ctx.clearRect(0, 0, w, h);

  const scale = 0.52;
  const cx = w * 0.5, cy = h * 0.5;
  const toX = (x) => cx + x * scale;
  const toY = (z) => cy + z * scale;

  // Oval track outline
  if (snap.track && snap.track.length > 2) {
    ctx.strokeStyle = "#525b6a";
    ctx.lineWidth = 6;
    ctx.beginPath();
    snap.track.forEach((p, idx) => {
      if (idx === 0) ctx.moveTo(toX(p[0]), toY(p[1]));
      else ctx.lineTo(toX(p[0]), toY(p[1]));
    });
    ctx.closePath();
    ctx.stroke();
  }

  // Crowd dots
  for (const p of snap.peds || []) {
    ctx.fillStyle = p[2] ? "#facc15" : "#4ade80";
    ctx.fillRect(toX(p[0]) - 1, toY(p[1]) - 1, 2.5, 2.5);
  }

  // Traffic cars (magandas highlighted magenta)
  for (const car of snap.cars || []) {
    ctx.fillStyle = car[2] ? "#e879f9" : "#38bdf8";
    ctx.beginPath();
    ctx.arc(toX(car[0]), toY(car[1]), 2.6, 0, Math.PI * 2);
    ctx.fill();
  }

  // Player arrow
  ctx.save();
  ctx.translate(toX(snap.px), toY(snap.pz));
  ctx.rotate(-snap.pyaw);
  ctx.fillStyle = "#f59e0b";
  ctx.beginPath();
  ctx.moveTo(0, -6);
  ctx.lineTo(4.5, 5);
  ctx.lineTo(-4.5, 5);
  ctx.closePath();
  ctx.fill();
  ctx.restore();

  // Active speech bubbles
  const bar = el("bubble-bar");
  if (snap.bubbles && snap.bubbles.length > 0) {
    bar.hidden = false;
    bar.textContent = `💬 ${snap.bubbles[0]}`;
  } else {
    bar.hidden = true;
  }
}

function updateHud() {
  if (!window.p3geTraffic) return;
  const s = window.p3geTraffic.status();
  const st = el("stat-state");
  st.textContent = s.ready ? "RUNNING" : "INIT";
  st.className = s.ready ? "state ready" : "state booting";

  el("hud-kmh").textContent = `${Math.round(s.kmh)}`;
  el("hud-gear").textContent = `${s.gear}`;
  const rpmPct = Math.max(0, Math.min(100, (s.rpm / Math.max(1, s.redline)) * 100));
  el("hud-rpm-fill").style.width = `${rpmPct.toFixed(1)}%`;

  el("hud-traffic").textContent = `${s.trafficCount} (${s.magandaCount}M)`;
  el("hud-crowd").textContent = `${s.crowdCount} (${s.crowdPanic}!)`;
  const radioTxt = s.radioStation || "OFF";
  el("hud-radio").textContent = radioTxt;
  el("btn-radio").textContent = `Radio: ${radioTxt}`;
  el("hud-hz").textContent = `${Math.round(s.engineHz)} Hz`;

  el("stat-backend").textContent = s.backend;
  el("stat-fps").textContent = `${s.fps.toFixed(1)}`;
  el("stat-ai").textContent = `${s.trafficCount} cars (${s.magandaCount} maganda) · ${s.crowdCount} peds`;
  el("stat-geom").textContent = `${s.drawCalls} / ${s.triangles}`;
  el("btn-auto").classList.toggle("active", s.autopilot);

  drawMinimap();
}

async function main() {
  updateOrient();
  window.addEventListener("resize", updateOrient);
  wireTouchControls();

  try {
    await init();
    const params = new URLSearchParams(location.search);
    const veh = params.get("vehicle") === "atv" ? "atv" : "chopper";
    const autoDrive = params.get("auto") === "1";
    await start_p3ge_traffic("p3ge-canvas", veh, autoDrive);
    updateHud();

    el("btn-auto").addEventListener("click", () => {
      const cur = window.p3geTraffic.status().autopilot;
      window.p3geTraffic.setAutopilot(!cur);
      updateHud();
    });
    el("btn-honk").addEventListener("click", () => {
      window.p3geTraffic.honk();
      updateHud();
    });
    el("btn-radio").addEventListener("click", () => {
      window.p3geTraffic.nextRadio();
      updateHud();
    });
    el("btn-map").addEventListener("click", () => {
      el("minimap-wrap").classList.toggle("big");
    });
    window.addEventListener("keydown", (e) => {
      if (e.code === "KeyM") el("minimap-wrap").classList.toggle("big");
    });
    el("btn-tm-buttons").addEventListener("click", () => window.p3geTouch.setMode("buttons"));
    el("btn-tm-drag").addEventListener("click", () => window.p3geTouch.setMode("drag"));
    el("btn-tm-tilt").addEventListener("click", () => window.p3geTouch.setMode("tilt"));
    el("btn-reset").addEventListener("click", () => {
      window.p3geTraffic.reset();
      updateHud();
    });

    setInterval(updateHud, 80);
  } catch (err) {
    console.error(err);
    const b = el("error-banner");
    b.hidden = false;
    b.textContent = `P3GE traffic runtime error: ${String(err)}`;
  }
}

main();
