import React, { useMemo } from 'react';
import { Pause, Play, RotateCcw, SkipBack, SkipForward } from 'lucide-react';
import type { CompareSyncMode, SimulatedFlight } from '../types/replay';

interface TimelineDockProps {
  mode: 'single' | 'compare';
  syncMode: CompareSyncMode;
  onSyncModeChange: (m: CompareSyncMode) => void;
  primaryFlight: SimulatedFlight | null;
  secondaryFlight: SimulatedFlight | null;
  simTimeS: number;
  maxTimeS: number;
  turnIndex: number;
  maxTurns: number;
  isPlaying: boolean;
  speed: number;
  onTogglePlay: () => void;
  onReset: () => void;
  onStepTurn: (delta: number) => void;
  onScrubTime: (timeS: number) => void;
  onScrubTurn: (turn: number) => void;
  onSpeedChange: (speed: number) => void;
}

const SPEEDS = [0.5, 1, 2, 4, 8, 16];

function formatMet(sec: number): string {
  const s = Math.max(0, sec);
  const mins = Math.floor(s / 60);
  const rem = s - mins * 60;
  return `${String(mins).padStart(2, '0')}:${rem.toFixed(2).padStart(5, '0')}`;
}

export const TimelineDock: React.FC<TimelineDockProps> = ({
  mode,
  syncMode,
  onSyncModeChange,
  primaryFlight,
  simTimeS,
  maxTimeS,
  turnIndex,
  maxTurns,
  isPlaying,
  speed,
  onTogglePlay,
  onReset,
  onStepTurn,
  onScrubTime,
  onScrubTurn,
  onSpeedChange,
}) => {
  const useTurnAxis = mode === 'compare' && syncMode === 'turn';

  const eventMarkers = useMemo(() => {
    if (!primaryFlight || primaryFlight.frames.length <= 1) return [];
    const dt = primaryFlight.brief.dt_s;
    const denom = useTurnAxis ? Math.max(1, maxTurns) : Math.max(0.001, maxTimeS);
    const markers: Array<{ pct: number; color: string; height: number }> = [];
    for (let i = 1; i < primaryFlight.frames.length; i++) {
      const f = primaryFlight.frames[i];
      const pos = useTurnAxis ? i / denom : (f.tick * dt) / denom;
      const pct = Math.min(100, Math.max(0, pos * 100));
      if (f.interrupt.startsWith('hold_acquired')) {
        markers.push({ pct, color: '#05DA96', height: 14 });
      } else if (f.interrupt.startsWith('failed_')) {
        markers.push({ pct, color: '#FF5A45', height: 16 });
      } else if (f.interrupt === 'docked') {
        markers.push({ pct, color: '#05DA96', height: 16 });
      } else if (f.on_ticks.some((t) => t > 0)) {
        markers.push({ pct, color: 'rgba(255, 122, 51, 0.55)', height: 7 });
      }
    }
    return markers;
  }, [primaryFlight, useTurnAxis, maxTurns, maxTimeS]);

  const dt = primaryFlight?.brief.dt_s ?? 0.005;
  const tickNow = Math.round(simTimeS / dt);

  return (
    <footer className="timeline-dock">
      <div className="timeline-controls">
        <button
          type="button"
          className="sb-btn"
          onClick={onReset}
          title="Reset to T=0 (R)"
          aria-label="Reset"
        >
          <RotateCcw size={13} />
        </button>
        <button
          type="button"
          className="sb-btn"
          onClick={() => onStepTurn(-1)}
          title="Step Back 1 Turn (Left Arrow)"
          aria-label="Previous Turn"
        >
          <SkipBack size={13} />
        </button>
        <button
          type="button"
          className="sb-btn sb-btn--accent"
          onClick={onTogglePlay}
          title="Play / Pause (Space)"
          style={{ width: 78 }}
        >
          {isPlaying ? <Pause size={13} /> : <Play size={13} />}
          {isPlaying ? 'Pause' : 'Play'}
        </button>
        <button
          type="button"
          className="sb-btn"
          onClick={() => onStepTurn(1)}
          title="Step Forward 1 Turn (Right Arrow)"
          aria-label="Next Turn"
        >
          <SkipForward size={13} />
        </button>
      </div>

      <div className="timeline-track-wrap">
        <div className="timeline-meta">
          <div style={{ display: 'flex', alignItems: 'center', gap: 14 }}>
            <span>
              MET{' '}
              <strong className="sb-matrix" style={{ fontSize: 16, color: 'var(--sb-fg)' }}>
                {formatMet(simTimeS)}
              </strong>{' '}
              / {formatMet(maxTimeS)}
            </span>
            <span>
              TURN <strong style={{ color: 'var(--sb-fg)' }}>{turnIndex}</strong> / {maxTurns}
            </span>
            <span>TICK {tickNow.toLocaleString()}</span>
          </div>

          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <span style={{ display: 'inline-flex', alignItems: 'center', gap: 4 }}>
              <i style={{ width: 6, height: 6, background: '#FF7A33', display: 'inline-block' }} />
              BURN
            </span>
            <span style={{ display: 'inline-flex', alignItems: 'center', gap: 4 }}>
              <i style={{ width: 6, height: 6, background: '#05DA96', display: 'inline-block' }} />
              HOLD/DOCK
            </span>
            {mode === 'compare' && (
              <div className="sb-tabs" role="group" aria-label="Comparison Sync Mode">
                <button
                  type="button"
                  aria-pressed={syncMode === 'time'}
                  onClick={() => onSyncModeChange('time')}
                >
                  Sync Time
                </button>
                <button
                  type="button"
                  aria-pressed={syncMode === 'turn'}
                  onClick={() => onSyncModeChange('turn')}
                >
                  Sync Turn
                </button>
              </div>
            )}
          </div>
        </div>

        <div className="scrubber-outer">
          <div className="scrubber-ticks">
            {eventMarkers.map((m, idx) => (
              <span
                key={idx}
                style={{
                  position: 'absolute',
                  left: `${m.pct}%`,
                  bottom: 2,
                  width: m.height > 10 ? 2 : 1,
                  height: m.height,
                  background: m.color,
                  transform: 'translateX(-50%)',
                }}
              />
            ))}
          </div>
          <input
            type="range"
            className="scrubber-range"
            aria-label="Mission Timeline Scrubber"
            min={0}
            max={useTurnAxis ? Math.max(1, maxTurns) : Math.max(0.01, maxTimeS)}
            step={useTurnAxis ? 1 : 0.05}
            value={useTurnAxis ? turnIndex : simTimeS}
            onChange={(e) => {
              const val = Number(e.target.value);
              if (useTurnAxis) onScrubTurn(val);
              else onScrubTime(val);
            }}
          />
        </div>
      </div>

      <div className="sb-tabs" role="group" aria-label="Playback Speed">
        {SPEEDS.map((s) => (
          <button
            key={s}
            type="button"
            aria-pressed={speed === s}
            onClick={() => onSpeedChange(s)}
            style={{ padding: '0 7px' }}
          >
            {s}×
          </button>
        ))}
      </div>
    </footer>
  );
};
