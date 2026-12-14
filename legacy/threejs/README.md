# P3GE Legacy Three.js Engine Archive

This directory preserves the original build-free Three.js ES module engine (`engine/` and `vendor/three/`) archived upon completion of **Phase 6** of the Rust + WebAssembly + `wgpu` migration (`docs/architecture/MIGRATION_ROADMAP.md`).

All active runtime development now lives in `crates/` (`p3ge-core`, `p3ge-math`, `p3ge-assets`, `p3ge-scene`, `p3ge-world`, `p3ge-physics`, `p3ge-vehicle`, `p3ge-animation`, `p3ge-ai`, `p3ge-audio`, `p3ge-renderer`, `p3ge-web`), `shaders/`, and `examples/{scene,vehicle,world,traffic}/`.
Shared Blender GLB assets (`chopper.glb`, `atv.glb`) remain in `examples/drive/assets/`.
