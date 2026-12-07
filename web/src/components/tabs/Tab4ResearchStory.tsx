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
  const tiers = [1, 2, 3, 4, 5, 6].map((t) => metrics.per_tier_pooled[String(t)]);

  return (
    <div className="t4-scroll">
      <div className="t4-container">
        {/* SECTION 1: HEADLINE SUMMARY */}
        <section style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'baseline', flexWrap: 'wrap', gap: 12 }}>
            <div>
              <div className="sb-micro" style={{ color: 'var(--sb-fg-3)', marginBottom: 4 }}>
                HALO AUTONOMOUS RENDEZVOUS RESEARCH REPORT · FROZEN RUST PHYSICS ENGINE
              </div>
              <h1
                className="hd-display"
                style={{ margin: 0, fontSize: 30, letterSpacing: '0.07em', color: 'var(--sb-fg)' }}
              >
                TEACHING A 4B LANGUAGE MODEL 6-DOF SPACECRAFT DOCKING FOR $112
              </h1>
            </div>
            <span className="hd-tag hd-tag--mint">
              REV {h.adapter_rev} · {h.parity_matches}/{h.parity_total} BIT-EXACT PARITY
            </span>
          </div>

          <p style={{ margin: 0, maxWidth: 920, color: 'var(--sb-fg-2)', fontSize: 13.5, lineHeight: 1.55 }}>
            Using targeted interactive DAgger with verified recovery tails and anti-chatter filtering on the frozen
            SpaceBench 6-DOF orbital simulator, a single LoRA adapter (r=64, alpha=128) lifts Qwen3-4B-Instruct-2507
            from 0/180 (0.0%) to 246/540 (45.56%, seed-clustered 95% CI [39.86%, 51.25%]) strict dockings across
            three repeated evaluations of the sealed 180-flight test split, while retaining general math capability
            (GSM8K 89.54%, -0.30 pp vs base, p=0.741).
          </p>

          <div className="t4-kpi-grid">
            <div className="t4-kpi-cell">
              <span className="sb-micro">HELD-OUT TEST-180 ×3</span>
              <span className="t4-kpi-num" style={{ color: 'var(--sb-mint)' }}>
                {h.r2_pooled_rate.toFixed(2)}%
              </span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                {h.r2_pooled_strict}/{h.r2_pooled_total} · BASE 0/180 (0.0%)
              </span>
            </div>
            <div className="t4-kpi-cell">
              <span className="sb-micro">VALID ACTION SYNTAX</span>
              <span className="t4-kpi-num">{h.r2_valid_rate.toFixed(3)}%</span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                {h.r2_valid_turns.toLocaleString()}/{h.r2_total_turns.toLocaleString()} TURNS
              </span>
            </div>
            <div className="t4-kpi-cell">
              <span className="sb-micro">GSM8K RETAINED (N=1,319)</span>
              <span className="t4-kpi-num">{metrics.gencap.gsm8k_r2.toFixed(2)}%</span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                BASE {metrics.gencap.gsm8k_base}% · R1 {metrics.gencap.gsm8k_r1}%
              </span>
            </div>
            <div className="t4-kpi-cell">
              <span className="sb-micro">MID-BAND CHATTER CUT</span>
              <span className="t4-kpi-num">
                {metrics.antichatter_dev60.midband_large_burn_r1.toFixed(1)}% → {metrics.antichatter_dev60.midband_large_burn_r2.toFixed(1)}%
              </span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                DEV-60 BURNS ≥ 1,500 N·S
              </span>
            </div>
            <div className="t4-kpi-cell">
              <span className="sb-micro">TOTAL GPU COMPUTE</span>
              <span className="t4-kpi-num">${h.total_gpu_spend_usd.toFixed(0)}</span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                COCHRAN Q={h.cochrans_q} (P={h.cochrans_p})
              </span>
            </div>
          </div>
        </section>

        {/* SECTION 2: CAMPAIGN PROGRESSION & PER-TIER BREAKDOWN (PURE VECTOR SVG) */}
        <section className="t4-two-col">
          {/* Chart A: Campaign Progression */}
          <div className="t4-card">
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
              <span className="sb-label">CAMPAIGN PROGRESSION · STRICT DOCKING RATE (95% CI)</span>
              <span className="sb-micro">DEV SPLITS | HELD-OUT TEST-180 ×3</span>
            </div>
            <svg viewBox="0 0 680 240" style={{ width: '100%', height: 'auto', display: 'block' }}>
              {/* Horizontal grid lines */}
              {[0, 20, 40, 60].map((pct) => {
                const y = 192 - (pct / 60) * 156;
                return (
                  <g key={pct}>
                    <line x1={38} y1={y} x2={668} y2={y} stroke="rgba(255,255,255,0.08)" strokeWidth={1} />
                    <text x={32} y={y + 3} textAnchor="end" fill="#636b78" fontSize={9.5} fontFamily="Geist Mono, monospace">
                      {pct}%
                    </text>
                  </g>
                );
              })}
              {/* Split boundary between dev (indices 0..4) and held-out test-180 (indices 5..9) */}
              <line x1={352} y1={24} x2={352} y2={196} stroke="rgba(255,255,255,0.28)" strokeDasharray="3 3" />
              <text x={194} y={18} textAnchor="middle" fill="#636b78" fontSize={9} fontFamily="Geist Mono, monospace">
                ITERATION SPLITS (DEV-60 / DEV-180)
              </text>
              <text x={512} y={18} textAnchor="middle" fill="#f4f6f9" fontSize={9} fontFamily="Geist Mono, monospace">
                SEALED HELD-OUT TEST-180 (REPEATS: 3)
              </text>

              {metrics.stages.map((st, idx) => {
                const slotW = 62.5;
                const x = 44 + idx * slotW;
                const barW = 36;
                const pct = st.rate * 100;
                const hBar = Math.max(1.5, (pct / 60) * 156);
                const y = 192 - hBar;
                const ciLoY = 192 - ((st.ci_lo * 100) / 60) * 156;
                const ciHiY = 192 - ((st.ci_hi * 100) / 60) * 156;
                const isPooled = idx === metrics.stages.length - 1;
                const fill = isPooled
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
                    {/* 95% CI Whisker */}
                    <line x1={x + barW / 2} y1={ciHiY} x2={x + barW / 2} y2={ciLoY} stroke="#f4f6f9" strokeWidth={1.1} />
                    <line x1={x + barW / 2 - 4} y1={ciHiY} x2={x + barW / 2 + 4} y2={ciHiY} stroke="#f4f6f9" strokeWidth={1.1} />
                    <line x1={x + barW / 2 - 4} y1={ciLoY} x2={x + barW / 2 + 4} y2={ciLoY} stroke="#f4f6f9" strokeWidth={1.1} />
                    <text
                      x={x + barW / 2}
                      y={Math.min(y, ciHiY) - 6}
                      textAnchor="middle"
                      fill={isPooled ? '#2ce59b' : '#f4f6f9'}
                      fontSize={9.5}
                      fontWeight={isPooled ? 700 : 500}
                      fontFamily="Geist Mono, monospace"
                    >
                      {pct.toFixed(1)}%
                    </text>
                    <text x={x + barW / 2} y={208} textAnchor="middle" fill="#9ba3b0" fontSize={8.5} fontFamily="Geist Mono, monospace">
                      {lines[0]}
                    </text>
                    <text x={x + barW / 2} y={219} textAnchor="middle" fill="#636b78" fontSize={8} fontFamily="Geist Mono, monospace">
                      {lines[2] ?? lines[1]}
                    </text>
                  </g>
                );
              })}
            </svg>
          </div>

          {/* Chart B: Per-Tier Breakdown Table */}
          <div className="t4-card">
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
              <span className="sb-label">HELD-OUT TEST-180 PER-TIER BREAKDOWN</span>
              <span className="sb-micro">POOLED N=90/TIER</span>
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
          </div>
        </section>

        {/* SECTION 3: ANTI-CHATTER, GENCAP & TRANSPARENT LIMITATIONS */}
        <section className="t4-two-col">
          <div className="t4-card">
            <span className="sb-label">ANTI-CHATTER & GENERAL CAPABILITY PRESERVATION</span>
            <table className="t4-table">
              <thead>
                <tr>
                  <th>METRIC</th>
                  <th>SPLIT</th>
                  <th>BEFORE / BASE</th>
                  <th>DAGGER R2</th>
                  <th>DELTA</th>
                </tr>
              </thead>
              <tbody>
                <tr>
                  <td>Mid-band large burns (≥1.5 kN·s)</td>
                  <td style={{ color: 'var(--sb-fg-3)' }}>dev-60</td>
                  <td>{metrics.antichatter_dev60.midband_large_burn_r1.toFixed(2)}% (R1)</td>
                  <td style={{ color: 'var(--sb-mint)' }}>{metrics.antichatter_dev60.midband_large_burn_r2.toFixed(2)}%</td>
                  <td style={{ color: 'var(--sb-mint)' }}>-40.58 pp</td>
                </tr>
                <tr>
                  <td>Fuel exhaustion failures</td>
                  <td style={{ color: 'var(--sb-fg-3)' }}>dev-60</td>
                  <td>{metrics.antichatter_dev60.fuel_exhaustion_r1.toFixed(2)}% (R1)</td>
                  <td style={{ color: 'var(--sb-mint)' }}>{metrics.antichatter_dev60.fuel_exhaustion_r2.toFixed(2)}%</td>
                  <td style={{ color: 'var(--sb-mint)' }}>-38.34 pp</td>
                </tr>
                <tr>
                  <td>GSM8K exact accuracy (n=1,319)</td>
                  <td style={{ color: 'var(--sb-fg-3)' }}>GenCap</td>
                  <td>{metrics.gencap.gsm8k_base.toFixed(2)}% (R1: {metrics.gencap.gsm8k_r1.toFixed(2)}%)</td>
                  <td style={{ color: 'var(--sb-mint)' }}>{metrics.gencap.gsm8k_r2.toFixed(2)}%</td>
                  <td>-0.30 pp (p=0.741)</td>
                </tr>
                <tr>
                  <td>MMLU subset accuracy (n=500)</td>
                  <td style={{ color: 'var(--sb-fg-3)' }}>GenCap</td>
                  <td>{metrics.gencap.mmlu_base.toFixed(2)}%</td>
                  <td>{metrics.gencap.mmlu_r2.toFixed(2)}%</td>
                  <td style={{ color: 'var(--sb-fg-2)' }}>-2.00 pp (4-item)</td>
                </tr>
                <tr>
                  <td>Plain chat action-grammar leaks</td>
                  <td style={{ color: 'var(--sb-fg-3)' }}>n=100</td>
                  <td>0 / 100</td>
                  <td style={{ color: 'var(--sb-mint)' }}>0 / 100</td>
                  <td style={{ color: 'var(--sb-mint)' }}>0 leaks</td>
                </tr>
              </tbody>
            </table>
          </div>

          <div className="t4-card">
            <span className="sb-label">TRANSPARENT DISCLOSURES & REMAINING CHALLENGES</span>
            <ul style={{ margin: 0, paddingLeft: 16, display: 'flex', flexDirection: 'column', gap: 7, color: 'var(--sb-fg-2)', fontSize: 12.5, lineHeight: 1.5 }}>
              <li>
                <strong style={{ color: 'var(--sb-fg)' }}>Tier 4 remains hard (1/90, 1.1%):</strong> Thruster
                degradation unlocked its first held-out strict dock in Draw 3 (seed 3023), while most Tier 4 runs
                still exhaust propellant fighting coupled thrust asymmetry.
              </li>
              <li>
                <strong style={{ color: 'var(--sb-fg)' }}>Tier 5 nav blackout (8/90, 8.9%):</strong> Intermittent
                navigation dropouts remain an open gap versus deterministic rule:4 (30/30).
              </li>
              <li>
                <strong style={{ color: 'var(--sb-fg)' }}>Evaluation protocol:</strong> Sealed test-180 seeds
                (3000–3029 × T1–T6) were never used in SFT, DAgger rollouts, or selection. Three full passes (n=540)
                show no draw drift (Cochran Q=0.975, p=0.6142) and 720/720 bit-exact Rust FFI parity.
              </li>
              <li>
                <strong style={{ color: 'var(--sb-fg)' }}>Frozen simulator integrity:</strong> Every replay in this
                demo executes the compiled Rust SpaceBench Wasm engine directly in your browser (FFI SHA256{' '}
                <code className="sb-mono" style={{ fontSize: 10.5 }}>{h.ffi_sha256.slice(0, 14)}…</code>).
              </li>
            </ul>
          </div>
        </section>

        {/* SECTION 4: INTERACTIVE 100-ROW SANITIZED TRAINING-DATA BROWSER */}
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
