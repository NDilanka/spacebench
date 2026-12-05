// Runs the SpaceBench WebAssembly build under Node for Step 1 and Step 2 gates.
//
// Usage:
//   node scripts/wasm_hash.mjs <wasm> --probe
//   node scripts/wasm_hash.mjs <wasm> <seed> <ticks>
//   node scripts/wasm_hash.mjs <wasm> --dock <tier 1..6> <seed> [--dump-log <path>]
//   node scripts/wasm_hash.mjs <wasm> --replay <tier 1..6> <seed> <log_path>
//   node scripts/wasm_hash.mjs <wasm> --text <tier 1..6> <seed> <actions_path>
//   node scripts/wasm_hash.mjs <wasm> --text-errors
//
// The module imports nothing, so the import object is empty.
// Failures print to stderr with exit code 1. Usage errors exit with code 2.

import { readFile, writeFile } from 'node:fs/promises';

const USAGE =
  'usage: node scripts/wasm_hash.mjs <wasm> --probe\n' +
  '       node scripts/wasm_hash.mjs <wasm> <seed> <ticks>\n' +
  '       node scripts/wasm_hash.mjs <wasm> --dock <tier 1..6> <seed> [--dump-log <path>]\n' +
  '       node scripts/wasm_hash.mjs <wasm> --replay <tier 1..6> <seed> <log_path>\n' +
  '       node scripts/wasm_hash.mjs <wasm> --text <tier 1..6> <seed> <actions_path>\n' +
  '       node scripts/wasm_hash.mjs <wasm> --text-errors';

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
  return formatSummaryLine(
    exportsObj,
    wasmPath,
    'spacebench_dock_result_hash',
    'spacebench_dock_result_meta',
  );
}

function formatSummaryLine(exportsObj, wasmPath, hashName, metaName) {
  const getHash = requireExport(exportsObj, hashName, wasmPath);
  const getMeta = requireExport(exportsObj, metaName, wasmPath);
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

const FNV_OFFSET = 0xcbf29ce484222325n;
const FNV_PRIME = 0x100000001b3n;
const U64_MASK = 0xffff_ffff_ffff_ffffn;

function fnv1aExtend(hash, bytes) {
  let h = hash;
  for (const byte of bytes) {
    h = ((h ^ BigInt(byte)) * FNV_PRIME) & U64_MASK;
  }
  return h;
}

function requireMemory(exportsObj, wasmPath) {
  const memory = exportsObj.memory;
  if (!(memory instanceof WebAssembly.Memory)) {
    throw new Error(`export memory is missing from ${wasmPath}`);
  }
  return memory;
}

// Calls `produce`, a text export that returns a byte length, and copies those bytes
// out of the shared output buffer.
function readOutBytes(exportsObj, wasmPath, produce) {
  const len = Number(produce());
  if (len === 0) {
    throw new Error(`text export returned no text in ${wasmPath}`);
  }
  const outPtr = Number(requireExport(exportsObj, 'spacebench_text_out_ptr', wasmPath)());
  return new Uint8Array(requireMemory(exportsObj, wasmPath).buffer, outPtr, len).slice();
}

function writeActionBytes(exportsObj, wasmPath, bytes) {
  const cap = Number(requireExport(exportsObj, 'spacebench_text_action_cap', wasmPath)());
  if (bytes.length > cap) {
    throw new Error(`action of ${bytes.length} bytes exceeds the ${cap}-byte scratch buffer`);
  }
  const ptr = Number(requireExport(exportsObj, 'spacebench_text_action_ptr', wasmPath)());
  new Uint8Array(requireMemory(exportsObj, wasmPath).buffer, ptr, bytes.length).set(bytes);
}

function textSnapshot(exportsObj, wasmPath) {
  const getHash = requireExport(exportsObj, 'spacebench_text_hash', wasmPath);
  const getMeta = requireExport(exportsObj, 'spacebench_text_meta', wasmPath);
  const parts = [];
  for (let i = 0; i < 5; i++) {
    parts.push(hex64(getHash(i)));
  }
  for (let i = 0; i < 6; i++) {
    parts.push(String(BigInt.asUintN(64, BigInt(getMeta(i)))));
  }
  return parts.join(' ');
}

function formatTextSummary(exportsObj, wasmPath, textFnv) {
  return (
    formatSummaryLine(exportsObj, wasmPath, 'spacebench_text_hash', 'spacebench_text_meta') +
    ` text_fnv=${hex64(textFnv)}`
  );
}

function runTextErrors(exportsObj, wasmPath) {
  const begin = requireExport(exportsObj, 'spacebench_text_begin', wasmPath);
  const step = requireExport(exportsObj, 'spacebench_text_step', wasmPath);
  const cap = Number(requireExport(exportsObj, 'spacebench_text_action_cap', wasmPath)());
  const enc = new TextEncoder();
  let failures = 0;
  let total = 0;

  // Writes `bytes` into the scratch buffer (null leaves it alone), calls step(len), and checks
  // the returned code and whether the observable state changed.
  const attempt = (name, bytes, len, expect, expectChanged) => {
    const before = textSnapshot(exportsObj, wasmPath);
    if (bytes !== null) {
      writeActionBytes(exportsObj, wasmPath, bytes);
    }
    const code = Number(step(len));
    const changed = textSnapshot(exportsObj, wasmPath) !== before;
    const ok = code === expect && changed === expectChanged;
    total += 1;
    if (!ok) {
      failures += 1;
    }
    process.stdout.write(
      `text-error ${name}: code=${code} expect=${expect} state=${changed ? 'changed' : 'unchanged'} -> ${ok ? 'PASS' : 'FAIL'}\n`,
    );
  };

  attempt('no-session', enc.encode('coast 1'), 7, 1, false);
  if (Number(begin(1, 0n)) !== 1) {
    throw new Error('spacebench_text_begin(1, 0) failed');
  }
  attempt('over-capacity', null, cap + 1, 4, false);
  attempt('non-utf8', Uint8Array.of(0xff, 0xfe, 0xfd), 3, 5, false);
  attempt('burn-3', enc.encode('burn 3'), 6, 6, false);
  attempt('coast-0', enc.encode('coast 0'), 7, 7, false);
  attempt('coast-1', enc.encode('coast 1'), 7, 0, true);

  process.stdout.write(`text-errors: ${total - failures} of ${total} expectations passed\n`);
  if (failures > 0) {
    process.exitCode = 1;
  }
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

  if (rest.length === 1 && rest[0] === '--text-errors') {
    runTextErrors(ex, wasmPath);
    return;
  }

  if (rest.length === 4 && rest[0] === '--text') {
    const tier = parseTier(rest[1]);
    const seed = parseU64(rest[2], 'seed');
    const actionsText = await readFile(rest[3], 'utf8');
    const begin = requireExport(ex, 'spacebench_text_begin', wasmPath);
    const step = requireExport(ex, 'spacebench_text_step', wasmPath);
    const briefFn = requireExport(ex, 'spacebench_text_brief', wasmPath);
    const displayFn = requireExport(ex, 'spacebench_text_display', wasmPath);
    if (begin(tier, seed) !== 1) {
      throw new Error(`spacebench_text_begin(${tier}, ${seed}) failed`);
    }
    let textFnv = fnv1aExtend(FNV_OFFSET, readOutBytes(ex, wasmPath, briefFn));
    textFnv = fnv1aExtend(textFnv, readOutBytes(ex, wasmPath, displayFn));
    const lines = actionsText.split(/\r?\n/);
    for (let idx = 0; idx < lines.length; idx++) {
      const trimmed = lines[idx].trim();
      if (trimmed.length === 0) continue;
      const bytes = new TextEncoder().encode(trimmed);
      writeActionBytes(ex, wasmPath, bytes);
      const code = Number(step(bytes.length));
      if (code !== 0) {
        throw new Error(`spacebench_text_step rejected action line ${idx + 1} with code ${code}`);
      }
      textFnv = fnv1aExtend(textFnv, readOutBytes(ex, wasmPath, displayFn));
    }
    process.stdout.write(formatTextSummary(ex, wasmPath, textFnv) + '\n');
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
