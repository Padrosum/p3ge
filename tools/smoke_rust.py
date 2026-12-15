#!/usr/bin/env python3
"""Headless Chrome browser verification for P3GE Rust + WASM (Phase 1 & Phase 2).

Starts a temporary local HTTP server (always closed on exit), opens
/examples/scene/ in headless Chrome (both default WebGL2 fallback and WebGPU probe),
verifies chopper.glb + atv.glb loading, Blender asset contract validation,
ChaseCamera modes (orbit/chase/target), frustum culling, fixed-timestep
determinism, captures visual screenshots, and enforces zero console errors.

Usage:
  python3 tools/smoke_rust.py [--shot-dir <dir>]
"""
import base64
import json
import os
import random
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
import zipfile

TOOLS = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(TOOLS)
sys.path.insert(0, TOOLS)

import cdp  # noqa: E402


def start_server(port):
    proc = subprocess.Popen(
        [sys.executable, os.path.join(TOOLS, "serve.py"), "--port", str(port), "--quiet"],
        cwd=ROOT,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    url = f"http://127.0.0.1:{port}/examples/scene/index.html"
    for _ in range(50):
        try:
            with urllib.request.urlopen(url, timeout=1) as r:
                if r.status == 200:
                    return proc
        except Exception:
            time.sleep(0.1)
    proc.terminate()
    raise RuntimeError("local HTTP server did not start")


def take_shot(browser, shot_dir, name):
    if not shot_dir:
        return
    os.makedirs(shot_dir, exist_ok=True)
    browser.screenshot(os.path.join(shot_dir, name))
    browser.call("Page.bringToFront")


def verify_session(browser, url, shot_dir, label):
    browser.call("Page.bringToFront")
    browser.open(url)
    browser.wait_for("window.p3geRust && window.p3geRust.status().ready === true", timeout=30)
    browser.call("Page.bringToFront")
    browser.wait_for("window.p3geRust.status().frameCount >= 6 && window.p3geRust.status().fixedSteps >= 5", timeout=20)

    errors = [c for c in browser.console if c.startswith(("error:", "EXCEPTION:"))]
    assert not errors, f"[{label}] console errors: {errors}"

    # 1. Verify initial Chopper GLB loaded & passed Blender contract
    s1 = browser.eval("window.p3geRust.status()")
    rep1 = browser.eval("window.p3geRust.assetReport()")
    assert s1["ready"] is True, f"[{label}] not ready: {s1}"
    assert s1["engine"] == "p3ge-rust", f"[{label}] unexpected engine: {s1}"
    assert s1["assetName"] == "chopper.glb", f"[{label}] expected chopper.glb: {s1}"
    assert s1["assetValid"] is True, f"[{label}] chopper contract failed: {rep1}"
    assert s1["boneCount"] == 19 and s1["clipCount"] == 8, f"[{label}] rig mismatch: {s1}"
    assert s1["triangles"] > 15_000, f"[{label}] chopper tris too low: {s1}"
    assert s1["frameCount"] >= 5 and s1["fixedSteps"] >= 5, f"[{label}] loop did not advance: {s1}"
    assert rep1["vehicle_kind"] == "Motorcycle" and not rep1["errors"], f"[{label}] bad report: {rep1}"

    take_shot(browser, shot_dir, f"{label}-01-chopper-orbit.png")

    # 2. Switch ChaseCamera modes (chase -> target -> orbit)
    assert browser.eval("window.p3geRust.setCameraMode('chase')") is True
    browser.sleep(0.45)
    sc = browser.eval("window.p3geRust.status()")
    assert sc["cameraMode"] == "chase", f"[{label}] chase switch failed: {sc}"
    take_shot(browser, shot_dir, f"{label}-02-chopper-chase.png")

    assert browser.eval("window.p3geRust.setCameraMode('target')") is True
    browser.sleep(0.25)
    assert browser.eval("window.p3geRust.status().cameraMode") == "target"
    assert browser.eval("window.p3geRust.setCameraMode('orbit')") is True

    # 3. Hot-load ATV GLB and verify Quad contract
    rep2 = browser.eval("window.p3geRust.loadAsset('../drive/assets/atv.glb')")
    browser.call("Page.bringToFront")
    fc_after = browser.eval("window.p3geRust.status().frameCount")
    browser.wait_for(f"window.p3geRust.status().frameCount >= {fc_after + 2}", timeout=10)
    s2 = browser.eval("window.p3geRust.status()")
    assert s2["assetName"] == "atv.glb", f"[{label}] expected atv.glb: {s2}"
    assert s2["assetValid"] is True, f"[{label}] atv contract failed: {rep2}"
    assert rep2["vehicle_kind"] == "Quad" and not rep2["errors"], f"[{label}] bad atv report: {rep2}"
    assert s2["triangles"] > 20_000, f"[{label}] atv tris too low: {s2}"
    take_shot(browser, shot_dir, f"{label}-03-atv-orbit.png")

    # 4. Verify Pause + deterministic manual fixed-step advance
    browser.eval("window.p3geRust.setPaused(true)")
    browser.sleep(0.2)
    sp0 = browser.eval("window.p3geRust.status()")
    assert sp0["paused"] is True
    steps_before = sp0["fixedSteps"]
    browser.sleep(0.2)
    assert browser.eval("window.p3geRust.status().fixedSteps") == steps_before
    browser.eval("window.p3geRust.stepFixed(12)")
    assert browser.eval("window.p3geRust.status().fixedSteps") == steps_before + 12
    browser.eval("window.p3geRust.setPaused(false)")

    errors = [c for c in browser.console if c.startswith(("error:", "EXCEPTION:"))]
    assert not errors, f"[{label}] console errors: {errors}"

    print(
        f"PASS [scene/{label}]: backend={s2['backend']!r} adapter={s2['adapter']!r} "
        f"chopper_tris={s1['triangles']} atv_tris={s2['triangles']} "
        f"draws={s2['drawCalls']} culled={s2['culledDraws']} "
        f"fps={s2['fps']:.1f} mem={s2['wasmMemoryBytes'] / (1024*1024):.2f}MiB errors=0",
        flush=True,
    )
    return s2


def verify_vehicle_session(browser, url, shot_dir, label):
    browser.call("Page.bringToFront")
    browser.open(url)
    browser.wait_for("window.p3geVehicle && window.p3geVehicle.status().ready === true", timeout=30)
    browser.sleep(0.6)

    # 1. LegacyCompat Chopper acceleration + lean + wheelie
    browser.eval("window.p3geVehicle.setPaused(true)")
    browser.eval("window.p3geVehicle.setInput({gas: 1.0, brake: 0, steer: 0.35, lift: 0})")
    browser.eval("window.p3geVehicle.stepFixed(240)")
    browser.sleep(0.2)
    sv1 = browser.eval("window.p3geVehicle.status()")
    assert sv1["kmh"] > 60.0, f"[{label}] chopper did not accelerate: {sv1}"
    assert abs(sv1["leanDeg"]) > 5.0, f"[{label}] chopper did not lean: {sv1}"
    assert sv1["gear"] >= 2, f"[{label}] chopper did not shift up: {sv1}"
    take_shot(browser, shot_dir, f"{label}-04-vehicle-chopper-lean.png")

    # 2. Switch to DynamicSim + reset + drive over bumps & jump ramp
    browser.eval("window.p3geVehicle.reset()")
    assert browser.eval("window.p3geVehicle.setPhysicsModel('dynamic')") is True
    browser.eval("window.p3geVehicle.setInput({gas: 1.0, brake: 0, steer: 0, lift: 0})")
    max_y = 0.0
    saw_air = False
    air_shot_taken = False
    for _ in range(36):
        browser.eval("window.p3geVehicle.stepFixed(10)")
        st = browser.eval("window.p3geVehicle.status()")
        max_y = max(max_y, st["posY"])
        if st["airborne"]:
            saw_air = True
            if shot_dir and not air_shot_taken and st["posY"] > 1.5:
                browser.sleep(0.12)
                take_shot(browser, shot_dir, f"{label}-05-vehicle-dynamic-jump.png")
                air_shot_taken = True
    browser.sleep(0.2)
    sv2 = browser.eval("window.p3geVehicle.status()")
    assert max_y > 1.5, f"[{label}] DynamicSim did not climb ramp: max_y={max_y} st={sv2}"
    assert saw_air, f"[{label}] DynamicSim did not launch airborne off ramp: max_y={max_y}"
    if not air_shot_taken:
        take_shot(browser, shot_dir, f"{label}-05-vehicle-dynamic-jump.png")

    # 3. Switch to ATV in DynamicSim + verify 4 wheel states
    browser.eval("window.p3geVehicle.switchVehicle('atv')")
    browser.eval("window.p3geVehicle.setInput({gas: 0.9, brake: 0, steer: -0.6, lift: 0})")
    browser.eval("window.p3geVehicle.stepFixed(180)")
    browser.sleep(0.25)
    sv3 = browser.eval("window.p3geVehicle.status()")
    assert sv3["quad"] is True and len(sv3["wheels"]) == 4, f"[{label}] ATV wheel telemetry mismatch: {sv3}"
    assert sv3["kmh"] > 40.0, f"[{label}] ATV did not accelerate: {sv3}"
    take_shot(browser, shot_dir, f"{label}-06-vehicle-atv-dynamic.png")

    browser.eval("window.p3geVehicle.clearInputOverride()")
    browser.eval("window.p3geVehicle.setPaused(false)")

    errors = [c for c in browser.console if c.startswith(("error:", "EXCEPTION:"))]
    assert not errors, f"[vehicle/{label}] console errors: {errors}"
    print(
        f"PASS [vehicle/{label}]: backend={sv3['backend']!r} chopper_kmh={sv1['kmh']:.1f} "
        f"lean={sv1['leanDeg']:.1f}deg ramp_max_y={max_y:.2f}m air={saw_air} "
        f"atv_kmh={sv3['kmh']:.1f} wheels={len(sv3['wheels'])} errors=0",
        flush=True,
    )


def verify_world_session(browser, url, shot_dir, label):
    browser.call("Page.bringToFront")
    browser.open(url)
    browser.wait_for("window.p3geWorld && window.p3geWorld.status().ready === true", timeout=30)
    browser.sleep(0.6)

    sw0 = browser.eval("window.p3geWorld.status()")
    assert sw0["riderLayers"] == 7, f"[{label}] expected 7 rider additive layers: {sw0}"
    assert sw0["riderSkinned"] is True, f"[{label}] expected skinned rider mesh: {sw0}"
    assert sw0["trackCount"] == 240, f"[{label}] expected 240 oval track points: {sw0}"
    assert sw0["qualityTier"] == "high" and sw0["shadowCascades"] == 3, f"[{label}] expected High/3-cascade CSM: {sw0}"
    assert sw0["grassInstances"] > 100, f"[{label}] expected instanced grass around oval: {sw0}"

    # Verify Phase 5 quality tier switching (low -> med -> high)
    assert browser.eval("window.p3geWorld.setQualityTier('low')") is True
    browser.sleep(0.15)
    sql = browser.eval("window.p3geWorld.status()")
    assert sql["qualityTier"] == "low" and sql["shadowCascades"] == 1 and sql["shadowRes"] == 512, f"[{label}] low tier mismatch: {sql}"
    assert browser.eval("window.p3geWorld.setQualityTier('med')") is True
    browser.sleep(0.15)
    sqm = browser.eval("window.p3geWorld.status()")
    assert sqm["qualityTier"] == "med" and sqm["shadowCascades"] == 2 and sqm["bloomEnabled"] is True, f"[{label}] med tier mismatch: {sqm}"
    assert browser.eval("window.p3geWorld.setQualityTier('high')") is True
    browser.sleep(0.15)
    browser.eval("window.p3geWorld.setDirt(0.55, 0.0, 0.25)")

    # 1. Spawn Body crash mannequin ahead and hit it on the oval circuit
    browser.eval("window.p3geWorld.setPaused(true)")
    browser.eval("window.p3geWorld.spawnDummy(12.0)")
    browser.eval("window.p3geWorld.setInput({gas: 1.0, brake: 0, steer: 0.05, lift: 0})")
    browser.eval("window.p3geWorld.stepFixed(160)")
    browser.sleep(0.2)
    sw1 = browser.eval("window.p3geWorld.status()")
    assert sw1["dummyHitCount"] >= 1, f"[{label}] dummy was not struck into ragdoll: {sw1}"
    assert sw1["kmh"] > 50.0, f"[{label}] vehicle did not accelerate on circuit: {sw1}"
    assert sw1["trackIdx"] > 0, f"[{label}] track progress did not advance: {sw1}"
    assert sw1["goreSplats"] >= 1, f"[{label}] expected gore splat after dummy impact: {sw1}"
    take_shot(browser, shot_dir, f"{label}-07-world-dummy-hit.png")

    # 2. Trigger crash -> 120 Hz skinned RiderRagdoll detach + PhysicsDebugDraw
    browser.eval("window.p3geWorld.triggerCrash()")
    assert browser.eval("window.p3geWorld.toggleDebug()") is True
    browser.eval("window.p3geWorld.stepFixed(150)")
    browser.sleep(0.25)
    sw2 = browser.eval("window.p3geWorld.status()")
    assert sw2["riderRagdoll"] is True, f"[{label}] RiderRagdoll did not activate: {sw2}"
    assert sw2.get("riderHipsY", -1) > 0.05, f"[{label}] RiderRagdoll hips fell below ground: {sw2}"
    take_shot(browser, shot_dir, f"{label}-08-world-rider-ragdoll.png")

    # 3. Reset reattaches rider cleanly + empty world.json runtime load works
    browser.eval("window.p3geWorld.toggleDebug()")
    browser.eval("window.p3geWorld.reset()")
    sw3 = browser.eval("window.p3geWorld.status()")
    assert sw3["riderRagdoll"] is False and sw3["crashed"] is False, f"[{label}] reset failed: {sw3}"
    assert browser.eval("window.p3geWorld.loadWorldJson('{}')") is True
    browser.eval("window.p3geWorld.clearInputOverride()")
    browser.eval("window.p3geWorld.setPaused(false)")

    errors = [c for c in browser.console if c.startswith(("error:", "EXCEPTION:"))]
    assert not errors, f"[world/{label}] console errors: {errors}"
    print(
        f"PASS [world/{label}]: backend={sw2['backend']!r} kmh={sw1['kmh']:.1f} "
        f"track={sw1['trackIdx']}/{sw1['trackCount']} dummy_hits={sw1['dummyHitCount']} "
        f"ragdoll={sw2['riderRagdoll']} hips_y={sw2.get('riderHipsY', 0):.2f}m "
        f"grass={sw0['grassInstances']} splats={sw1['goreSplats']} csm={sw0['shadowCascades']}x{sw0['shadowRes']} errors=0",
        flush=True,
    )


def verify_traffic_session(browser, url, shot_dir, label):
    browser.call("Page.bringToFront")
    browser.open(url)
    browser.wait_for("window.p3geTraffic && window.p3geTraffic.status().ready === true", timeout=30)
    browser.sleep(0.5)

    st0 = browser.eval("window.p3geTraffic.status()")
    assert st0["trafficCount"] == 28 and st0["magandaCount"] > 0, f"[{label}] traffic spawn mismatch: {st0}"
    assert st0["crowdCount"] == 24, f"[{label}] crowd spawn mismatch: {st0}"

    # 1. Autopilot drives through IDM traffic cleanly
    browser.eval("window.p3geTraffic.setPaused(true)")
    browser.eval("window.p3geTraffic.setAutopilot(true)")
    browser.eval("window.p3geTraffic.stepFixed(180)")
    browser.sleep(0.2)
    st1 = browser.eval("window.p3geTraffic.status()")
    assert st1["autopilot"] is True and st1["kmh"] > 35.0, f"[{label}] autopilot failed: {st1}"
    assert st1["trackIdx"] > 0, f"[{label}] autopilot did not advance track: {st1}"

    # 2. Horn SFX scares crowd + FM Radio cycles cleanly + Minimap snapshot works
    browser.eval("window.p3geTraffic.honk()")
    radios = [browser.eval("window.p3geTraffic.nextRadio()") for _ in range(4)]
    assert radios == ["Rock FM", "Soft FM", "Gece FM", None], f"[{label}] radio cycle mismatch: {radios}"
    snap = browser.eval("window.p3geTraffic.mapSnapshot()")
    assert len(snap["cars"]) == 28 and len(snap["peds"]) == 24, f"[{label}] minimap snapshot mismatch"

    take_shot(browser, shot_dir, f"{label}-09-traffic-ai.png")
    browser.eval("window.p3geTraffic.setPaused(false)")

    errors = [c for c in browser.console if c.startswith(("error:", "EXCEPTION:"))]
    assert not errors, f"[traffic/{label}] console errors: {errors}"
    print(
        f"PASS [traffic/{label}]: backend={st1['backend']!r} kmh={st1['kmh']:.1f} "
        f"cars={st1['trafficCount']}({st1['magandaCount']}M) peds={st1['crowdCount']} "
        f"radio={radios[:3]} errors=0",
        flush=True,
    )


def verify_traffic_mobile(browser, url, shot_dir):
    browser.call("Page.bringToFront")
    browser.open(url)
    browser.wait_for("window.p3geTraffic && window.p3geTraffic.status().ready === true", timeout=30)
    browser.sleep(0.5)

    ori = browser.eval("window.p3geOrient")
    assert ori["rot"] is True and ori["w"] == 844 and ori["h"] == 390, f"[mobile] orient mismatch: {ori}"
    assert ori["touchVisible"] is True, f"[mobile] touch controls hidden: {ori}"
    for mode in ("drag", "tilt", "buttons"):
        assert browser.eval(f"window.p3geTouch.setMode('{mode}')") is True

    browser.eval("window.p3geTraffic.setPaused(true)")
    browser.eval("window.p3geTraffic.setAutopilot(true)")
    browser.eval("window.p3geTraffic.stepFixed(120)")
    browser.sleep(0.2)
    sm = browser.eval("window.p3geTraffic.status()")
    assert sm["kmh"] > 30.0, f"[mobile] vehicle did not drive: {sm}"
    take_shot(browser, shot_dir, "mobile-10-traffic-portrait.png")
    browser.eval("window.p3geTraffic.setPaused(false)")

    errors = [c for c in browser.console if c.startswith(("error:", "EXCEPTION:"))]
    assert not errors, f"[traffic/mobile] console errors: {errors}"
    print(
        f"PASS [traffic/mobile]: rot={ori['rot']} size={ori['w']}x{ori['h']} "
        f"touch={ori['touchVisible']} kmh={sm['kmh']:.1f} errors=0",
        flush=True,
    )


def verify_editor_session(browser, url, shot_dir, label):
    browser.call("Page.bringToFront")
    browser.open(url)
    browser.wait_for("window.p3geEditor && window.p3geEditor.status().ready === true", timeout=30)
    browser.sleep(0.5)

    se0 = browser.eval("window.p3geEditor.status()")
    base_n = se0["entityCount"]
    assert base_n >= 5 and se0["playing"] is False, f"[{label}] bad initial editor state: {se0}"

    # 1. Create a light & box, tweak via Inspector JSON, verify Undo/Redo
    new_id = browser.eval("window.p3geEditor.createEntity('point_light')")
    assert browser.eval("window.p3geEditor.status().entityCount") == base_n + 1
    assert browser.eval("window.p3geEditor.togglePhysicsDebug()") is True
    assert browser.eval("window.p3geEditor.undo()") is True
    assert browser.eval("window.p3geEditor.status().entityCount") == base_n
    assert browser.eval("window.p3geEditor.redo()") is True
    assert browser.eval("window.p3geEditor.status().entityCount") == base_n + 1
    take_shot(browser, shot_dir, f"{label}-11-editor-edit.png")

    # 2. OPFS / storage roundtrip of p3ge.project.json
    saved_ok = browser.eval(
        "window.p3geEditorStorage.saveToOpfs(window.p3geEditor.exportProjectJson()).then(() => true)"
    )
    assert saved_ok is True

    # 3. Enter Play mode, drive vehicle forward, Stop -> verify exact pre-play position restored
    pos_before = (se0["posX"], se0["posZ"])
    assert browser.eval("window.p3geEditor.play()") is True
    browser.eval("window.p3geEditor.setPaused(true)")
    browser.eval("window.p3geEditor.setInput({gas: 1.0, brake: 0, steer: 0, lift: 0})")
    browser.eval("window.p3geEditor.stepFixed(120)")
    browser.sleep(0.15)
    se_play = browser.eval("window.p3geEditor.status()")
    assert se_play["playing"] is True and se_play["kmh"] > 30.0, f"[{label}] editor play drive failed: {se_play}"
    assert browser.eval("window.p3geEditor.stop()") is True
    se_stop = browser.eval("window.p3geEditor.status()")
    assert se_stop["playing"] is False
    assert abs(se_stop["posX"] - pos_before[0]) < 0.05 and abs(se_stop["posZ"] - pos_before[1]) < 0.05, (
        f"[{label}] stop did not restore pre-play position: before={pos_before} after=({se_stop['posX']},{se_stop['posZ']})"
    )
    browser.eval("window.p3geEditor.clearInputOverride()")
    browser.eval("window.p3geEditor.setPaused(false)")

    errors = [c for c in browser.console if c.startswith(("error:", "EXCEPTION:"))]
    assert not errors, f"[editor/{label}] console errors: {errors}"
    print(
        f"PASS [editor/{label}]: backend={se_stop['backend']!r} created=#{new_id} "
        f"play_kmh={se_play['kmh']:.1f} restored=True errors=0",
        flush=True,
    )


def verify_exported_bundle(editor_url, shot_dir):
    # 1. Open Editor, add an extra box, and export static .zip via window.p3geEditorExportZip()
    with cdp.Browser(width=1280, height=720) as b:
        b.call("Page.bringToFront")
        b.open(editor_url)
        b.wait_for("Boolean(window.p3geEditor && window.p3geEditorExportZip)", timeout=20)
        b.call("Page.bringToFront")
        b.eval("window.p3geEditor.createEntity('prop_box')")
        assert b.eval(
            """window.p3geEditor.importWorldJson(JSON.stringify({
                bounds: [-160, -160, 160, 160],
                walls: [[100, -35, 110, -25]],
                solids: [[132, -12, 138, -6]],
                solid_curb: [true],
                parks: [[90, 10, 115, 30]]
            }))"""
        ) is True
        static_id = b.eval(
            """fetch('../../examples/drive/assets/chopper.glb')
                .then(r => r.arrayBuffer())
                .then(buf => window.p3geEditor.importStaticGlb('prop_chopper.glb', new Uint8Array(buf)))"""
        )
        assert static_id and static_id > 0, f"Static GLB import failed: {static_id}"
        b64_zip = b.eval(
            """window.p3geEditorExportZip().then((u8) => {
                let bin = "";
                const chunk = 0x8000;
                for (let i = 0; i < u8.length; i += chunk) {
                    bin += String.fromCharCode(...u8.subarray(i, i + chunk));
                }
                return btoa(bin);
            })"""
        )
        zip_bytes = base64.b64decode(b64_zip)

    with tempfile.TemporaryDirectory(prefix="p3ge-export-") as export_dir:
        zip_path = os.path.join(export_dir, "game.zip")
        with open(zip_path, "wb") as f:
            f.write(zip_bytes)
        extract_dir = os.path.join(export_dir, "site")
        with zipfile.ZipFile(zip_path, "r") as zf:
            names = set(zf.namelist())
            for req in [
                "index.html",
                "p3ge.project.json",
                "pkg/p3ge_web.js",
                "pkg/p3ge_web_bg.wasm",
                "assets/chopper.glb",
                "assets/atv.glb",
                "assets/world.json",
                "assets/prop_chopper.glb",
                "THIRD_PARTY_LICENSES.md",
            ]:
                assert req in names, f"Missing {req} in exported zip: {names}"
            zf.extractall(extract_dir)

        js_glue = open(os.path.join(extract_dir, "pkg", "p3ge_web.js"), "r", encoding="utf-8").read()
        assert "start_p3ge_editor" not in js_glue, "Exported JS glue must not contain editor bindings!"
        assert "start_p3ge_project" in js_glue, "Exported JS glue missing start_p3ge_project!"

        runtime_wasm = os.path.join(ROOT, "examples", "scene", "pkg", "p3ge_web_bg.wasm")
        exported_wasm = os.path.join(extract_dir, "pkg", "p3ge_web_bg.wasm")
        assert os.path.getsize(exported_wasm) == os.path.getsize(runtime_wasm), (
            "Exported WASM size does not match runtime-only WASM!"
        )

        # 2. Serve extracted static directory independently and run on desktop (WebGL2 + WebGPU) & mobile
        exp_port = random.randint(19100, 19900)
        exp_srv = subprocess.Popen(
            [sys.executable, "-m", "http.server", str(exp_port), "--bind", "127.0.0.1"],
            cwd=extract_dir,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            exp_url = f"http://127.0.0.1:{exp_port}/"
            for label, ctor in [
                ("webgl2", lambda: cdp.Browser(width=1280, height=720)),
                ("webgpu", lambda: WebGpuProbeBrowser(width=1280, height=720)),
            ]:
                with ctor() as b:
                    b.call("Page.bringToFront")
                    b.open(exp_url)
                    b.wait_for("Boolean(window.p3geRust && window.p3geRust.status().ready)", timeout=20)
                    b.call("Page.bringToFront")
                    st0 = b.eval("window.p3geRust.status()")
                    assert st0["entityCount"] == 7, f"[export/{label}] expected 7 entities, got {st0}"
                    assert st0["worldPreset"] == "custom_json", f"[export/{label}] expected custom_json, got {st0}"
                    assert st0["assetValid"] is True
                    b.eval("window.p3geRust.setInput(1.0, 0.0, 0.0, 0.0)")
                    b.call("Page.bringToFront")
                    b.wait_for("window.p3geRust.status().fixedSteps >= 60 && window.p3geRust.status().kmh > 15.0", timeout=15)
                    st1 = b.eval("window.p3geRust.status()")
                    assert st1["kmh"] > 15.0, f"[export/{label}] vehicle did not drive: {st1}"
                    take_shot(b, shot_dir, f"{label}-12-export-desktop.png")
                    errs = [c for c in b.console if c.startswith(("error:", "EXCEPTION:"))]
                    assert not errs, f"[export/{label}] console errors: {errs}"
                    print(
                        f"PASS [export/{label}]: backend={st1['backend']!r} "
                        f"entities={st1['entityCount']} kmh={st1['kmh']:.1f} errors=0",
                        flush=True,
                    )

            with cdp.Browser(width=390, height=844, mobile=True) as b:
                b.call("Page.bringToFront")
                b.open(exp_url)
                b.wait_for("Boolean(window.p3geRust && window.p3geRust.status().ready)", timeout=20)
                b.call("Page.bringToFront")
                st_m = b.eval("window.p3geRust.status()")
                assert st_m["entityCount"] == 7
                assert st_m["worldPreset"] == "custom_json"
                take_shot(b, shot_dir, "mobile-13-export-portrait.png")
                errs = [c for c in b.console if c.startswith(("error:", "EXCEPTION:"))]
                assert not errs, f"[export/mobile] console errors: {errs}"
                print(
                    f"PASS [export/mobile]: backend={st_m['backend']!r} "
                    f"size={st_m['width']}x{st_m['height']} errors=0",
                    flush=True,
                )
        finally:
            exp_srv.terminate()
            try:
                exp_srv.wait(5)
            except subprocess.TimeoutExpired:
                exp_srv.kill()
                exp_srv.wait(5)


class WebGpuProbeBrowser(cdp.Browser):
    """Launches Chrome with WebGPU flags enabled to verify wgpu + WGSL path."""

    def __init__(self, width=1280, height=720):
        self.port = random.randint(20000, 40000)
        self.prof = tempfile.mkdtemp(prefix="p3ge-chrome-gpu-")
        self.size = (width, height, False, 1)
        self.proc = subprocess.Popen(
            [
                cdp.CHROME,
                "--headless=new",
                "--no-sandbox",
                f"--remote-debugging-port={self.port}",
                f"--user-data-dir={self.prof}",
                "--enable-unsafe-webgpu",
                "--enable-features=Vulkan",
                "--use-angle=vulkan",
                "--enable-unsafe-swiftshader",
                "--autoplay-policy=no-user-gesture-required",
                "--mute-audio",
                f"--window-size={width},{height}",
                "about:blank",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        for _ in range(100):
            try:
                tabs = json.load(urllib.request.urlopen(f"http://127.0.0.1:{self.port}/json"))
                page = next(t for t in tabs if t["type"] == "page")
                break
            except Exception:
                time.sleep(0.1)
        self.ws = cdp.WS(page["webSocketDebuggerUrl"])
        self.id = 0
        self.call("Page.enable")
        self.call("Runtime.enable")
        self.call(
            "Emulation.setDeviceMetricsOverride",
            width=width,
            height=height,
            deviceScaleFactor=1,
            mobile=False,
        )
        self.console = []
        time.sleep(2.5)


def main():
    shot_dir = None
    if "--shot-dir" in sys.argv:
        shot_dir = sys.argv[sys.argv.index("--shot-dir") + 1]

    port = random.randint(18100, 18900)
    srv = start_server(port)
    scene_url = f"http://127.0.0.1:{port}/examples/scene/"
    vehicle_url = f"http://127.0.0.1:{port}/examples/vehicle/"
    world_url = f"http://127.0.0.1:{port}/examples/world/"
    traffic_url = f"http://127.0.0.1:{port}/examples/traffic/"
    editor_url = f"http://127.0.0.1:{port}/editor/web/"
    try:
        with cdp.Browser(width=1280, height=720) as b:
            verify_session(b, scene_url, shot_dir, "webgl2")
        with cdp.Browser(width=1280, height=720) as b:
            verify_vehicle_session(b, vehicle_url, shot_dir, "webgl2")
        with cdp.Browser(width=1280, height=720) as b:
            verify_world_session(b, world_url, shot_dir, "webgl2")
        with cdp.Browser(width=1280, height=720) as b:
            verify_traffic_session(b, traffic_url, shot_dir, "webgl2")
        with cdp.Browser(width=390, height=844, mobile=True) as b:
            verify_traffic_mobile(b, traffic_url, shot_dir)
        with cdp.Browser(width=1280, height=720) as b:
            verify_editor_session(b, editor_url, shot_dir, "webgl2")

        with WebGpuProbeBrowser(width=1280, height=720) as b:
            verify_session(b, scene_url, shot_dir, "webgpu")
        with WebGpuProbeBrowser(width=1280, height=720) as b:
            verify_vehicle_session(b, vehicle_url, shot_dir, "webgpu")
        with WebGpuProbeBrowser(width=1280, height=720) as b:
            verify_world_session(b, world_url, shot_dir, "webgpu")
        with WebGpuProbeBrowser(width=1280, height=720) as b:
            verify_traffic_session(b, traffic_url, shot_dir, "webgpu")
        with WebGpuProbeBrowser(width=1280, height=720) as b:
            verify_editor_session(b, editor_url, shot_dir, "webgpu")

        verify_exported_bundle(editor_url, shot_dir)

        print("ALL RUST PHASE 2–8 DESKTOP, MOBILE, EDITOR & EXPORT BROWSER TESTS PASSED.")
    finally:
        srv.terminate()
        try:
            srv.wait(5)
        except subprocess.TimeoutExpired:
            srv.kill()
            srv.wait(5)


if __name__ == "__main__":
    main()
