#!/usr/bin/env python3
"""Headless Chrome browser verification for P3GE Rust + WASM Milestone 1.

Starts a temporary local HTTP server (always closed on exit), opens
/examples/scene/ in headless Chrome, validates runtime status, fixed-timestep
determinism (pause + stepFixed), captures visual screenshots, and verifies zero
console errors.

Usage:
  python3 tools/smoke_rust.py [--shot-dir <dir>]
"""
import json
import os
import random
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request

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


def verify_session(browser, url, shot_path, label):
    browser.call("Page.bringToFront")
    browser.open(url)
    browser.wait_for("window.p3geRust && window.p3geRust.status().ready === true", timeout=30)
    browser.sleep(1.2)

    s1 = browser.eval("window.p3geRust.status()")
    errors = [c for c in browser.console if c.startswith(("error:", "EXCEPTION:"))]
    assert not errors, f"[{label}] console errors: {errors}"
    assert s1["ready"] is True, f"[{label}] not ready: {s1}"
    assert s1["engine"] == "p3ge-rust", f"[{label}] unexpected engine: {s1}"
    assert s1["width"] > 0 and s1["height"] > 0, f"[{label}] invalid viewport: {s1}"
    assert s1["drawCalls"] >= 2, f"[{label}] drawCalls too low: {s1}"
    assert s1["triangles"] > 200, f"[{label}] triangles too low: {s1}"
    assert s1["frameCount"] >= 5, f"[{label}] frameCount did not advance: {s1} console={browser.console}"
    assert s1["fixedSteps"] >= 5, f"[{label}] fixedSteps did not advance: {s1}"
    assert s1["wasmMemoryBytes"] > 0, f"[{label}] wasmMemoryBytes missing: {s1}"

    # Verify Pause + deterministic manual fixed-step advance
    browser.eval("window.p3geRust.setPaused(true)")
    browser.sleep(0.25)
    sp0 = browser.eval("window.p3geRust.status()")
    assert sp0["paused"] is True, f"[{label}] failed to pause"
    steps_before = sp0["fixedSteps"]
    browser.sleep(0.25)
    sp1 = browser.eval("window.p3geRust.status()")
    assert sp1["fixedSteps"] == steps_before, f"[{label}] fixedSteps moved while paused"

    browser.eval("window.p3geRust.stepFixed(12)")
    browser.sleep(0.15)
    sp2 = browser.eval("window.p3geRust.status()")
    assert sp2["fixedSteps"] == steps_before + 12, (
        f"[{label}] stepFixed(12) expected {steps_before + 12}, got {sp2['fixedSteps']}"
    )

    # Resume and capture screenshot
    browser.eval("window.p3geRust.setPaused(false)")
    browser.sleep(0.35)
    if shot_path:
        os.makedirs(os.path.dirname(shot_path), exist_ok=True)
        browser.screenshot(shot_path)

    errors = [c for c in browser.console if c.startswith(("error:", "EXCEPTION:"))]
    assert not errors, f"[{label}] console errors: {errors}"

    print(
        f"PASS [{label}]: backend={s1['backend']!r} adapter={s1['adapter']!r} "
        f"surface={s1['surfaceFormat']!r} {s1['width']}x{s1['height']} "
        f"fps={s1['fps']:.1f} steps={s1['fixedSteps']} draws={s1['drawCalls']} "
        f"tris={s1['triangles']} mem={s1['wasmMemoryBytes'] / (1024*1024):.2f}MiB errors=0",
        flush=True,
    )
    return s1


class WebGpuProbeBrowser(cdp.Browser):
    """Variant launching Chrome with WebGPU flags enabled to verify wgpu+WGSL path if GPU/Vulkan exists."""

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
        time.sleep(2.0)


def main():
    shot_dir = None
    if "--shot-dir" in sys.argv:
        shot_dir = sys.argv[sys.argv.index("--shot-dir") + 1]

    port = random.randint(18100, 18900)
    srv = start_server(port)
    url = f"http://127.0.0.1:{port}/examples/scene/"
    try:
        # 1. Standard headless Chrome (SwiftShader -> verifies WebGL2 fallback or WebGPU)
        with cdp.Browser(width=1280, height=720) as b:
            shot1 = os.path.join(shot_dir, "01-rust-scene-default.png") if shot_dir else None
            verify_session(b, url, shot1, "desktop-default")

        # 2. WebGPU-enabled headless Chrome (verifies wgpu + WGSL path if host Vulkan/Dawn adapter exists)
        with WebGpuProbeBrowser(width=1280, height=720) as b:
            shot2 = os.path.join(shot_dir, "02-rust-scene-webgpu-probe.png") if shot_dir else None
            verify_session(b, url, shot2, "desktop-webgpu-probe")

        print("ALL RUST MILESTONE 1 BROWSER TESTS PASSED.")
    finally:
        srv.terminate()
        try:
            srv.wait(5)
        except subprocess.TimeoutExpired:
            srv.kill()
            srv.wait(5)


if __name__ == "__main__":
    main()
