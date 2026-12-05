import type {
  CanonicalHashes,
  ReplayFileV1,
  SimulatedFlight,
  WasmBrief,
  WasmFrame,
} from '../types/replay';

interface SpacebenchWasmExports {
  memory: WebAssembly.Memory;
  spacebench_abi_probe(): bigint;
  spacebench_text_begin(tier: number, seed: bigint): number;
  spacebench_text_action_ptr(): number;
  spacebench_text_action_cap(): number;
  spacebench_text_step(len: number): number;
  spacebench_text_step_encoded(len: number, encoding: number): number;
  spacebench_text_display(): number;
  spacebench_text_out_ptr(): number;
  spacebench_viewer_brief_json(): number;
  spacebench_viewer_frame_json(): number;
}

let cachedModule: WebAssembly.Module | null = null;
let cachedWasmUrl: string | null = null;

async function getWasmModule(wasmUrl: string): Promise<WebAssembly.Module> {
  if (cachedModule && cachedWasmUrl === wasmUrl) {
    return cachedModule;
  }
  const resp = await fetch(wasmUrl);
  if (!resp.ok) {
    throw new Error(`Failed to fetch Wasm binary (${resp.status} ${resp.statusText}) at ${wasmUrl}`);
  }
  const bytes = await resp.arrayBuffer();
  cachedModule = await WebAssembly.compile(bytes);
  cachedWasmUrl = wasmUrl;
  return cachedModule;
}

function readOutText(ex: SpacebenchWasmExports, dec: TextDecoder, producer: () => number): string {
  const len = Number(producer());
  if (len <= 0) {
    throw new Error('Wasm text export returned empty output');
  }
  const ptr = Number(ex.spacebench_text_out_ptr());
  const view = new Uint8Array(ex.memory.buffer, ptr, len);
  return dec.decode(view);
}

export function compareHashes(
  actual: CanonicalHashes,
  expected: CanonicalHashes | null | undefined,
): { verified: boolean | null; mismatches: string[] } {
  if (!expected) {
    return { verified: null, mismatches: [] };
  }
  const keys: (keyof CanonicalHashes)[] = ['config', 'truth', 'display', 'command', 'outcome'];
  const mismatches = keys.filter((k) => expected[k] && actual[k] !== expected[k]);
  return { verified: mismatches.length === 0, mismatches };
}

export async function simulateReplayInWasm(
  replay: ReplayFileV1,
  wasmUrl: string,
  onProgress?: (done: number, total: number) => void,
): Promise<SimulatedFlight> {
  const t0 = performance.now();
  const mod = await getWasmModule(wasmUrl);
  const instance = await WebAssembly.instantiate(mod, {});
  const ex = instance.exports as unknown as SpacebenchWasmExports;

  const probe = BigInt.asUintN(64, BigInt(ex.spacebench_abi_probe()));
  if (probe !== 0xfedcba9876543210n) {
    throw new Error(`SpaceBench Wasm ABI probe mismatch: 0x${probe.toString(16)}`);
  }

  const tier = Math.max(1, Math.min(6, Math.trunc(replay.tier)));
  const seed = BigInt(replay.seed);
  if (ex.spacebench_text_begin(tier, seed) !== 1) {
    throw new Error(`spacebench_text_begin(${tier}, ${seed}) failed`);
  }

  const enc = new TextEncoder();
  const dec = new TextDecoder();
  const encodingCode = replay.encoding === 'ladder16' ? 1 : 0;
  const actionPtr = Number(ex.spacebench_text_action_ptr());
  const actionCap = Number(ex.spacebench_text_action_cap());

  const brief = JSON.parse(
    readOutText(ex, dec, () => ex.spacebench_viewer_brief_json()),
  ) as WasmBrief;

  const frames: WasmFrame[] = [];
  const readCurrentFrame = (actionText: string | null): WasmFrame => {
    const raw = JSON.parse(
      readOutText(ex, dec, () => ex.spacebench_viewer_frame_json()),
    ) as Omit<WasmFrame, 'actionText' | 'displayText'>;
    const displayText = readOutText(ex, dec, () => ex.spacebench_text_display());
    return {
      ...raw,
      actionText,
      displayText,
    };
  };

  frames.push(readCurrentFrame(null));
  const total = replay.actions.length;
  onProgress?.(0, total);

  for (let i = 0; i < total; i++) {
    const actionStr = replay.actions[i].trim();
    const bytes = enc.encode(actionStr);
    if (bytes.length > actionCap) {
      throw new Error(`Turn ${i + 1}: action exceeds ${actionCap} bytes`);
    }
    new Uint8Array(ex.memory.buffer, actionPtr, bytes.length).set(bytes);
    let rc = Number(ex.spacebench_text_step_encoded(bytes.length, encodingCode));
    // Fallback to Ticks parsing if an imported file omitted/mislabeled encoding
    if (rc === 6 && encodingCode === 1) {
      rc = Number(ex.spacebench_text_step(bytes.length));
    }
    if (rc !== 0) {
      throw new Error(`Wasm rejected action at turn ${i + 1} ("${actionStr}") with code ${rc}`);
    }
    frames.push(readCurrentFrame(actionStr));
    if (onProgress && ((i + 1) % 12 === 0 || i + 1 === total)) {
      onProgress(i + 1, total);
    }
  }

  const last = frames[frames.length - 1];
  const { verified, mismatches } = compareHashes(last.hashes, replay.expected_hashes);
  const simDurationMs = performance.now() - t0;
  const maxSimTimeS = last.tick * brief.dt_s;

  return {
    replay,
    brief,
    frames,
    hashVerified: verified,
    hashMismatchFields: mismatches,
    simDurationMs,
    maxSimTimeS,
  };
}
