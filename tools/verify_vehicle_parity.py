#!/usr/bin/env python3
"""Automated JS (`engine/vehicle/vehicle.js`) vs Rust (`p3ge-vehicle`) physics parity verifier.

Executes BOTH the real legacy JavaScript Vehicle class (against real Three.js r187)
and the Rust `p3ge-vehicle` crate across 6 standardized 60 Hz fixed-step input tapes:
  1. chopper_accel_and_gears        (0 -> top speed, 6 gears, RPM, drag)
  2. chopper_slalom_lean            (motorcycle lean spring + yaw rate)
  3. chopper_wheelie_hold_and_land  (wheelie assist PD controller + touchdown)
  4. chopper_wheelie_loop_crash     (unassisted loop-out crash timing)
  5. chopper_brake_and_reverse      (brake hold 0.45s -> reverse + reverse turn)
  6. atv_slalom_and_grade           (ATV quad lateral-G cap, uphill grade, rough surface)

Asserts every step against docs/architecture/PHYSICS_SPEC.md Section 5 tolerances:
  - speed <= 0.05 m/s
  - position (x, z) <= 0.10 m
  - yaw / lean / pitch <= 0.01 rad
  - normalized RPM <= 0.015
  - gear transitions & crash trigger within <= 1 fixed step (16.7 ms)
"""
import json
import os
import subprocess
import sys
import tempfile

TOOLS = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(TOOLS)

# Documented tolerances (docs/architecture/PHYSICS_SPEC.md Section 5)
TOL_SPEED = 0.05
TOL_POS = 0.10
TOL_ANGLE = 0.01
TOL_RPM_NORM = 0.015
TOL_EVENT_STEPS = 1

JS_RUNNER = r"""
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const ROOT = process.argv[2];
const threeUrl = pathToFileURL(path.join(ROOT, "vendor/three/build/three.module.js")).href;
const vehPath = path.join(ROOT, "engine/vehicle/vehicle.js");
const vehSrc = fs.readFileSync(vehPath, "utf8").replace(
  'import * as THREE from "three";',
  `import * as THREE from ${JSON.stringify(threeUrl)};`
);
const tmpMjs = process.argv[3];
fs.writeFileSync(tmpMjs, vehSrc, "utf8");

const THREE = await import(threeUrl);
const { Vehicle } = await import(pathToFileURL(tmpMjs).href);

function makeFakeGltf(ud) {
  const scene = new THREE.Group();
  const root = new THREE.Group();
  root.userData = { p3ge: 1, ...ud };
  scene.add(root);
  const add = (name) => {
    const g = new THREE.Group();
    g.name = name;
    root.add(g);
    return g;
  };
  add("Body");
  add("Steer");
  add("Wheel_Rear");
  if (ud.quad) {
    add("Knuckle_L");
    add("Knuckle_R");
    add("Wheel_FL");
    add("Wheel_FR");
  } else {
    add("Wheel_Front");
  }
  const rideClip = new THREE.AnimationClip("Ride", 1, []);
  return { scene, animations: [rideClip] };
}

const CHOPPER_SPEC = {
  ud: { wheelbase: 1.9002367997538026, wheel_radius_front: 0.36, wheel_radius_rear: 0.33, steer_max_deg: 30.0 },
  spec: {
    id: "chopper",
    phys: { top: 47, accel: 6.2, brake: 10, agility: 4.6, maxLean: 34, cgB: 0.8, cgH: 0.6, redline: 5600, idle: 850 },
  },
};

const ATV_SPEC = {
  ud: { quad: 1, wheelbase: 1.2401612963087678, wheel_radius_front: 0.29, wheel_radius_rear: 0.31, steer_max_deg: 32.0 },
  spec: {
    id: "atv",
    phys: { top: 36, accel: 6.4, brake: 10.5, agility: 6.0, maxLean: 38, cgB: 0.65, cgH: 0.55, redline: 8200, idle: 1100 },
  },
};

function runScenario(name, preset, assist, totalSteps, inputFn, groundFn) {
  const v = new Vehicle(makeFakeGltf(preset.ud), preset.spec);
  v.assist = assist;
  v.place(0, 0, 0);
  const dt = 1 / 60;
  const steps = [];
  for (let i = 0; i < totalSteps; i++) {
    const g = groundFn(i);
    v.grade = g.grade;
    v.rough = g.rough;
    v.update(dt, inputFn(i));
    steps.push({
      step: i,
      x: v.object.position.x,
      z: v.object.position.z,
      speed: v.speed,
      yaw: v.yaw,
      lean: v.lean,
      pitch: v.pitch,
      rpm: v.rpm,
      gear: v.gear,
      reverse: v.reverse,
      crashed: v.crashed > 0,
      events: v.events.map((e) => (typeof e === "string" ? e : "wheelie")),
    });
  }
  return { name, steps, redline: preset.spec.phys.redline };
}

const flat = () => ({ grade: 0, rough: 0 });
const out = [
  runScenario("chopper_accel_and_gears", CHOPPER_SPEC, true, 600,
    () => ({ gas: 1, brake: 0, steer: 0, lift: 0 }), flat),
  runScenario("chopper_slalom_lean", CHOPPER_SPEC, true, 600,
    (i) => ({
      gas: 0.75, brake: 0, lift: 0,
      steer: i < 120 ? 0 : i < 240 ? 0.8 : i < 380 ? -0.85 : i < 500 ? 0.5 : 0,
    }), flat),
  runScenario("chopper_wheelie_hold_and_land", CHOPPER_SPEC, true, 600,
    (i) => ({
      gas: i < 420 ? 1 : 0,
      lift: i >= 30 && i < 270 ? 1 : 0,
      brake: i >= 480 ? 0.7 : 0,
      steer: 0,
    }), flat),
  runScenario("chopper_wheelie_loop_crash", CHOPPER_SPEC, false, 300,
    () => ({ gas: 1, brake: 0, steer: 0, lift: 1 }), flat),
  runScenario("chopper_brake_and_reverse", CHOPPER_SPEC, true, 600,
    (i) => i < 150 ? { gas: 0.9, brake: 0, steer: 0, lift: 0 }
         : i < 360 ? { gas: 0, brake: 1, steer: 0, lift: 0 }
         : i < 510 ? { gas: 0, brake: 1, steer: 0.7, lift: 0 }
         : { gas: 0.8, brake: 0, steer: 0, lift: 0 }, flat),
  runScenario("atv_slalom_and_grade", ATV_SPEC, true, 600,
    (i) => ({
      gas: 0.95, brake: 0, lift: 0,
      steer: i < 90 ? 0 : i < 240 ? 0.9 : i < 420 ? -0.9 : 0.2,
    }),
    (i) => ({ grade: i >= 200 && i < 400 ? 0.12 : 0, rough: i >= 350 ? 1 : 0 })),
];

process.stdout.write(JSON.stringify(out));
"""


def run_rust_traces():
    cmd = ["cargo", "run", "--quiet", "-p", "p3ge-vehicle", "--example", "trace_dump"]
    res = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True)
    if res.returncode != 0:
        raise RuntimeError(f"Rust trace_dump failed:\n{res.stderr}")
    return json.loads(res.stdout)


def run_js_traces():
    with tempfile.TemporaryDirectory(prefix="p3ge-parity-") as td:
        runner = os.path.join(td, "runner.mjs")
        veh_copy = os.path.join(td, "vehicle_patched.mjs")
        with open(runner, "w", encoding="utf-8") as f:
            f.write(JS_RUNNER)
        res = subprocess.run(["node", runner, ROOT, veh_copy], capture_output=True, text=True)
        if res.returncode != 0:
            raise RuntimeError(f"Node JS runner failed:\n{res.stderr}")
        return json.loads(res.stdout)


def first_step_where(steps, pred):
    for s in steps:
        if pred(s):
            return s["step"]
    return None


def gear_change_steps(steps):
    out = []
    prev = steps[0]["gear"]
    for s in steps[1:]:
        if s["gear"] != prev:
            out.append((s["step"], s["gear"]))
            prev = s["gear"]
    return out


def main():
    rust_scenarios = {s["name"]: s for s in run_rust_traces()}
    js_scenarios = run_js_traces()

    all_ok = True
    print("=== P3GE JS (vehicle.js) vs RUST (p3ge-vehicle) FIXED-STEP PARITY ===")
    for js in js_scenarios:
        name = js["name"]
        redline = js["redline"]
        rs = rust_scenarios[name]
        assert len(js["steps"]) == len(rs["steps"]), f"{name}: step count mismatch"

        max_speed = 0.0
        max_pos = 0.0
        max_yaw = 0.0
        max_lean = 0.0
        max_pitch = 0.0
        max_rpm_norm = 0.0

        for a, b in zip(js["steps"], rs["steps"]):
            max_speed = max(max_speed, abs(a["speed"] - b["speed"]))
            max_pos = max(max_pos, ((a["x"] - b["x"]) ** 2 + (a["z"] - b["z"]) ** 2) ** 0.5)
            max_yaw = max(max_yaw, abs(a["yaw"] - b["yaw"]))
            max_lean = max(max_lean, abs(a["lean"] - b["lean"]))
            max_pitch = max(max_pitch, abs(a["pitch"] - b["pitch"]))
            max_rpm_norm = max(max_rpm_norm, abs(a["rpm"] - b["rpm"]) / redline)

        js_gears = gear_change_steps(js["steps"])
        rs_gears = gear_change_steps(rs["steps"])
        gear_ok = len(js_gears) == len(rs_gears) and all(
            g1 == g2 and abs(s1 - s2) <= TOL_EVENT_STEPS
            for (s1, g1), (s2, g2) in zip(js_gears, rs_gears)
        )

        js_crash = first_step_where(js["steps"], lambda s: s["crashed"])
        rs_crash = first_step_where(rs["steps"], lambda s: s["crashed"])
        crash_ok = (js_crash is None and rs_crash is None) or (
            js_crash is not None and rs_crash is not None and abs(js_crash - rs_crash) <= TOL_EVENT_STEPS
        )

        js_rev = first_step_where(js["steps"], lambda s: s["reverse"])
        rs_rev = first_step_where(rs["steps"], lambda s: s["reverse"])
        rev_ok = (js_rev is None and rs_rev is None) or (
            js_rev is not None and rs_rev is not None and abs(js_rev - rs_rev) <= TOL_EVENT_STEPS
        )

        ok = (
            max_speed <= TOL_SPEED
            and max_pos <= TOL_POS
            and max_yaw <= TOL_ANGLE
            and max_lean <= TOL_ANGLE
            and max_pitch <= TOL_ANGLE
            and max_rpm_norm <= TOL_RPM_NORM
            and gear_ok
            and crash_ok
            and rev_ok
        )
        all_ok = all_ok and ok
        tag = "PASS" if ok else "FAIL"
        print(
            f"  [{tag}] {name:30s} "
            f"dSpeed={max_speed:.2e} dPos={max_pos:.2e} "
            f"dYaw={max_yaw:.2e} dLean={max_lean:.2e} dPitch={max_pitch:.2e} "
            f"dRpmNorm={max_rpm_norm:.2e} gears={len(rs_gears)} crash={rs_crash} rev={rs_rev}"
        )

    if not all_ok:
        print("PARITY CHECK FAILED!", file=sys.stderr)
        return 1
    print("ALL 6 JS-vs-RUST VEHICLE PHYSICS PARITY SCENARIOS PASSED.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
