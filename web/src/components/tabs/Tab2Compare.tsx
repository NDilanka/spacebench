import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Pause, Play, RotateCcw } from 'lucide-react';
import { DockViewport, type OrbitSyncState } from '../../scene/DockViewport';
import { sampleFlightAtTime } from '../../sim/interpolate';
import { useWasmSimulation } from '../../sim/useWasmSimulation';
import type { CameraPreset, ReplayFileV1 } from '../../types/replay';
import {
  buildReplayFromMeta,
  formatOutcomeLabel,
  TIER_META,
  type Test180FlightMeta,
} from '../../data/haloData';

interface Tab2CompareProps {
  flights: Test180FlightMeta[];
}

type PairMode = 'base_vs_tuned' | 'tuned_vs_rule4' | 'base_vs_rule4';

const SHOWCASE_SEEDS = [
  { tier: 6, seed: 3016, draw: 2, label: 'T6 · 3016 (STRICT DOCK)' },
  { tier: 4, seed: 3001, draw: 2, label: 'T4 · 3001 (T4 FAIL)' },
  { tier: 4, seed: 3023, draw: 3, label: 'T4 · 3023 (T4 UNLOCK)' },
  { tier: 1, seed: 3001, draw: 2, label: 'T1 · 3001 (NOMINAL)' },
];

export const Tab2Compare: React.FC<Tab2CompareProps> = ({ flights }) => {
  const [tier, setTier] = useState<number>(6);
  const [seed, setSeed] = useState<number>(3016);
  const [tunedDraw, setTunedDraw] = useState<number>(2);
  const [pairMode, setPairMode] = useState<PairMode>('base_vs_tuned');
  const [cameraPreset, setCameraPreset] = useState<CameraPreset>('chase');
  const [orbitSync, setOrbitSync] = useState<OrbitSyncState | null>(null);

  const [isPlaying, setIsPlaying] = useState<boolean>(false);
  const [speed, setSpeed] = useState<number>(4);
  const [simTimeS, setSimTimeS] = useState<number>(0);
  const simTimeRef = useRef<number>(0);
  const seekTime = useCallback((t: number) => {
    simTimeRef.current = t;
    setSimTimeS(t);
  }, []);

  const key = `t${tier}_s${seed}`;

  const baseMeta = useMemo(() => flights.find((f) => f.shard === 'base' && f.key === key) ?? null, [flights, key]);
  const tunedMeta = useMemo(
    () => flights.find((f) => f.shard === `d${tunedDraw}` && f.key === key) ?? null,
    [flights, key, tunedDraw],
  );
  const rule4Meta = useMemo(() => flights.find((f) => f.shard === 'rule4' && f.key === key) ?? null, [flights, key]);

  const leftMeta = pairMode === 'tuned_vs_rule4' ? tunedMeta : baseMeta;
  const rightMeta = pairMode === 'base_vs_tuned' ? tunedMeta : rule4Meta;

  const [leftReplay, setLeftReplay] = useState<ReplayFileV1 | null>(null);
  const [rightReplay, setRightReplay] = useState<ReplayFileV1 | null>(null);

  useEffect(() => {
    let cancelled = false;
    Promise.all([
      leftMeta ? buildReplayFromMeta(leftMeta) : Promise.resolve(null),
      rightMeta ? buildReplayFromMeta(rightMeta) : Promise.resolve(null),
    ])
      .then(([l, r]) => {
        if (cancelled) return;
        setLeftReplay(l);
        setRightReplay(r);
        seekTime(0);
        setIsPlaying(false);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [leftMeta, rightMeta, seekTime]);

  const leftSim = useWasmSimulation(leftReplay);
  const rightSim = useWasmSimulation(rightReplay);
  const leftFlight = leftSim.flight;
  const rightFlight = rightSim.flight;

  const maxTimeS = Math.max(0.01, leftFlight?.maxSimTimeS ?? 0, rightFlight?.maxSimTimeS ?? 0);

  // Jump initial view to an active approach timestamp (~55% of tuned/right flight) so divergence is visible immediately
  const jumpedPairRef = useRef<string | null>(null);
  useEffect(() => {
    const pairKey = `${leftFlight?.replay.id ?? ''}|${rightFlight?.replay.id ?? ''}`;
    if (!leftFlight || !rightFlight || jumpedPairRef.current === pairKey) return;
    jumpedPairRef.current = pairKey;
    const refFlight = rightFlight;
    const targetFrame = refFlight.frames[Math.floor(refFlight.frames.length * 0.58)] ?? refFlight.frames[0];
    if (targetFrame) seekTime(targetFrame.tick * refFlight.brief.dt_s);
  }, [leftFlight, rightFlight, seekTime]);

  const lastRafRef = useRef<number | null>(null);
  const lastHudCommitRef = useRef<number>(0);
  useEffect(() => {
    if (!isPlaying) {
      lastRafRef.current = null;
      return;
    }
    let raf = 0;
    const step = (now: number) => {
      if (lastRafRef.current !== null) {
        const dt = Math.min(0.05, (now - lastRafRef.current) / 1000);
        const next = simTimeRef.current + dt * speed * 4.0;
        if (next >= maxTimeS) {
          simTimeRef.current = maxTimeS;
          setSimTimeS(maxTimeS);
          setIsPlaying(false);
          return;
        }
        simTimeRef.current = next;
        if (now - lastHudCommitRef.current >= 66) {
          lastHudCommitRef.current = now;
          setSimTimeS(next);
        }
      }
      lastRafRef.current = now;
      raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [isPlaying, speed, maxTimeS]);

  const leftSample = useMemo(
    () => (leftFlight ? sampleFlightAtTime(leftFlight, simTimeS, isPlaying, speed) : null),
    [leftFlight, simTimeS, isPlaying, speed],
  );
  const rightSample = useMemo(
    () => (rightFlight ? sampleFlightAtTime(rightFlight, simTimeS, isPlaying, speed) : null),
    [rightFlight, simTimeS, isPlaying, speed],
  );

  return (
    <div className="t2-layout">
      {/* MISSION & PAIR SELECTOR */}
      <div className="t2-toolbar">
        <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
          <span className="sb-label">TEST-180 SEED</span>
          <div className="hd-seg">
            {[1, 2, 3, 4, 5, 6].map((t) => (
              <button key={t} type="button" aria-pressed={tier === t} onClick={() => setTier(t)}>
                T{t}
              </button>
            ))}
          </div>
          <select
            aria-label="Select test-180 seed"
            className="hd-select"
            value={seed}
            onChange={(e) => setSeed(Number(e.target.value))}
          >
            {Array.from({ length: 30 }, (_, i) => 3000 + i).map((s) => (
              <option key={s} value={s}>
                SEED {s}
              </option>
            ))}
          </select>
          <div className="hd-seg" role="group" aria-label="Tuned draw">
            {[1, 2, 3].map((d) => (
              <button key={d} type="button" aria-pressed={tunedDraw === d} onClick={() => setTunedDraw(d)}>
                D{d}
              </button>
            ))}
          </div>
          <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
            {TIER_META[tier]?.short}
          </span>
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: 6, flexWrap: 'wrap' }}>
          <div className="hd-seg" role="group" aria-label="Comparison viewports">
            <button
              type="button"
              aria-pressed={pairMode === 'base_vs_tuned'}
              onClick={() => setPairMode('base_vs_tuned')}
            >
              BASE vs TUNED
            </button>
            <button
              type="button"
              aria-pressed={pairMode === 'tuned_vs_rule4'}
              onClick={() => setPairMode('tuned_vs_rule4')}
            >
              TUNED vs RULE:4
            </button>
            <button
              type="button"
              aria-pressed={pairMode === 'base_vs_rule4'}
              onClick={() => setPairMode('base_vs_rule4')}
            >
              BASE vs RULE:4
            </button>
          </div>
          {SHOWCASE_SEEDS.map((s) => (
            <button
              key={s.label}
              type="button"
              className="hd-btn"
              style={{ padding: '4px 7px', fontSize: 10.5 }}
              onClick={() => {
                setTier(s.tier);
                setSeed(s.seed);
                setTunedDraw(s.draw);
                setPairMode('base_vs_tuned');
              }}
            >
              {s.label}
            </button>
          ))}
        </div>
      </div>

      {/* 3-WAY SYNCHRONIZED MODEL SCOREBOARD FOR THIS EXACT SEED */}
      <div className="t2-scoreboard">
        {[
          { title: 'BASE QWEN3-4B (0.0% TEST-180)', meta: baseMeta, active: pairMode !== 'tuned_vs_rule4' },
          { title: `TUNED DAGGER R2 · D${tunedDraw} (180×3 · 45.6%)`, meta: tunedMeta, active: pairMode !== 'base_vs_rule4' },
          { title: 'RULE:4 TEACHER (99.4% TEST-180)', meta: rule4Meta, active: pairMode !== 'base_vs_tuned' },
        ].map((col) => (
          <div key={col.title} className="t2-score-card">
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 8 }}>
              <span className="sb-label" style={{ color: col.active ? 'var(--sb-fg)' : 'var(--sb-fg-3)' }}>
                {col.title}
              </span>
              {col.meta && (
                <span className={`hd-tag ${col.meta.strict ? 'hd-tag--mint' : 'hd-tag--alert'}`}>
                  {formatOutcomeLabel(col.meta.outcome, col.meta.strict)}
                </span>
              )}
            </div>
            {col.meta && (
              <div style={{ display: 'flex', gap: 14, fontSize: 11 }} className="sb-mono">
                <span style={{ color: 'var(--sb-fg-2)' }}>{col.meta.turns} TURNS</span>
                <span style={{ color: 'var(--sb-fg-2)' }}>{(col.meta.impulse / 1000).toFixed(1)} kN·s</span>
                <span style={{ color: col.meta.holds === 3 ? 'var(--sb-mint)' : 'var(--sb-fg-3)' }}>
                  HOLDS {col.meta.holds}/3
                </span>
                <span style={{ color: 'var(--sb-fg-3)' }}>INV {col.meta.invalid}</span>
              </div>
            )}
          </div>
        ))}
      </div>

      {/* SYNCHRONIZED DUAL 3D VIEWPORTS */}
      <div className="t2-split-grid">
        <div className="t2-pane">
          <DockViewport
            viewportId="compare-left"
            flight={leftFlight}
            sample={leftSample}
            cameraPreset={cameraPreset}
            showCorridor
            showVectors={false}
            isPlaying={isPlaying}
            liveTimeRef={simTimeRef}
            playbackSpeed={speed}
            compact
            orbitSync={orbitSync}
            onOrbitChange={setOrbitSync}
            label={leftReplay?.label}
            loading={leftSim.loading}
            progress={leftSim.progress}
            error={leftSim.error}
          />
          <ComparePaneHud sample={leftSample} />
        </div>

        <div className="t2-pane">
          <DockViewport
            viewportId="compare-right"
            flight={rightFlight}
            sample={rightSample}
            cameraPreset={cameraPreset}
            showCorridor
            showVectors={false}
            isPlaying={isPlaying}
            liveTimeRef={simTimeRef}
            playbackSpeed={speed}
            compact
            orbitSync={orbitSync}
            onOrbitChange={setOrbitSync}
            onCameraPresetChange={setCameraPreset}
            label={rightReplay?.label}
            loading={rightSim.loading}
            progress={rightSim.progress}
            error={rightSim.error}
          />
          <ComparePaneHud sample={rightSample} />
        </div>
      </div>

      {/* SYNCHRONIZED PLAYBACK BAR */}
      <footer className="timeline-bar">
        <div className="timeline-controls">
          <button
            type="button"
            className="hd-btn hd-btn--primary"
            onClick={() => setIsPlaying((p) => !p)}
            style={{ width: 88 }}
          >
            {isPlaying ? <Pause size={13} /> : <Play size={13} />}
            {isPlaying ? 'PAUSE' : 'PLAY'}
          </button>
          <button
            type="button"
            className="hd-btn"
            onClick={() => {
              setIsPlaying(false);
              seekTime(0);
            }}
          >
            <RotateCcw size={13} />
          </button>
        </div>

        <div className="timeline-scrub-wrap">
          <div className="timeline-meta-row">
            <span className="sb-micro">
              SYNCHRONIZED MET T+{simTimeS.toFixed(1)}S / {maxTimeS.toFixed(1)}S
            </span>
            <span className="sb-micro">
              LEFT TURN {leftSample?.turnIndex ?? 0} · RIGHT TURN {rightSample?.turnIndex ?? 0} · BOTH RE-SIMULATED IN WASM
            </span>
          </div>
          <input
            type="range"
            className="hd-range"
            aria-label="Synchronized comparison timeline"
            min={0}
            max={maxTimeS}
            step={0.1}
            value={Math.min(simTimeS, maxTimeS)}
            onChange={(e) => {
              setIsPlaying(false);
              seekTime(Number(e.target.value));
            }}
          />
        </div>

        <div className="hd-seg">
          {[1, 2, 4, 8, 16].map((sp) => (
            <button key={sp} type="button" aria-pressed={speed === sp} onClick={() => setSpeed(sp)}>
              {sp}×
            </button>
          ))}
        </div>
      </footer>
    </div>
  );
};

const ComparePaneHud: React.FC<{ sample: ReturnType<typeof sampleFlightAtTime> | null }> = ({ sample }) => {
  const f = sample?.frame;
  const lat = f ? Math.hypot(f.ring.lateral_m[0], f.ring.lateral_m[1]) : 0;
  return (
    <div className="t2-pane-hud">
      <div className="telem-cell">
        <span className="sb-micro">RANGE / RATE</span>
        <span className="sb-mono" style={{ fontSize: 12 }}>
          {f ? `${f.ring.range_m.toFixed(1)}m · ${f.ring.closing_m_s >= 0 ? '+' : ''}${f.ring.closing_m_s.toFixed(3)} m/s` : '—'}
        </span>
      </div>
      <div className="telem-cell">
        <span className="sb-micro">LAT / MARGIN</span>
        <span className="sb-mono" style={{ fontSize: 12, color: f && f.display.corridor_margin_m < 2 ? 'var(--sb-alert)' : 'var(--sb-fg)' }}>
          {f ? `${lat.toFixed(2)}m · ${f.display.corridor_margin_m.toFixed(1)}m` : '—'}
        </span>
      </div>
      <div className="telem-cell">
        <span className="sb-micro">HOLDS / IMPULSE</span>
        <span className="sb-mono" style={{ fontSize: 12 }}>
          {f ? `${f.holds_completed.filter(Boolean).length}/3 · ${(f.fuel.total_n_s / 1000).toFixed(1)}k` : '—'}
        </span>
      </div>
      <div className="telem-cell" style={{ minWidth: 0 }}>
        <span className="sb-micro">ACTIVE CMD</span>
        <span
          className="sb-mono"
          style={{
            fontSize: 11,
            color: f?.actionText?.startsWith('fire') ? 'var(--sb-amber)' : 'var(--sb-fg-2)',
            overflow: 'hidden',
            textOverflow: 'ellipsis',
            whiteSpace: 'nowrap',
          }}
          title={f?.actionText ?? ''}
        >
          {f?.actionText ?? 'initial'}
        </span>
      </div>
    </div>
  );
};
