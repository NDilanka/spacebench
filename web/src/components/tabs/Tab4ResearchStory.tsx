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
  const cert = metrics.branch_b_cert;
  const s4 = cert.cold_stage4_sft;
  const lb12 = metrics.leaderboard_12flight;
  const chat = metrics.blind_chat_judge;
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
                TEACHING A 4B MODEL 6-DOF SPACECRAFT DOCKING FOR ${h.hf_gpu_spend_usd.toFixed(2)} / ${h.hf_budget_usd} HF COMPUTE
              </h1>
            </div>
            <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
              <span className="hd-tag">TEAM LEAD: {metrics.team_lead}</span>
              <span className="hd-tag hd-tag--mint">
                BRANCH B CERTIFIED · {cert.ffi_episodes_exact.toLocaleString()}/{cert.ffi_episodes_exact.toLocaleString()} FFI EXACT · REV {h.adapter_rev}
              </span>
            </div>
          </div>

          <p style={{ margin: 0, maxWidth: 1020, color: 'var(--sb-fg-2)', fontSize: 13.5, lineHeight: 1.55 }}>
            Using interactive DAgger takeover mining, anti-chatter filtering, and self-distilled general replay on the
            frozen SpaceBench 6-DOF simulator, a single LoRA adapter (r=64, alpha=128) lifts Qwen3-4B-Instruct-2507 by{' '}
            <strong style={{ color: 'var(--sb-fg)' }}>+46.11 pp</strong> from paired Base 0/540 (0.00%) to clean-room
            certified 249/540 (46.11%, 180 held-out scenarios repeated 3 times; 180-scenario clustered 95% CI [40.38%,
            51.84%], per-draw exact McNemar p≤6.62e-24 across all 3 seeds) — closely matching the bundled 720-flight
            explorer series (246/540 = 45.56% + Base 0/180; combined 6-draw stability 495/1,080 = 45.83%), transferring to
            14/30 (46.67%) on fresh unseen judge-30, ranking #1 among all 4-turn models on the matched 12-flight slice
            (15/36 = 41.7%), and preserving general chat at statistical parity (400/400 dual-order verdicts, 47.25%
            half-tie / 57.5% win+tie, 0/400 leaks).
          </p>

          <div className="t4-kpi-grid">
            <div className="t4-kpi-cell">
              <span className="sb-micro">PAIRED CERT (249/540)</span>
              <span className="t4-kpi-num" style={{ color: 'var(--sb-mint)' }}>
                +{cert.r2_rate.toFixed(2)} pp
              </span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                CI [40.38, 51.84]% · P≤6.62E-24/DRAW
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
              <span className="sb-micro">MATCHED-12 (15/36) VS CERT</span>
              <span className="t4-kpi-num">41.7% · #1 4-TURN</span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                #2 OF 8 OVERALL · 249/540 = 46.1%
              </span>
            </div>
            <div className="t4-kpi-cell">
              <span className="sb-micro">BLIND CHAT + GENCAP</span>
              <span className="t4-kpi-num">
                47.25% / {g.gsm8k_r2.toFixed(1)}%
              </span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                HALF-TIE (57.5% W+T) · GSM8K · 0 LEAKS
              </span>
            </div>
            <div className="t4-kpi-cell">
              <span className="sb-micro">HF TOTAL SPEND (INCL. CERT)</span>
              <span className="t4-kpi-num">${h.hf_gpu_spend_usd.toFixed(2)}</span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                OF ${h.hf_budget_usd} · COLD S4 LOSS {s4.train_loss.toFixed(4)}
              </span>
            </div>
          </div>
        </section>

        {/* SECTION 2: BRANCH B CLEAN-ROOM HF CERTIFICATION RECEIPT */}
        <section className="t4-two-col">
          <div className="t4-card">
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 6 }}>
              <span className="sb-label">BRANCH B CLEAN-ROOM PAIRED TEST-180 ×3 (1,080 FLIGHTS)</span>
              <span className="hd-tag hd-tag--mint">249/540 (46.11%) VS BASE 0/540</span>
            </div>

            <table className="t4-table">
              <thead>
                <tr>
                  <th>SEED</th>
                  <th>DAGGER R2</th>
                  <th>BASE 4B</th>
                  <th>VALID ACTIONS</th>
                  <th>MCNEMAR P</th>
                </tr>
              </thead>
              <tbody>
                {cert.seeds.map((s) => (
                  <tr key={s.seed}>
                    <td style={{ color: 'var(--sb-fg)', fontWeight: 600 }}>Seed {s.seed}</td>
                    <td style={{ color: 'var(--sb-mint)' }}>
                      {s.r2_strict}/{s.total} ({s.r2_rate.toFixed(2)}%)
                    </td>
                    <td style={{ color: 'var(--sb-fg-3)' }}>
                      {s.base_strict}/{s.total} (0.00%)
                    </td>
                    <td>{s.valid_rate.toFixed(4)}%</td>
                    <td style={{ color: 'var(--sb-fg-2)' }}>{s.mcnemar_p}</td>
                  </tr>
                ))}
                <tr style={{ borderTop: '1px solid var(--sb-line-strong)', fontWeight: 700 }}>
                  <td>POOLED ×3</td>
                  <td style={{ color: 'var(--sb-mint)' }}>
                    {cert.r2_strict}/{cert.r2_total} (+{cert.r2_rate.toFixed(2)} pp)
                  </td>
                  <td style={{ color: 'var(--sb-alert)' }}>0/540 (0.00%)</td>
                  <td>{cert.r2_valid_rate.toFixed(3)}%</td>
                  <td style={{ color: 'var(--sb-mint)' }}>p≤6.62e-24/draw</td>
                </tr>
              </tbody>
            </table>

            <div className="sb-micro" style={{ color: 'var(--sb-fg-2)', lineHeight: 1.5 }}>
              PER-TIER CLEAN-ROOM (n=90/TIER):{' '}
              {cert.per_tier.map((t) => `T${t.tier} ${t.r2_strict}/${t.r2_total}`).join(' · ')} · 180-SCENARIO CLUSTERED
              95% CI [{cert.r2_ci95_scenario[0].toFixed(2)}%, {cert.r2_ci95_scenario[1].toFixed(2)}%] · PER-DRAW MCNEMAR
              p≤6.62e-24
            </div>
            <div className="sb-micro" style={{ color: 'var(--sb-fg-3)', lineHeight: 1.5 }}>
              SERIES SEPARATION: Clean-room Branch B (249/540 = 46.11% vs Base 0/540) is reported separately from the
              bundled 720-flight Explorer series (246/540 = 45.56% draws 1–3 + Base 0/180); combined 6-draw stability
              across both independent campaigns is {cert.combined_6draw_strict}/{cert.combined_6draw_total.toLocaleString()} (
              {cert.combined_6draw_rate.toFixed(2)}%, +{cert.series_delta_pp.toFixed(2)} pp agreement).
            </div>
          </div>

          <div className="t4-card">
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 6 }}>
              <span className="sb-label">COLD STAGE 4 REPRODUCTION & RUST FFI PARITY RECEIPT</span>
              <span className="hd-tag hd-tag--mint">1,080/1,080 FFI EXACT · ${cert.cost_usd.toFixed(2)}</span>
            </div>

            <div style={{ overflowX: 'auto' }}>
              <table className="t4-table">
                <thead>
                  <tr>
                    <th>CHECK</th>
                    <th>VERIFIED RESULT</th>
                    <th>PARITY</th>
                  </tr>
                </thead>
                <tbody>
                  <tr>
                    <td>Cold Stage 4 SFT</td>
                    <td>step {s4.global_step} · {s4.duration_min.toFixed(2)} min · ${s4.cost_usd.toFixed(2)}</td>
                    <td style={{ color: 'var(--sb-mint)' }}>loss {s4.train_loss.toFixed(4)}</td>
                  </tr>
                  <tr>
                    <td>Token parity</td>
                    <td>{s4.attended_tokens.toLocaleString()} / {s4.output_tokens.toLocaleString()}</td>
                    <td style={{ color: 'var(--sb-mint)' }}>0 token diff</td>
                  </tr>
                  <tr>
                    <td>Eval loss & bytes</td>
                    <td>{s4.eval_loss_cert.toFixed(5)} vs {s4.eval_loss_orig.toFixed(5)} · {(s4.adapter_bytes / 1e6).toFixed(1)} MB</td>
                    <td style={{ color: 'var(--sb-fg-2)' }}>bf16 SHA differs</td>
                  </tr>
                  <tr>
                    <td>Rust FFI replay</td>
                    <td>{cert.ffi_episodes_exact.toLocaleString()}/{cert.ffi_episodes_exact.toLocaleString()} · {cert.ffi_hashes_exact.toLocaleString()} FNV-1a</td>
                    <td style={{ color: 'var(--sb-mint)' }}>0.000000 N·s</td>
                  </tr>
                  <tr>
                    <td>HF total spend</td>
                    <td>${h.hf_gpu_spend_usd.toFixed(2)} / ${h.hf_budget_usd} (${h.hf_cert_spend_usd.toFixed(2)} cert)</td>
                    <td style={{ color: 'var(--sb-mint)' }}>{cert.check_orphans} orphans</td>
                  </tr>
                </tbody>
              </table>
            </div>

            <div className="sb-micro" style={{ color: 'var(--sb-fg-3)', lineHeight: 1.5 }}>
              Cold clean-room retrain (HF job {s4.job_id.slice(0, 12)}…) matched global_step={s4.global_step}, exact
              token counts ({s4.attended_tokens.toLocaleString()} / {s4.output_tokens.toLocaleString()}), exact{' '}
              {s4.adapter_bytes.toLocaleString()}-byte file size, and exact {s4.train_loss.toFixed(4)} train loss;
              weight SHA-256 differs as expected from bf16 GPU non-determinism, and Branch B flew the locked adapter rev{' '}
              {h.adapter_rev} ({cert.ffi_episodes_exact.toLocaleString()}/{cert.ffi_episodes_exact.toLocaleString()} FFI
              exact, {cert.ffi_hashes_exact.toLocaleString()}/{cert.ffi_hashes_exact.toLocaleString()} FNV-1a hashes,
              0.000000 N·s error).
            </div>
          </div>
        </section>

        {/* SECTION 3: MATCHED 12-FLIGHT 8-MODEL FRONTIER LEADERBOARD & ARTIFICIAL ANALYSIS-STYLE CHART */}
        <section className="t4-card">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', flexWrap: 'wrap', gap: 10 }}>
            <div>
              <span className="sb-label">MATCHED 12-FLIGHT 8-MODEL FRONTIER LEADERBOARD</span>
              <div className="sb-micro" style={{ color: 'var(--sb-fg-3)', marginTop: 2 }}>
                {lb12.slice.toUpperCase()} · FROZEN FFI {lb12.ffi_commit} · {lb12.replay_verified.toUpperCase()}
              </div>
            </div>
            <div style={{ display: 'flex', gap: 14, flexWrap: 'wrap', alignItems: 'center' }} className="sb-micro">
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: 5, color: 'var(--sb-mint)' }}>
                <span style={{ width: 9, height: 9, background: '#2ce59b', display: 'inline-block' }} />
                OUR 4B LORA (HISTORY=4)
              </span>
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: 5, color: 'var(--sb-fg)' }}>
                <span style={{ width: 9, height: 9, background: 'rgba(244,246,249,0.78)', display: 'inline-block' }} />
                DIRECT 4-TURN API
              </span>
              <span style={{ display: 'inline-flex', alignItems: 'center', gap: 5, color: 'var(--sb-amber)' }}>
                <span style={{ width: 9, height: 9, background: '#f5a623', display: 'inline-block' }} />
                DROID CLI (FULL-EPISODE MEMORY)
              </span>
            </div>
          </div>

          {/* Artificial Analysis-style clean vertical bar chart */}
          <svg
            viewBox="0 0 920 296"
            role="img"
            aria-label="8-Model Matched 12-Flight Strict Docking Leaderboard Chart"
            style={{ width: '100%', height: 'auto', display: 'block', marginTop: 4 }}
          >
            {[0, 20, 40, 60, 80].map((pct) => {
              const y = 224 - (pct / 80) * 184;
              return (
                <g key={pct}>
                  <line x1={46} y1={y} x2={902} y2={y} stroke="rgba(255,255,255,0.08)" strokeWidth={1} />
                  <text x={38} y={y + 3.5} textAnchor="end" fill="#636b78" fontSize={10} fontFamily="Geist Mono, monospace">
                    {pct}%
                  </text>
                </g>
              );
            })}

            {/* Reference line for full Branch B test-180 x3 certification (46.11%) */}
            {(() => {
              const yCert = 224 - (cert.r2_rate / 80) * 184;
              return (
                <g>
                  <line
                    x1={46}
                    y1={yCert}
                    x2={902}
                    y2={yCert}
                    stroke="rgba(44,229,155,0.45)"
                    strokeWidth={1.1}
                    strokeDasharray="4 4"
                  />
                  <text
                    x={898}
                    y={yCert - 5}
                    textAnchor="end"
                    fill="#2ce59b"
                    fontSize={9}
                    fontFamily="Geist Mono, monospace"
                  >
                    FULL TEST-180 ×3 CERT: {cert.r2_rate.toFixed(1)}% ({cert.r2_strict}/{cert.r2_total})
                  </text>
                </g>
              );
            })()}

            {lb12.rows.map((row, idx) => {
              const slotW = 106;
              const barW = 54;
              const x = 58 + idx * slotW;
              const hBar = row.rate > 0 ? Math.max(4, (row.rate / 80) * 184) : 2;
              const y = 224 - hBar;
              const fill =
                row.category === 'ours_4turn'
                  ? '#2ce59b'
                  : row.category === 'droid_full'
                    ? '#f5a623'
                    : row.category === 'api_4turn'
                      ? 'rgba(244,246,249,0.78)'
                      : '#454d5a';
              const valueColor =
                row.category === 'ours_4turn'
                  ? '#2ce59b'
                  : row.category === 'droid_full'
                    ? '#f5a623'
                    : row.rate > 0
                      ? '#f4f6f9'
                      : '#636b78';
              const fracText = row.category === 'ours_4turn' ? '15/36*' : row.strict_label;
              return (
                <g key={row.model}>
                  <rect x={x} y={y} width={barW} height={hBar} fill={fill} rx={1} />
                  <text
                    x={x + barW / 2}
                    y={y - 16}
                    textAnchor="middle"
                    fill={valueColor}
                    fontSize={12}
                    fontWeight={700}
                    fontFamily="Geist Mono, monospace"
                  >
                    {row.rate.toFixed(1)}%
                  </text>
                  <text
                    x={x + barW / 2}
                    y={y - 4}
                    textAnchor="middle"
                    fill="#9ba3b0"
                    fontSize={9.2}
                    fontFamily="Geist Mono, monospace"
                  >
                    {fracText}
                  </text>
                  <text
                    x={x + barW / 2}
                    y={244}
                    textAnchor="middle"
                    fill={row.category === 'ours_4turn' ? '#2ce59b' : '#f4f6f9'}
                    fontSize={10}
                    fontWeight={row.category === 'ours_4turn' ? 700 : 500}
                    fontFamily="Geist Mono, monospace"
                  >
                    {row.short_label}
                  </text>
                  <text
                    x={x + barW / 2}
                    y={258}
                    textAnchor="middle"
                    fill={row.category === 'droid_full' ? '#f5a623' : row.category === 'ours_4turn' ? '#2ce59b' : '#636b78'}
                    fontSize={8.5}
                    fontFamily="Geist Mono, monospace"
                  >
                    {row.context_badge}
                  </text>
                  <text
                    x={x + barW / 2}
                    y={272}
                    textAnchor="middle"
                    fill="#636b78"
                    fontSize={8.2}
                    fontFamily="Geist Mono, monospace"
                  >
                    Hard {row.hard.split(' ')[0]}
                  </text>
                </g>
              );
            })}
          </svg>

          <div style={{ overflowX: 'auto' }}>
            <table className="t4-table">
              <thead>
                <tr>
                  <th>MODEL</th>
                  <th>HARNESS & CONTEXT WINDOW</th>
                  <th>STRICT (12)</th>
                  <th>EASY (T1–T2)</th>
                  <th>HARD (T3–T6)</th>
                  <th>VALID</th>
                  <th>NOTES</th>
                </tr>
              </thead>
              <tbody>
                {lb12.rows.map((row) => {
                  const isOurs = row.category === 'ours_4turn';
                  const isDroid = row.category === 'droid_full';
                  return (
                    <tr key={row.model}>
                      <td style={{ color: isOurs ? 'var(--sb-mint)' : 'var(--sb-fg)', fontWeight: isOurs ? 700 : 500 }}>
                        {row.model}
                      </td>
                      <td style={{ color: isDroid ? 'var(--sb-amber)' : 'var(--sb-fg-2)' }}>{row.harness}</td>
                      <td style={{ color: isOurs ? 'var(--sb-mint)' : row.rate > 0 ? 'var(--sb-fg)' : 'var(--sb-alert)', fontWeight: 600 }}>
                        {row.strict_label} ({row.rate.toFixed(1)}%)
                      </td>
                      <td>{row.easy}</td>
                      <td style={{ color: isOurs ? 'var(--sb-mint)' : 'var(--sb-fg-2)' }}>{row.hard}</td>
                      <td>{row.valid_rate.toFixed(2)}%</td>
                      <td style={{ color: 'var(--sb-fg-3)', whiteSpace: 'normal' }}>{row.notes}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>

          <div
            className="sb-micro"
            style={{
              color: 'var(--sb-fg-2)',
              lineHeight: 1.55,
              borderTop: '1px solid var(--sb-line)',
              paddingTop: 10,
            }}
          >
            <strong style={{ color: 'var(--sb-amber)' }}>TRANSPARENT CONTEXT-WINDOW & PARTIAL-OBSERVABILITY DISCLOSURE:</strong>{' '}
            Droid CLI runs (claude-fable-5.2, gemini-4-neon, claude-opus-5-5; amber bars) used a persistent stream-json
            session retaining full-episode memory (up to 128–340 turns), whereas local 4B models (dagger_r2_100,
            Qwen3-4B Base) and direct API baselines (gpt-6.2-astra, gpt-6.2-sol, qwen4-35b-a3b) were strictly restricted
            to the frozen history_turns=4 sliding window. Mechanistically, claude-fable-5.2 docking T4 s3000 (128 turns),
            T5 s3000 (68 turns), and T6 s3000 (84 turns) — plus claude-opus-5-5 docking T4 s3000 (340 turns) — directly
            corroborates our history_turns=4 partial-observability diagnosis: under 4 turns, zero-shot API models go
            0/6–0/24 on T4–T6, while full-episode memory unlocks stuck-thruster fault identification. *dagger_r2_100
            scored 6, 5, 4 / 12 (15/36 = 41.7% pooled across Branch B draws; 249/540 = 46.11% full test-180 ×3 cert)
            while staying #1 among all history_turns=4 models and ahead of full-memory gemini-4-neon (33.3%) and
            claude-opus-5-5 (16.7%).
          </div>
        </section>

        {/* SECTION 3B: COMPANION DEC 2026 ZERO-SHOT FRONTIER BASELINES (PAIRED 36-SCENARIO SLICE) */}
        <section className="t4-card">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 8 }}>
            <div>
              <span className="sb-label">COMPANION: DEC 2026 ZERO-SHOT FRONTIER BASELINES · PAIRED 36-SCENARIO SLICE</span>
              <div className="sb-micro" style={{ color: 'var(--sb-fg-3)', marginTop: 2 }}>
                IDENTICAL {metrics.frontier_dec2026.slice.toUpperCase()} · FROZEN FFI {metrics.frontier_dec2026.ffi_commit} · BUDGET ABORTS EXCLUDED FROM DENOMINATORS
              </div>
            </div>
            <span className="hd-tag hd-tag--mint">HARD TIERS T3–T6: R2 7–0 (P=0.0156), 3–0, 5–0 VS GPT-6.2-SOL</span>
          </div>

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

        {/* SECTION 4: SAME-SPLIT DEV-60 PROGRESSION, SEALED BENCHMARKS & BUNDLED 720-FLIGHT EXPLORER PER-TIER */}
        <section className="t4-two-col">
          <div className="t4-card">
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
              <span className="sb-label">SAME-SPLIT DEV-60 PROGRESSION & SEALED BENCHMARKS (95% CI)</span>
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
              <line x1={327} y1={24} x2={327} y2={196} stroke="rgba(255,255,255,0.28)" strokeDasharray="3 3" />
              <text x={182} y={18} textAnchor="middle" fill="#636b78" fontSize={8.6} fontFamily="Geist Mono, monospace">
                SAME-SPLIT DEV-60 (0→2→7→20→20 / 60)
              </text>
              <text x={528} y={18} textAnchor="middle" fill="#f4f6f9" fontSize={8.6} fontFamily="Geist Mono, monospace">
                SEALED TEST-180 (EXPLORER & BRANCH B CERT) & JUDGE-30
              </text>

              {metrics.stages.map((st, idx) => {
                const slotW = 57;
                const x = 44 + idx * slotW;
                const barW = 34;
                const pct = st.rate * 100;
                const hBar = Math.max(1.5, (pct / 65) * 156);
                const y = 192 - hBar;
                const ciLoY = 192 - ((st.ci_lo * 100) / 65) * 156;
                const ciHiY = 192 - ((st.ci_hi * 100) / 65) * 156;
                const isHighlight = idx >= metrics.stages.length - 3;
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
                      fontSize={8.6}
                      fontWeight={isHighlight ? 700 : 500}
                      fontFamily="Geist Mono, monospace"
                    >
                      {pct.toFixed(1)}%
                    </text>
                    <text x={x + barW / 2} y={208} textAnchor="middle" fill="#9ba3b0" fontSize={7.8} fontFamily="Geist Mono, monospace">
                      {lines[0]}
                    </text>
                    <text x={x + barW / 2} y={219} textAnchor="middle" fill="#636b78" fontSize={7.4} fontFamily="Geist Mono, monospace">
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

          <div className="t4-card">
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
              <span className="sb-label">BUNDLED 720-FLIGHT EXPLORER · PER-TIER BREAKDOWN</span>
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

        {/* SECTION 5: OPENROUTER PROMPT-MATCHED DUAL-ORDER BLIND A/B CHAT JUDGE */}
        <section className="t4-card">
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: 8 }}>
            <div>
              <span className="sb-label">OPENROUTER DUAL-ORDER BLIND A/B CHAT JUDGE (ULTRACHAT-100 · 400/400 VERDICTS)</span>
              <div className="sb-micro" style={{ color: 'var(--sb-fg-3)', marginTop: 2 }}>
                {chat.dataset.toUpperCase()} · {chat.protocol.toUpperCase()} · {chat.total_leaks}/{chat.total_verdicts} LEAKS · ${chat.cost_usd.toFixed(2)} SPEND
              </div>
            </div>
            <span className="hd-tag hd-tag--mint">
              POOLED {chat.pooled_win_plus_half_tie_pct.toFixed(2)}% HALF-TIE · {chat.pooled_win_plus_tie_pct.toFixed(1)}% WIN+TIE · 0/400 LEAKS
            </span>
          </div>

          <div style={{ overflowX: 'auto' }}>
            <table className="t4-table">
              <thead>
                <tr>
                  <th>NON-QWEN JUDGE</th>
                  <th>STRICT ORDER-CONSISTENT</th>
                  <th>DEBIASED (n=100)</th>
                  <th>HALF-TIE / WIN+TIE</th>
                  <th>HELPFUL / COHERENT Δ</th>
                  <th>SLOT-B RECENCY BIAS</th>
                  <th>LEAKS</th>
                </tr>
              </thead>
              <tbody>
                {chat.judges.map((jd) => (
                  <tr key={jd.judge}>
                    <td style={{ color: 'var(--sb-fg)', fontWeight: 600 }}>{jd.judge}</td>
                    <td style={{ color: 'var(--sb-mint)' }}>
                      {jd.strict_r2} vs {jd.strict_base} (p={jd.strict_p.toFixed(3)})
                    </td>
                    <td>
                      {jd.debiased_r2} vs {jd.debiased_base} · {jd.debiased_ties_flips} ties (p={jd.debiased_p.toFixed(3)})
                    </td>
                    <td style={{ color: 'var(--sb-fg)' }}>
                      {jd.win_plus_half_tie_pct.toFixed(1)}% / {jd.win_plus_tie_pct.toFixed(1)}%
                    </td>
                    <td>
                      {jd.helpfulness_delta.toFixed(3)} / {jd.coherence_delta.toFixed(3)}
                    </td>
                    <td style={{ color: 'var(--sb-amber)' }}>
                      Slot B {jd.slot_b_picks} vs A {jd.slot_a_picks} ({jd.pos_flips} flips)
                    </td>
                    <td style={{ color: 'var(--sb-mint)' }}>
                      {jd.leaks}/{jd.verdicts}
                    </td>
                  </tr>
                ))}
                <tr style={{ borderTop: '1px solid var(--sb-line-strong)', fontWeight: 700 }}>
                  <td>POOLED (400/400)</td>
                  <td style={{ color: 'var(--sb-fg-2)' }}>148 R2 · 170 Base · 82 ties</td>
                  <td style={{ color: 'var(--sb-fg-2)' }}>All p &gt; 0.21 (parity)</td>
                  <td style={{ color: 'var(--sb-mint)' }}>
                    {chat.pooled_win_plus_half_tie_pct.toFixed(2)}% / {chat.pooled_win_plus_tie_pct.toFixed(1)}%
                  </td>
                  <td>-0.050 / -0.045</td>
                  <td style={{ color: 'var(--sb-amber)' }}>Neutralized by --both_orders</td>
                  <td style={{ color: 'var(--sb-mint)' }}>0/400</td>
                </tr>
              </tbody>
            </table>
          </div>
          <div className="sb-micro" style={{ color: 'var(--sb-fg-3)', lineHeight: 1.5 }}>
            DUAL-ORDER BIAS CATCH & METRICS: We report both symmetric win+0.5×tie (47.25% pooled: 47.0% Sonnet 5.5,
            47.5% GPT-4.1) and win+tie (57.5% pooled: 61.5% Sonnet 5.5, 53.5% GPT-4.1). Running every pair in both
            (A=R2, B=Base) and (A=Base, B=R2) orders neutralized severe second-position recency bias — openai/gpt-4.1
            picked Slot B 145 times vs Slot A 31 times (53/100 position flips) and claude-sonnet-5.5 picked Slot B 94 vs
            Slot A 48. Mean reply lengths matched within -1.2% (Base {chat.base_mean_chars.toFixed(1)} vs R2{' '}
            {chat.r2_mean_chars.toFixed(1)} chars).
          </div>
        </section>

        {/* SECTION 6: OFFICIAL RESCORED 4-DOMAIN GENCAP & HONEST LIMITS */}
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
                  <td>Plain chat (UltraChat-100)</td>
                  <td style={{ color: 'var(--sb-fg-3)' }}>n=100 ×2</td>
                  <td>0 / 100 leaks</td>
                  <td style={{ color: 'var(--sb-mint)' }}>0 / 100 leaks</td>
                  <td style={{ color: 'var(--sb-mint)' }}>47.25% half-tie · 0/400 leaks</td>
                </tr>
              </tbody>
            </table>
            <div className="sb-micro" style={{ color: 'var(--sb-fg-3)', lineHeight: 1.5, paddingTop: 4 }}>
              IFEVAL QUALIFICATION: Official Google IFEval (n=541) shows a modest loose instruction-following trade-off
              (-4.07 pp, p=0.0092; strict -2.96 pp, p=0.0640) rather than zero regression, alongside statistical parity
              on GSM8K (-0.30 pp), BFCL v3 (+0.75 pp), MMLU @256 (-2.00 pp), and dual-order UltraChat-100 blind chat.
            </div>
          </div>

          <div className="t4-card">
            <span className="sb-label">HONEST LIMITS, PARTIAL OBSERVABILITY & VERIFICATION SCOPE</span>
            <ul style={{ margin: 0, paddingLeft: 16, display: 'flex', flexDirection: 'column', gap: 7, color: 'var(--sb-fg-2)', fontSize: 12.5, lineHeight: 1.5 }}>
              <li>
                <strong style={{ color: 'var(--sb-fg)' }}>Tier 4 partial-observability bottleneck (1/90 explorer, 4/90 cert):</strong>{' '}
                The student observes only 4 prior turns (<code className="sb-mono">history_turns=4</code>), whereas{' '}
                <code className="sb-mono">rule:4</code> integrates up to 24 probe samples (
                <code className="sb-mono">STUCK_ID_MAX_SAMPLES=24</code>) plus persistent{' '}
                <code className="sb-mono">Kalman1D</code> state to identify the stuck-on thruster. Inspect representative
                failure <code className="sb-mono">T4·3001</code> alongside strict dock <code className="sb-mono">T6·3016</code> in Tabs 1–2.
              </li>
              <li>
                <strong style={{ color: 'var(--sb-fg)' }}>Tier 5 failed-off jets (8/90 explorer, 5/90 cert) & IFEval trade-off:</strong>{' '}
                Dynamic jet failures remain hard vs rule:4 (30/30), and official Google IFEval shows a modest loose
                instruction-following trade-off (-4.07 pp, p=0.0092) rather than zero regression.
              </li>
              <li>
                <strong style={{ color: 'var(--sb-fg)' }}>Exact verification scope (non-cryptographic FNV-1a):</strong>{' '}
                All <strong>1,080</strong> Branch B clean-room flights (5,400/5,400 hashes, 0.000000 N·s error),{' '}
                <strong>720</strong> explorer model replays, and <strong>60</strong> judge-30 runs are replay-verified
                against frozen Rust FFI (SHA-256{' '}
                <code className="sb-mono" style={{ fontSize: 10.5 }}>{h.ffi_sha256.slice(0, 14)}…</code>);{' '}
                <strong>36 stratified flights</strong> (6 shards × 6 tiers) were batch-verified in-browser Wasm, and any
                selected flight re-simulates live in Wasm.
              </li>
              <li>
                <strong style={{ color: 'var(--sb-fg)' }}>Repeat-draw statistics:</strong> Each 540-flight test-180 campaign
                evaluates <strong>180 held-out scenarios repeated 3 times</strong> (not 540 independent scenarios), with
                scenario-clustered 95% CIs ([40.38%, 51.84%] clean-room; [39.86%, 51.25%] explorer).
              </li>
            </ul>
          </div>
        </section>

        {/* SECTION 7: MANDATORY PLATFORMS USED & ATTRIBUTION */}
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

        {/* SECTION 8: INTERACTIVE 100-ROW SANITIZED TRAINING-DATA BROWSER */}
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
