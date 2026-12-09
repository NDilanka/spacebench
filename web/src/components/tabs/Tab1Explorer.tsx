import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Check, ChevronLeft, ChevronRight, Pause, Play, RotateCcw, ShieldCheck } from 'lucide-react';
import { DockViewport } from '../../scene/DockViewport';
import { sampleFlightAtTime } from '../../sim/interpolate';
import { useWasmSimulation } from '../../sim/useWasmSimulation';
import type { CameraPreset, ReplayFileV1 } from '../../types/replay';
import {
  buildReplayFromMeta,
  formatOutcomeLabel,
  modelDisplayName,
  TIER_META,
  type HaloModelId,
  type Test180FlightMeta,
} from '../../data/haloData';

interface Tab1ExplorerProps {
  flights: Test180FlightMeta[];
}

const SPEED_OPTIONS = [1, 2, 4, 8, 16];

export const Tab1Explorer: React.FC<Tab1ExplorerProps> = ({ flights }) => {
  const [modelFilter, setModelFilter] = useState<'all' | HaloModelId>('dagger_r2_100');
  const [tierFilter, setTierFilter] = useState<number>(0); // 0 = all
  const [drawFilter, setDrawFilter] = useState<number>(0); // 0 = all
  const [outcomeFilter, setOutcomeFilter] = useState<'all' | 'strict' | 'failed'>('all');
  const [seedQuery, setSeedQuery] = useState<string>('');

  // Default to the verified X-showcase hero flight: T6 Seed 3016 DAgger R2 Draw 2 (strict dock)
  const [selectedId, setSelectedId] = useState<string>('d2_t6_s3016');
  const [activeReplay, setActiveReplay] = useState<ReplayFileV1 | null>(null);
  const [loadErr, setLoadErr] = useState<string | null>(null);

  const [cameraPreset, setCameraPreset] = useState<CameraPreset>('chase');
  const [showCorridor, setShowCorridor] = useState<boolean>(true);
  const [showVectors, setShowVectors] = useState<boolean>(false);
  const [showHashes, setShowHashes] = useState<boolean>(false);

  const [isPlaying, setIsPlaying] = useState<boolean>(false);
  const [speed, setSpeed] = useState<number>(4);
  const [simTimeS, setSimTimeS] = useState<number>(0);
  const simTimeRef = useRef<number>(0);
  const seekTime = useCallback((t: number) => {
    simTimeRef.current = t;
    setSimTimeS(t);
  }, []);

  const filtered = useMemo(() => {
    const q = seedQuery.trim().toLowerCase();
    return flights.filter((f) => {
      if (modelFilter !== 'all' && f.model !== modelFilter) return false;
      if (tierFilter !== 0 && f.tier !== tierFilter) return false;
      if (modelFilter === 'dagger_r2_100' && drawFilter !== 0 && f.draw !== drawFilter) return false;
      if (outcomeFilter === 'strict' && !f.strict) return false;
      if (outcomeFilter === 'failed' && f.strict) return false;
      if (q && !String(f.seed).includes(q) && !f.key.includes(q) && !f.outcome.includes(q)) return false;
      return true;
    });
  }, [flights, modelFilter, tierFilter, drawFilter, outcomeFilter, seedQuery]);

  const selectedMeta = useMemo(
    () => flights.find((f) => f.id === selectedId) ?? filtered[0] ?? flights[0] ?? null,
    [flights, filtered, selectedId],
  );

  // Lazy-load action shard and trigger real Wasm deterministic simulation
  useEffect(() => {
    if (!selectedMeta) return;
    let cancelled = false;
    setLoadErr(null);
    buildReplayFromMeta(selectedMeta)
      .then((rep) => {
        if (cancelled) return;
        setActiveReplay(rep);
        seekTime(0);
        setIsPlaying(false);
      })
      .catch((e) => {
        if (!cancelled) setLoadErr(e instanceof Error ? e.message : String(e));
      });
    return () => {
      cancelled = true;
    };
  }, [selectedMeta, seekTime]);

  const sim = useWasmSimulation(activeReplay);
  const flight = sim.flight;
  const maxTimeS = Math.max(0.01, flight?.maxSimTimeS ?? 0.01);

  // Jump initial view to an interesting mid-approach timestamp (~58% through flight) once loaded
  // so visitors immediately see the spacecraft approaching ISS Harmony instead of far 275m start
  const jumpedIdRef = useRef<string | null>(null);
  useEffect(() => {
    if (!flight || jumpedIdRef.current === flight.replay.id) return;
    jumpedIdRef.current = flight.replay.id;
    const targetFrame = flight.frames[Math.floor(flight.frames.length * 0.62)] ?? flight.frames[0];
    if (targetFrame) {
      seekTime(targetFrame.tick * flight.brief.dt_s);
    }
  }, [flight, seekTime]);

  // Playback loop: advances continuous simTimeRef at native rAF for zero-jitter 3D rendering,
  // while throttling React HUD state commits to ~15 Hz to avoid 60 Hz full-tree reconciliation.
  const lastRafRef = useRef<number | null>(null);
  const lastHudCommitRef = useRef<number>(0);
  useEffect(() => {
    if (!isPlaying) {
      lastRafRef.current = null;
      return;
    }
    let raf = 0;
    const tick = (now: number) => {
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
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [isPlaying, speed, maxTimeS]);

  const sample = useMemo(
    () => (flight ? sampleFlightAtTime(flight, simTimeS, isPlaying, speed) : null),
    [flight, simTimeS, isPlaying, speed],
  );

  const stepTurn = useCallback(
    (delta: number) => {
      if (!flight || !sample) return;
      setIsPlaying(false);
      const nextIdx = Math.max(0, Math.min(flight.frames.length - 1, sample.turnIndex + delta));
      seekTime(flight.frames[nextIdx].tick * flight.brief.dt_s);
    },
    [flight, sample, seekTime],
  );

  const strictInFilter = useMemo(() => filtered.filter((f) => f.strict).length, [filtered]);
  const f = sample?.frame;
  const latNorm = f ? Math.hypot(f.ring.lateral_m[0], f.ring.lateral_m[1]) : 0;

  return (
    <div className="t1-layout">
      <div className="t1-main">
        {/* LEFT RAIL: 720+ Test-180 Flight Manifest */}
        <aside className="t1-rail-left">
          <div className="panel-section">
            <div className="panel-title-row">
              <span className="sb-label">720 MODEL + 360 BASELINE</span>
              <span className="sb-micro" style={{ color: 'var(--sb-fg)' }}>
                {filtered.length} FLIGHTS · {strictInFilter} DOCK
              </span>
            </div>

            {/* Model filter */}
            <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 4, marginBottom: 6 }}>
              {(
                [
                  ['dagger_r2_100', 'DAgger R2 (540)'],
                  ['base_qwen3_4b', 'Base 4B (180)'],
                  ['rule4', 'rule:4 (180)'],
                  ['classical', 'Classical (180)'],
                ] as const
              ).map(([id, lbl]) => (
                <button
                  key={id}
                  type="button"
                  className="hd-btn"
                  aria-pressed={modelFilter === id}
                  onClick={() => setModelFilter(id)}
                  style={{ padding: '4px 6px', fontSize: 11 }}
                >
                  {lbl}
                </button>
              ))}
            </div>

            {/* Tier filter */}
            <div className="hd-seg" style={{ width: '100%', marginBottom: 6 }}>
              {[0, 1, 2, 3, 4, 5, 6].map((t) => (
                <button
                  key={t}
                  type="button"
                  aria-pressed={tierFilter === t}
                  onClick={() => setTierFilter(t)}
                  style={{ flex: 1, padding: '4px 0' }}
                >
                  {t === 0 ? 'ALL' : `T${t}`}
                </button>
              ))}
            </div>

            {/* Draw + Outcome + Seed search */}
            <div style={{ display: 'flex', gap: 4, alignItems: 'center' }}>
              {modelFilter === 'dagger_r2_100' && (
                <select
                  aria-label="Filter Draw"
                  className="hd-select"
                  value={drawFilter}
                  onChange={(e) => setDrawFilter(Number(e.target.value))}
                  style={{ width: 64 }}
                >
                  <option value={0}>D1-3</option>
                  <option value={1}>D1</option>
                  <option value={2}>D2</option>
                  <option value={3}>D3</option>
                </select>
              )}
              <select
                aria-label="Filter Outcome"
                className="hd-select"
                value={outcomeFilter}
                onChange={(e) => setOutcomeFilter(e.target.value as 'all' | 'strict' | 'failed')}
                style={{ width: 92 }}
              >
                <option value="all">ALL OUT</option>
                <option value="strict">STRICT</option>
                <option value="failed">FAILED</option>
              </select>
              <input
                type="text"
                className="hd-input"
                placeholder="Seed 3000..3029"
                value={seedQuery}
                onChange={(e) => setSeedQuery(e.target.value)}
                style={{ flex: 1, minWidth: 0 }}
              />
            </div>

            {/* Quick showcase jumps: strict dock win + representative Tier 4 failure + Base */}
            <div style={{ display: 'flex', gap: 4, marginTop: 7, flexWrap: 'wrap' }}>
              {[
                { id: 'd2_t6_s3016', model: 'dagger_r2_100' as const, label: 'T6·3016 DOCK' },
                { id: 'd2_t4_s3001', model: 'dagger_r2_100' as const, label: 'T4·3001 FAIL' },
                { id: 'd3_t4_s3023', model: 'dagger_r2_100' as const, label: 'T4·3023 UNLOCK' },
                { id: 'base_t6_s3016', model: 'base_qwen3_4b' as const, label: 'BASE T6·3016' },
              ].map((s) => (
                <button
                  key={s.id}
                  type="button"
                  className="hd-btn"
                  style={{ padding: '2px 7px', fontSize: 10.5 }}
                  onClick={() => {
                    setModelFilter(s.model);
                    setTierFilter(0);
                    setDrawFilter(0);
                    setOutcomeFilter('all');
                    setSeedQuery('');
                    setSelectedId(s.id);
                  }}
                >
                  {s.label}
                </button>
              ))}
            </div>
          </div>

          <FlightManifestList
            filtered={filtered}
            selectedId={selectedMeta?.id ?? null}
            onSelect={setSelectedId}
          />
        </aside>

        {/* CENTER: Full-Bleed 3D Orbital Docking Viewport */}
        <section style={{ position: 'relative', minWidth: 0, minHeight: 0 }}>
          <DockViewport
            viewportId="explorer-main"
            flight={flight}
            sample={sample}
            cameraPreset={cameraPreset}
            showCorridor={showCorridor}
            showVectors={showVectors}
            isPlaying={isPlaying}
            liveTimeRef={simTimeRef}
            playbackSpeed={speed}
            label={
              selectedMeta
                ? `${modelDisplayName(selectedMeta.model, selectedMeta.draw)} · T${selectedMeta.tier} SEED ${selectedMeta.seed}`
                : undefined
            }
            onCameraPresetChange={setCameraPreset}
            loading={sim.loading}
            progress={sim.progress}
            error={loadErr ?? sim.error}
          />
          <div
            style={{
              position: 'absolute',
              top: 44,
              right: 10,
              zIndex: 8,
              display: 'flex',
              gap: 4,
            }}
          >
            <button
              type="button"
              className="hd-btn"
              aria-pressed={showCorridor}
              onClick={() => setShowCorridor((v) => !v)}
              style={{ background: showCorridor ? undefined : 'rgba(5,6,8,0.78)', padding: '3px 7px', fontSize: 10.5 }}
            >
              CORRIDOR
            </button>
            <button
              type="button"
              className="hd-btn"
              aria-pressed={showVectors}
              onClick={() => setShowVectors((v) => !v)}
              style={{ background: showVectors ? undefined : 'rgba(5,6,8,0.78)', padding: '3px 7px', fontSize: 10.5 }}
            >
              VECTORS
            </button>
          </div>
        </section>

        {/* RIGHT RAIL: SpaceX-Style Monochrome Telemetry & 5-Hash Verification */}
        <aside className="t1-rail-right">
          <div className="panel-section">
            <div className="panel-title-row">
              <span className="sb-label">FLIGHT VERIFICATION</span>
              {flight?.hashVerified === true ? (
                <span className="hd-tag hd-tag--mint" title="5-stream non-cryptographic FNV-1a replay hashes matched">
                  <ShieldCheck size={11} /> 5/5 FNV-1A EXACT
                </span>
              ) : (
                <span className="hd-tag">REPLAYING</span>
              )}
            </div>
            {selectedMeta && (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
                <div className="sb-mono" style={{ fontSize: 12, color: 'var(--sb-fg)' }}>
                  {TIER_META[selectedMeta.tier]?.name}
                </div>
                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
                  <span className="sb-micro">
                    SEED {selectedMeta.seed} · {selectedMeta.turns} TURNS
                  </span>
                  <span className={`hd-tag ${selectedMeta.strict ? 'hd-tag--mint' : 'hd-tag--alert'}`}>
                    {formatOutcomeLabel(selectedMeta.outcome, selectedMeta.strict)}
                  </span>
                </div>
              </div>
            )}
          </div>

          <div className="panel-section">
            <div className="panel-title-row">
              <span className="sb-label">RANGE & VELOCITY</span>
              <span className="sb-micro">{f ? f.display.zone.replace(/_/g, ' ') : '—'}</span>
            </div>
            <div className="telem-grid">
              <div className="telem-cell">
                <span className="sb-micro">RANGE</span>
                <span className="telem-val telem-val--lg">{f ? `${f.ring.range_m.toFixed(2)}m` : '—'}</span>
              </div>
              <div className="telem-cell">
                <span className="sb-micro">CLOSING RATE</span>
                <span className="telem-val telem-val--lg">
                  {f ? `${f.ring.closing_m_s >= 0 ? '+' : ''}${f.ring.closing_m_s.toFixed(3)}` : '—'}
                </span>
              </div>
              <div className="telem-cell">
                <span className="sb-micro">LATERAL ERR</span>
                <span className="telem-val">{f ? `${latNorm.toFixed(3)}m` : '—'}</span>
              </div>
              <div className="telem-cell">
                <span className="sb-micro">CORRIDOR MARGIN</span>
                <span
                  className="telem-val"
                  style={{
                    color:
                      f && f.display.corridor_margin_m < 1.5
                        ? 'var(--sb-alert)'
                        : f && f.display.corridor_margin_m < 4.0
                          ? 'var(--sb-amber)'
                          : 'var(--sb-fg)',
                  }}
                >
                  {f ? `${f.display.corridor_margin_m.toFixed(2)}m` : '—'}
                </span>
              </div>
            </div>
          </div>

          <div className="panel-section">
            <div className="panel-title-row">
              <span className="sb-label">ATTITUDE & RATES</span>
              <span className="sb-micro">DEG / DEG·S⁻¹</span>
            </div>
            <div className="telem-grid">
              <div className="telem-cell">
                <span className="sb-micro">ROLL / PITCH / YAW</span>
                <span className="telem-val" style={{ fontSize: 12 }}>
                  {f
                    ? `${f.ring.roll_deg.toFixed(1)}° / ${f.ring.pitch_deg.toFixed(1)}° / ${f.ring.yaw_deg.toFixed(1)}°`
                    : '—'}
                </span>
              </div>
              <div className="telem-cell">
                <span className="sb-micro">ANGULAR RATE</span>
                <span className="telem-val" style={{ fontSize: 12 }}>
                  {f ? `${Math.hypot(...f.ring.rel_rate_deg_s).toFixed(3)}°/s` : '—'}
                </span>
              </div>
            </div>
          </div>

          <div className="panel-section">
            <div className="panel-title-row">
              <span className="sb-label">MANDATORY HOLD GATES</span>
              <span className="sb-micro">250M · 30M · 10M</span>
            </div>
            <div className="hold-strip">
              {[0, 1, 2].map((i) => {
                const done = Boolean(f?.holds_completed[i]);
                return (
                  <div key={i} className={`hold-box ${done ? 'hold-box--done' : ''}`}>
                    {done && <Check size={10} style={{ verticalAlign: 'middle', marginRight: 3 }} />}
                    H{i + 1} · {done ? 'PASS' : 'OPEN'}
                  </div>
                );
              })}
            </div>
          </div>

          <div className="panel-section">
            <div className="panel-title-row">
              <span className="sb-label">PROPELLANT & ACTIVE COMMAND</span>
              <span className="sb-micro">LADDER16</span>
            </div>
            <div style={{ display: 'flex', justifyContent: 'space-between', marginBottom: 6 }}>
              <span className="sb-micro">IMPULSE USED</span>
              <span className="sb-mono" style={{ fontSize: 12 }}>
                {f ? `${Math.round(f.fuel.total_n_s).toLocaleString()} / ${Math.round(f.fuel.initial_n_s).toLocaleString()} N·s` : '—'}
              </span>
            </div>
            <div
              style={{
                height: 4,
                background: 'var(--sb-bg-sunken)',
                border: '1px solid var(--sb-line)',
                marginBottom: 8,
              }}
            >
              <div
                style={{
                  height: '100%',
                  width: f ? `${Math.max(0, Math.min(100, (f.fuel.remaining_n_s / f.fuel.initial_n_s) * 100))}%` : '100%',
                  background: f && f.fuel.remaining_n_s < f.fuel.initial_n_s * 0.15 ? 'var(--sb-alert)' : 'var(--sb-fg)',
                }}
              />
            </div>
            <div
              className="sb-mono"
              style={{
                fontSize: 11,
                padding: '6px 8px',
                background: 'var(--sb-bg-sunken)',
                border: '1px solid var(--sb-line)',
                color: f?.actionText?.startsWith('fire') ? 'var(--sb-amber)' : 'var(--sb-fg-2)',
                wordBreak: 'break-word',
              }}
            >
              {f?.actionText ?? 'initial state (turn 0)'}
            </div>
          </div>

          <div className="panel-section" style={{ borderBottom: 'none' }}>
            <button
              type="button"
              className="hd-btn"
              style={{ width: '100%' }}
              onClick={() => setShowHashes((v) => !v)}
            >
              {showHashes ? 'HIDE FNV-1A RECEIPT' : 'INSPECT 5-STREAM FNV-1A RECEIPT'}
            </button>
            {showHashes && flight && (
              <div style={{ marginTop: 8, display: 'flex', flexDirection: 'column', gap: 3 }}>
                {(['config', 'truth', 'display', 'command', 'outcome'] as const).map((k) => {
                  const lastH = flight.frames[flight.frames.length - 1]?.hashes[k];
                  const expH = flight.replay.expected_hashes?.[k];
                  const ok = expH && lastH === expH;
                  return (
                    <div key={k} style={{ display: 'flex', justifyContent: 'space-between', fontSize: 10.5 }} className="sb-mono">
                      <span style={{ color: 'var(--sb-fg-3)' }}>{k.toUpperCase()}</span>
                      <span style={{ color: ok ? 'var(--sb-mint)' : 'var(--sb-fg)' }}>{lastH}</span>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </aside>
      </div>

      {/* BOTTOM PLAYBACK TIMELINE */}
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
          <button type="button" className="hd-btn" onClick={() => stepTurn(-1)} title="Previous Turn">
            <ChevronLeft size={14} />
          </button>
          <button type="button" className="hd-btn" onClick={() => stepTurn(1)} title="Next Turn">
            <ChevronRight size={14} />
          </button>
          <button
            type="button"
            className="hd-btn"
            onClick={() => {
              setIsPlaying(false);
              seekTime(0);
            }}
            title="Reset to Turn 0"
          >
            <RotateCcw size={13} />
          </button>
        </div>

        <div className="timeline-scrub-wrap">
          <div className="timeline-meta-row">
            <span className="sb-micro">
              MET T+{simTimeS.toFixed(1)}S / {maxTimeS.toFixed(1)}S · TURN {sample?.turnIndex ?? 0} /{' '}
              {flight ? flight.frames.length - 1 : 0}
            </span>
            <span className="sb-micro">
              TICK {f?.tick ?? 0} · SIMULATED LIVE IN RUST WASM ({flight ? `${flight.simDurationMs.toFixed(0)}ms` : '…'})
            </span>
          </div>
          <input
            type="range"
            className="hd-range"
            aria-label="Replay timeline scrub"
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

        <div className="hd-seg" role="group" aria-label="Playback speed">
          {SPEED_OPTIONS.map((sp) => (
            <button key={sp} type="button" aria-pressed={speed === sp} onClick={() => setSpeed(sp)}>
              {sp}×
            </button>
          ))}
        </div>
      </footer>
    </div>
  );
};

const FlightManifestList: React.FC<{
  filtered: Test180FlightMeta[];
  selectedId: string | null;
  onSelect: (id: string) => void;
}> = React.memo(({ filtered, selectedId, onSelect }) => (
  <div className="flight-list" role="listbox" aria-label="Filtered test-180 flights">
    {filtered.slice(0, 300).map((item) => {
      const active = selectedId === item.id;
      return (
        <button
          key={item.id}
          type="button"
          role="option"
          aria-selected={active}
          className={`flight-row ${active ? 'flight-row--active' : ''}`}
          onClick={() => onSelect(item.id)}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: 6, minWidth: 0 }}>
            <span className="sb-mono" style={{ fontSize: 12, fontWeight: 600 }}>
              T{item.tier}·{item.seed}
            </span>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
              {item.model === 'dagger_r2_100'
                ? `R2 D${item.draw}`
                : item.model === 'base_qwen3_4b'
                  ? 'BASE'
                  : item.model.toUpperCase()}
            </span>
          </div>
          <span className={`hd-tag ${item.strict ? 'hd-tag--mint' : 'hd-tag--alert'}`}>
            {item.strict
              ? 'DOCK'
              : item.outcome
                  .replace('contact_out_of_limits', 'LIMIT')
                  .replace('corridor_breach', 'CORRIDOR')
                  .replace('fuel_exhausted', 'FUEL')
                  .replace('hull_collision', 'HULL')
                  .toUpperCase()}
          </span>
          <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
            {item.turns}T · {(item.impulse / 1000).toFixed(0)}k N·s
          </span>
          <span
            className="sb-micro"
            style={{ textAlign: 'right', color: item.holds === 3 ? 'var(--sb-mint)' : 'var(--sb-fg-3)' }}
          >
            H {item.holds}/3
          </span>
        </button>
      );
    })}
    {filtered.length > 300 && (
      <div className="sb-micro" style={{ padding: '10px 12px', color: 'var(--sb-fg-3)' }}>
        Showing 300 of {filtered.length}. Filter by Tier, Draw, or Seed to narrow.
      </div>
    )}
  </div>
));
