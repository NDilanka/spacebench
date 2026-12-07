import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Check, CornerUpLeft, Flame, Play, RotateCcw, Sparkles, Terminal } from 'lucide-react';
import { DockViewport } from '../../scene/DockViewport';
import { sampleFlightAtTurn } from '../../sim/interpolate';
import {
  COAST_LADDER16,
  formatCoupleCommand,
  LiveWasmPilot,
  ON_LADDER16,
  SIX_DOF_COUPLES,
} from '../../sim/liveWasmPilot';
import type { CameraPreset, SimulatedFlight } from '../../types/replay';
import {
  formatOutcomeLabel,
  loadShardActions,
  TIER_META,
  type Test180FlightMeta,
} from '../../data/haloData';

interface Tab3FlySandboxProps {
  flights: Test180FlightMeta[];
}

export const Tab3FlySandbox: React.FC<Tab3FlySandboxProps> = ({ flights }) => {
  const [tier, setTier] = useState<number>(1);
  const [seed, setSeed] = useState<number>(3000);
  const [pulseTicks, setPulseTicks] = useState<number>(38);
  const [coastTicks, setCoastTicks] = useState<number>(110);
  const [customCmd, setCustomCmd] = useState<string>('fire 0:38 4:38 8:38 12:38 coast 110');
  const [cmdError, setCmdError] = useState<string | null>(null);
  const [cameraPreset, setCameraPreset] = useState<CameraPreset>('chase');
  const [showRawDisplay, setShowRawDisplay] = useState<boolean>(false);

  const pilotRef = useRef<LiveWasmPilot | null>(null);
  const [flight, setFlight] = useState<SimulatedFlight | null>(null);
  const [initError, setInitError] = useState<string | null>(null);
  const [rule4Actions, setRule4Actions] = useState<string[]>([]);

  const key = `t${tier}_s${seed}`;
  const baseBench = useMemo(() => flights.find((f) => f.shard === 'base' && f.key === key) ?? null, [flights, key]);
  const r2Bench = useMemo(() => flights.find((f) => f.shard === 'd2' && f.key === key) ?? null, [flights, key]);
  const r4Bench = useMemo(() => flights.find((f) => f.shard === 'rule4' && f.key === key) ?? null, [flights, key]);

  const startSession = useCallback(async (t: number, s: number) => {
    setCmdError(null);
    setInitError(null);
    try {
      const p = new LiveWasmPilot();
      pilotRef.current = p;
      const snap = await p.begin(t, s);
      setFlight(snap);
    } catch (e) {
      setInitError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  useEffect(() => {
    void startSession(tier, seed);
    let cancelled = false;
    loadShardActions('rule4')
      .then((m) => {
        if (!cancelled) setRule4Actions(m[key] ?? []);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [tier, seed, key, startSession]);

  const executeCommand = useCallback((cmd: string) => {
    const p = pilotRef.current;
    if (!p) return;
    setCmdError(null);
    const res = p.step(cmd);
    if (!res.ok) {
      setCmdError(res.error);
      return;
    }
    setFlight(res.flight);
    setCustomCmd(cmd);
  }, []);

  const handleUndo = useCallback(async () => {
    const p = pilotRef.current;
    if (!p) return;
    setCmdError(null);
    const snap = await p.undo();
    setFlight(snap);
  }, []);

  const turnIdx = flight ? flight.frames.length - 1 : 0;
  const sample = useMemo(() => (flight ? sampleFlightAtTurn(flight, turnIdx) : null), [flight, turnIdx]);
  const f = sample?.frame;
  const isDone = Boolean(f && f.outcome !== 'in_flight');
  const nextRule4Hint = rule4Actions[turnIdx] ?? null;

  const latNorm = f ? Math.hypot(f.ring.lateral_m[0], f.ring.lateral_m[1]) : 0;
  const transCouples = SIX_DOF_COUPLES.filter((c) => c.axis === 'trans');
  const rotCouples = SIX_DOF_COUPLES.filter((c) => c.axis === 'rot');

  return (
    <div className="t3-layout">
      {/* LEFT: LIVE INTERACTIVE 3D WASM VIEWPORT */}
      <section style={{ position: 'relative', minWidth: 0, minHeight: 0 }}>
        <DockViewport
          viewportId="fly-sandbox"
          flight={flight}
          sample={sample}
          cameraPreset={cameraPreset}
          showCorridor
          showVectors
          isPlaying={false}
          label={`MANUAL 6-DOF PILOT · T${tier} SEED ${seed}`}
          onCameraPresetChange={setCameraPreset}
          error={initError}
        />
      </section>

      {/* RIGHT: 6-DOF FLIGHT-DECK CONTROL CONSOLE */}
      <aside className="t3-cockpit">
        {/* Scenario & Reset */}
        <div className="panel-section">
          <div className="panel-title-row">
            <span className="sb-label">6-DOF WASM FLIGHT SANDBOX</span>
            <span className={`hd-tag ${f?.strict_success ? 'hd-tag--mint' : isDone ? 'hd-tag--alert' : ''}`}>
              {f ? formatOutcomeLabel(f.outcome, f.strict_success) : 'READY'}
            </span>
          </div>

          <div style={{ display: 'flex', gap: 6, alignItems: 'center', marginBottom: 8 }}>
            <div className="hd-seg" style={{ flex: 1 }}>
              {[1, 2, 3, 4, 5, 6].map((t) => (
                <button
                  key={t}
                  type="button"
                  aria-pressed={tier === t}
                  onClick={() => setTier(t)}
                  style={{ flex: 1, padding: '4px 0' }}
                >
                  T{t}
                </button>
              ))}
            </div>
            <select
              aria-label="Sandbox seed"
              className="hd-select"
              value={seed}
              onChange={(e) => setSeed(Number(e.target.value))}
              style={{ width: 96 }}
            >
              {Array.from({ length: 30 }, (_, i) => 3000 + i).map((s) => (
                <option key={s} value={s}>
                  S {s}
                </option>
              ))}
            </select>
            <button
              type="button"
              className="hd-btn"
              onClick={() => void handleUndo()}
              disabled={turnIdx === 0}
              title="Undo last turn"
            >
              <CornerUpLeft size={12} />
            </button>
            <button
              type="button"
              className="hd-btn"
              onClick={() => void startSession(tier, seed)}
              title="Reset mission"
            >
              <RotateCcw size={12} />
            </button>
          </div>
          <div className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
            {TIER_META[tier]?.name} · LIVE RUST WASM PHYSICS (ZERO MOCKS)
          </div>
        </div>

        {/* Live Telemetry */}
        <div className="panel-section">
          <div className="telem-grid" style={{ gridTemplateColumns: 'repeat(3, 1fr)', gap: '6px 8px' }}>
            <div className="telem-cell">
              <span className="sb-micro">RANGE</span>
              <span className="telem-val" style={{ fontSize: 16 }}>
                {f ? `${f.ring.range_m.toFixed(2)}m` : '—'}
              </span>
            </div>
            <div className="telem-cell">
              <span className="sb-micro">CLOSING</span>
              <span className="telem-val" style={{ fontSize: 16 }}>
                {f ? `${f.ring.closing_m_s >= 0 ? '+' : ''}${f.ring.closing_m_s.toFixed(3)}` : '—'}
              </span>
            </div>
            <div className="telem-cell">
              <span className="sb-micro">MARGIN</span>
              <span
                className="telem-val"
                style={{
                  fontSize: 16,
                  color: f && f.display.corridor_margin_m < 2 ? 'var(--sb-alert)' : 'var(--sb-fg)',
                }}
              >
                {f ? `${f.display.corridor_margin_m.toFixed(1)}m` : '—'}
              </span>
            </div>
            <div className="telem-cell">
              <span className="sb-micro">LAT Y / Z</span>
              <span className="sb-mono" style={{ fontSize: 11 }}>
                {f ? `${f.ring.lateral_m[0].toFixed(2)} / ${f.ring.lateral_m[1].toFixed(2)}m` : '—'}
              </span>
            </div>
            <div className="telem-cell">
              <span className="sb-micro">R / P / Y</span>
              <span className="sb-mono" style={{ fontSize: 11 }}>
                {f
                  ? `${f.ring.roll_deg.toFixed(1)}° / ${f.ring.pitch_deg.toFixed(1)}° / ${f.ring.yaw_deg.toFixed(1)}°`
                  : '—'}
              </span>
            </div>
            <div className="telem-cell">
              <span className="sb-micro">FUEL / TURN</span>
              <span className="sb-mono" style={{ fontSize: 11 }}>
                {f ? `${Math.round(f.fuel.remaining_n_s / 1000)}k · T${turnIdx}` : '—'}
              </span>
            </div>
          </div>

          <div className="hold-strip" style={{ marginTop: 8 }}>
            {[0, 1, 2].map((i) => {
              const done = Boolean(f?.holds_completed[i]);
              return (
                <div key={i} className={`hold-box ${done ? 'hold-box--done' : ''}`}>
                  {done && <Check size={10} style={{ verticalAlign: 'middle', marginRight: 2 }} />}
                  H{i + 1} ({i === 0 ? '250M' : i === 1 ? '30M' : '10M'})
                </div>
              );
            })}
          </div>
        </div>

        {/* Pulse & Coast Ladder16 Selectors */}
        <div className="panel-section">
          <div className="panel-title-row">
            <span className="sb-label">LADDER16 PULSE & COAST</span>
            <span className="sb-micro">
              Δt = {(pulseTicks * 0.005).toFixed(3)}S BURN · {(coastTicks * 0.005).toFixed(2)}S COAST
            </span>
          </div>
          <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 8, marginBottom: 10 }}>
            <label style={{ display: 'flex', flexDirection: 'column', gap: 3 }}>
              <span className="sb-micro">ON PULSE (TICKS)</span>
              <select
                className="hd-select"
                value={pulseTicks}
                onChange={(e) => setPulseTicks(Number(e.target.value))}
              >
                {ON_LADDER16.map((v) => (
                  <option key={v} value={v}>
                    {v} ticks ({(v * 0.005).toFixed(3)}s)
                  </option>
                ))}
              </select>
            </label>
            <label style={{ display: 'flex', flexDirection: 'column', gap: 3 }}>
              <span className="sb-micro">COAST AFTER (TICKS)</span>
              <select
                className="hd-select"
                value={coastTicks}
                onChange={(e) => setCoastTicks(Number(e.target.value))}
              >
                {COAST_LADDER16.map((v) => (
                  <option key={v} value={v}>
                    {v} ticks ({(v * 0.005).toFixed(2)}s)
                  </option>
                ))}
              </select>
            </label>
          </div>

          <div className="sb-micro" style={{ marginBottom: 4 }}>
            TRANSLATION THRUSTERS (PURE FORCE)
          </div>
          <div className="t3-pad-grid" style={{ marginBottom: 8 }}>
            {transCouples.map((c) => (
              <button
                key={c.id}
                type="button"
                className="t3-axis-btn"
                disabled={isDone}
                title={c.desc}
                onClick={() => executeCommand(formatCoupleCommand(c.jets, pulseTicks, coastTicks))}
              >
                <span>{c.label}</span>
                <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                  {c.jets.join(',')}
                </span>
              </button>
            ))}
          </div>

          <div className="sb-micro" style={{ marginBottom: 4 }}>
            ATTITUDE COUPLES (PURE TORQUE)
          </div>
          <div className="t3-pad-grid" style={{ marginBottom: 8 }}>
            {rotCouples.map((c) => (
              <button
                key={c.id}
                type="button"
                className="t3-axis-btn"
                disabled={isDone}
                title={c.desc}
                onClick={() => executeCommand(formatCoupleCommand(c.jets, pulseTicks, coastTicks))}
              >
                <span>{c.label}</span>
                <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                  {c.jets.join(',')}
                </span>
              </button>
            ))}
          </div>

          {/* Coast Only + Rule:4 Autopilot Step */}
          <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 6 }}>
            <button
              type="button"
              className="hd-btn"
              disabled={isDone}
              onClick={() => executeCommand(`coast ${coastTicks === 0 ? 110 : coastTicks}`)}
            >
              <Play size={11} /> COAST {coastTicks === 0 ? 110 : coastTicks}
            </button>
            <button
              type="button"
              className="hd-btn hd-btn--mint"
              disabled={isDone || !nextRule4Hint}
              onClick={() => nextRule4Hint && executeCommand(nextRule4Hint)}
              title={nextRule4Hint ? `Step rule:4 teacher cmd: ${nextRule4Hint}` : 'No teacher hint at this turn'}
            >
              <Sparkles size={11} /> STEP RULE:4 HINT
            </button>
          </div>
        </div>

        {/* Direct ladder16 CLI */}
        <div className="panel-section">
          <div className="panel-title-row">
            <span className="sb-label">
              <Terminal size={11} style={{ verticalAlign: 'middle', marginRight: 4 }} />
              RAW LADDER16 COMMAND
            </span>
            <button
              type="button"
              className="hd-btn"
              style={{ padding: '2px 6px', fontSize: 10 }}
              onClick={() => setShowRawDisplay((v) => !v)}
            >
              {showRawDisplay ? 'HIDE TEXT OBS' : 'TEXT OBS'}
            </button>
          </div>
          <form
            style={{ display: 'flex', gap: 6 }}
            onSubmit={(e) => {
              e.preventDefault();
              executeCommand(customCmd);
            }}
          >
            <input
              type="text"
              className="hd-input"
              aria-label="Raw ladder16 command"
              value={customCmd}
              onChange={(e) => setCustomCmd(e.target.value)}
              style={{ flex: 1, minWidth: 0 }}
            />
            <button type="submit" className="hd-btn hd-btn--primary" disabled={isDone}>
              <Flame size={11} /> FIRE
            </button>
          </form>
          {cmdError && (
            <div className="sb-mono" style={{ fontSize: 10.5, color: 'var(--sb-alert)', marginTop: 6 }}>
              {cmdError}
            </div>
          )}
          {showRawDisplay && f && (
            <pre className="t4-pre" style={{ marginTop: 8, maxHeight: 150, overflow: 'auto', fontSize: 10 }}>
              {f.displayText}
            </pre>
          )}
        </div>

        {/* Live Benchmark Comparison on This Exact Seed */}
        <div className="panel-section" style={{ borderBottom: 'none' }}>
          <div className="panel-title-row">
            <span className="sb-label">SAME-SEED BENCHMARK (T{tier} · S{seed})</span>
            <span className="sb-micro">LAT {latNorm.toFixed(2)}M</span>
          </div>
          <div className="t3-bench-strip">
            <div className="t3-bench-cell">
              <span className="sb-micro">YOU</span>
              <span className="sb-mono" style={{ fontSize: 11, color: f?.strict_success ? 'var(--sb-mint)' : 'var(--sb-fg)' }}>
                {f ? (f.strict_success ? 'DOCK' : f.outcome === 'in_flight' ? `${f.ring.range_m.toFixed(0)}m` : 'FAIL') : '—'}
              </span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                {turnIdx}T · {f ? `${(f.fuel.total_n_s / 1000).toFixed(0)}k` : '0k'}
              </span>
            </div>
            <div className="t3-bench-cell">
              <span className="sb-micro">BASE 4B</span>
              <span className="sb-mono" style={{ fontSize: 11, color: 'var(--sb-alert)' }}>
                {baseBench ? (baseBench.strict ? 'DOCK' : 'FAIL') : '—'}
              </span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                {baseBench ? `${baseBench.turns}T · ${(baseBench.impulse / 1000).toFixed(0)}k` : '—'}
              </span>
            </div>
            <div className="t3-bench-cell">
              <span className="sb-micro">DAGGER R2</span>
              <span className="sb-mono" style={{ fontSize: 11, color: r2Bench?.strict ? 'var(--sb-mint)' : 'var(--sb-alert)' }}>
                {r2Bench ? (r2Bench.strict ? 'DOCK' : 'FAIL') : '—'}
              </span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                {r2Bench ? `${r2Bench.turns}T · ${(r2Bench.impulse / 1000).toFixed(0)}k` : '—'}
              </span>
            </div>
            <div className="t3-bench-cell">
              <span className="sb-micro">RULE:4</span>
              <span className="sb-mono" style={{ fontSize: 11, color: r4Bench?.strict ? 'var(--sb-mint)' : 'var(--sb-alert)' }}>
                {r4Bench ? (r4Bench.strict ? 'DOCK' : 'FAIL') : '—'}
              </span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
                {r4Bench ? `${r4Bench.turns}T · ${(r4Bench.impulse / 1000).toFixed(0)}k` : '—'}
              </span>
            </div>
          </div>
        </div>
      </aside>
    </div>
  );
};
