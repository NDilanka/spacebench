# SpaceBench Dock — Interactive 3D Three.js + WebAssembly Replay Viewer

Zero-backend static web application that deterministically re-simulates closed-loop 6-DOF spacecraft docking flights directly in the browser using `crates/wasm` (`spacebench_wasm.wasm`) and renders them in Three.js.

## Features

- **Live Deterministic Wasm Re-Simulation**: Loads compact action-log JSONs (`seed`, `tier`, `encoding`, `actions[]`) and steps the real Rust rigid-body + Clohessy-Wiltshire orbital + IDSS Rev F referee physics in-browser via Web Workers, verifying all 5 canonical 64-bit hashes (`config`, `truth`, `display`, `command`, `outcome`) bit-for-bit.
- **6-DOF Three.js Photorealistic LEO Viewport**: 1:1 Blender 5.3.0 Cycles-baked PBR spacecraft models (`public/models/crew_dragon.glb` and `public/models/iss_harmony_ida.glb`, 2K WebP ORM/Normal/Emissive atlases) rendered over real 4K NASA Visible Earth (`public/textures/earth/`) with `AgXToneMapping`, `EffectComposer` + `UnrealBloomPass` optical halation, pure `#000000` starless LEO void, AM0 Key Sun + nadir Earthshine + dynamic `PCFSoftShadowMap` shadows, razor-thin electric-blue Rayleigh horizon limb, 16 empirical vacuum Draco RCS plumes anchored to `THRUSTER_00`..`THRUSTER_15`, grazing-edge Fresnel approach corridor cone (`15°` + `200 m` keep-out sphere), `250 m / 30 m / 10 m` hold-point gates, body axes, velocity vector, and trajectory ribbon.
- **Camera Presets**: `Chase`, `Boresight` (with live COAS alignment reticle), `Corridor` (side elevation), and `Free Orbit` (synced across split-screen viewports).
- **Mission Telemetry HUD & Action Feed**: SpaceBench brand identity (`Geist`, `Geist Mono`, `SB Matrix`), live range/closing/lateral/attitude/rate readouts, propellant bar, 16-jet RCS pod schematic, turn-by-turn LLM action & rejected-attempt feed, and quantized `PilotDisplay` observation inspector.
- **Side-by-Side Comparison Mode**: Compare two flights on the exact same `(tier, seed)` (e.g. Zero-Shot Base Qwen3-4B vs. Fine-Tuned Qwen3-4B / `rule:4` / `classical`), synced by Sim Time (`MET`) or Turn, plus drag-and-drop / file-picker loading for any new SFT or DAgger `evaluate_docking.py` JSONL or `spacebench.replay.v1` JSON.

## Development & Build

```bash
cd web
npm install

# Rebuild crates/wasm (release wasm32-unknown-unknown) and copy into public/wasm/
npm run sync-wasm

# Verify all bundled replays achieve bit-exact 5-hash parity in Wasm
npm run verify-wasm

# Local dev server
npm run dev

# Production static bundle (output: web/dist/ — deploy directly to HF Static Spaces / GitHub Pages)
npm run build
npm run preview
```

## Converting New SFT / DAgger Eval Trajectories

Convert any Halo `evaluate_docking.py` trajectory JSONL into compact replay JSONs (or drag-and-drop the raw `.jsonl` directly into the viewer):

```bash
python3 web/scripts/convert_eval_trajectory.py \
  --input /path/to/eval_sft.jsonl \
  --output /tmp/sft_t6_s2004.json \
  --episode t6_s2004 \
  --label "Qwen3-4B SFT" \
  --pilot-kind sft
```
