import type { ReplayFileV1, SimulatedFlight, WasmBrief, WasmFrame } from '../types/replay';

// Exact frozen ladder16 tables from crates/text/src/action.rs
export const ON_LADDER16: readonly number[] = [
  7, 9, 12, 16, 22, 29, 38, 50, 67, 88, 117, 155, 206, 273, 362, 480,
];

export const COAST_LADDER16: readonly number[] = [
  0, 3, 5, 8, 14, 23, 39, 66, 110, 183, 306, 512, 856, 1431, 2392, 4000,
];

export interface ThrusterCoupleSpec {
  id: string;
  label: string;
  short: string;
  axis: 'trans' | 'rot';
  jets: number[];
  desc: string;
}

// Verified exact 16-thruster geometry from spacebench_viewer_brief_json()
export const SIX_DOF_COUPLES: readonly ThrusterCoupleSpec[] = [
  { id: 'tx_pos', label: '+X APPROACH', short: '+X', axis: 'trans', jets: [0, 4, 8, 12], desc: 'Forward closing burn (4×400N)' },
  { id: 'tx_neg', label: '-X BRAKE', short: '-X', axis: 'trans', jets: [1, 5, 9, 13], desc: 'Retro braking burn (4×400N)' },
  { id: 'ty_pos', label: '+Y RIGHT', short: '+Y', axis: 'trans', jets: [10, 14], desc: 'Lateral +Y translation (2×400N)' },
  { id: 'ty_neg', label: '-Y LEFT', short: '-Y', axis: 'trans', jets: [11, 15], desc: 'Lateral -Y translation (2×400N)' },
  { id: 'tz_neg', label: '-Z UP', short: '-Z', axis: 'trans', jets: [3, 7], desc: 'Vertical -Z zenith (2×400N)' },
  { id: 'tz_pos', label: '+Z DOWN', short: '+Z', axis: 'trans', jets: [2, 6], desc: 'Vertical +Z nadir (2×400N)' },
  { id: 'rx_pos', label: '+ROLL', short: '+R', axis: 'rot', jets: [2, 7], desc: 'Pure +X roll torque couple' },
  { id: 'rx_neg', label: '-ROLL', short: '-R', axis: 'rot', jets: [3, 6], desc: 'Pure -X roll torque couple' },
  { id: 'ry_pos', label: '+PITCH', short: '+P', axis: 'rot', jets: [8, 13], desc: 'Pure +Y pitch torque couple' },
  { id: 'ry_neg', label: '-PITCH', short: '-P', axis: 'rot', jets: [9, 12], desc: 'Pure -Y pitch torque couple' },
  { id: 'rz_pos', label: '+YAW', short: '+YW', axis: 'rot', jets: [1, 4], desc: 'Pure +Z yaw torque couple' },
  { id: 'rz_neg', label: '-YAW', short: '-YW', axis: 'rot', jets: [0, 5], desc: 'Pure -Z yaw torque couple' },
];

export function formatCoupleCommand(jets: number[], pulseTicks: number, coastTicks: number): string {
  const sorted = [...jets].sort((a, b) => a - b);
  const pulses = sorted.map((j) => `${j}:${pulseTicks}`).join(' ');
  return `fire ${pulses} coast ${coastTicks}`;
}

interface SpacebenchWasmExports {
  memory: WebAssembly.Memory;
  spacebench_abi_probe(): bigint;
  spacebench_text_begin(tier: number, seed: bigint): number;
  spacebench_text_action_ptr(): number;
  spacebench_text_action_cap(): number;
  spacebench_text_step_encoded(len: number, encoding: number): number;
  spacebench_text_display(): number;
  spacebench_text_out_ptr(): number;
  spacebench_viewer_brief_json(): number;
  spacebench_viewer_frame_json(): number;
}

let cachedMod: WebAssembly.Module | null = null;
async function loadWasmMod(): Promise<WebAssembly.Module> {
  if (cachedMod) return cachedMod;
  const url = new URL('./wasm/spacebench_wasm.wasm', window.location.href).href;
  const resp = await fetch(url);
  if (!resp.ok) throw new Error(`Failed to fetch Wasm binary (${resp.status})`);
  cachedMod = await WebAssembly.compile(await resp.arrayBuffer());
  return cachedMod;
}

function readOut(ex: SpacebenchWasmExports, dec: TextDecoder, fn: () => number): string {
  const len = Number(fn());
  if (len <= 0) throw new Error('Wasm returned empty output');
  const ptr = Number(ex.spacebench_text_out_ptr());
  return dec.decode(new Uint8Array(ex.memory.buffer, ptr, len));
}

export class LiveWasmPilot {
  private ex: SpacebenchWasmExports | null = null;
  private enc = new TextEncoder();
  private dec = new TextDecoder();
  private tier = 1;
  private seed = 3000;
  private brief: WasmBrief | null = null;
  private frames: WasmFrame[] = [];
  private actions: string[] = [];
  private done = false;

  async begin(tier: number, seed: number): Promise<SimulatedFlight> {
    const mod = await loadWasmMod();
    const inst = await WebAssembly.instantiate(mod, {});
    const ex = inst.exports as unknown as SpacebenchWasmExports;
    const probe = BigInt.asUintN(64, BigInt(ex.spacebench_abi_probe()));
    if (probe !== 0xfedcba9876543210n) {
      throw new Error(`ABI probe mismatch: 0x${probe.toString(16)}`);
    }
    this.tier = Math.max(1, Math.min(6, Math.trunc(tier)));
    this.seed = Math.trunc(seed);
    if (ex.spacebench_text_begin(this.tier, BigInt(this.seed)) !== 1) {
      throw new Error(`spacebench_text_begin(${this.tier}, ${this.seed}) failed`);
    }
    this.ex = ex;
    this.brief = JSON.parse(readOut(ex, this.dec, () => ex.spacebench_viewer_brief_json())) as WasmBrief;
    this.actions = [];
    this.done = false;
    this.frames = [this.readFrame(null)];
    return this.snapshotFlight();
  }

  private readFrame(actionText: string | null): WasmFrame {
    if (!this.ex) throw new Error('Wasm session not initialized');
    const raw = JSON.parse(readOut(this.ex, this.dec, () => this.ex!.spacebench_viewer_frame_json())) as Omit<
      WasmFrame,
      'actionText' | 'displayText'
    >;
    const displayText = readOut(this.ex, this.dec, () => this.ex!.spacebench_text_display());
    return { ...raw, actionText, displayText };
  }

  step(actionCmd: string): { ok: true; flight: SimulatedFlight; done: boolean } | { ok: false; error: string } {
    if (!this.ex || !this.brief) {
      return { ok: false, error: 'Simulator not initialized' };
    }
    if (this.done) {
      return { ok: false, error: 'Episode already terminated. Reset or Undo to continue.' };
    }
    const clean = actionCmd.trim();
    if (!clean) return { ok: false, error: 'Empty command' };
    const bytes = this.enc.encode(clean);
    const cap = Number(this.ex.spacebench_text_action_cap());
    if (bytes.length > cap) {
      return { ok: false, error: `Command exceeds ${cap} bytes` };
    }
    const ptr = Number(this.ex.spacebench_text_action_ptr());
    new Uint8Array(this.ex.memory.buffer, ptr, bytes.length).set(bytes);
    const rc = this.ex.spacebench_text_step_encoded(bytes.length, 1);
    if (rc < 0) {
      return {
        ok: false,
        error: `Rejected by SpaceBench ladder16 parser (code ${rc}). Use legal ON_LADDER16 pulses and COAST_LADDER16 coast.`,
      };
    }
    this.actions.push(clean);
    const nextFrame = this.readFrame(clean);
    this.frames = [...this.frames, nextFrame];
    if (rc === 1 || nextFrame.outcome !== 'in_flight') {
      this.done = true;
    }
    return { ok: true, flight: this.snapshotFlight(), done: this.done };
  }

  async undo(): Promise<SimulatedFlight> {
    const prevActions = this.actions.slice(0, -1);
    await this.begin(this.tier, this.seed);
    for (const a of prevActions) {
      const r = this.step(a);
      if (!r.ok) break;
    }
    return this.snapshotFlight();
  }

  isDone(): boolean {
    return this.done;
  }

  getActions(): string[] {
    return [...this.actions];
  }

  snapshotFlight(): SimulatedFlight {
    const brief = this.brief!;
    const last = this.frames[this.frames.length - 1];
    const replay: ReplayFileV1 = {
      schema: 'spacebench.replay.v1',
      id: `manual_t${this.tier}_s${this.seed}`,
      label: `MANUAL PILOT · T${this.tier} S${this.seed}`,
      model: 'human_pilot',
      pilot_kind: 'manual',
      tier: this.tier,
      seed: this.seed,
      encoding: 'ladder16',
      actions: [...this.actions],
    };
    return {
      replay,
      brief,
      frames: this.frames,
      hashVerified: true,
      hashMismatchFields: [],
      simDurationMs: 0,
      maxSimTimeS: last ? last.tick * brief.dt_s : 0,
    };
  }
}
