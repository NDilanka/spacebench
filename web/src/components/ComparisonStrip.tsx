import React from 'react';
import type { InterpolatedSample, SimulatedFlight } from '../types/replay';

interface ComparisonStripProps {
  leftFlight: SimulatedFlight | null;
  rightFlight: SimulatedFlight | null;
  leftSample: InterpolatedSample | null;
  rightSample: InterpolatedSample | null;
}

function summarize(flight: SimulatedFlight | null, sample: InterpolatedSample | null) {
  if (!flight || !sample) return null;
  const end = flight.frames[flight.frames.length - 1];
  const holdsDone = sample.frame.holds_completed.filter(Boolean).length;
  return {
    label: flight.replay.label,
    strict: end.strict_success,
    outcome: end.outcome,
    holdsDone,
    turns: flight.frames.length - 1,
    impulse: Math.round(sample.frame.fuel.total_n_s),
    range: sample.frame.ring.range_m,
  };
}

export const ComparisonStrip: React.FC<ComparisonStripProps> = ({
  leftFlight,
  rightFlight,
  leftSample,
  rightSample,
}) => {
  const a = summarize(leftFlight, leftSample);
  const b = summarize(rightFlight, rightSample);

  const sameScenario =
    leftFlight &&
    rightFlight &&
    leftFlight.replay.tier === rightFlight.replay.tier &&
    leftFlight.replay.seed === rightFlight.replay.seed;

  return (
    <div className="compare-strip">
      <div className="compare-side">
        <span className="sb-chip sb-chip--orange" style={{ height: 19, fontSize: 9 }}>
          FLIGHT A
        </span>
        {a ? (
          <>
            <strong style={{ color: 'var(--sb-fg)' }}>{a.label}</strong>
            <span className={`sb-chip ${a.strict ? 'sb-chip--mint' : 'sb-chip--alert'}`} style={{ height: 19, fontSize: 9 }}>
              {a.strict ? 'STRICT DOCK' : a.outcome.replace(/_/g, ' ')}
            </span>
            <span style={{ color: 'var(--sb-fg-2)' }}>
              Holds {a.holdsDone}/3 · {a.impulse.toLocaleString()} N·s · {a.turns}T
            </span>
          </>
        ) : (
          <span style={{ color: 'var(--sb-fg-3)' }}>Loading...</span>
        )}
      </div>

      <div className="compare-metrics">
        {sameScenario ? (
          <span className="sb-chip sb-chip--violet" style={{ height: 19, fontSize: 9 }}>
            LOCKED SCENARIO · TIER {leftFlight.replay.tier} · SEED {leftFlight.replay.seed}
          </span>
        ) : (
          <span className="sb-chip" style={{ height: 19, fontSize: 9 }}>
            CROSS-SCENARIO COMPARE
          </span>
        )}
      </div>

      <div className="compare-side">
        <span className="sb-chip sb-chip--mint" style={{ height: 19, fontSize: 9 }}>
          FLIGHT B
        </span>
        {b ? (
          <>
            <strong style={{ color: 'var(--sb-fg)' }}>{b.label}</strong>
            <span className={`sb-chip ${b.strict ? 'sb-chip--mint' : 'sb-chip--alert'}`} style={{ height: 19, fontSize: 9 }}>
              {b.strict ? 'STRICT DOCK' : b.outcome.replace(/_/g, ' ')}
            </span>
            <span style={{ color: 'var(--sb-fg-2)' }}>
              Holds {b.holdsDone}/3 · {b.impulse.toLocaleString()} N·s · {b.turns}T
            </span>
          </>
        ) : (
          <span style={{ color: 'var(--sb-fg-3)' }}>Loading...</span>
        )}
      </div>
    </div>
  );
};
