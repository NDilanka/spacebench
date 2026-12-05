import React from 'react';
import { AlertTriangle, CheckCircle2, Flame, ShieldAlert, XCircle } from 'lucide-react';
import type { InterpolatedSample, SimulatedFlight } from '../types/replay';

interface TelemetryHudProps {
  flight: SimulatedFlight | null;
  sample: InterpolatedSample | null;
}

const HOLD_LABELS = ['250M', '30M', '10M'];

const POD_GROUPS = [
  { name: 'POD 0 (+Y)', jets: [0, 1, 2, 3], dirs: ['+X', '-X', '+Z', '-Z'] },
  { name: 'POD 1 (-Y)', jets: [4, 5, 6, 7], dirs: ['+X', '-X', '+Z', '-Z'] },
  { name: 'POD 2 (+Z)', jets: [8, 9, 10, 11], dirs: ['+X', '-X', '+Y', '-Y'] },
  { name: 'POD 3 (-Z)', jets: [12, 13, 14, 15], dirs: ['+X', '-X', '+Y', '-Y'] },
];

function fmtSigned(v: number, digits: number): string {
  const clean = Math.abs(v) < 10 ** -(digits + 1) ? 0 : v;
  return `${clean >= 0 ? '+' : ''}${clean.toFixed(digits)}`;
}

export const TelemetryHud: React.FC<TelemetryHudProps> = ({ flight, sample }) => {
  if (!flight || !sample) {
    return (
      <aside className="panel panel--left">
        <div className="panel-section">
          <div className="sb-label" style={{ color: 'var(--sb-fg-2)' }}>
            TELEMETRY DECK
          </div>
          <p className="sb-mono" style={{ color: 'var(--sb-fg-3)', marginTop: 12 }}>
            Waiting for Wasm simulation...
          </p>
        </div>
      </aside>
    );
  }

  const f = sample.frame;
  const finalFrame = flight.frames[flight.frames.length - 1];
  const latNorm = Math.hypot(f.ring.lateral_m[0], f.ring.lateral_m[1]);
  const latVelNorm = Math.hypot(f.display.lateral_vel_m_s[0], f.display.lateral_vel_m_s[1]);
  const pyAngle = Math.hypot(f.ring.pitch_deg, f.ring.yaw_deg);
  const pyRate = Math.hypot(f.ring.rel_rate_deg_s[1], f.ring.rel_rate_deg_s[2]);
  const fuelPct =
    f.fuel.initial_n_s > 0 ? Math.max(0, Math.min(100, (f.fuel.remaining_n_s / f.fuel.initial_n_s) * 100)) : 0;

  const corridorStatus =
    f.outcome === 'corridor_breach' || f.outcome === 'hull_collision'
      ? 'alert'
      : f.display.corridor_margin_m < 2.0
        ? 'warn'
        : 'ok';

  return (
    <aside className="panel panel--left">
      {/* Mission & Verdict Header */}
      <div className="panel-section">
        <div className="panel-header">
          <span className="sb-micro">MISSION &amp; VERDICT</span>
          <span className="sb-chip sb-chip--violet" style={{ height: 19, fontSize: 9 }}>
            T{flight.brief.tier} · SEED {flight.replay.seed}
          </span>
        </div>

        <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
          <div style={{ fontWeight: 600, fontSize: 13.5, color: 'var(--sb-fg)' }}>
            {flight.replay.label}
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 6, flexWrap: 'wrap' }}>
            <span
              className={`sb-chip ${
                finalFrame.strict_success
                  ? 'sb-chip--mint'
                  : finalFrame.outcome === 'in_flight'
                    ? 'sb-chip--orange'
                    : 'sb-chip--alert'
              }`}
            >
              {finalFrame.strict_success ? (
                <CheckCircle2 size={11} />
              ) : (
                <XCircle size={11} />
              )}
              {finalFrame.strict_success
                ? 'STRICT DOCK PASS'
                : finalFrame.outcome.replace(/_/g, ' ').toUpperCase()}
            </span>
            <span className="sb-chip" style={{ fontSize: 9.5 }}>
              {flight.replay.encoding.toUpperCase()}
            </span>
            {flight.brief.orbital_dynamics && (
              <span className="sb-chip sb-chip--violet" style={{ fontSize: 9.5 }}>
                CW ORBIT
              </span>
            )}
          </div>
        </div>
      </div>

      {/* Primary Range & Closing Matrix Readouts */}
      <div className="panel-section">
        <div className="panel-header">
          <span className="sb-micro">APPROACH KINEMATICS</span>
          <span className="sb-micro" style={{ color: 'var(--sb-accent-text)' }}>
            {f.display.zone.replace(/_/g, ' ')}
          </span>
        </div>

        <div className="readout-grid-2">
          <div className="readout-cell">
            <span className="sb-micro" style={{ color: 'var(--sb-fg-2)' }}>
              RING RANGE
            </span>
            <div className="readout-val">
              {f.ring.range_m.toFixed(2)}
              <span className="readout-unit">m</span>
            </div>
          </div>
          <div
            className={`readout-cell ${
              f.ring.range_m < 10 && (f.ring.closing_m_s < 0.05 || f.ring.closing_m_s > 0.1)
                ? 'readout-cell--warn'
                : ''
            }`}
          >
            <span className="sb-micro" style={{ color: 'var(--sb-fg-2)' }}>
              CLOSING RATE
            </span>
            <div className="readout-val">
              {fmtSigned(f.ring.closing_m_s, 3)}
              <span className="readout-unit">m/s</span>
            </div>
          </div>
          <div className={`readout-cell ${latNorm > 0.1 && f.ring.range_m < 5 ? 'readout-cell--warn' : ''}`}>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-2)' }}>
              LATERAL |dYZ|
            </span>
            <div className="readout-val-sm">
              {latNorm.toFixed(3)}
              <span className="readout-unit">m</span>
            </div>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
              Y {fmtSigned(f.ring.lateral_m[0], 2)} · Z {fmtSigned(f.ring.lateral_m[1], 2)}
            </span>
          </div>
          <div className="readout-cell">
            <span className="sb-micro" style={{ color: 'var(--sb-fg-2)' }}>
              LAT VEL |vYZ|
            </span>
            <div className="readout-val-sm">
              {latVelNorm.toFixed(3)}
              <span className="readout-unit">m/s</span>
            </div>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
              LIMIT ≤0.040
            </span>
          </div>
        </div>
      </div>

      {/* 6-DOF Relative Attitude & Rates */}
      <div className="panel-section">
        <div className="panel-header">
          <span className="sb-micro">ATTITUDE &amp; RELATIVE RATES</span>
          <span className="sb-micro" style={{ color: pyAngle > 4 ? 'var(--sb-orange-400)' : 'var(--sb-fg-3)' }}>
            IDSS ±4° / 0.20°/s
          </span>
        </div>

        <div className="readout-grid-3">
          <div className={`readout-cell ${Math.abs(f.ring.roll_deg) > 4 ? 'readout-cell--warn' : ''}`}>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-2)' }}>ROLL</span>
            <span className="readout-val-sm">{fmtSigned(f.ring.roll_deg, 2)}°</span>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
              {fmtSigned(f.ring.rel_rate_deg_s[0], 2)}°/s
            </span>
          </div>
          <div className={`readout-cell ${pyAngle > 4 ? 'readout-cell--warn' : ''}`}>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-2)' }}>PITCH</span>
            <span className="readout-val-sm">{fmtSigned(f.ring.pitch_deg, 2)}°</span>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
              {fmtSigned(f.ring.rel_rate_deg_s[1], 2)}°/s
            </span>
          </div>
          <div className={`readout-cell ${pyAngle > 4 || pyRate > 0.2 ? 'readout-cell--warn' : ''}`}>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-2)' }}>YAW</span>
            <span className="readout-val-sm">{fmtSigned(f.ring.yaw_deg, 2)}°</span>
            <span className="sb-micro" style={{ color: 'var(--sb-fg-3)' }}>
              {fmtSigned(f.ring.rel_rate_deg_s[2], 2)}°/s
            </span>
          </div>
        </div>
      </div>

      {/* Hold Points & Corridor Status */}
      <div className="panel-section">
        <div className="panel-header">
          <span className="sb-micro">HOLD POINTS &amp; CORRIDOR</span>
          <span
            className="sb-micro"
            style={{
              color:
                corridorStatus === 'alert'
                  ? 'var(--sb-alert)'
                  : corridorStatus === 'warn'
                    ? 'var(--sb-orange-400)'
                    : 'var(--sb-mint)',
            }}
          >
            MARGIN {fmtSigned(f.display.corridor_margin_m, 2)}M
          </span>
        </div>

        <div className="hold-row">
          {HOLD_LABELS.map((lbl, idx) => {
            const done = f.holds_completed[idx];
            return (
              <div key={lbl} className={`hold-pill ${done ? 'hold-pill--done' : ''}`}>
                <span>{lbl}</span>
                <span className={`sb-dot ${done ? 'sb-dot--filled' : ''}`} />
              </div>
            );
          })}
        </div>

        {f.display.actuator_alarm && (
          <div
            className="sb-chip sb-chip--alert"
            style={{ marginTop: 8, width: '100%', justifyContent: 'center', height: 24 }}
          >
            <AlertTriangle size={12} />
            ACTUATOR FAULT ALARM ACTIVE
          </div>
        )}

        {f.safety_violations > 0 && (
          <div
            className="sb-chip sb-chip--alert"
            style={{ marginTop: 6, width: '100%', justifyContent: 'center', height: 24 }}
          >
            <ShieldAlert size={12} />
            SAFETY VIOLATIONS: {f.safety_violations}
          </div>
        )}
      </div>

      {/* Impulse / Propellant */}
      <div className="panel-section">
        <div className="panel-header">
          <span className="sb-micro">PROPELLANT IMPULSE</span>
          <span className="sb-mono" style={{ fontSize: 11, color: 'var(--sb-fg)' }}>
            {fuelPct.toFixed(1)}%
          </span>
        </div>
        <div className="fuel-track">
          <div className={`fuel-fill ${fuelPct < 15 ? 'fuel-fill--low' : ''}`} style={{ width: `${fuelPct}%` }} />
        </div>
        <div style={{ display: 'flex', justifyContent: 'space-between', color: 'var(--sb-fg-2)' }} className="sb-micro">
          <span>USED {Math.round(f.fuel.total_n_s).toLocaleString()} N·s</span>
          <span>REM {Math.round(f.fuel.remaining_n_s).toLocaleString()}</span>
        </div>
      </div>

      {/* 16-Jet RCS Pod Schematic */}
      <div className="panel-section">
        <div className="panel-header">
          <span className="sb-micro">16-JET RCS THRUSTER MATRIX</span>
          <Flame
            size={12}
            color={sample.thrusterActive.some((v) => v > 0.01) ? '#FF7A33' : '#6E6E68'}
          />
        </div>
        <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 6 }}>
          {POD_GROUPS.map((pod) => (
            <div
              key={pod.name}
              style={{
                background: 'var(--sb-bg-sunken)',
                border: '1px solid var(--sb-line)',
                borderRadius: 3,
                padding: '5px 6px',
              }}
            >
              <div className="sb-micro" style={{ color: 'var(--sb-fg-3)', marginBottom: 4 }}>
                {pod.name}
              </div>
              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(4, 1fr)', gap: 3 }}>
                {pod.jets.map((jetId, idx) => {
                  const active = (sample.thrusterActive[jetId] ?? 0) > 0.01;
                  const onTicks = f.on_ticks[jetId] ?? 0;
                  return (
                    <div
                      key={jetId}
                      title={`Jet ${jetId} (${pod.dirs[idx]} push): ${onTicks} ticks`}
                      style={{
                        textAlign: 'center',
                        padding: '3px 0',
                        borderRadius: 2,
                        fontFamily: 'var(--sb-font-mono)',
                        fontSize: 9.5,
                        background: active ? 'rgba(255, 122, 51, 0.25)' : 'var(--sb-surface)',
                        border: `1px solid ${active ? '#FF7A33' : 'var(--sb-line)'}`,
                        color: active ? '#FF9E66' : 'var(--sb-fg-3)',
                      }}
                    >
                      {jetId}
                    </div>
                  );
                })}
              </div>
            </div>
          ))}
        </div>
      </div>

      {/* Contact Sample Breakdown if Ring Contact Occurred */}
      {finalFrame.contact && (
        <div className="panel-section">
          <div className="panel-header">
            <span className="sb-micro">IDSS REV F CONTACT SAMPLE</span>
            <span className={`sb-chip ${finalFrame.contact.passed ? 'sb-chip--mint' : 'sb-chip--alert'}`} style={{ height: 18, fontSize: 9 }}>
              {finalFrame.contact.passed ? 'PASS' : 'FAIL'}
            </span>
          </div>
          <div className="sb-mono" style={{ fontSize: 10.5, display: 'grid', gap: 3, color: 'var(--sb-fg-2)' }}>
            <div>Closing: {finalFrame.contact.closing_m_s.toFixed(4)} m/s [0.05..0.10]</div>
            <div>Lat Offset: {finalFrame.contact.lat_offset_m.toFixed(4)} m [≤0.10]</div>
            <div>CG Lat Vel: {finalFrame.contact.cg_lat_speed_m_s.toFixed(4)} m/s [≤0.04]</div>
            <div>
              R/P/Y: {finalFrame.contact.roll_deg.toFixed(2)}° / {finalFrame.contact.pitch_deg.toFixed(2)}° /{' '}
              {finalFrame.contact.yaw_deg.toFixed(2)}°
            </div>
            {finalFrame.contact.failed.length > 0 && (
              <div style={{ color: 'var(--sb-alert)', marginTop: 3 }}>
                Failed: {finalFrame.contact.failed.join(', ')}
              </div>
            )}
          </div>
        </div>
      )}
    </aside>
  );
};
