// Verifies 100% bit-exact Native <-> wasm32-unknown-unknown per-tick FNV-1a
// whole-state hash parity for SpaceBench v2 (`crates/env`, `crates/dock2`
// Phases 1-5: propulsion/plume, RelNav sensors, soft-capture, ES-EKF closed-loop GNC).
//
// Usage:
//   node scripts/wasm2_parity.mjs <wasm_path> <native_bin_path>

import { execFileSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';

function hex64(val) {
  return BigInt.asUintN(64, BigInt(val)).toString(16).padStart(16, '0');
}

async function main() {
  const [wasmPath, nativeBin] = process.argv.slice(2);
  if (!wasmPath || !nativeBin) {
    console.error('usage: node scripts/wasm2_parity.mjs <wasm_path> <native_bin_path>');
    process.exit(2);
  }

  const wasmBytes = await readFile(wasmPath);
  const { instance } = await WebAssembly.instantiate(wasmBytes, {});
  const exp = instance.exports;

  let failures = 0;

  // 1. ABI probe
  const nativeProbe = execFileSync(nativeBin, ['--probe'], { encoding: 'utf8' }).trim();
  const wasmProbe = hex64(exp.spacebench_v2_abi_probe());
  const probeOk = nativeProbe === '20261205cafebabe' && wasmProbe === '20261205cafebabe';
  console.log(`ABI_PROBE         native=${nativeProbe} wasm=${wasmProbe} -> ${probeOk ? 'MATCH' : 'FAIL'}`);
  if (!probeOk) failures++;

  // 2. crates/env per-tick FNV-1a whole-state parity across seeds & tick horizons
  const envCases = [
    [1n, 0],
    [1n, 1],
    [1n, 200],
    [1n, 2000],
    [42n, 2000],
    [3735928559n, 2000],
    [999n, 2000],
  ];
  for (const [seed, ticks] of envCases) {
    const nh = execFileSync(nativeBin, ['--env', String(seed), String(ticks)], { encoding: 'utf8' }).trim();
    const wh = hex64(exp.spacebench_v2_env_run(seed, ticks));
    const ok = nh === wh && /^[0-9a-f]{16}$/.test(nh);
    console.log(`ENV_PARITY        seed=${seed} ticks=${ticks} native=${nh} wasm=${wh} -> ${ok ? 'MATCH' : 'FAIL'}`);
    if (!ok) failures++;
  }

  // 3. crates/dock2 full closed-loop As-Flown ISS per-tick FNV-1a whole-state parity
  const dock2Cases = [
    [1n, 0n],
    [1n, 500n],
    [1n, 4000n],
    [2n, 4000n],
    [7n, 4000n],
    [1n, 48000n],
  ];
  for (const [seed, ticks] of dock2Cases) {
    const nh = execFileSync(nativeBin, ['--dock2', String(seed), String(ticks)], { encoding: 'utf8' }).trim();
    const wh = hex64(exp.spacebench_v2_dock2_run(seed, ticks));
    const ok = nh === wh && /^[0-9a-f]{16}$/.test(nh);
    console.log(`DOCK2_PARITY      seed=${seed} ticks=${ticks} native=${nh} wasm=${wh} -> ${ok ? 'MATCH' : 'FAIL'}`);
    if (!ok) failures++;
  }

  // 4. Phase 3 RelNav sensor suite (DragonEye + IDA-2 PDT + Star Tracker + IMU across eclipse)
  const sensorCases = [
    [1n, 200],
    [1n, 3000],
    [42n, 3000],
    [999n, 3000],
  ];
  for (const [seed, ticks] of sensorCases) {
    const nh = execFileSync(nativeBin, ['--sensors', String(seed), String(ticks)], { encoding: 'utf8' }).trim();
    const wh = hex64(exp.spacebench_v2_sensors_run(seed, ticks));
    const ok = nh === wh && /^[0-9a-f]{16}$/.test(nh);
    console.log(`SENSORS_PARITY    seed=${seed} ticks=${ticks} native=${nh} wasm=${wh} -> ${ok ? 'MATCH' : 'FAIL'}`);
    if (!ok) failures++;
  }

  // 5. Phase 4 6-strut Stewart hexapod soft-capture & hard-capture mechanics (incl. bounce seed 999)
  const scCases = [
    [1n, 200],
    [1n, 4000],
    [7n, 6000],
    [999n, 1000],
  ];
  for (const [seed, ticks] of scCases) {
    const nh = execFileSync(nativeBin, ['--soft-capture', String(seed), String(ticks)], { encoding: 'utf8' }).trim();
    const wh = hex64(exp.spacebench_v2_soft_capture_run(seed, ticks));
    const ok = nh === wh && /^[0-9a-f]{16}$/.test(nh);
    console.log(`SOFTCAP_PARITY    seed=${seed} ticks=${ticks} native=${nh} wasm=${wh} -> ${ok ? 'MATCH' : 'FAIL'}`);
    if (!ok) failures++;
  }

  // 6. Phase 5 end-to-end closed-loop ES-EKF GNC -> Free Drift -> Soft-Capture -> Hard-Mate
  //    (seed 101 = mid-approach failed-off Draco jet; seed 202 = 12 s LIDAR blackout;
  //     seed 303 = simultaneous close-range blackout triggering Safe Abort Retreat)
  const clCases = [
    [1n, 500n],
    [1n, 40000n],
    [101n, 40000n],
    [202n, 40000n],
    [303n, 60000n],
  ];
  for (const [seed, ticks] of clCases) {
    const nh = execFileSync(nativeBin, ['--closed-loop', String(seed), String(ticks)], { encoding: 'utf8' }).trim();
    const wh = hex64(exp.spacebench_v2_closed_loop_run(seed, ticks));
    const ok = nh === wh && /^[0-9a-f]{16}$/.test(nh);
    console.log(`CLOSEDLOOP_PARITY seed=${seed} ticks=${ticks} native=${nh} wasm=${wh} -> ${ok ? 'MATCH' : 'FAIL'}`);
    if (!ok) failures++;
  }

  const total = 1 + envCases.length + dock2Cases.length + sensorCases.length + scCases.length + clCases.length;
  console.log(`\nWASM2_PARITY_SUMMARY: ${failures === 0 ? `ALL ${total}/${total} BIT-EXACT MATCHES` : `${failures} FAILURES`}`);
  process.exit(failures === 0 ? 0 : 1);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
