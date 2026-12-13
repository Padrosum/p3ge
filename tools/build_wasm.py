#!/usr/bin/env python3
"""Build P3GE Rust WASM runtime (p3ge-web) and generate web JS bindings.

Usage:
  python3 tools/build_wasm.py           # release build -> examples/scene/pkg/
  python3 tools/build_wasm.py --debug   # debug build
"""
import gzip
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT_DIR = os.path.join(ROOT, "examples", "scene", "pkg")


def run(cmd):
    print("+", " ".join(cmd), flush=True)
    res = subprocess.run(cmd, cwd=ROOT)
    if res.returncode != 0:
        sys.exit(res.returncode)


def main():
    debug = "--debug" in sys.argv
    profile = "debug" if debug else "release"

    cargo_cmd = [
        "cargo",
        "build",
        "--target",
        "wasm32-unknown-unknown",
        "-p",
        "p3ge-web",
    ]
    if not debug:
        cargo_cmd.append("--release")
    run(cargo_cmd)

    wasm_path = os.path.join(ROOT, "target", "wasm32-unknown-unknown", profile, "p3ge_web.wasm")
    os.makedirs(OUT_DIR, exist_ok=True)
    run([
        "wasm-bindgen",
        "--target",
        "web",
        "--no-typescript",
        "--out-dir",
        OUT_DIR,
        wasm_path,
    ])

    bg_wasm = os.path.join(OUT_DIR, "p3ge_web_bg.wasm")
    if os.path.exists(bg_wasm):
        raw = open(bg_wasm, "rb").read()
        gz = gzip.compress(raw, compresslevel=9)
        print(f"WASM bundle: {len(raw) / 1024:.1f} KiB raw, {len(gz) / 1024:.1f} KiB gzip -> {OUT_DIR}")


if __name__ == "__main__":
    main()
