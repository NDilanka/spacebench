// Verifies all bundled replays in web/public/replays/manifest.json against
// web/public/wasm/spacebench_wasm.wasm for bit-exact 5-hash parity.

import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const webRoot = path.resolve(__dirname, '..');
const wasmPath = path.join(webRoot, 'public', 'wasm', 'spacebench_wasm.wasm');
const manifestPath = path.join(webRoot, 'public', 'replays', 'manifest.json');

const wasmBytes = await readFile(wasmPath);
const wasmMod = await WebAssembly.compile(wasmBytes);
const manifest = JSON.parse(await readFile(manifestPath, 'utf8'));

const enc = new TextEncoder();
const dec = new TextDecoder();

function readOut(ex, fn) {
  const len = Number(fn());
  if (len <= 0) throw new Error('Wasm export returned 0 bytes');
  const ptr = Number(ex.spacebench_text_out_ptr());
  return dec.decode(new Uint8Array(ex.memory.buffer, ptr, len));
}

let passed = 0;
let failed = 0;

for (const entry of manifest.replays) {
  const replayPath = path.join(webRoot, 'public', entry.file);
  const replay = JSON.parse(await readFile(replayPath, 'utf8'));

  const instance = await WebAssembly.instantiate(wasmMod, {});
  const ex = instance.exports;
  const probe = BigInt.asUintN(64, BigInt(ex.spacebench_abi_probe()));
  if (probe !== 0xfedcba9876543210n) {
    throw new Error(`ABI probe mismatch: 0x${probe.toString(16)}`);
  }

  const t0 = performance.now();
  if (Number(ex.spacebench_text_begin(replay.tier, BigInt(replay.seed))) !== 1) {
    throw new Error(`spacebench_text_begin failed for ${replay.id}`);
  }
  const brief = JSON.parse(readOut(ex, () => ex.spacebench_viewer_brief_json()));
  if (brief.thrusters.length !== 16 || brief.holds.length !== 3) {
    throw new Error(`unexpected brief geometry for ${replay.id}`);
  }

  const actionPtr = Number(ex.spacebench_text_action_ptr());
  const encCode = replay.encoding === 'ladder16' ? 1 : 0;

  let lastFrame = JSON.parse(readOut(ex, () => ex.spacebench_viewer_frame_json()));
  for (let i = 0; i < replay.actions.length; i++) {
    const bytes = enc.encode(replay.actions[i]);
    new Uint8Array(ex.memory.buffer, actionPtr, bytes.length).set(bytes);
    const rc = Number(ex.spacebench_text_step_encoded(bytes.length, encCode));
    if (rc !== 0) {
      throw new Error(`${replay.id} turn ${i + 1} rejected rc=${rc} ("${replay.actions[i]}")`);
    }
    lastFrame = JSON.parse(readOut(ex, () => ex.spacebench_viewer_frame_json()));
  }
  const elapsedMs = (performance.now() - t0).toFixed(0);

  const exp = replay.expected_hashes;
  const act = lastFrame.hashes;
  const hashOk =
    exp &&
    ['config', 'truth', 'display', 'command', 'outcome'].every((k) => exp[k] === act[k]);
  const outcomeOk = lastFrame.outcome === replay.summary.outcome && lastFrame.strict_success === replay.summary.strict_success;

  if (hashOk && outcomeOk) {
    passed += 1;
    console.log(
      `PASS ${replay.id.padEnd(36)} T${replay.tier} s${replay.seed} ${String(replay.actions.length).padStart(3)}T ` +
        `${lastFrame.outcome.padEnd(22)} strict=${String(lastFrame.strict_success).padEnd(5)} truth=${act.truth} (${elapsedMs}ms)`,
    );
  } else {
    failed += 1;
    console.error(`FAIL ${replay.id}: hashOk=${hashOk} outcomeOk=${outcomeOk}`);
    console.error('  expected:', JSON.stringify(exp), replay.summary.outcome, replay.summary.strict_success);
    console.error('  actual:  ', JSON.stringify(act), lastFrame.outcome, lastFrame.strict_success);
  }
}

console.log(`\nWasm replay parity: ${passed}/${manifest.replays.length} passed, ${failed} failed`);
if (failed > 0) process.exit(1);
