// Runs the SpaceBench WebAssembly build under Node for Step 1 and Step 2 gates.
//
// Usage:
//   node scripts/wasm_hash.mjs <wasm> --probe
//   node scripts/wasm_hash.mjs <wasm> <seed> <ticks>
//   node scripts/wasm_hash.mjs <wasm> --dock <tier 1..6> <seed> [--dump-log <path>]
//   node scripts/wasm_hash.mjs <wasm> --replay <tier 1..6> <seed> <log_path>
//
// The module imports nothing, so the import object is empty.
// Failures print to stderr with exit code 1. Usage errors exit with code 2.

import { readFile, writeFile } from 'node:fs/promises';

const USAGE =
  'usage: node scripts/wasm_hash.mjs <wasm> --probe\n' +
  '       node scripts/wasm_hash.mjs <wasm> <seed> <ticks>\n' +
  '       node scripts/wasm_hash.mjs <wasm> --dock <tier 1..6> <seed> [--dump-log <path>]\n' +
  '       node scripts/wasm_hash.mjs <wasm> --replay <tier 1..6> <seed> <log_path>';

class UsageError extends Error {}

function parseU32(text, name) {
  if (!/^\d+$/.test(text)) {
    throw new UsageError(`${name} must be a whole number, got "${text}"`);
  }
  const value = Number(text);
  if (value > 0xffff_ffff) {
    throw new UsageError(`${name} must fit in 32 bits, got "${text}"`);
  }
  return value;
}

function parseU64(text, name) {
  if (!/^\d+$/.test(text)) {
    throw new UsageError(`${name} must be a whole number, got "${text}"`);
  }
  const value = BigInt(text);
  if (value > 0xffff_ffff_ffff_ffffn) {
    throw new UsageError(`${name} must fit in 64 bits, got "${text}"`);
  }
  return value;
}

function parseTier(text) {
  const tier = parseU32(text, 'tier');
  if (tier < 1 || tier > 6) {
    throw new UsageError(`tier must be in 1..6, got "${text}"`);
  }
  return tier;
}

function hex64(val) {
  return BigInt.asUintN(64, BigInt(val)).toString(16).padStart(16, '0');
}

function outcomeLabel(code) {
  switch (Number(code)) {
    case 0:
      return 'InProgress';
    case 1:
      return 'Docked';
    case 2:
      return 'Failed(ContactOutOfLimits)';
    case 3:
      return 'Failed(HullCollision)';
    case 4:
      return 'Failed(CorridorBreach)';
    case 5:
      return 'Failed(FuelExhausted)';
    case 6:
      return 'Failed(Timeout)';
    default:
      return 'Unknown';
  }
}

function requireExport(exportsObj, name, wasmPath) {
  const fn = exportsObj[name];
  if (typeof fn !== 'function') {
    throw new Error(`export ${name} is missing from ${wasmPath}`);
  }
  return fn;
}

function formatDockSummary(exportsObj, wasmPath) {
  const getHash = requireExport(exportsObj, 'spacebench_dock_result_hash', wasmPath);
  const getMeta = requireExport(exportsObj, 'spacebench_dock_result_meta', wasmPath);
  const outcomeCode = BigInt.asUintN(64, BigInt(getMeta(0)));
  const holdsMask = BigInt.asUintN(64, BigInt(getMeta(1)));
  const violations = BigInt.asUintN(64, BigInt(getMeta(2)));
  const ticks = BigInt.asUintN(64, BigInt(getMeta(3)));
  const turns = BigInt.asUintN(64, BigInt(getMeta(4)));
  const cfg = hex64(getHash(0));
  const truth = hex64(getHash(1));
  const disp = hex64(getHash(2));
  const cmd = hex64(getHash(3));
  const out = hex64(getHash(4));
  return (
    `outcome=${outcomeLabel(outcomeCode)} holds=${holdsMask} violations=${violations} ` +
    `ticks=${ticks} turns=${turns} config=${cfg} truth=${truth} display=${disp} ` +
    `command=${cmd} outcome_hash=${out}`
  );
}

async function main(argv) {
  const [wasmPath, ...rest] = argv;
  if (wasmPath === undefined) {
    throw new UsageError('missing <wasm> path');
  }

  const bytes = await readFile(wasmPath);
  const { instance } = await WebAssembly.instantiate(bytes, {});
  const ex = instance.exports;

  if (rest.length === 1 && rest[0] === '--probe') {
    const probe = requireExport(ex, 'spacebench_abi_probe', wasmPath);
    process.stdout.write(hex64(probe()) + '\n');
    return;
  }

  if (rest.length === 2 && !rest[0].startsWith('--')) {
    const run = requireExport(ex, 'spacebench_scripted_run', wasmPath);
    const seed = parseU32(rest[0], 'seed');
    const ticks = parseU32(rest[1], 'ticks');
    process.stdout.write(hex64(run(seed, ticks)) + '\n');
    return;
  }

  if (
    (rest.length === 3 && rest[0] === '--dock') ||
    (rest.length === 5 && rest[0] === '--dock' && rest[3] === '--dump-log')
  ) {
    const tier = parseTier(rest[1]);
    const seed = parseU64(rest[2], 'seed');
    const dockRun = requireExport(ex, 'spacebench_dock_run', wasmPath);
    const ok = dockRun(tier, seed);
    if (ok !== 1) {
      throw new Error(`spacebench_dock_run(${tier}, ${seed}) returned ${ok}`);
    }
    if (rest.length === 5) {
      const getMeta = requireExport(ex, 'spacebench_dock_result_meta', wasmPath);
      const getWord = requireExport(ex, 'spacebench_dock_log_word', wasmPath);
      const logLen = Number(BigInt.asUintN(64, BigInt(getMeta(5))));
      const lines = [];
      for (let i = 0; i < logLen; i++) {
        const fields = [];
        for (let f = 0; f < 17; f++) {
          fields.push(String(getWord(i, f) >>> 0));
        }
        lines.push(fields.join(' '));
      }
      await writeFile(rest[4], lines.join('\n') + (lines.length > 0 ? '\n' : ''), 'utf8');
    }
    process.stdout.write(formatDockSummary(ex, wasmPath) + '\n');
    return;
  }

  if (rest.length === 4 && rest[0] === '--replay') {
    const tier = parseTier(rest[1]);
    const seed = parseU64(rest[2], 'seed');
    const logText = await readFile(rest[3], 'utf8');
    const begin = requireExport(ex, 'spacebench_dock_replay_begin', wasmPath);
    const setOn = requireExport(ex, 'spacebench_dock_replay_set_on', wasmPath);
    const step = requireExport(ex, 'spacebench_dock_replay_step', wasmPath);
    const finish = requireExport(ex, 'spacebench_dock_replay_finish', wasmPath);

    if (begin(tier, seed) !== 1) {
      throw new Error(`spacebench_dock_replay_begin(${tier}, ${seed}) failed`);
    }
    const lines = logText.split(/\r?\n/);
    for (let idx = 0; idx < lines.length; idx++) {
      const trimmed = lines[idx].trim();
      if (trimmed.length === 0) continue;
      const parts = trimmed.split(/\s+/);
      if (parts.length !== 17) {
        throw new Error(`log ${rest[3]}:${idx + 1}: expected 17 integers, found ${parts.length}`);
      }
      for (let j = 0; j < 16; j++) {
        setOn(j, parseU32(parts[j], `on_ticks[${j}]`));
      }
      const coast = parseU32(parts[16], 'coast_ticks');
      if (step(coast) !== 1) {
        throw new Error(`replay rejected command at line ${idx + 1}`);
      }
    }
    if (finish() !== 1) {
      throw new Error('spacebench_dock_replay_finish() failed');
    }
    process.stdout.write(formatDockSummary(ex, wasmPath) + '\n');
    return;
  }

  throw new UsageError('unrecognized arguments');
}

main(process.argv.slice(2)).catch((err) => {
  if (err instanceof UsageError) {
    console.error(`${err.message}\n${USAGE}`);
    process.exitCode = 2;
  } else {
    console.error(`error: ${err.name}: ${err.message}`);
    process.exitCode = 1;
  }
});
