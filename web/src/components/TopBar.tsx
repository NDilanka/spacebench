import React from 'react';
import { Columns2, Eye, ShieldCheck, Square, Upload } from 'lucide-react';
import type { ComparisonPreset, ManifestReplayEntry, SimulatedFlight } from '../types/replay';

interface TopBarProps {
  mode: 'single' | 'compare';
  onModeChange: (mode: 'single' | 'compare') => void;
  presets: ComparisonPreset[];
  activePresetId: string | null;
  onSelectPreset: (preset: ComparisonPreset) => void;
  replays: ManifestReplayEntry[];
  leftReplayId: string;
  rightReplayId: string;
  onSelectLeft: (id: string) => void;
  onSelectRight: (id: string) => void;
  showCorridor: boolean;
  onToggleCorridor: () => void;
  showVectors: boolean;
  onToggleVectors: () => void;
  onOpenLoadModal: () => void;
  onOpenHashModal: () => void;
  primaryFlight: SimulatedFlight | null;
}

export const TopBar: React.FC<TopBarProps> = ({
  mode,
  onModeChange,
  presets,
  activePresetId,
  onSelectPreset,
  replays,
  leftReplayId,
  rightReplayId,
  onSelectLeft,
  onSelectRight,
  showCorridor,
  onToggleCorridor,
  showVectors,
  onToggleVectors,
  onOpenLoadModal,
  onOpenHashModal,
  primaryFlight,
}) => {
  return (
    <header className="topbar">
      <div className="topbar-left">
        <div className="brand-lockup">
          <img src="./brand/spacebench-dock-lockup-on-ink.svg" alt="SpaceBench Dock" />
        </div>
        <div className="brand-divider" />
        <div className="sb-tabs" role="group" aria-label="View Mode">
          <button
            type="button"
            aria-pressed={mode === 'single'}
            onClick={() => onModeChange('single')}
          >
            <Square size={11} />
            Single
          </button>
          <button
            type="button"
            aria-pressed={mode === 'compare'}
            onClick={() => onModeChange('compare')}
          >
            <Columns2 size={11} />
            Compare
          </button>
        </div>
      </div>

      <div className="topbar-center">
        {mode === 'compare' && presets.length > 0 && (
          <select
            className="sb-select"
            aria-label="Comparison Scenario Preset"
            value={activePresetId ?? ''}
            onChange={(e) => {
              const found = presets.find((p) => p.id === e.target.value);
              if (found) onSelectPreset(found);
            }}
            style={{ maxWidth: 220, minWidth: 130 }}
          >
            <option value="" disabled>
              Select Preset...
            </option>
            {presets.map((p) => (
              <option key={p.id} value={p.id}>
                {p.title}
              </option>
            ))}
          </select>
        )}

        {mode === 'single' && (
          <select
            className="sb-select"
            aria-label="Select Flight Replay"
            value={leftReplayId}
            onChange={(e) => onSelectLeft(e.target.value)}
            style={{ maxWidth: 360 }}
          >
            {replays.map((r) => (
              <option key={r.id} value={r.id}>
                T{r.tier} s{r.seed} · {r.label} [{r.summary.strict_success ? 'DOCKED' : r.summary.outcome.toUpperCase()}]
              </option>
            ))}
          </select>
        )}

        {mode === 'compare' && (
          <>
            <select
              className="sb-select"
              aria-label="Left Flight"
              value={leftReplayId}
              onChange={(e) => onSelectLeft(e.target.value)}
              style={{ maxWidth: 165, minWidth: 100 }}
            >
              {replays.map((r) => (
                <option key={r.id} value={r.id}>
                  A: T{r.tier} s{r.seed} · {r.label}
                </option>
              ))}
            </select>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-3)', flexShrink: 0 }}>
              VS
            </span>
            <select
              className="sb-select"
              aria-label="Right Flight"
              value={rightReplayId}
              onChange={(e) => onSelectRight(e.target.value)}
              style={{ maxWidth: 165, minWidth: 100 }}
            >
              {replays.map((r) => (
                <option key={r.id} value={r.id}>
                  B: T{r.tier} s{r.seed} · {r.label}
                </option>
              ))}
            </select>
          </>
        )}
      </div>

      <div className="topbar-right">
        <button
          type="button"
          className="sb-btn"
          onClick={onToggleCorridor}
          title="Toggle Approach Corridor & Keep-Out Sphere"
          style={{
            borderColor: showCorridor ? 'var(--sb-accent-line)' : undefined,
            color: showCorridor ? 'var(--sb-accent-text)' : 'var(--sb-fg-2)',
          }}
        >
          <Eye size={12} />
          Corridor
        </button>
        <button
          type="button"
          className="sb-btn"
          onClick={onToggleVectors}
          title="Toggle Body Axes & Velocity Vector"
          style={{
            borderColor: showVectors ? 'var(--sb-mint-line)' : undefined,
            color: showVectors ? 'var(--sb-mint)' : 'var(--sb-fg-2)',
          }}
        >
          Axes
        </button>

        {primaryFlight && (
          <button
            type="button"
            className={`sb-chip ${
              primaryFlight.hashVerified === true
                ? 'sb-chip--mint'
                : primaryFlight.hashVerified === false
                  ? 'sb-chip--alert'
                  : 'sb-chip--violet'
            }`}
            onClick={onOpenHashModal}
            style={{ cursor: 'pointer', height: 30, padding: '0 10px' }}
            title="Inspect Deterministic Wasm State Hashes"
          >
            <ShieldCheck size={12} />
            {primaryFlight.hashVerified === true
              ? 'WASM VERIFIED'
              : primaryFlight.hashVerified === false
                ? 'HASH MISMATCH'
                : 'WASM LIVE'}
          </button>
        )}

        <button type="button" className="sb-btn sb-btn--cmd" onClick={onOpenLoadModal}>
          <Upload size={12} />
          Load JSON
        </button>
      </div>
    </header>
  );
};
