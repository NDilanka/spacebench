import React, { useEffect, useRef, useState } from 'react';
import { AlertOctagon, ChevronDown, ChevronRight, Terminal } from 'lucide-react';
import type { InterpolatedSample, SimulatedFlight } from '../types/replay';

interface ActionFeedProps {
  flight: SimulatedFlight | null;
  sample: InterpolatedSample | null;
  onJumpToTurn: (turnIndex: number) => void;
}

export const ActionFeed: React.FC<ActionFeedProps> = ({ flight, sample, onJumpToTurn }) => {
  const [showRawDisplay, setShowRawDisplay] = useState(true);
  const activeRowRef = useRef<HTMLButtonElement | null>(null);

  const curTurn = sample?.turnIndex ?? 0;

  useEffect(() => {
    activeRowRef.current?.scrollIntoView({ block: 'nearest' });
  }, [curTurn]);

  if (!flight || !sample) {
    return (
      <aside className="panel panel--right">
        <div className="panel-section">
          <div className="sb-label" style={{ color: 'var(--sb-fg-2)' }}>
            ACTION &amp; MODEL FEED
          </div>
        </div>
      </aside>
    );
  }

  const f = sample.frame;
  const turnEvent = flight.replay.turn_events?.[String(curTurn)];
  const isFire = f.actionText?.startsWith('fire') ?? false;
  const activeJets = f.on_ticks
    .map((ticks, jet) => ({ jet, ticks }))
    .filter((x) => x.ticks > 0);
  const totalInvalid = flight.replay.summary?.invalid_actions ?? 0;

  return (
    <aside className="panel panel--right">
      {/* Current Turn Action */}
      <div className="panel-section">
        <div className="panel-header">
          <span className="sb-micro" style={{ display: 'inline-flex', alignItems: 'center', gap: 5 }}>
            <Terminal size={11} />
            TURN {curTurn} / {flight.frames.length - 1} ACTION
          </span>
          <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
            Δ{f.elapsed_turn_ticks} TICKS ({(f.elapsed_turn_ticks * flight.brief.dt_s).toFixed(2)}s)
          </span>
        </div>

        <div className={`action-box ${isFire ? 'action-box--fire' : ''}`}>
          {f.actionText ? (
            <span style={{ color: isFire ? 'var(--sb-orange-300)' : 'var(--sb-fg)' }}>
              {f.actionText}
            </span>
          ) : (
            <span style={{ color: 'var(--sb-fg-3)' }}>[INITIAL STATE · TICK 0]</span>
          )}
        </div>

        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 5, marginTop: 7 }}>
          <span className="sb-chip" style={{ height: 19, fontSize: 9 }}>
            INT: {f.interrupt.replace(/_/g, ' ')}
          </span>
          {activeJets.length > 0 && (
            <span className="sb-chip sb-chip--orange" style={{ height: 19, fontSize: 9 }}>
              {activeJets.length} JET{activeJets.length > 1 ? 'S' : ''} FIRED
            </span>
          )}
          {totalInvalid > 0 && (
            <span className="sb-chip sb-chip--alert" style={{ height: 19, fontSize: 9 }}>
              {totalInvalid} INVALID IN EP
            </span>
          )}
        </div>

        {/* Rejected/Invalid LLM completions right before this turn */}
        {turnEvent?.rejected_before && turnEvent.rejected_before.length > 0 && (
          <div style={{ marginTop: 9, display: 'flex', flexDirection: 'column', gap: 5 }}>
            <div className="sb-micro" style={{ color: 'var(--sb-alert)', display: 'flex', alignItems: 'center', gap: 4 }}>
              <AlertOctagon size={11} />
              REJECTED MODEL ATTEMPTS ({turnEvent.rejected_before.length})
            </div>
            {turnEvent.rejected_before.map((rej, idx) => (
              <div key={idx} className="action-box action-box--error" style={{ fontSize: 10.5 }}>
                <div style={{ color: 'var(--sb-fg)' }}>&ldquo;{rej.raw_text}&rdquo;</div>
                <div style={{ color: 'var(--sb-alert)', marginTop: 3, fontSize: 9.5 }}>
                  {rej.error ?? rej.status}
                </div>
              </div>
            ))}
          </div>
        )}
      </div>

      {/* Quantized Prompt Telemetry (Exact LLM Observation) */}
      <div className="panel-section">
        <button
          type="button"
          onClick={() => setShowRawDisplay((v) => !v)}
          style={{
            width: '100%',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            background: 'none',
            border: 0,
            padding: 0,
            color: 'var(--sb-fg-2)',
            cursor: 'pointer',
            marginBottom: showRawDisplay ? 7 : 0,
          }}
        >
          <span className="sb-micro" style={{ display: 'inline-flex', alignItems: 'center', gap: 4 }}>
            {showRawDisplay ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
            PROMPT TELEMETRY (PILOT DISPLAY)
          </span>
          <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
            TICK {f.tick}
          </span>
        </button>
        {showRawDisplay && <pre className="display-pre">{f.displayText}</pre>}
      </div>

      {/* Scrollable Turn-by-Turn Action Log */}
      <div className="panel-section" style={{ flex: 1, display: 'flex', flexDirection: 'column', minHeight: 160 }}>
        <div className="panel-header">
          <span className="sb-micro">TURN LOG ({flight.frames.length - 1} TURNS)</span>
          <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>CLICK TO JUMP</span>
        </div>
        <div className="turn-list" style={{ flex: 1, maxHeight: 'none' }}>
          {flight.frames.map((frame, idx) => {
            const isActive = idx === curTurn;
            const hasFire = frame.actionText?.startsWith('fire') ?? false;
            const hasRej = Boolean(flight.replay.turn_events?.[String(idx)]?.rejected_before?.length);
            return (
              <button
                key={idx}
                ref={isActive ? activeRowRef : null}
                type="button"
                className={`turn-item ${isActive ? 'turn-item--active' : ''}`}
                onClick={() => onJumpToTurn(idx)}
              >
                <span style={{ color: isActive ? 'var(--sb-accent-text)' : 'var(--sb-fg-3)' }}>
                  #{idx}
                </span>
                <span style={{ color: 'var(--sb-fg-2)' }}>
                  {frame.ring.range_m.toFixed(1)}m
                </span>
                <span
                  style={{
                    overflow: 'hidden',
                    textOverflow: 'ellipsis',
                    whiteSpace: 'nowrap',
                    color: hasRej
                      ? 'var(--sb-alert)'
                      : hasFire
                        ? 'var(--sb-orange-300)'
                        : 'var(--sb-fg-2)',
                  }}
                >
                  {frame.actionText ?? 'reset (t=0)'}
                </span>
              </button>
            );
          })}
        </div>
      </div>

      {/* Live Wasm Canonical Hash Footer */}
      <div className="panel-section" style={{ background: 'var(--sb-bg-sunken)' }}>
        <div className="panel-header" style={{ marginBottom: 4 }}>
          <span className="sb-micro">TURN {curTurn} WASM TRUTH HASH</span>
          <span
            className="sb-micro"
            style={{
              color:
                flight.hashVerified === true
                  ? 'var(--sb-mint)'
                  : flight.hashVerified === false
                    ? 'var(--sb-alert)'
                    : 'var(--sb-accent-text)',
            }}
          >
            {flight.simDurationMs.toFixed(0)}ms RESIM
          </span>
        </div>
        <div className="sb-mono" style={{ fontSize: 10.5, color: 'var(--sb-fg-2)' }}>
          truth={f.hashes.truth} · cmd={f.hashes.command.slice(0, 8)}
        </div>
      </div>
    </aside>
  );
};
