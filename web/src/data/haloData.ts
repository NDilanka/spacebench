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
  is_test: boolean;
}

export interface FrontierBaselineRow {
  model: string;
  provider: string;
  scope: string;
  completed: number;
  strict: number;
  rate: number;
  t1_t2: string;
  t3_t6: string;
  cost: string;
  is_ours: boolean;
  is_pilot: boolean;
}

export interface Leaderboard12Row {
  model: string;
  short_label: string;
  harness: string;
  context_badge: string;
  category: 'ours_4turn' | 'api_4turn' | 'droid_full' | 'base_4turn';
  strict_label: string;
  rate: number;
  easy: string;
  hard: string;
  valid_rate: number;
  notes: string;
}

export interface PlatformUsageRow {
  platform: string;
  role: string;
  spend: string;
}

export interface ResearchMetricsData {
  schema: string;
  team_lead: string;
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
    ffi_parity_test180: number;
    ffi_parity_judge30: number;
    wasm_sampled_verified: number;
    classical_strict: number;
    classical_rate: number;
    rule4_strict: number;
    rule4_rate: number;
    hf_gpu_spend_usd: number;
    hf_budget_usd: number;
    hf_dev_spend_usd: number;
    hf_cert_spend_usd: number;
    adapter_rev: string;
    ffi_commit: string;
    ffi_sha256: string;
  };
  branch_b_cert: {
    r2_strict: number;
    r2_total: number;
    r2_rate: number;
    r2_ci95_scenario: [number, number];
    r2_ci95_seed: [number, number];
    r2_holds_ge1: number;
    r2_holds_ge1_rate: number;
    r2_valid_turns: number;
    r2_total_turns: number;
    r2_valid_rate: number;
    base_strict: number;
    base_total: number;
    base_rate: number;
    mcnemar_p: string;
    ffi_episodes_exact: number;
    ffi_hashes_exact: number;
    ffi_max_impulse_err_ns: number;
    combined_6draw_strict: number;
    combined_6draw_total: number;
    combined_6draw_rate: number;
    series_delta_pp: number;
    cost_usd: number;
    check_orphans: number;
    seeds: Array<{
      seed: number;
      r2_strict: number;
      base_strict: number;
      total: number;
      r2_rate: number;
      valid_rate: number;
      mcnemar_p: string;
    }>;
    per_tier: Array<{
      tier: number;
      r2_strict: number;
      r2_total: number;
      r2_rate: number;
      base_strict: number;
    }>;
    cold_stage4_sft: {
      job_id: string;
      global_step: number;
      attended_tokens: number;
      output_tokens: number;
      train_loss: number;
      eval_loss_cert: number;
      eval_loss_orig: number;
      adapter_bytes: number;
      duration_min: number;
      cost_usd: number;
    };
  };
  leaderboard_12flight: {
    slice: string;
    ffi_commit: string;
    replay_verified: string;
    rows: Leaderboard12Row[];
  };
  blind_chat_judge: {
    dataset: string;
    protocol: string;
    total_verdicts: number;
    total_leaks: number;
    pooled_win_plus_tie_pct: number;
    pooled_win_plus_half_tie_pct: number;
    pooled_raw_p: number;
    cost_usd: number;
    base_mean_chars: number;
    r2_mean_chars: number;
    judges: Array<{
      judge: string;
      verdicts: number;
      raw_r2: number;
      raw_base: number;
      raw_ties: number;
      win_plus_tie_pct: number;
      win_plus_half_tie_pct: number;
      raw_p: number;
      strict_r2: number;
      strict_base: number;
      strict_p: number;
      debiased_r2: number;
      debiased_base: number;
      debiased_ties_flips: number;
      debiased_p: number;
      helpfulness_delta: number;
      coherence_delta: number;
      slot_a_picks: number;
      slot_b_picks: number;
      pos_flips: number;
      leaks: number;
    }>;
  };
  judge30: {
    n: number;
    seeds: string;
    base_strict: number;
    base_rate: number;
    r2_strict: number;
    r2_rate: number;
    r2_ci95: [number, number];
    mcnemar_p: number;
    valid_turns: number;
    total_turns: number;
    ffi_verified: number;
  };
  frontier_dec2026: {
    slice: string;
    ffi_commit: string;
    rows: FrontierBaselineRow[];
  };
  dev60_progression: Array<{
    stage: string;
    strict: number;
    total: number;
    rate: number;
  }>;
  draws: Array<{
    draw: number;
    strict: number;
    total: number;
    rate: number;
    valid_turns: number;
    total_turns: number;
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
    fuel_exhaustion_r1_count: number;
    fuel_exhaustion_r2_count: number;
    fuel_exhaustion_r1: number;
    fuel_exhaustion_r2: number;
  };
  gencap: {
    total_dock_leaks: number;
    total_dock_leak_prompts: number;
    gsm8k_n: number;
    gsm8k_base: number;
    gsm8k_r1: number;
    gsm8k_r2: number;
    gsm8k_delta: number;
    gsm8k_p: number;
    bfcl_n: number;
    bfcl_base: number;
    bfcl_r2: number;
    bfcl_delta: number;
    bfcl_p: number;
    mmlu_n: number;
    mmlu_base_256: number;
    mmlu_r2_256: number;
    mmlu_delta_256: number;
    mmlu_p: number;
    ifeval_n: number;
    ifeval_strict_base: number;
    ifeval_strict_r2: number;
    ifeval_strict_delta: number;
    ifeval_strict_p: number;
    ifeval_loose_base: number;
    ifeval_loose_r2: number;
    ifeval_loose_delta: number;
    ifeval_loose_p: number;
    plain_chat_leaks: number;
    plain_chat_n: number;
  };
  platforms_used: PlatformUsageRow[];
  t4_draw3_passes: string[];
  t4_representative_failure: string;
}

export const TIER_META: Record<number, { name: string; short: string; desc: string }> = {
  1: { name: 'Tier 1 · Idealised Nominal', short: 'T1 NOMINAL', desc: 'Clean state, nominal corridor offset' },
  2: { name: 'Tier 2 · Idealised Large Offset', short: 'T2 OFFSET', desc: 'Idealised physics with larger lateral & attitude offsets' },
  3: { name: 'Tier 3 · Sensor Noise & Bias', short: 'T3 NOISY', desc: 'Realistic navigation noise & attitude measurement bias' },
  4: { name: 'Tier 4 · Stuck-On Thruster Fault', short: 'T4 STUCK-ON', desc: 'Persistent stuck-on jet from reset; hard partial observability' },
  5: { name: 'Tier 5 · Failed-Off Thrusters + Noise', short: 'T5 FAILED-OFF', desc: '2–3 failed-off thrusters introduced over time with sensor noise' },
  6: { name: 'Tier 6 · Orbital CW Dynamics + Disturbances', short: 'T6 ORBITAL CW', desc: 'Full 6-DOF Clohessy–Wiltshire LEO orbital dynamics & disturbances' },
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
