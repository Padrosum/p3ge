#!/usr/bin/env python3
"""Build P3GE Rust WASM runtime (p3ge-web) and generate web JS bindings.

Usage:
  python3 tools/build_wasm.py           # release build -> examples/scene/pkg/
  python3 tools/build_wasm.py --debug   # debug build
"""
import gzip
import os
import shutil
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT_DIRS = [
    os.path.join(ROOT, "examples", "scene", "pkg"),
    os.path.join(ROOT, "examples", "vehicle", "pkg"),
    os.path.join(ROOT, "examples", "world", "pkg"),
    os.path.join(ROOT, "examples", "traffic", "pkg"),
]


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
    primary_dir = OUT_DIRS[0]
    os.makedirs(primary_dir, exist_ok=True)
    run([
        "wasm-bindgen",
        "--target",
        "web",
        "--no-typescript",
        "--out-dir",
        primary_dir,
        wasm_path,
    ])
    for extra in OUT_DIRS[1:]:
        if os.path.exists(extra):
            shutil.rmtree(extra)
        shutil.copytree(primary_dir, extra)

    runtime_export_dir = os.path.join(ROOT, "editor", "web", "runtime_pkg")
    if os.path.exists(runtime_export_dir):
        shutil.rmtree(runtime_export_dir)
    shutil.copytree(primary_dir, runtime_export_dir)
    shutil.copy2(
        os.path.join(ROOT, "THIRD_PARTY_LICENSES.md"),
        os.path.join(runtime_export_dir, "THIRD_PARTY_LICENSES.md"),
    )

    bg_wasm = os.path.join(primary_dir, "p3ge_web_bg.wasm")
    if os.path.exists(bg_wasm):
        raw = open(bg_wasm, "rb").read()
        gz = gzip.compress(raw, compresslevel=9)
        print(f"Runtime WASM bundle: {len(raw) / 1024:.1f} KiB raw, {len(gz) / 1024:.1f} KiB gzip -> {len(OUT_DIRS)} example pkg dirs")

    # Build separate Editor WASM bundle (`--features editor`) into editor/web/pkg/
    editor_cmd = [
        "cargo",
        "build",
        "--target",
        "wasm32-unknown-unknown",
        "-p",
        "p3ge-web",
        "--features",
        "editor",
    ]
    if not debug:
        editor_cmd.append("--release")
    run(editor_cmd)
    editor_dir = os.path.join(ROOT, "editor", "web", "pkg")
    os.makedirs(editor_dir, exist_ok=True)
    run([
        "wasm-bindgen",
        "--target",
        "web",
        "--no-typescript",
        "--out-dir",
        editor_dir,
        wasm_path,
    ])
    ed_wasm = os.path.join(editor_dir, "p3ge_web_bg.wasm")
    if os.path.exists(ed_wasm):
        raw = open(ed_wasm, "rb").read()
        gz = gzip.compress(raw, compresslevel=9)
        print(f"Editor WASM bundle:  {len(raw) / 1024:.1f} KiB raw, {len(gz) / 1024:.1f} KiB gzip -> editor/web/pkg/")


if __name__ == "__main__":
    main()
