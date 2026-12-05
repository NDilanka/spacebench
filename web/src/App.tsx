import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { TopBar } from './components/TopBar';
import { TelemetryHud } from './components/TelemetryHud';
import { ActionFeed } from './components/ActionFeed';
import { TimelineDock } from './components/TimelineDock';
import { ComparisonStrip } from './components/ComparisonStrip';
import { HashModal, LoadModal } from './components/LoadModal';
import { DockViewport, type OrbitSyncState } from './scene/DockViewport';
import type { OrbitalPhaseMode } from './scene/orbitalLighting';
import { useWasmSimulation } from './sim/useWasmSimulation';
import { sampleFlightAtTime, sampleFlightAtTurn } from './sim/interpolate';
import { parseUploadedReplayText } from './sim/replayLoader';
import type {
  CameraOpticsMode,
  CameraPreset,
  CompareSyncMode,
  ComparisonPreset,
  ManifestFile,
  ManifestReplayEntry,
  ReplayFileV1,
} from './types/replay';

const DEFAULT_REPLAY_MAP = new Map<string, ReplayFileV1>();

export const App: React.FC = () => {
  const [mode, setMode] = useState<'single' | 'compare'>('compare');
  const [syncMode, setSyncMode] = useState<CompareSyncMode>('time');
  const [cameraPreset, setCameraPreset] = useState<CameraPreset>('chase');
  const [orbitalPhase, setOrbitalPhase] = useState<OrbitalPhaseMode>('auto');
  const [cameraOpticsMode, setCameraOpticsMode] = useState<CameraOpticsMode>('clean');
  const [showBroadcastHud, setShowBroadcastHud] = useState<boolean>(false);
  const [betaDeg] = useState<number>(28);
  const [showCorridor, setShowCorridor] = useState(true);
  const [showVectors, setShowVectors] = useState(false);

  const [presets, setPresets] = useState<ComparisonPreset[]>([]);
  const [activePresetId, setActivePresetId] = useState<string | null>(null);
  const [replayIndex, setReplayIndex] = useState<ManifestReplayEntry[]>([]);
  const [customReplays, setCustomReplays] = useState<Map<string, ReplayFileV1>>(
    () => new Map(DEFAULT_REPLAY_MAP),
  );

  const [leftId, setLeftId] = useState<string>('');
  const [rightId, setRightId] = useState<string>('');
  const [leftReplay, setLeftReplay] = useState<ReplayFileV1 | null>(null);
  const [rightReplay, setRightReplay] = useState<ReplayFileV1 | null>(null);

  const [isPlaying, setIsPlaying] = useState(false);
  const [speed, setSpeed] = useState<number>(4);
  const [simTimeS, setSimTimeS] = useState<number>(0);
  const [syncTurnIndex, setSyncTurnIndex] = useState<number>(0);
  const [orbitSync, setOrbitSync] = useState<OrbitSyncState | null>(null);

  const [loadModalOpen, setLoadModalOpen] = useState(false);
  const [hashModalOpen, setHashModalOpen] = useState(false);
  const [draggingFile, setDraggingFile] = useState(false);
  const [manifestError, setManifestError] = useState<string | null>(null);

  // Load curated manifest.json on startup
  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const res = await fetch('./replays/manifest.json');
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        const data = (await res.json()) as ManifestFile;
        if (cancelled) return;
        setPresets(data.presets ?? []);
        setReplayIndex(data.replays ?? []);
        if (data.presets && data.presets.length > 0) {
          const first = data.presets[0];
          setActivePresetId(first.id);
          setLeftId(first.leftId);
          setRightId(first.rightId);
        } else if (data.replays && data.replays.length > 0) {
          setLeftId(data.replays[0].id);
          setRightId(data.replays[Math.min(1, data.replays.length - 1)].id);
        }
      } catch (e) {
        if (!cancelled) {
          setManifestError(e instanceof Error ? e.message : String(e));
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  // Resolve ReplayFileV1 from bundled files or imported custom map
  const resolveReplayById = useCallback(
    async (id: string): Promise<ReplayFileV1 | null> => {
      if (!id) return null;
      const custom = customReplays.get(id);
      if (custom) return custom;
      const entry = replayIndex.find((r) => r.id === id);
      if (!entry) return null;
      const resp = await fetch(`./${entry.file}`);
      if (!resp.ok) throw new Error(`Failed to fetch ${entry.file}`);
      return (await resp.json()) as ReplayFileV1;
    },
    [customReplays, replayIndex],
  );

  useEffect(() => {
    let cancelled = false;
    resolveReplayById(leftId)
      .then((r) => {
        if (!cancelled) {
          setLeftReplay(r);
          setSimTimeS(0);
          setSyncTurnIndex(0);
          setIsPlaying(false);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [leftId, resolveReplayById]);

  useEffect(() => {
    if (mode !== 'compare') return;
    let cancelled = false;
    resolveReplayById(rightId)
      .then((r) => {
        if (!cancelled) {
          setRightReplay(r);
          setSimTimeS(0);
          setSyncTurnIndex(0);
          setIsPlaying(false);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [rightId, mode, resolveReplayById]);

  // Run deterministic Wasm re-simulations in Web Workers
  const leftSim = useWasmSimulation(leftReplay);
  const rightSim = useWasmSimulation(mode === 'compare' ? rightReplay : null);

  const leftFlight = leftSim.flight;
  const rightFlight = mode === 'compare' ? rightSim.flight : null;

  const maxTimeS = useMemo(() => {
    const tA = leftFlight?.maxSimTimeS ?? 0;
    const tB = rightFlight?.maxSimTimeS ?? 0;
    return mode === 'compare' ? Math.max(tA, tB, 0.01) : Math.max(tA, 0.01);
  }, [leftFlight, rightFlight, mode]);

  const maxTurns = useMemo(() => {
    const nA = leftFlight ? leftFlight.frames.length - 1 : 0;
    const nB = rightFlight ? rightFlight.frames.length - 1 : 0;
    return mode === 'compare' ? Math.max(nA, nB) : nA;
  }, [leftFlight, rightFlight, mode]);

  // Playback animation loop
  const lastRafRef = useRef<number | null>(null);
  useEffect(() => {
    if (!isPlaying) {
      lastRafRef.current = null;
      return;
    }
    let id = 0;
    const step = (now: number) => {
      if (lastRafRef.current !== null) {
        const dtWall = Math.min(0.1, (now - lastRafRef.current) / 1000);
        if (mode === 'compare' && syncMode === 'turn') {
          setSyncTurnIndex((prev) => {
            const next = prev + dtWall * speed * 3.5;
            if (next >= maxTurns) {
              setIsPlaying(false);
              return maxTurns;
            }
            return next;
          });
        } else {
          setSimTimeS((prev) => {
            // Scale base sim time advance slightly so 450s approaches feel responsive at 1x-16x
            const next = prev + dtWall * speed * 4.0;
            if (next >= maxTimeS) {
              setIsPlaying(false);
              return maxTimeS;
            }
            return next;
          });
        }
      }
      lastRafRef.current = now;
      id = requestAnimationFrame(step);
    };
    id = requestAnimationFrame(step);
    return () => cancelAnimationFrame(id);
  }, [isPlaying, speed, maxTimeS, maxTurns, mode, syncMode]);

  const leftSample = useMemo(() => {
    if (!leftFlight) return null;
    if (mode === 'compare' && syncMode === 'turn') {
      return sampleFlightAtTurn(leftFlight, Math.floor(syncTurnIndex));
    }
    return sampleFlightAtTime(leftFlight, simTimeS, isPlaying, speed);
  }, [leftFlight, mode, syncMode, syncTurnIndex, simTimeS, isPlaying, speed]);

  const rightSample = useMemo(() => {
    if (!rightFlight) return null;
    if (mode === 'compare' && syncMode === 'turn') {
      return sampleFlightAtTurn(rightFlight, Math.floor(syncTurnIndex));
    }
    return sampleFlightAtTime(rightFlight, simTimeS, isPlaying, speed);
  }, [rightFlight, mode, syncMode, syncTurnIndex, simTimeS, isPlaying, speed]);

  const activeTurnIndex =
    mode === 'compare' && syncMode === 'turn'
      ? Math.floor(syncTurnIndex)
      : (leftSample?.turnIndex ?? 0);

  const handleJumpToTurn = useCallback(
    (turnIdx: number) => {
      setIsPlaying(false);
      const clamped = Math.max(0, Math.min(maxTurns, turnIdx));
      setSyncTurnIndex(clamped);
      if (leftFlight && leftFlight.frames[clamped]) {
        setSimTimeS(leftFlight.frames[clamped].tick * leftFlight.brief.dt_s);
      }
    },
    [leftFlight, maxTurns],
  );

  const handleStepTurn = useCallback(
    (delta: number) => {
      handleJumpToTurn(activeTurnIndex + delta);
    },
    [activeTurnIndex, handleJumpToTurn],
  );

  const handleReset = useCallback(() => {
    setIsPlaying(false);
    setSimTimeS(0);
    setSyncTurnIndex(0);
  }, []);

  // Keyboard shortcuts: Space (play/pause), Left/Right (step turn), R (reset)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement) return;
      if (e.code === 'Space') {
        e.preventDefault();
        setIsPlaying((p) => !p);
      } else if (e.code === 'ArrowRight') {
        e.preventDefault();
        handleStepTurn(1);
      } else if (e.code === 'ArrowLeft') {
        e.preventDefault();
        handleStepTurn(-1);
      } else if (e.key === 'r' || e.key === 'R') {
        handleReset();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [handleStepTurn, handleReset]);

  const handleImportReplays = useCallback((replays: ReplayFileV1[], slot: 'left' | 'right') => {
    if (replays.length === 0) return;
    setCustomReplays((prev) => {
      const next = new Map(prev);
      for (const r of replays) next.set(r.id, r);
      return next;
    });
    setReplayIndex((prev) => {
      const existingIds = new Set(prev.map((x) => x.id));
      const added: ManifestReplayEntry[] = [];
      for (const r of replays) {
        if (existingIds.has(r.id)) continue;
        added.push({
          id: r.id,
          file: '',
          label: r.label,
          model: r.model,
          pilot_kind: r.pilot_kind,
          tier: r.tier,
          tier_name: r.tier_name ?? `Tier ${r.tier}`,
          seed: r.seed,
          encoding: r.encoding,
          summary: r.summary ?? {
            outcome: 'in_flight',
            outcome_code: 0,
            strict_success: false,
            turns_taken: r.actions.length,
            elapsed_ticks: 0,
            total_impulse_n_s: 0,
            holds_completed: [false, false, false],
            safety_violations: 0,
          },
        });
      }
      return [...added, ...prev];
    });
    const first = replays[0];
    setActivePresetId(null);
    if (slot === 'left') setLeftId(first.id);
    else {
      setRightId(first.id);
      setMode('compare');
    }
  }, []);

  const handleSelectPreset = useCallback((p: ComparisonPreset) => {
    setActivePresetId(p.id);
    setLeftId(p.leftId);
    setRightId(p.rightId);
    setMode('compare');
  }, []);

  // Global drag-and-drop support
  const handleGlobalDrop = async (e: React.DragEvent) => {
    e.preventDefault();
    setDraggingFile(false);
    const file = e.dataTransfer.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      const parsed = parseUploadedReplayText(text, file.name);
      if (parsed.length === 1) {
        handleImportReplays(parsed, 'left');
      } else {
        setLoadModalOpen(true);
      }
    } catch {
      setLoadModalOpen(true);
    }
  };

  return (
    <div
      className="app-shell"
      onDragOver={(e) => {
        e.preventDefault();
        if (!draggingFile) setDraggingFile(true);
      }}
      onDragLeave={(e) => {
        if (e.currentTarget === e.target) setDraggingFile(false);
      }}
      onDrop={(e) => void handleGlobalDrop(e)}
    >
      <TopBar
        mode={mode}
        onModeChange={setMode}
        presets={presets}
        activePresetId={activePresetId}
        onSelectPreset={handleSelectPreset}
        replays={replayIndex}
        leftReplayId={leftId}
        rightReplayId={rightId}
        onSelectLeft={(id) => {
          setActivePresetId(null);
          setLeftId(id);
        }}
        onSelectRight={(id) => {
          setActivePresetId(null);
          setRightId(id);
        }}
        orbitalPhase={orbitalPhase}
        onOrbitalPhaseChange={setOrbitalPhase}
        cameraOpticsMode={cameraOpticsMode}
        onCameraOpticsModeChange={(m) => {
          setCameraOpticsMode(m);
          if (m === 'optical_boresight') setCameraPreset('boresight');
        }}
        showBroadcastHud={showBroadcastHud}
        onToggleBroadcastHud={() => setShowBroadcastHud((v) => !v)}
        showCorridor={showCorridor}
        onToggleCorridor={() => setShowCorridor((v) => !v)}
        showVectors={showVectors}
        onToggleVectors={() => setShowVectors((v) => !v)}
        onOpenLoadModal={() => setLoadModalOpen(true)}
        onOpenHashModal={() => setHashModalOpen(true)}
        primaryFlight={leftFlight}
      />

      {mode === 'compare' ? (
        <ComparisonStrip
          leftFlight={leftFlight}
          rightFlight={rightFlight}
          leftSample={leftSample}
          rightSample={rightSample}
        />
      ) : (
        <div style={{ height: 0 }} />
      )}

      {manifestError ? (
        <div style={{ padding: 32, color: 'var(--sb-alert)' }} className="sb-mono">
          Failed to load bundled replay manifest: {manifestError}
        </div>
      ) : mode === 'single' ? (
        <main className="workspace">
          <TelemetryHud flight={leftFlight} sample={leftSample} />
          <DockViewport
            viewportId="single"
            flight={leftFlight}
            sample={leftSample}
            cameraPreset={cameraPreset}
            orbitalPhase={orbitalPhase}
            cameraOpticsMode={cameraOpticsMode}
            showBroadcastHud={showBroadcastHud}
            betaDeg={betaDeg}
            showVectors={showVectors}
            showCorridor={showCorridor}
            isPlaying={isPlaying}
            label={leftReplay?.label}
            onCameraPresetChange={setCameraPreset}
            loading={leftSim.loading}
            progress={leftSim.progress}
            error={leftSim.error}
          />
          <ActionFeed flight={leftFlight} sample={leftSample} onJumpToTurn={handleJumpToTurn} />
        </main>
      ) : (
        <main className="workspace workspace--compare">
          <div className="compare-grid">
            {/* Flight A (Left) */}
            <div className="compare-pane">
              <DockViewport
                viewportId="compare-left"
                flight={leftFlight}
                sample={leftSample}
                cameraPreset={cameraPreset}
                showVectors={showVectors}
                showCorridor={showCorridor}
                isPlaying={isPlaying}
                label={leftReplay ? `A · ${leftReplay.label}` : 'Flight A'}
                compact
                orbitSync={orbitSync}
                onOrbitChange={setOrbitSync}
                loading={leftSim.loading}
                progress={leftSim.progress}
                error={leftSim.error}
              />
              <CompareMiniHud flight={leftFlight} sample={leftSample} />
            </div>

            {/* Flight B (Right) */}
            <div className="compare-pane">
              <DockViewport
                viewportId="compare-right"
                flight={rightFlight}
                sample={rightSample}
                cameraPreset={cameraPreset}
                showVectors={showVectors}
                showCorridor={showCorridor}
                isPlaying={isPlaying}
                label={rightReplay ? `B · ${rightReplay.label}` : 'Flight B'}
                compact
                orbitSync={orbitSync}
                onOrbitChange={setOrbitSync}
                onCameraPresetChange={setCameraPreset}
                loading={rightSim.loading}
                progress={rightSim.progress}
                error={rightSim.error}
              />
              <CompareMiniHud flight={rightFlight} sample={rightSample} />
            </div>
          </div>
        </main>
      )}

      <TimelineDock
        mode={mode}
        syncMode={syncMode}
        onSyncModeChange={setSyncMode}
        primaryFlight={leftFlight}
        secondaryFlight={rightFlight}
        simTimeS={mode === 'compare' && syncMode === 'turn' ? (leftSample?.simTimeS ?? 0) : simTimeS}
        maxTimeS={maxTimeS}
        turnIndex={activeTurnIndex}
        maxTurns={maxTurns}
        isPlaying={isPlaying}
        speed={speed}
        onTogglePlay={() => setIsPlaying((p) => !p)}
        onReset={handleReset}
        onStepTurn={handleStepTurn}
        onScrubTime={(t) => {
          setIsPlaying(false);
          setSimTimeS(t);
        }}
        onScrubTurn={(turn) => {
          setIsPlaying(false);
          setSyncTurnIndex(turn);
        }}
        onSpeedChange={setSpeed}
      />

      <LoadModal
        open={loadModalOpen}
        onClose={() => setLoadModalOpen(false)}
        onImportReplays={handleImportReplays}
      />
      <HashModal
        open={hashModalOpen}
        onClose={() => setHashModalOpen(false)}
        flight={leftFlight}
      />

      {draggingFile && (
        <div
          className="modal-backdrop"
          style={{ pointerEvents: 'none', border: '3px dashed var(--sb-accent)' }}
        >
          <div className="sb-label" style={{ fontSize: 16, color: 'var(--sb-accent-text)' }}>
            DROP SPACEBENCH REPLAY JSON / HALO JSONL TO RE-SIMULATE IN WASM
          </div>
        </div>
      )}
    </div>
  );
};

const CompareMiniHud: React.FC<{
  flight: ReturnType<typeof useWasmSimulation>['flight'];
  sample: ReturnType<typeof sampleFlightAtTime> | null;
}> = ({ flight, sample }) => {
  const f = sample?.frame;
  const latNorm = f ? Math.hypot(f.ring.lateral_m[0], f.ring.lateral_m[1]) : 0;
  return (
    <div className="compare-hud-bar">
      <div className="compare-hud-cell">
        <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>RANGE / CLOSING</span>
        <span className="sb-mono" style={{ fontSize: 12, color: 'var(--sb-fg)' }}>
          {f ? `${f.ring.range_m.toFixed(1)}m · ${f.ring.closing_m_s >= 0 ? '+' : ''}${f.ring.closing_m_s.toFixed(3)} m/s` : '—'}
        </span>
      </div>
      <div className="compare-hud-cell">
        <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>LATERAL / MARGIN</span>
        <span className="sb-mono" style={{ fontSize: 12, color: f && f.display.corridor_margin_m < 2 ? 'var(--sb-alert)' : 'var(--sb-fg)' }}>
          {f ? `${latNorm.toFixed(2)}m · ${f.display.corridor_margin_m.toFixed(1)}m` : '—'}
        </span>
      </div>
      <div className="compare-hud-cell">
        <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>ATT R/P/Y</span>
        <span className="sb-mono" style={{ fontSize: 11.5, color: 'var(--sb-fg)' }}>
          {f ? `${f.ring.roll_deg.toFixed(1)}° / ${f.ring.pitch_deg.toFixed(1)}° / ${f.ring.yaw_deg.toFixed(1)}°` : '—'}
        </span>
      </div>
      <div className="compare-hud-cell">
        <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>ACTION (TURN {sample?.turnIndex ?? 0})</span>
        <span
          className="sb-mono"
          style={{
            fontSize: 11,
            color: f?.actionText?.startsWith('fire') ? 'var(--sb-orange-300)' : 'var(--sb-fg-2)',
            overflow: 'hidden',
            textOverflow: 'ellipsis',
            whiteSpace: 'nowrap',
          }}
          title={f?.actionText ?? ''}
        >
          {f?.actionText ?? 'initial'}
        </span>
      </div>
      <div className="compare-hud-cell">
        <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>HOLDS / IMPULSE</span>
        <span className="sb-mono" style={{ fontSize: 11.5, color: 'var(--sb-fg)' }}>
          {f
            ? `[${f.holds_completed.map((h) => (h ? '●' : '○')).join('')}] · ${Math.round(f.fuel.total_n_s).toLocaleString()} N·s`
            : '—'}
        </span>
        {flight && (
          <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
            {f?.interrupt.replace(/_/g, ' ')}
          </span>
        )}
      </div>
    </div>
  );
};
