import type { RejectedAttempt, ReplayFileV1, TurnEventAnnotation } from '../types/replay';

const OUTCOME_SLUGS: Record<number, string> = {
  0: 'in_flight',
  1: 'docked',
  2: 'contact_out_of_limits',
  3: 'hull_collision',
  4: 'corridor_breach',
  5: 'fuel_exhausted',
  6: 'timeout',
};

const TIER_NAMES: Record<number, string> = {
  1: 'Tier 1 · Idealised Aligned',
  2: 'Tier 2 · Idealised 6-DOF',
  3: 'Tier 3 · Noisy 6-DOF',
  4: 'Tier 4 · Stuck-On Fault',
  5: 'Tier 5 · Failed-Off Jets',
  6: 'Tier 6 · Orbital + Tumble',
};

function convertHaloEpisodeObject(
  ep: Record<string, unknown>,
  meta: Record<string, unknown>,
  fileName: string,
): ReplayFileV1 {
  const info = (ep.info as Record<string, unknown>) ?? ep;
  const tier = Number(info.tier ?? ep.tier ?? 1);
  const seed = Number(info.seed ?? ep.seed ?? 0);
  const envKwargs = (meta.env_kwargs as Record<string, unknown>) ?? {};
  const encoding = String(info.encoding ?? envKwargs.encoding ?? 'ladder16').toLowerCase();
  const model = String(meta.model ?? ep.model ?? fileName.replace(/\.(jsonl?|txt)$/i, ''));
  const actions = Array.isArray(info.executed_actions)
    ? info.executed_actions.map(String)
    : Array.isArray(ep.actions)
      ? ep.actions.map(String)
      : [];

  const turnEvents: Record<string, TurnEventAnnotation> = {};
  const trailingRejections: RejectedAttempt[] = [];
  if (Array.isArray(info.turn_log)) {
    let acceptedIdx = 0;
    let pending: RejectedAttempt[] = [];
    for (const rawEntry of info.turn_log) {
      const entry = rawEntry as Record<string, unknown>;
      if (entry.accepted) {
        acceptedIdx += 1;
        const rawText = typeof entry.raw_text === 'string' ? entry.raw_text : undefined;
        const canonical = actions[acceptedIdx - 1] ?? '';
        if (pending.length > 0 || (rawText && rawText.trim() !== canonical.trim())) {
          turnEvents[String(acceptedIdx)] = {
            ...(rawText && rawText.trim() !== canonical.trim() ? { raw_text: rawText.slice(0, 240) } : {}),
            ...(pending.length > 0 ? { rejected_before: pending } : {}),
          };
          pending = [];
        }
      } else {
        pending.push({
          status: String(entry.status ?? 'rejected'),
          raw_text: String(entry.raw_text ?? '').slice(0, 240),
          error: entry.error_message ? String(entry.error_message) : undefined,
        });
      }
    }
    if (pending.length > 0) {
      trailingRejections.push(...pending);
    }
  }

  const outcomeCode = Number(info.outcome ?? 0);
  const holdsRaw = Array.isArray(info.holds_completed) ? info.holds_completed : [false, false, false];
  const shortModel = model.includes('/') ? model.split('/').pop() ?? model : model;

  return {
    schema: 'spacebench.replay.v1',
    id: `imported_t${tier}_s${seed}_${Date.now().toString(36)}`,
    label: `${shortModel} (Imported)`,
    model,
    pilot_kind: 'imported',
    tier,
    tier_name: TIER_NAMES[tier] ?? `Tier ${tier}`,
    seed,
    encoding,
    actions,
    summary: {
      outcome: OUTCOME_SLUGS[outcomeCode] ?? 'in_flight',
      outcome_code: outcomeCode,
      strict_success: Boolean(info.strict_success),
      turns_taken: Number(info.turns_taken ?? actions.length),
      elapsed_ticks: Number(info.elapsed_ticks ?? 0),
      total_impulse_n_s: Number(info.total_impulse_n_s ?? 0),
      holds_completed: [Boolean(holdsRaw[0]), Boolean(holdsRaw[1]), Boolean(holdsRaw[2])],
      safety_violations: Number(info.safety_violations ?? 0),
      invalid_actions: Number(info.invalid_actions ?? 0),
      termination_reason: info.termination_reason ? String(info.termination_reason) : undefined,
    },
    expected_hashes: (info.hashes as ReplayFileV1['expected_hashes']) ?? null,
    ...(Object.keys(turnEvents).length > 0 ? { turn_events: turnEvents } : {}),
    ...(trailingRejections.length > 0 ? { trailing_rejections: trailingRejections } : {}),
  };
}

/**
 * Parses any SpaceBench replay artifact:
 * 1) SpaceBenchReplayV1 JSON (single object, array, or { replays: [...] })
 * 2) Raw Halo evaluate_docking.py trajectory JSONL (one or many episodes)
 * 3) SpaceBench crates/export JSONL (header + turn + footer records)
 */
export function parseUploadedReplayText(text: string, fileName: string): ReplayFileV1[] {
  const trimmed = text.trim();
  if (!trimmed) {
    throw new Error('File is empty');
  }

  // Try whole-file JSON first
  if (trimmed.startsWith('{') || trimmed.startsWith('[')) {
    try {
      const parsed = JSON.parse(trimmed) as unknown;
      if (Array.isArray(parsed)) {
        return parsed.map((item, idx) => normalizeSingleReplay(item as Record<string, unknown>, `${fileName}#${idx + 1}`));
      }
      const obj = parsed as Record<string, unknown>;
      if (Array.isArray(obj.replays)) {
        return obj.replays.map((item, idx) =>
          normalizeSingleReplay(item as Record<string, unknown>, `${fileName}#${idx + 1}`),
        );
      }
      if (Array.isArray(obj.flights)) {
        return obj.flights.map((item, idx) =>
          normalizeSingleReplay(item as Record<string, unknown>, `${fileName}#${idx + 1}`),
        );
      }
      return [normalizeSingleReplay(obj, fileName)];
    } catch {
      // Fall through to JSONL parsing
    }
  }

  // Parse as JSONL
  const lines = trimmed.split(/\r?\n/).filter((l) => l.trim().length > 0);
  const records = lines.map((line, i) => {
    try {
      return JSON.parse(line) as Record<string, unknown>;
    } catch (e) {
      throw new Error(`Invalid JSON on line ${i + 1}: ${(e as Error).message}`);
    }
  });

  // Case A: crates/export JSONL
  if (records[0]?.record === 'header') {
    const header = records[0];
    const actions: string[] = [];
    let footerHashes: ReplayFileV1['expected_hashes'] = null;
    for (const rec of records) {
      if (rec.record === 'turn' && typeof rec.action === 'string') {
        actions.push(rec.action);
      } else if (rec.record === 'footer' && rec.hashes) {
        footerHashes = rec.hashes as ReplayFileV1['expected_hashes'];
      }
    }
    const tier = Number(header.tier ?? 1);
    const seed = Number(header.seed ?? 0);
    const source = String(header.source ?? 'export');
    return [
      {
        schema: 'spacebench.replay.v1',
        id: `export_t${tier}_s${seed}_${source}`,
        label: `Export (${source}) · ${fileName}`,
        model: source,
        pilot_kind: 'imported',
        tier,
        tier_name: TIER_NAMES[tier] ?? `Tier ${tier}`,
        seed,
        encoding: 'ticks',
        actions,
        expected_hashes: footerHashes,
      },
    ];
  }

  // Case B: Halo evaluate_docking.py JSONL
  let meta: Record<string, unknown> = {};
  const replays: ReplayFileV1[] = [];
  for (const rec of records) {
    if (rec.type === 'meta') {
      meta = rec;
    } else if (rec.type === 'episode' || rec.info) {
      replays.push(convertHaloEpisodeObject(rec, meta, fileName));
    } else if (Array.isArray(rec.actions)) {
      replays.push(normalizeSingleReplay(rec, fileName));
    }
  }

  if (replays.length === 0) {
    throw new Error('No recognizable SpaceBench Dock episodes found in file');
  }
  return replays;
}

function normalizeSingleReplay(obj: Record<string, unknown>, fileName: string): ReplayFileV1 {
  if (obj.info && typeof obj.info === 'object') {
    return convertHaloEpisodeObject(obj, {}, fileName);
  }
  if (!Array.isArray(obj.actions)) {
    throw new Error('Replay JSON must contain an "actions" array (or Halo "info.executed_actions")');
  }
  const tier = Number(obj.tier ?? 1);
  const seed = Number(obj.seed ?? 0);
  return {
    schema: 'spacebench.replay.v1',
    id: String(obj.id ?? `custom_t${tier}_s${seed}_${Date.now().toString(36)}`),
    label: String(obj.label ?? obj.model ?? fileName.replace(/\.json$/i, '')),
    model: String(obj.model ?? obj.label ?? 'custom'),
    pilot_kind: String(obj.pilot_kind ?? 'imported'),
    tier,
    tier_name: String(obj.tier_name ?? TIER_NAMES[tier] ?? `Tier ${tier}`),
    seed,
    encoding: String(obj.encoding ?? 'ladder16').toLowerCase(),
    actions: obj.actions.map(String),
    summary: obj.summary as ReplayFileV1['summary'],
    expected_hashes: (obj.expected_hashes as ReplayFileV1['expected_hashes']) ?? null,
    notes: typeof obj.notes === 'string' ? obj.notes : undefined,
    turn_events: obj.turn_events as ReplayFileV1['turn_events'],
    trailing_rejections: obj.trailing_rejections as ReplayFileV1['trailing_rejections'],
  };
}
