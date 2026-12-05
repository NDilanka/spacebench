import React, { useRef, useState } from 'react';
import { CheckCircle2, FileJson, ShieldCheck, Upload, X, XCircle } from 'lucide-react';
import { parseUploadedReplayText } from '../sim/replayLoader';
import type { ReplayFileV1, SimulatedFlight } from '../types/replay';

interface LoadModalProps {
  open: boolean;
  onClose: () => void;
  onImportReplays: (replays: ReplayFileV1[], slot: 'left' | 'right') => void;
}

export const LoadModal: React.FC<LoadModalProps> = ({ open, onClose, onImportReplays }) => {
  const inputRef = useRef<HTMLInputElement | null>(null);
  const [slot, setSlot] = useState<'left' | 'right'>('left');
  const [error, setError] = useState<string | null>(null);
  const [parsedList, setParsedList] = useState<ReplayFileV1[] | null>(null);

  if (!open) return null;

  const handleFile = async (file: File) => {
    setError(null);
    try {
      const text = await file.text();
      const replays = parseUploadedReplayText(text, file.name);
      if (replays.length === 1) {
        onImportReplays(replays, slot);
        setParsedList(null);
        onClose();
      } else {
        setParsedList(replays);
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card" onClick={(e) => e.stopPropagation()}>
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <FileJson size={16} color="#AC95FF" />
            <span className="sb-label">LOAD TRAJECTORY JSON / JSONL</span>
          </div>
          <button type="button" className="sb-btn" onClick={onClose} style={{ height: 26, padding: '0 8px' }}>
            <X size={13} />
          </button>
        </div>

        <p style={{ margin: 0, color: 'var(--sb-fg-2)', lineHeight: 1.5 }}>
          Drop any SpaceBench Replay JSON (<code className="sb-mono">spacebench.replay.v1</code>), raw Halo{' '}
          <code className="sb-mono">evaluate_docking.py</code> trajectory JSONL (SFT / DAgger / Base evals), or{' '}
          <code className="sb-mono">sb_export</code> JSONL. Every flight is re-simulated live in WebAssembly.
        </p>

        <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
          <span className="sb-micro" style={{ color: 'var(--sb-fg-2)' }}>LOAD INTO SLOT:</span>
          <div className="sb-tabs">
            <button type="button" aria-pressed={slot === 'left'} onClick={() => setSlot('left')}>
              Primary / Flight A
            </button>
            <button type="button" aria-pressed={slot === 'right'} onClick={() => setSlot('right')}>
              Compare / Flight B
            </button>
          </div>
        </div>

        <div
          className="drop-target"
          onClick={() => inputRef.current?.click()}
          onDragOver={(e) => e.preventDefault()}
          onDrop={(e) => {
            e.preventDefault();
            const f = e.dataTransfer.files[0];
            if (f) void handleFile(f);
          }}
        >
          <Upload size={22} color="#AC95FF" style={{ marginBottom: 8 }} />
          <div className="sb-label" style={{ color: 'var(--sb-fg)' }}>
            CLICK TO CHOOSE OR DRAG &amp; DROP .JSON / .JSONL
          </div>
          <div className="sb-micro" style={{ color: 'var(--sb-fg-3)', marginTop: 6 }}>
            ZERO BACKEND · 100% LOCAL IN-BROWSER WASM RE-SIMULATION
          </div>
          <input
            ref={inputRef}
            type="file"
            accept=".json,.jsonl,.txt"
            style={{ display: 'none' }}
            onChange={(e) => {
              const f = e.target.files?.[0];
              if (f) void handleFile(f);
            }}
          />
        </div>

        {error && (
          <div className="action-box action-box--error" style={{ color: 'var(--sb-alert)' }}>
            {error}
          </div>
        )}

        {parsedList && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
            <div className="sb-micro" style={{ color: 'var(--sb-accent-text)' }}>
              FOUND {parsedList.length} EPISODES IN FILE — SELECT ONE TO RE-SIMULATE:
            </div>
            <div className="turn-list" style={{ maxHeight: 240 }}>
              {parsedList.map((r) => (
                <button
                  key={r.id}
                  type="button"
                  className="turn-item"
                  style={{ gridTemplateColumns: '80px 1fr 120px' }}
                  onClick={() => {
                    onImportReplays(parsedList, slot);
                    onImportReplays([r], slot);
                    setParsedList(null);
                    onClose();
                  }}
                >
                  <span style={{ color: 'var(--sb-accent-text)' }}>
                    T{r.tier} s{r.seed}
                  </span>
                  <span style={{ color: 'var(--sb-fg)' }}>
                    {r.label} ({r.actions.length} turns)
                  </span>
                  <span style={{ color: r.summary?.strict_success ? 'var(--sb-mint)' : 'var(--sb-alert)' }}>
                    {r.summary?.strict_success ? 'STRICT DOCK' : r.summary?.outcome ?? 'loaded'}
                  </span>
                </button>
              ))}
            </div>
          </div>
        )}
      </div>
    </div>
  );
};

interface HashModalProps {
  open: boolean;
  onClose: () => void;
  flight: SimulatedFlight | null;
}

export const HashModal: React.FC<HashModalProps> = ({ open, onClose, flight }) => {
  if (!open || !flight) return null;
  const last = flight.frames[flight.frames.length - 1];
  const expected = flight.replay.expected_hashes;
  const rows: Array<{ key: keyof typeof last.hashes; label: string }> = [
    { key: 'config', label: 'config_hash' },
    { key: 'truth', label: 'truth_hash' },
    { key: 'display', label: 'display_hash' },
    { key: 'command', label: 'command_hash' },
    { key: 'outcome', label: 'outcome_hash' },
  ];

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card" onClick={(e) => e.stopPropagation()}>
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <ShieldCheck size={16} color="#05DA96" />
            <span className="sb-label">DETERMINISTIC WASM 5-HASH VERIFICATION</span>
          </div>
          <button type="button" className="sb-btn" onClick={onClose} style={{ height: 26, padding: '0 8px' }}>
            <X size={13} />
          </button>
        </div>

        <div className="sb-mono" style={{ fontSize: 11.5, color: 'var(--sb-fg-2)' }}>
          {flight.replay.label} · Tier {flight.brief.tier} · Seed {flight.replay.seed} ·{' '}
          {flight.frames.length - 1} turns · {last.tick.toLocaleString()} physics ticks · Re-simulated in{' '}
          {flight.simDurationMs.toFixed(1)} ms
        </div>

        <table className="hash-table">
          <thead>
            <tr>
              <th>Stream</th>
              <th>Wasm Computed (Browser)</th>
              <th>Expected (Eval Log)</th>
              <th>Status</th>
            </tr>
          </thead>
          <tbody>
            {rows.map(({ key, label }) => {
              const actualVal = last.hashes[key];
              const expVal = expected?.[key];
              const ok = expVal ? actualVal === expVal : null;
              return (
                <tr key={key}>
                  <td style={{ color: 'var(--sb-fg-2)' }}>{label}</td>
                  <td style={{ color: 'var(--sb-fg)' }}>{actualVal}</td>
                  <td style={{ color: 'var(--sb-fg-2)' }}>{expVal ?? '—'}</td>
                  <td>
                    {ok === true ? (
                      <span style={{ color: 'var(--sb-mint)', display: 'inline-flex', alignItems: 'center', gap: 4 }}>
                        <CheckCircle2 size={12} /> BIT-EXACT
                      </span>
                    ) : ok === false ? (
                      <span style={{ color: 'var(--sb-alert)', display: 'inline-flex', alignItems: 'center', gap: 4 }}>
                        <XCircle size={12} /> DIFF
                      </span>
                    ) : (
                      <span style={{ color: 'var(--sb-fg-3)' }}>LIVE</span>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </div>
  );
};
