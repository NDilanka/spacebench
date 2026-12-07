import type { CanonicalHashes, ReplayFileV1 } from '../types/replay';

export type DataShard = 'd1' | 'd2' | 'd3' | 'base' | 'rule4' | 'classical';
export type HaloModelId = 'dagger_r2_100' | 'base_qwen3_4b' | 'rule4' | 'classical';

export interface Test180FlightMeta {
  id: string;
  key: string; // e.g. "t6_s3016"
  shard: DataShard;
  model: HaloModelId;
  draw: number; // 1, 2, 3 for dagger_r2_100; 0 otherwise
  tier: number;
  seed: number;
  outcome: string;
  strict: boolean;
  turns: number;
  ticks: number;
  impulse: number;
  holds: number;
  invalid: number;
  hashes: CanonicalHashes;
}

export interface Test180IndexData {
  schema: string;
  total_flights: number;
  eval_flights_count: number;
  baseline_flights_count: number;
  tiers: number[];
  seeds: number[];
  encoding: string;
  adapter: {
    name: string;
    checkpoint: string;
    rev: string;
    base_model: string;
    lora: string;
  };
  flights: Test180FlightMeta[];
}

export interface TrainSampleRow {
  row_id: string;
  source: string;
  tier: number | null;
  seed: number | null;
  turn: number | null;
  priority_tag: string;
  tail_offset: number | null;
  range_m: number | null;
  closing_m_s: number | null;
  impulse_ns: number | null;
  coast_ticks: number | null;
  history_actions: string[];
  prompt: string;
  target: string;
  supervised: string;
}

export interface Train100SampleData {
  schema: string;
  dataset_name: string;
  total_train_rows: number;
  val_rows: number;
  sample_count: number;
  pool_counts: Record<string, number>;
  antichatter_audit: {
    midband_range_m: [number, number];
    large_burn_threshold_ns: number;
    max_allowed_large_burn_share: number;
    midband_total_rows: number;
    midband_large_burn_rows: number;
    midband_large_burn_share: number;
    midband_coast0_burn_share: number;
  };
  rows: TrainSampleRow[];
}

export interface ResearchStage {
  label: string;
  k: number;
  n: number;
  rate: number;
  ci_lo: number;
  ci_hi: number;
  color: string;
  is_test: boolean;
}

export interface ResearchMetricsData {
  schema: string;
  headline: {
    base_test180_strict: number;
    base_test180_total: number;
    base_test180_rate: number;
    base_test180_ci95: [number, number];
    base_valid_turns: number;
    base_total_turns: number;
    base_valid_rate: number;
    r2_pooled_strict: number;
    r2_pooled_total: number;
    r2_pooled_rate: number;
    r2_pooled_ci95: [number, number];
    cochrans_q: number;
    cochrans_p: number;
    r2_valid_turns: number;
    r2_total_turns: number;
    r2_valid_rate: number;
    parity_matches: number;
    parity_total: number;
    classical_strict: number;
    classical_rate: number;
    rule4_strict: number;
    rule4_rate: number;
    total_gpu_spend_usd: number;
    adapter_rev: string;
    ffi_sha256: string;
  };
  draws: Array<{
    draw: number;
    strict: number;
    total: number;
    rate: number;
    valid_turns: number;
    total_turns: number;
    by_tier: Record<string, { strict: number; total: number; holds3: number }>;
  }>;
  stages: ResearchStage[];
  per_tier_pooled: Record<
    string,
    {
      tier: number;
      r2_strict: number;
      r2_total: number;
      r2_rate: number;
      base_strict: number;
      base_total: number;
      rule4_strict: number;
      classical_strict: number;
    }
  >;
  antichatter_dev60: {
    midband_large_burn_r1: number;
    midband_large_burn_r2: number;
    fuel_exhaustion_r1: number;
    fuel_exhaustion_r2: number;
  };
  gencap: {
    gsm8k_n: number;
    gsm8k_base: number;
    gsm8k_r1: number;
    gsm8k_r2: number;
    gsm8k_p: number;
    mmlu_n: number;
    mmlu_base: number;
    mmlu_r2: number;
    plain_chat_leaks: number;
    plain_chat_n: number;
  };
  t4_draw3_passes: string[];
}

export const TIER_META: Record<number, { name: string; short: string; desc: string }> = {
  1: { name: 'Tier 1 · Idealised Nominal', short: 'T1 NOMINAL', desc: 'Clean state, nominal initial corridor offset' },
  2: { name: 'Tier 2 · Idealised Offset', short: 'T2 OFFSET', desc: 'Larger cross-track & attitude offsets' },
  3: { name: 'Tier 3 · Sensor Noise + Bias', short: 'T3 NOISY', desc: 'Realistic navigation noise & attitude bias' },
  4: { name: 'Tier 4 · Thruster Degradation', short: 'T4 DEGRADED', desc: 'Hardest tier: actuator mismatch & perturbations' },
  5: { name: 'Tier 5 · Nav Blackout', short: 'T5 BLACKOUT', desc: 'Intermittent navigation dropouts & sensor lag' },
  6: { name: 'Tier 6 · Full Orbital Stress', short: 'T6 FULL', desc: 'Full 6-DOF LEO disturbances & orbital dynamics' },
};

export function modelDisplayName(model: HaloModelId, draw?: number): string {
  switch (model) {
    case 'dagger_r2_100':
      return draw ? `DAgger R2 · D${draw}` : 'DAgger R2 (4B LoRA)';
    case 'base_qwen3_4b':
      return 'Base Qwen3-4B';
    case 'rule4':
      return 'rule:4 Teacher';
    case 'classical':
      return 'Classical Controller';
  }
}

export function formatOutcomeLabel(outcome: string, strict: boolean): string {
  if (strict) return 'STRICT DOCK';
  return outcome.replace(/_/g, ' ').toUpperCase();
}

let indexPromise: Promise<Test180IndexData> | null = null;
const shardPromises = new Map<DataShard, Promise<Record<string, string[]>>>();
let trainPromise: Promise<Train100SampleData> | null = null;
let metricsPromise: Promise<ResearchMetricsData> | null = null;

export function loadTest180Index(): Promise<Test180IndexData> {
  if (!indexPromise) {
    indexPromise = fetch('./data/test180_index.json').then(async (r) => {
      if (!r.ok) throw new Error(`Failed to load test180_index.json (${r.status})`);
      return (await r.json()) as Test180IndexData;
    });
  }
  return indexPromise;
}

export function loadShardActions(shard: DataShard): Promise<Record<string, string[]>> {
  let p = shardPromises.get(shard);
  if (!p) {
    p = fetch(`./data/actions_${shard}.json`).then(async (r) => {
      if (!r.ok) throw new Error(`Failed to load actions_${shard}.json (${r.status})`);
      return (await r.json()) as Record<string, string[]>;
    });
    shardPromises.set(shard, p);
  }
  return p;
}

export async function buildReplayFromMeta(meta: Test180FlightMeta): Promise<ReplayFileV1> {
  const shardMap = await loadShardActions(meta.shard);
  const actions = shardMap[meta.key] ?? [];
  const label = `${modelDisplayName(meta.model, meta.draw)} · T${meta.tier} S${meta.seed}`;
  return {
    schema: 'spacebench.replay.v1',
    id: meta.id,
    label,
    model: meta.model,
    pilot_kind: meta.model === 'rule4' || meta.model === 'classical' ? 'baseline' : 'llm',
    tier: meta.tier,
    tier_name: TIER_META[meta.tier]?.name ?? `Tier ${meta.tier}`,
    seed: meta.seed,
    encoding: 'ladder16',
    actions,
    expected_hashes: meta.hashes,
    summary: {
      outcome: meta.outcome,
      outcome_code: meta.strict ? 1 : 0,
      strict_success: meta.strict,
      turns_taken: meta.turns,
      elapsed_ticks: meta.ticks,
      total_impulse_n_s: meta.impulse,
      holds_completed: [meta.holds >= 1, meta.holds >= 2, meta.holds >= 3],
      safety_violations: 0,
      invalid_actions: meta.invalid,
    },
  };
}

export function loadTrain100Sample(): Promise<Train100SampleData> {
  if (!trainPromise) {
    trainPromise = fetch('./data/train_100_sample.json').then(async (r) => {
      if (!r.ok) throw new Error(`Failed to load train_100_sample.json (${r.status})`);
      return (await r.json()) as Train100SampleData;
    });
  }
  return trainPromise;
}

export function loadResearchMetrics(): Promise<ResearchMetricsData> {
  if (!metricsPromise) {
    metricsPromise = fetch('./data/research_metrics.json').then(async (r) => {
      if (!r.ok) throw new Error(`Failed to load research_metrics.json (${r.status})`);
      return (await r.json()) as ResearchMetricsData;
    });
  }
  return metricsPromise;
}
