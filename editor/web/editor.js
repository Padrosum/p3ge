import init, { start_p3ge_editor } from "./pkg/p3ge_web.js";

const el = (id) => document.getElementById(id);
const fpsHistory = [];
let lastSceneSig = "";
let lastConsoleLen = -1;

// OPFS project storage with automatic localStorage fallback
async function saveToOpfs(jsonText) {
  try {
    if (navigator.storage && navigator.storage.getDirectory) {
      const root = await navigator.storage.getDirectory();
      const fh = await root.getFileHandle("p3ge.project.json", { create: true });
      const w = await fh.createWritable();
      await w.write(jsonText);
      await w.close();
      return "OPFS";
    }
  } catch (_) {}
  localStorage.setItem("p3ge.project.json", jsonText);
  return "localStorage";
}

async function loadFromOpfs() {
  try {
    if (navigator.storage && navigator.storage.getDirectory) {
      const root = await navigator.storage.getDirectory();
      const fh = await root.getFileHandle("p3ge.project.json");
      const file = await fh.getFile();
      return await file.text();
    }
  } catch (_) {}
  return localStorage.getItem("p3ge.project.json");
}

window.p3geEditorStorage = { saveToOpfs, loadFromOpfs };

function renderHierarchy(scene, selectedId) {
  const filter = (el("hier-filter").value || "").trim().toLowerCase();
  const ul = el("hier-list");
  ul.innerHTML = "";
  for (const ent of scene.entities || []) {
    if (filter && !ent.name.toLowerCase().includes(filter) && !ent.kind.includes(filter)) continue;
    const li = document.createElement("li");
    if (ent.id === selectedId) li.className = "selected";
    li.innerHTML = `<span>${ent.name}</span><span class="kind-tag">${ent.kind}</span>`;
    li.addEventListener("click", () => {
      window.p3geEditor.selectEntity(ent.id);
      refreshPanels(true);
    });
    ul.appendChild(li);
  }
}

function renderInspector(scene, selectedId) {
  const body = el("insp-body");
  const ent = (scene.entities || []).find((e) => e.id === selectedId);
  el("insp-id").textContent = ent ? `#${ent.id} (${ent.kind})` : "#—";
  if (!ent) {
    body.innerHTML = `<p class="muted">Select an entity in Hierarchy or Viewport.</p>`;
    return;
  }

  const commit = (mutator) => {
    const clone = structuredClone(ent);
    mutator(clone);
    window.p3geEditor.updateEntityJson(JSON.stringify(clone));
    refreshPanels(true);
  };

  body.innerHTML = `
    <div class="insp-group">
      <div class="insp-title">Identity</div>
      <div class="field-row"><span>Name</span><input id="in-name" type="text" value="${ent.name}"></div>
      <div class="field-row"><span>Visible</span><input id="in-vis" type="checkbox" ${ent.visible ? "checked" : ""}></div>
    </div>
    <div class="insp-group">
      <div class="insp-title">Position (X, Y, Z)</div>
      <div class="vec3-row">
        <input id="in-px" type="number" step="0.25" value="${ent.position[0].toFixed(2)}">
        <input id="in-py" type="number" step="0.25" value="${ent.position[1].toFixed(2)}">
        <input id="in-pz" type="number" step="0.25" value="${ent.position[2].toFixed(2)}">
      </div>
      <div class="insp-title">Rotation Deg (X, Y, Z)</div>
      <div class="vec3-row">
        <input id="in-rx" type="number" step="5" value="${ent.rotation_deg[0].toFixed(1)}">
        <input id="in-ry" type="number" step="5" value="${ent.rotation_deg[1].toFixed(1)}">
        <input id="in-rz" type="number" step="5" value="${ent.rotation_deg[2].toFixed(1)}">
      </div>
      <div class="insp-title">Scale (X, Y, Z)</div>
      <div class="vec3-row">
        <input id="in-sx" type="number" step="0.1" value="${ent.scale[0].toFixed(2)}">
        <input id="in-sy" type="number" step="0.1" value="${ent.scale[1].toFixed(2)}">
        <input id="in-sz" type="number" step="0.1" value="${ent.scale[2].toFixed(2)}">
      </div>
    </div>
    <div class="insp-group">
      <div class="insp-title">Material PBR</div>
      <div class="field-row"><span>Roughness</span><input id="in-rough" type="number" min="0.05" max="1" step="0.05" value="${ent.roughness.toFixed(2)}"></div>
      <div class="field-row"><span>Metallic</span><input id="in-metal" type="number" min="0" max="1" step="0.05" value="${ent.metallic.toFixed(2)}"></div>
    </div>
    ${ent.kind === "point_light" ? `
    <div class="insp-group">
      <div class="insp-title">Point Light</div>
      <div class="field-row"><span>Radius</span><input id="in-lrad" type="number" min="1" max="60" step="1" value="${ent.light_radius.toFixed(1)}"></div>
      <div class="field-row"><span>Intensity</span><input id="in-lint" type="number" min="0" max="12" step="0.2" value="${ent.light_intensity.toFixed(1)}"></div>
    </div>` : ""}
    ${ent.kind === "vehicle" ? `
    <div class="insp-group">
      <div class="insp-title">Vehicle Physics</div>
      <div class="field-row">
        <span>Model</span>
        <select id="in-pmodel">
          <option value="legacy" ${ent.physics_model === "legacy" ? "selected" : ""}>LegacyCompat</option>
          <option value="dynamic" ${ent.physics_model === "dynamic" ? "selected" : ""}>DynamicSim</option>
        </select>
      </div>
    </div>` : ""}
  `;

  el("in-name").addEventListener("change", (e) => commit((c) => { c.name = e.target.value; }));
  el("in-vis").addEventListener("change", (e) => commit((c) => { c.visible = e.target.checked; }));
  const bindNum = (id, fn) => {
    const node = el(id);
    if (!node) return;
    node.addEventListener("change", (e) => {
      const v = parseFloat(e.target.value);
      if (Number.isFinite(v)) commit((c) => fn(c, v));
    });
  };
  bindNum("in-px", (c, v) => { c.position[0] = v; });
  bindNum("in-py", (c, v) => { c.position[1] = v; });
  bindNum("in-pz", (c, v) => { c.position[2] = v; });
  bindNum("in-rx", (c, v) => { c.rotation_deg[0] = v; });
  bindNum("in-ry", (c, v) => { c.rotation_deg[1] = v; });
  bindNum("in-rz", (c, v) => { c.rotation_deg[2] = v; });
  bindNum("in-sx", (c, v) => { c.scale[0] = Math.max(0.1, v); });
  bindNum("in-sy", (c, v) => { c.scale[1] = Math.max(0.1, v); });
  bindNum("in-sz", (c, v) => { c.scale[2] = Math.max(0.1, v); });
  bindNum("in-rough", (c, v) => { c.roughness = Math.max(0.05, Math.min(1, v)); });
  bindNum("in-metal", (c, v) => { c.metallic = Math.max(0, Math.min(1, v)); });
  bindNum("in-lrad", (c, v) => { c.light_radius = Math.max(0.5, v); });
  bindNum("in-lint", (c, v) => { c.light_intensity = Math.max(0, v); });
  const pm = el("in-pmodel");
  if (pm) pm.addEventListener("change", (e) => commit((c) => { c.physics_model = e.target.value; }));
}

function drawSparkline(fps) {
  fpsHistory.push(fps);
  if (fpsHistory.length > 80) fpsHistory.shift();
  const c = el("perf-spark");
  const ctx = c.getContext("2d");
  ctx.clearRect(0, 0, c.width, c.height);
  ctx.strokeStyle = "#f59e0b";
  ctx.lineWidth = 1.6;
  ctx.beginPath();
  fpsHistory.forEach((v, i) => {
    const x = (i / Math.max(1, fpsHistory.length - 1)) * c.width;
    const y = c.height - Math.min(1, v / 90) * (c.height - 6) - 3;
    if (i === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
  });
  ctx.stroke();
}

function refreshPanels(force = false) {
  if (!window.p3geEditor) return;
  const s = window.p3geEditor.status();

  const st = el("ed-state");
  st.textContent = s.playing ? (s.paused ? "PAUSED" : "PLAYING") : "EDIT";
  st.className = s.playing ? "pill playing" : "pill";

  el("btn-play").disabled = s.playing;
  el("btn-pause").disabled = !s.playing;
  el("btn-step").disabled = !s.playing;
  el("btn-stop").disabled = !s.playing;
  el("btn-undo").disabled = !s.canUndo || s.playing;
  el("btn-redo").disabled = !s.canRedo || s.playing;

  el("btn-gizmo-t").classList.toggle("active", s.gizmoMode === "translate");
  el("btn-gizmo-r").classList.toggle("active", s.gizmoMode === "rotate");
  el("btn-gizmo-s").classList.toggle("active", s.gizmoMode === "scale");
  el("chk-phys-debug").checked = s.physicsDebug;

  el("vp-backend").textContent = s.backend;
  el("vp-fps").textContent = `${s.fps.toFixed(1)} FPS`;
  el("vp-kmh").hidden = !s.playing;
  el("vp-kmh").textContent = `${Math.round(s.kmh)} km/h`;

  el("pm-fps").textContent = `${s.fps.toFixed(1)}`;
  el("pm-ms").textContent = `${s.frameTimeMs.toFixed(2)} / ${s.simTimeMs.toFixed(2)} ms`;
  el("pm-geom").textContent = `${s.drawCalls} / ${s.triangles}`;
  el("pm-mem").textContent = `${(s.wasmMemoryBytes / (1024 * 1024)).toFixed(2)} MiB`;
  drawSparkline(s.fps);

  const sceneRaw = window.p3geEditor.getSceneJson();
  const sig = `${s.selectedId}:${s.entityCount}:${sceneRaw.length}:${s.canUndo}:${s.canRedo}`;
  if (force || sig !== lastSceneSig) {
    lastSceneSig = sig;
    const scene = JSON.parse(sceneRaw);
    renderHierarchy(scene, s.selectedId);
    renderInspector(scene, s.selectedId);
  }

  const logs = JSON.parse(window.p3geEditor.getConsoleJson());
  el("console-count").textContent = `${logs.length}`;
  if (force || logs.length !== lastConsoleLen) {
    lastConsoleLen = logs.length;
    const ul = el("console-list");
    ul.innerHTML = "";
    for (const row of logs.slice(-40).reverse()) {
      const li = document.createElement("li");
      li.className = row.level;
      li.textContent = `[${row.category}] ${row.message}`;
      ul.appendChild(li);
    }
  }
}

async function main() {
  await init();
  await start_p3ge_editor("p3ge-editor-canvas");
  refreshPanels(true);

  el("btn-gizmo-t").addEventListener("click", () => { window.p3geEditor.setGizmoMode("translate"); refreshPanels(true); });
  el("btn-gizmo-r").addEventListener("click", () => { window.p3geEditor.setGizmoMode("rotate"); refreshPanels(true); });
  el("btn-gizmo-s").addEventListener("click", () => { window.p3geEditor.setGizmoMode("scale"); refreshPanels(true); });
  el("btn-undo").addEventListener("click", () => { window.p3geEditor.undo(); refreshPanels(true); });
  el("btn-redo").addEventListener("click", () => { window.p3geEditor.redo(); refreshPanels(true); });
  el("btn-play").addEventListener("click", () => { window.p3geEditor.play(); refreshPanels(true); });
  el("btn-pause").addEventListener("click", () => {
    const cur = window.p3geEditor.status().paused;
    window.p3geEditor.setPaused(!cur);
    refreshPanels(true);
  });
  el("btn-step").addEventListener("click", () => { window.p3geEditor.stepFixed(1); refreshPanels(true); });
  el("btn-stop").addEventListener("click", () => { window.p3geEditor.stop(); refreshPanels(true); });

  el("btn-add-box").addEventListener("click", () => { window.p3geEditor.createEntity("prop_box"); refreshPanels(true); });
  el("btn-add-sphere").addEventListener("click", () => { window.p3geEditor.createEntity("prop_sphere"); refreshPanels(true); });
  el("btn-add-light").addEventListener("click", () => { window.p3geEditor.createEntity("point_light"); refreshPanels(true); });
  el("btn-add-wall").addEventListener("click", () => { window.p3geEditor.createEntity("collider_wall"); refreshPanels(true); });
  el("btn-add-trigger").addEventListener("click", () => { window.p3geEditor.createEntity("trigger_volume"); refreshPanels(true); });
  el("btn-add-spawn").addEventListener("click", () => { window.p3geEditor.createEntity("spawn_point"); refreshPanels(true); });
  el("btn-dup").addEventListener("click", () => { window.p3geEditor.duplicateSelected(); refreshPanels(true); });
  el("btn-del").addEventListener("click", () => { window.p3geEditor.deleteSelected(); refreshPanels(true); });
  el("hier-filter").addEventListener("input", () => refreshPanels(true));

  el("sel-quality").addEventListener("change", (e) => { window.p3geEditor.setQualityTier(e.target.value); refreshPanels(true); });
  el("chk-phys-debug").addEventListener("change", () => { window.p3geEditor.togglePhysicsDebug(); refreshPanels(true); });
  el("btn-clear-console").addEventListener("click", () => { window.p3geEditor.clearConsole(); refreshPanels(true); });

  el("btn-save-opfs").addEventListener("click", async () => {
    const json = window.p3geEditor.exportProjectJson();
    await saveToOpfs(json);
    refreshPanels(true);
  });
  el("btn-load-opfs").addEventListener("click", async () => {
    const raw = await loadFromOpfs();
    if (raw) { window.p3geEditor.importProjectJson(raw); refreshPanels(true); }
  });
  el("btn-download-json").addEventListener("click", () => {
    const blob = new Blob([window.p3geEditor.exportProjectJson()], { type: "application/json" });
    const a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = "p3ge.project.json";
    a.click();
  });

  async function buildStaticExportZipBytes() {
    const sources = [
      { url: "./runtime_pkg/p3ge_web.js", path: "pkg/p3ge_web.js" },
      { url: "./runtime_pkg/p3ge_web_bg.wasm", path: "pkg/p3ge_web_bg.wasm" },
      { url: "./runtime_pkg/THIRD_PARTY_LICENSES.md", path: "THIRD_PARTY_LICENSES.md" },
      { url: "../../examples/drive/assets/chopper.glb", path: "assets/chopper.glb" },
      { url: "../../examples/drive/assets/atv.glb", path: "assets/atv.glb" },
    ];
    const files = await Promise.all(
      sources.map(async (s) => {
        const resp = await fetch(s.url);
        if (!resp.ok) throw new Error(`HTTP ${resp.status} fetching ${s.url}`);
        return { path: s.path, bytes: new Uint8Array(await resp.arrayBuffer()) };
      })
    );
    const custom = window.p3geEditor.getCustomExportFiles
      ? window.p3geEditor.getCustomExportFiles()
      : [];
    for (const item of custom) {
      if (!files.some((f) => f.path === item.path)) {
        files.push(item);
      }
    }
    return window.p3geEditor.buildExportZip(files);
  }
  window.p3geEditorExportZip = buildStaticExportZipBytes;

  el("btn-export-zip").addEventListener("click", async () => {
    const zipBytes = await buildStaticExportZipBytes();
    const blob = new Blob([zipBytes], { type: "application/zip" });
    const a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = "p3ge-game-export.zip";
    a.click();
    refreshPanels(true);
  });
  el("file-import").addEventListener("change", async (e) => {
    const file = e.target.files?.[0];
    if (!file) return;
    window.p3geEditor.importProjectJson(await file.text());
    refreshPanels(true);
  });
  el("sel-world-preset").addEventListener("change", (e) => {
    window.p3geEditor.setWorldPreset(e.target.value);
    refreshPanels(true);
  });
  el("file-import-world").addEventListener("change", async (e) => {
    const file = e.target.files?.[0];
    if (!file) return;
    window.p3geEditor.importWorldJson(await file.text());
    refreshPanels(true);
  });
  el("file-import-glb").addEventListener("change", async (e) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const bytes = new Uint8Array(await file.arrayBuffer());
    window.p3geEditor.importStaticGlb(file.name, bytes);
    refreshPanels(true);
  });

  document.querySelectorAll(".btn-use-veh").forEach((btn) => {
    btn.addEventListener("click", async () => {
      await window.p3geEditor.switchVehicle(btn.dataset.veh);
      refreshPanels(true);
    });
  });

  document.querySelectorAll(".dock-tabs .tab").forEach((tab) => {
    tab.addEventListener("click", () => {
      document.querySelectorAll(".dock-tabs .tab").forEach((t) => t.classList.remove("active"));
      document.querySelectorAll(".dock-pane").forEach((p) => p.classList.remove("active"));
      tab.classList.add("active");
      el(`tab-${tab.dataset.tab}`).classList.add("active");
    });
  });

  setInterval(() => refreshPanels(false), 120);
}

main();
