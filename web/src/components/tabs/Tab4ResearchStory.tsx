import React, { useEffect, useMemo, useState } from 'react';
import {
  loadResearchMetrics,
  loadTrain100Sample,
  type ResearchMetricsData,
  type Train100SampleData,
} from '../../data/haloData';

const POOL_LABELS: Record<string, string> = {
  all: 'ALL 100 ROWS',
  spacebench_dagger_r2_tail: 'DAGGER R2 TAIL (10,000)',
  spacebench_r2_anchor: 'R2 ANCHOR (5,800)',
  spacebench_r1_retained: 'R1 RETAINED (4,000)',
  spacebench_cpu_noise_tail: 'CPU NOISE TAIL (2,200)',
  replay_gsm8k_self_distill: 'GSM8K SELF-DISTILL (997)',
  replay_mmlu_self_distill: 'MMLU SELF-DISTILL (227)',
  replay_chat_self_distill: 'CHAT SELF-DISTILL (166)',
};

export const Tab4ResearchStory: React.FC = () => {
  const [metrics, setMetrics] = useState<ResearchMetricsData | null>(null);
  const [sampleData, setSampleData] = useState<Train100SampleData | null>(null);
  const [err, setErr] = useState<string | null>(null);

  const [poolFilter, setPoolFilter] = useState<string>('all');
  const [tierFilter, setTierFilter] = useState<string>('all');
  const [search, setSearch] = useState<string>('');
  const [selectedRowId, setSelectedRowId] = useState<string>('');

  useEffect(() => {
    let cancelled = false;
    Promise.all([loadResearchMetrics(), loadTrain100Sample()])
      .then(([m, s]) => {
        if (cancelled) return;
        setMetrics(m);
        setSampleData(s);
        if (s.rows[0]) setSelectedRowId(s.rows[0].row_id);
      })
      .catch((e) => {
        if (!cancelled) setErr(e instanceof Error ? e.message : String(e));
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const filteredRows = useMemo(() => {
    if (!sampleData) return [];
    const q = search.trim().toLowerCase();
    return sampleData.rows.filter((r) => {
      if (poolFilter !== 'all' && r.source !== poolFilter) return false;
      if (tierFilter !== 'all' && String(r.tier ?? 'none') !== tierFilter) return false;
      if (q) {
        const hay = `${r.row_id} ${r.source} ${r.priority_tag} ${r.prompt} ${r.target}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [sampleData, poolFilter, tierFilter, search]);

  const activeRow = useMemo(
    () => filteredRows.find((r) => r.row_id === selectedRowId) ?? filteredRows[0] ?? null,
    [filteredRows, selectedRowId],
  );

  if (err) {
    return (
      <div className="t4-scroll">
        <div className="t4-container sb-mono" style={{ color: 'var(--sb-alert)' }}>
          Failed to load research metrics: {err}
        </div>
      </div>
    );
  }

  if (!metrics || !sampleData) {
    return (
      <div className="t4-scroll">
        <div className="t4-container sb-micro">LOADING VERIFIED BENCHMARK DATA…</div>
      </div>
    );
  }

  const h = metrics.headline;
  const j = metrics.judge30;
  const g = metrics.gencap;
  const tiers = [1, 2, 3, 4, 5, 6].map((t) => metrics.per_tier_pooled[String(t)]);
  const full36Frontier = metrics.frontier_dec2026.rows.filter((r) => !r.is_pilot);

  return (
    <div className="t4-scroll">
      <div className="t4-container">
        {/* SECTION 1: HEADLINE SUMMARY & MANDATORY ATTRIBUTION */}
        <section style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', flexWrap: 'wrap', gap: 12 }}>
            <div>
              <div className="sb-micro" style={{ color: 'var(--sb-fg-3)', marginBottom: 4 }}>
                HALO FT-HF TECHNICAL WRITEUP · TEAM LEAD: {metrics.team_lead} · FROZEN SPACEBENCH FFI {h.ffi_commit}
              </div>
              <h1
                className="hd-display"
                style={{ margin: 0, fontSize: 30, letterSpacing: '0.07em', color: 'var(--sb-fg)' }}
              >
                TEACHING A 4B MODEL 6-DOF SPACECRAFT DOCKING FOR ~$115 HF COMPUTE
              </h1>
            </div>
            <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
              <span className="hd-tag">TEAM LEAD: {metrics.team_lead}</span>
              <span className="hd-tag hd-tag--mint">
                REV {h.adapter_rev} · {h.ffi_parity_test180}+{h.ffi_parity_judge30} FULL FFI · {h.wasm_sampled_verified} WASM VERIFIED
              </span>
            </div>
          </div>

          <p style={{ margin: 0, maxWidth: 980, color: 'var(--sb-fg-2)', fontSize: 13.5, lineHeight: 1.55 }}>
            Using interactive DAgger takeover mining, anti-chatter filtering, and self-distilled general replay on the
            frozen SpaceBench 6-DOF simulator, a single LoRA adapter (r=64, alpha=128) lifts Qwen3-4B-Instruct-2507 from
            0/180 (0.0%) to 246/540 (45.56%, 180 held-out scenarios repeated 3 times; scenario-clustered 95% CI
            [39.86%, 51.25%]) strict dockings, transfers to 14/30 (46.67%) on fresh unseen judge-30 scenarios
            (p=0.000122), and beats Dec 2026 zero-shot frontier baselines on the paired 36-scenario slice — including
            gpt-6.2-sol (10/36; 0/24 on hard tiers T3–T6) and 9x larger qwen4-35b-a3b (0/36).
          </p>

          <div className="t4-kpi-grid">
            <div className="t4-kpi-cell">
              <span className="sb-micro">180 SCENARIOS ×3 REPEATS</span>
              <span className="t4-kpi-num" style={{ color: 'var(--sb-mint)' }}>
                {h.r2_pooled_rate.toFixed(2)}%
              </span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                {h.r2_pooled_strict}/{h.r2_pooled_total} · BASE 0/180 (0.0%)
              </span>
            </div>
            <div className="t4-kpi-cell">
              <span className="sb-micro">FRESH UNSEEN JUDGE-30</span>
              <span className="t4-kpi-num" style={{ color: 'var(--sb-mint)' }}>
                {j.r2_rate.toFixed(2)}%
              </span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                {j.r2_strict}/{j.n} VS 0/30 · P={j.mcnemar_p}
              </span>
            </div>
            <div className="t4-kpi-cell">
              <span className="sb-micro">PAIRED 36-FLIGHT FRONTIER</span>
              <span className="t4-kpi-num">16/13/13 vs 10</span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                GPT-6.2-SOL 0/24 T3–T6 · QWEN4 0/36
              </span>
            </div>
            <div className="t4-kpi-cell">
              <span className="sb-micro">4-DOMAIN GENCAP RETENTION</span>
              <span className="t4-kpi-num">
                {g.gsm8k_r2.toFixed(1)}% / {g.bfcl_r2.toFixed(1)}%
              </span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                GSM8K / BFCL V3 · {g.total_dock_leaks}/{g.total_dock_leak_prompts.toLocaleString()} LEAKS
              </span>
            </div>
            <div className="t4-kpi-cell">
              <span className="sb-micro">HF TRAINING & EVAL SPEND</span>
              <span className="t4-kpi-num">~${h.hf_gpu_spend_usd}</span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                1× H200 · VALID {h.r2_valid_rate.toFixed(3)}%
              </span>
            </div>
          </div>
        </section>

        {/* SECTION 2: DEC 2026 ZERO-SHOT FRONTIER BASELINES (PUBLIC-SAFE) */}
        <section className="t4-card">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 8 }}>
            <div>
              <span className="sb-label">DEC 2026 ZERO-SHOT FRONTIER BASELINES · PAIRED 36-SCENARIO SLICE</span>
              <div className="sb-micro" style={{ color: 'var(--sb-fg-3)', marginTop: 2 }}>
                IDENTICAL {metrics.frontier_dec2026.slice.toUpperCase()} · FROZEN FFI {metrics.frontier_dec2026.ffi_commit} · BUDGET ABORTS EXCLUDED FROM DENOMINATORS
              </div>
            </div>
            <span className="hd-tag hd-tag--mint">HARD TIERS T3–T6: R2 7–0 (P=0.0156), 3–0, 5–0 VS GPT-6.2-SOL</span>
          </div>

          {/* Horizontal comparison bar visual for Full-36 completed runs */}
          <div style={{ display: 'grid', gridTemplateColumns: '1fr', gap: 6, padding: '4px 0 6px' }}>
            {full36Frontier.map((r) => (
              <div
                key={r.model}
                style={{
                  display: 'grid',
                  gridTemplateColumns: '260px minmax(0, 1fr) 150px',
                  alignItems: 'center',
                  gap: 12,
                }}
              >
                <span className="sb-mono" style={{ fontSize: 11.5, color: r.is_ours ? 'var(--sb-fg)' : 'var(--sb-fg-2)' }}>
                  {r.model}
                </span>
                <div style={{ height: 10, background: 'rgba(255,255,255,0.06)', position: 'relative' }}>
                  <div
                    style={{
                      width: `${Math.max(r.rate > 0 ? 2 : 0, (r.rate / 50) * 100)}%`,
                      height: '100%',
                      background: r.is_ours ? 'var(--sb-mint)' : r.rate > 0 ? 'rgba(244,246,249,0.55)' : 'var(--sb-alert)',
                    }}
                  />
                </div>
                <span className="sb-mono" style={{ fontSize: 11, textAlign: 'right', color: r.is_ours ? 'var(--sb-mint)' : 'var(--sb-fg-2)' }}>
                  {r.strict}/{r.completed} ({r.rate.toFixed(1)}%) · T3–6 {r.t3_t6}
                </span>
              </div>
            ))}
          </div>

          <div style={{ overflowX: 'auto' }}>
            <table className="t4-table">
              <thead>
                <tr>
                  <th>MODEL</th>
                  <th>PROVIDER</th>
                  <th>SCOPE</th>
                  <th>STRICT DOCKED</th>
                  <th>T1–T2</th>
                  <th>HARD T3–T6</th>
                  <th>COST / NOTES</th>
                </tr>
              </thead>
              <tbody>
                {metrics.frontier_dec2026.rows.map((r) => (
                  <tr key={r.model}>
                    <td style={{ color: r.is_ours ? 'var(--sb-mint)' : 'var(--sb-fg)', fontWeight: r.is_ours ? 600 : 400 }}>
                      {r.model}
                    </td>
                    <td style={{ color: 'var(--sb-fg-3)' }}>{r.provider}</td>
                    <td style={{ color: r.is_pilot ? 'var(--sb-amber)' : 'var(--sb-fg-2)' }}>{r.scope}</td>
                    <td style={{ color: r.is_ours ? 'var(--sb-mint)' : r.strict > 0 ? 'var(--sb-fg)' : 'var(--sb-alert)' }}>
                      {r.strict}/{r.completed} ({r.rate.toFixed(1)}%)
                    </td>
                    <td>{r.t1_t2}</td>
                    <td style={{ color: r.is_ours ? 'var(--sb-mint)' : 'var(--sb-fg-2)' }}>{r.t3_t6}</td>
                    <td style={{ color: 'var(--sb-fg-3)' }}>{r.cost}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="sb-micro" style={{ color: 'var(--sb-fg-3)', lineHeight: 1.5 }}>
            *PILOT NOTE: Budget/latency-gated pilots (mistral-large-4 T2 cut after 84 min at ~20–25 s/turn; claude-haiku-5.5,
            claude-opus-5.5, gpt-4.1 capped by per-provider budget) exclude incomplete episodes from denominators. Every
            completed frontier episode is deterministically replay-verified on frozen FFI {metrics.frontier_dec2026.ffi_commit}.
          </div>
        </section>

        {/* SECTION 3: SAME-SPLIT DEV-60 PROGRESSION, TEST-180 x3 & PER-TIER BREAKDOWN */}
        <section className="t4-two-col">
          {/* Chart A: Same-split dev-60 vs sealed test-180 x3 & Judge-30 */}
          <div className="t4-card">
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
              <span className="sb-label">SAME-SPLIT DEV-60 PROGRESSION & SEALED FINAL BENCHMARKS (95% CI)</span>
              <span className="sb-micro">DEV-60: 2→7→20→20 · BURNS 63.8%→23.2%</span>
            </div>
            <svg viewBox="0 0 740 245" style={{ width: '100%', height: 'auto', display: 'block' }}>
              {[0, 20, 40, 60].map((pct) => {
                const y = 192 - (pct / 65) * 156;
                return (
                  <g key={pct}>
                    <line x1={38} y1={y} x2={728} y2={y} stroke="rgba(255,255,255,0.08)" strokeWidth={1} />
                    <text x={32} y={y + 3} textAnchor="end" fill="#636b78" fontSize={9.5} fontFamily="Geist Mono, monospace">
                      {pct}%
                    </text>
                  </g>
                );
              })}
              {/* Split boundary between same-split dev-60 (0..4) and sealed final splits (5..10) */}
              <line x1={352} y1={24} x2={352} y2={196} stroke="rgba(255,255,255,0.28)" strokeDasharray="3 3" />
              <text x={194} y={18} textAnchor="middle" fill="#636b78" fontSize={8.8} fontFamily="Geist Mono, monospace">
                SAME-SPLIT DEV-60 (0→2→7→20→20 / 60)
              </text>
              <text x={542} y={18} textAnchor="middle" fill="#f4f6f9" fontSize={8.8} fontFamily="Geist Mono, monospace">
                SEALED TEST-180 (×3 REPEATS) & FRESH JUDGE-30
              </text>

              {metrics.stages.map((st, idx) => {
                const slotW = 62;
                const x = 44 + idx * slotW;
                const barW = 36;
                const pct = st.rate * 100;
                const hBar = Math.max(1.5, (pct / 65) * 156);
                const y = 192 - hBar;
                const ciLoY = 192 - ((st.ci_lo * 100) / 65) * 156;
                const ciHiY = 192 - ((st.ci_hi * 100) / 65) * 156;
                const isHighlight = idx >= metrics.stages.length - 2;
                const fill = isHighlight
                  ? '#2ce59b'
                  : st.is_test
                    ? st.k === 0
                      ? '#3b424d'
                      : 'rgba(244,246,249,0.72)'
                    : 'rgba(255,255,255,0.26)';
                const lines = st.label.split('\n');
                return (
                  <g key={st.label}>
                    <rect x={x} y={y} width={barW} height={hBar} fill={fill} />
                    <line x1={x + barW / 2} y1={ciHiY} x2={x + barW / 2} y2={ciLoY} stroke="#f4f6f9" strokeWidth={1.1} />
                    <line x1={x + barW / 2 - 4} y1={ciHiY} x2={x + barW / 2 + 4} y2={ciHiY} stroke="#f4f6f9" strokeWidth={1.1} />
                    <line x1={x + barW / 2 - 4} y1={ciLoY} x2={x + barW / 2 + 4} y2={ciLoY} stroke="#f4f6f9" strokeWidth={1.1} />
                    <text
                      x={x + barW / 2}
                      y={Math.min(y, ciHiY) - 6}
                      textAnchor="middle"
                      fill={isHighlight ? '#2ce59b' : '#f4f6f9'}
                      fontSize={9}
                      fontWeight={isHighlight ? 700 : 500}
                      fontFamily="Geist Mono, monospace"
                    >
                      {pct.toFixed(1)}%
                    </text>
                    <text x={x + barW / 2} y={208} textAnchor="middle" fill="#9ba3b0" fontSize={8} fontFamily="Geist Mono, monospace">
                      {lines[0]}
                    </text>
                    <text x={x + barW / 2} y={219} textAnchor="middle" fill="#636b78" fontSize={7.8} fontFamily="Geist Mono, monospace">
                      {lines[2] ?? lines[1]}
                    </text>
                  </g>
                );
              })}
            </svg>
            <div className="sb-micro" style={{ color: 'var(--sb-fg-2)', lineHeight: 1.45 }}>
              SAME-SPLIT DEV-60 DIAGNOSIS: R1 & R2 both dock 20/60 (33.3%), while R2 cuts mid-band large burns (≥1,500 N·s)
              from 63.76% → 23.18%, drops fuel-exhaustion failures from 34/60 (56.7%) → 11/60 (18.3%), and recovers GSM8K
              from 79.45% → 89.54%.
            </div>
          </div>

          {/* Chart B: Per-Tier Breakdown Table */}
          <div className="t4-card">
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
              <span className="sb-label">180 HELD-OUT SCENARIOS ×3 · PER-TIER BREAKDOWN</span>
              <span className="sb-micro">30 SCENARIOS/TIER ×3 = 90</span>
            </div>
            <table className="t4-table">
              <thead>
                <tr>
                  <th>TIER</th>
                  <th>BASE 4B</th>
                  <th>DAGGER R2 (×3)</th>
                  <th>RATE</th>
                  <th>RULE:4</th>
                  <th>CLASSICAL</th>
                </tr>
              </thead>
              <tbody>
                {tiers.map((row) => (
                  <tr key={row.tier}>
                    <td style={{ color: 'var(--sb-fg)', fontWeight: 600 }}>T{row.tier}</td>
                    <td style={{ color: 'var(--sb-fg-3)' }}>0 / 30</td>
                    <td style={{ color: row.r2_strict > 0 ? 'var(--sb-fg)' : 'var(--sb-alert)' }}>
                      {row.r2_strict} / {row.r2_total}
                    </td>
                    <td>
                      <div style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                        <div style={{ width: 58, height: 5, background: 'rgba(255,255,255,0.08)' }}>
                          <div
                            style={{
                              width: `${row.r2_rate}%`,
                              height: '100%',
                              background: row.r2_rate >= 50 ? 'var(--sb-mint)' : row.r2_rate > 5 ? 'var(--sb-fg)' : 'var(--sb-amber)',
                            }}
                          />
                        </div>
                        <span>{row.r2_rate.toFixed(1)}%</span>
                      </div>
                    </td>
                    <td style={{ color: 'var(--sb-fg-2)' }}>{row.rule4_strict}/30</td>
                    <td style={{ color: 'var(--sb-fg-2)' }}>{row.classical_strict}/30</td>
                  </tr>
                ))}
                <tr style={{ borderTop: '1px solid var(--sb-line-strong)', fontWeight: 700 }}>
                  <td>TOTAL</td>
                  <td style={{ color: 'var(--sb-alert)' }}>0 / 180</td>
                  <td style={{ color: 'var(--sb-mint)' }}>246 / 540</td>
                  <td style={{ color: 'var(--sb-mint)' }}>45.56%</td>
                  <td>179/180</td>
                  <td>178/180</td>
                </tr>
              </tbody>
            </table>

            <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: 11, color: 'var(--sb-fg-2)', paddingTop: 4 }} className="sb-mono">
              <span>D1: 78/180 (43.3%)</span>
              <span>D2: 85/180 (47.2%)</span>
              <span>D3: 83/180 (46.1%)</span>
            </div>
            <div className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
              FRESH JUDGE-30 (SEEDS 1,000,000–1,000,004): 14/30 (46.67%) VS BASE 0/30 · 6,812/6,812 VALID · 60/60 FFI EXACT
            </div>
          </div>
        </section>

        {/* SECTION 4: OFFICIAL RESCORED 4-DOMAIN GENCAP & HONEST LIMITS */}
        <section className="t4-two-col">
          <div className="t4-card">
            <span className="sb-label">4-DOMAIN GENERAL-CAPABILITY AUDIT (OFFICIAL RESCORED IFEVAL · 0/1,541 LEAKS)</span>
            <table className="t4-table">
              <thead>
                <tr>
                  <th>BENCHMARK</th>
                  <th>SAMPLE</th>
                  <th>BASE 4B</th>
                  <th>DAGGER R2</th>
                  <th>DELTA / P</th>
                </tr>
              </thead>
              <tbody>
                <tr>
                  <td>GSM8K exact accuracy</td>
                  <td style={{ color: 'var(--sb-fg-3)' }}>n=1,319</td>
                  <td>{g.gsm8k_base.toFixed(2)}% (R1 {g.gsm8k_r1.toFixed(2)}%)</td>
                  <td style={{ color: 'var(--sb-mint)' }}>{g.gsm8k_r2.toFixed(2)}%</td>
                  <td>{g.gsm8k_delta.toFixed(2)} pp (p={g.gsm8k_p})</td>
                </tr>
                <tr>
                  <td>BFCL v3 tool-use (custom JSON)</td>
                  <td style={{ color: 'var(--sb-fg-3)' }}>n=400</td>
                  <td>{g.bfcl_base.toFixed(2)}%</td>
                  <td style={{ color: 'var(--sb-mint)' }}>{g.bfcl_r2.toFixed(2)}%</td>
                  <td style={{ color: 'var(--sb-mint)' }}>+{g.bfcl_delta.toFixed(2)} pp (p={g.bfcl_p})</td>
                </tr>
                <tr>
                  <td>MMLU subset (max_tokens=256)</td>
                  <td style={{ color: 'var(--sb-fg-3)' }}>n=500</td>
                  <td>{g.mmlu_base_256.toFixed(2)}%</td>
                  <td>{g.mmlu_r2_256.toFixed(2)}%</td>
                  <td style={{ color: 'var(--sb-fg-2)' }}>{g.mmlu_delta_256.toFixed(2)} pp (p={g.mmlu_p})</td>
                </tr>
                <tr>
                  <td>Official Google IFEval (strict)</td>
                  <td style={{ color: 'var(--sb-fg-3)' }}>n=541</td>
                  <td>{g.ifeval_strict_base.toFixed(2)}%</td>
                  <td>{g.ifeval_strict_r2.toFixed(2)}%</td>
                  <td style={{ color: 'var(--sb-amber)' }}>{g.ifeval_strict_delta.toFixed(2)} pp (p={g.ifeval_strict_p.toFixed(4)})</td>
                </tr>
                <tr>
                  <td>Official Google IFEval (loose)</td>
                  <td style={{ color: 'var(--sb-fg-3)' }}>n=541</td>
                  <td>{g.ifeval_loose_base.toFixed(2)}%</td>
                  <td>{g.ifeval_loose_r2.toFixed(2)}%</td>
                  <td style={{ color: 'var(--sb-amber)' }}>{g.ifeval_loose_delta.toFixed(2)} pp (p={g.ifeval_loose_p.toFixed(4)})</td>
                </tr>
                <tr>
                  <td>Plain chat (UltraChat) dock leaks</td>
                  <td style={{ color: 'var(--sb-fg-3)' }}>n=100</td>
                  <td>0 / 100</td>
                  <td style={{ color: 'var(--sb-mint)' }}>0 / 100</td>
                  <td style={{ color: 'var(--sb-mint)' }}>0 / 1,541 total leaks</td>
                </tr>
              </tbody>
            </table>
          </div>

          <div className="t4-card">
            <span className="sb-label">HONEST LIMITS, PARTIAL OBSERVABILITY & VERIFICATION SCOPE</span>
            <ul style={{ margin: 0, paddingLeft: 16, display: 'flex', flexDirection: 'column', gap: 7, color: 'var(--sb-fg-2)', fontSize: 12.5, lineHeight: 1.5 }}>
              <li>
                <strong style={{ color: 'var(--sb-fg)' }}>Tier 4 partial-observability bottleneck (1/90, 1.1%):</strong>{' '}
                The student observes only 4 prior turns (<code className="sb-mono">history_turns=4</code>), whereas{' '}
                <code className="sb-mono">rule:4</code> integrates up to 24 probe samples (
                <code className="sb-mono">STUCK_ID_MAX_SAMPLES=24</code>) plus persistent{' '}
                <code className="sb-mono">Kalman1D</code> state to identify the stuck-on thruster. Inspect representative
                failure <code className="sb-mono">T4·3001</code> alongside strict dock <code className="sb-mono">T6·3016</code> in Tabs 1–2.
              </li>
              <li>
                <strong style={{ color: 'var(--sb-fg)' }}>Tier 5 failed-off jets (8/90, 8.9%) & IFEval trade-off:</strong>{' '}
                Dynamic jet failures remain hard vs rule:4 (30/30), and official Google IFEval shows a modest loose
                instruction-following trade-off (-4.07 pp, p=0.0092) rather than zero regression.
              </li>
              <li>
                <strong style={{ color: 'var(--sb-fg)' }}>Exact verification scope (non-cryptographic FNV-1a):</strong>{' '}
                All <strong>720</strong> model replays (test-180 ×3 + Base) plus <strong>60</strong> judge-30 runs are
                deterministically replay-verified against the frozen Rust FFI (SHA-256{' '}
                <code className="sb-mono" style={{ fontSize: 10.5 }}>{h.ffi_sha256.slice(0, 14)}…</code>);{' '}
                <strong>36 stratified flights</strong> (6 shards × 6 tiers) were additionally batch-verified in-browser
                Wasm via 5-stream non-cryptographic FNV-1a state hashes, and any selected flight re-simulates live in Wasm.
              </li>
              <li>
                <strong style={{ color: 'var(--sb-fg)' }}>Repeat-draw statistics:</strong> The 540 evaluated runs are{' '}
                <strong>180 held-out scenarios repeated 3 times</strong> (43 pass all 3 draws, 37 pass 2×, 43 pass 1×,
                57 pass 0×; Cochran Q=0.975, p=0.6142) — not 540 independent scenarios.
              </li>
            </ul>
          </div>
        </section>

        {/* SECTION 5: MANDATORY PLATFORMS USED & ATTRIBUTION */}
        <section className="t4-card">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 8 }}>
            <span className="sb-label">PLATFORMS USED & COMPETITION ATTRIBUTION</span>
            <span className="hd-tag">TEAM LEAD: {metrics.team_lead} · HALO FT-HF SUBMISSION</span>
          </div>
          <div style={{ overflowX: 'auto' }}>
            <table className="t4-table">
              <thead>
                <tr>
                  <th>PLATFORM</th>
                  <th>HOW IT WAS USED</th>
                  <th>REPORTED SPEND</th>
                </tr>
              </thead>
              <tbody>
                {metrics.platforms_used.map((p) => (
                  <tr key={p.platform}>
                    <td style={{ color: 'var(--sb-fg)', fontWeight: 600 }}>{p.platform}</td>
                    <td style={{ color: 'var(--sb-fg-2)', whiteSpace: 'normal' }}>{p.role}</td>
                    <td style={{ color: 'var(--sb-fg)' }}>{p.spend}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>

        {/* SECTION 6: INTERACTIVE 100-ROW SANITIZED TRAINING-DATA BROWSER */}
        <section className="t4-card">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 10 }}>
            <div>
              <span className="sb-label">DAGGER_R2_V1 TRAINING-DATA BROWSER (100-ROW SANITIZED SAMPLE)</span>
              <div className="sb-micro" style={{ color: 'var(--sb-fg-3)', marginTop: 2 }}>
                SAMPLED ACROSS ALL 7 POOLS OF THE {sampleData.total_train_rows.toLocaleString()}-ROW DATASET ·
                TRAINED LAST-ASSISTANT-ONLY · MID-BAND LARGE BURNS {(sampleData.antichatter_audit.midband_large_burn_share * 100).toFixed(2)}%
              </div>
            </div>

            <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap', alignItems: 'center' }}>
              <select
                aria-label="Filter training pool"
                className="hd-select"
                value={poolFilter}
                onChange={(e) => setPoolFilter(e.target.value)}
              >
                {Object.entries(POOL_LABELS).map(([k, lbl]) => (
                  <option key={k} value={k}>
                    {lbl}
                  </option>
                ))}
              </select>
              <select
                aria-label="Filter training tier"
                className="hd-select"
                value={tierFilter}
                onChange={(e) => setTierFilter(e.target.value)}
              >
                <option value="all">ALL TIERS</option>
                {[1, 2, 3, 4, 5, 6].map((t) => (
                  <option key={t} value={String(t)}>
                    TIER {t}
                  </option>
                ))}
                <option value="none">REPLAY (NON-DOCK)</option>
              </select>
              <input
                type="text"
                className="hd-input"
                placeholder="Search tag, action, text…"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                style={{ width: 190 }}
              />
              <span className="sb-micro">{filteredRows.length} / 100 SHOWN</span>
            </div>
          </div>

          <div className="t4-browser-grid">
            <div className="t4-browser-list" role="listbox" aria-label="Sanitized training sample rows">
              {filteredRows.map((row) => {
                const active = activeRow?.row_id === row.row_id;
                return (
                  <button
                    key={row.row_id}
                    type="button"
                    role="option"
                    aria-selected={active}
                    className={`flight-row ${active ? 'flight-row--active' : ''}`}
                    onClick={() => setSelectedRowId(row.row_id)}
                  >
                    <div style={{ display: 'flex', alignItems: 'center', gap: 6, minWidth: 0 }}>
                      <span className="sb-mono" style={{ fontSize: 11.5, fontWeight: 600 }}>
                        {row.row_id}
                      </span>
                      <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                        {row.source.replace('spacebench_', '').replace('replay_', 'gencap_')}
                      </span>
                    </div>
                    <span className="hd-tag">
                      {row.tier ? `T${row.tier}` : 'TEXT'}
                    </span>
                    <span
                      className="sb-mono"
                      style={{
                        fontSize: 10.5,
                        color: 'var(--sb-fg-2)',
                        overflow: 'hidden',
                        textOverflow: 'ellipsis',
                        whiteSpace: 'nowrap',
                      }}
                    >
                      {row.priority_tag || 'self_distill'}
                    </span>
                    <span className="sb-micro" style={{ textAlign: 'right', color: 'var(--sb-fg-3)' }}>
                      {row.range_m != null ? `${row.range_m.toFixed(1)}m` : `${row.target.length}ch`}
                    </span>
                  </button>
                );
              })}
            </div>

            <div className="t4-browser-detail">
              {activeRow ? (
                <>
                  <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 6 }}>
                    <span className="sb-mono" style={{ fontSize: 13, fontWeight: 600 }}>
                      {activeRow.row_id} · {activeRow.source}
                    </span>
                    <span className="hd-tag hd-tag--mint">{activeRow.supervised.toUpperCase()}</span>
                  </div>
                  <div style={{ display: 'flex', gap: 12, flexWrap: 'wrap' }} className="sb-micro">
                    <span>TAG: {activeRow.priority_tag || '—'}</span>
                    {activeRow.tier && <span>TIER {activeRow.tier} · SEED {activeRow.seed} · TURN {activeRow.turn}</span>}
                    {activeRow.range_m != null && <span>RNG {activeRow.range_m.toFixed(2)}M</span>}
                    {activeRow.impulse_ns != null && <span>IMPULSE {activeRow.impulse_ns.toFixed(0)} N·S</span>}
                  </div>
                  {activeRow.history_actions.length > 0 && (
                    <div>
                      <div className="sb-micro" style={{ marginBottom: 4 }}>PRIOR CONTEXT ACTIONS (4-TURN WINDOW)</div>
                      <pre className="t4-pre" style={{ color: 'var(--sb-fg-2)' }}>
                        {activeRow.history_actions.join('\n')}
                      </pre>
                    </div>
                  )}
                  <div>
                    <div className="sb-micro" style={{ marginBottom: 4 }}>LATEST OBSERVATION / PROMPT</div>
                    <pre className="t4-pre">{activeRow.prompt}</pre>
                  </div>
                  <div>
                    <div className="sb-micro" style={{ marginBottom: 4, color: 'var(--sb-mint)' }}>
                      SUPERVISED TARGET (LAST ASSISTANT TURN)
                    </div>
                    <pre className="t4-pre" style={{ borderColor: 'var(--sb-mint-line)', color: 'var(--sb-mint)' }}>
                      {activeRow.target}
                    </pre>
                  </div>
                </>
              ) : (
                <div className="sb-micro">NO ROWS MATCH CURRENT FILTER</div>
              )}
            </div>
          </div>
        </section>
      </div>
    </div>
  );
};
