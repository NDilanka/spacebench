import type { InterpolatedSample, Quat, SimulatedFlight, Vec3, WasmFrame } from '../types/replay';

function hermiteVec3(p0: Vec3, v0: Vec3, p1: Vec3, v1: Vec3, dt: number, u: number): Vec3 {
  const u2 = u * u;
  const u3 = u2 * u;
  const h00 = 2 * u3 - 3 * u2 + 1;
  const h10 = u3 - 2 * u2 + u;
  const h01 = -2 * u3 + 3 * u2;
  const h11 = u3 - u2;
  return [
    h00 * p0[0] + h10 * dt * v0[0] + h01 * p1[0] + h11 * dt * v1[0],
    h00 * p0[1] + h10 * dt * v0[1] + h01 * p1[1] + h11 * dt * v1[1],
    h00 * p0[2] + h10 * dt * v0[2] + h01 * p1[2] + h11 * dt * v1[2],
  ];
}

function lerpVec3(a: Vec3, b: Vec3, u: number): Vec3 {
  const m = 1 - u;
  return [m * a[0] + u * b[0], m * a[1] + u * b[1], m * a[2] + u * b[2]];
}

function slerpQuat(q0: Quat, q1: Quat, u: number): Quat {
  let [w1, x1, y1, z1] = q1;
  let dot = q0[0] * w1 + q0[1] * x1 + q0[2] * y1 + q0[3] * z1;
  if (dot < 0) {
    dot = -dot;
    w1 = -w1;
    x1 = -x1;
    y1 = -y1;
    z1 = -z1;
  }
  let res: Quat;
  if (dot > 0.9995) {
    const m = 1 - u;
    res = [m * q0[0] + u * w1, m * q0[1] + u * x1, m * q0[2] + u * y1, m * q0[3] + u * z1];
  } else {
    const theta0 = Math.acos(Math.min(1, Math.max(-1, dot)));
    const sinTheta0 = Math.sin(theta0);
    const s0 = Math.sin((1 - u) * theta0) / sinTheta0;
    const s1 = Math.sin(u * theta0) / sinTheta0;
    res = [
      s0 * q0[0] + s1 * w1,
      s0 * q0[1] + s1 * x1,
      s0 * q0[2] + s1 * y1,
      s0 * q0[3] + s1 * z1,
    ];
  }
  const n = Math.hypot(res[0], res[1], res[2], res[3]) || 1;
  return [res[0] / n, res[1] / n, res[2] / n, res[3] / n];
}

function computeThrusterIntensities(
  activeFrame: WasmFrame,
  ticksIntoTurn: number,
  isPlaying: boolean,
  playbackSpeed: number,
): number[] {
  const out = new Array<number>(16).fill(0);
  const on = activeFrame.on_ticks;
  if (!on || on.length < 16) return out;
  const maxOn = Math.max(...on);
  if (maxOn <= 0) return out;

  // When paused on a turn boundary, keep that turn's firing jets clearly illuminated
  if (!isPlaying) {
    for (let j = 0; j < 16; j++) {
      if (on[j] > 0) {
        out[j] = Math.min(1, 0.45 + 0.55 * (on[j] / Math.max(60, maxOn)));
      }
    }
    return out;
  }

  // During playback, guarantee short pulses (e.g. 7 ticks = 35ms) stay visible for at least ~180ms of wall time
  // with smooth rise/decay edges (zero harsh 0->1 snap at turn onset)
  const minVisualTicks = Math.max(18, Math.round((0.18 * playbackSpeed) / 0.005));
  for (let j = 0; j < 16; j++) {
    if (on[j] <= 0) continue;
    const visEnd = Math.max(on[j], minVisualTicks);
    if (ticksIntoTurn >= 0 && ticksIntoTurn <= visEnd) {
      const rampIn = Math.min(1, ticksIntoTurn / Math.max(2, Math.min(6, on[j] * 0.35)));
      const tailU = ticksIntoTurn <= on[j] ? 0 : (ticksIntoTurn - on[j]) / Math.max(1, visEnd - on[j]);
      const fade = 0.5 * (1 + Math.cos(Math.PI * Math.min(1, Math.max(0, tailU))));
      const scale = Math.min(1, 0.55 + 0.45 * (on[j] / 120));
      out[j] = Math.max(0.02, rampIn) * fade * scale;
    }
  }
  return out;
}

export function sampleFlightAtTime(
  flight: SimulatedFlight,
  simTimeS: number,
  isPlaying: boolean,
  playbackSpeed: number,
): InterpolatedSample {
  const frames = flight.frames;
  const dt = flight.brief.dt_s;
  const clampedTime = Math.max(0, Math.min(flight.maxSimTimeS, simTimeS));
  const targetTick = clampedTime / dt;

  if (frames.length <= 1) {
    const f0 = frames[0];
    return {
      turnIndex: 0,
      simTimeS: 0,
      tickApprox: 0,
      chaserPosI: f0.chaser.pos_i,
      chaserQuatI: f0.chaser.quat_i,
      chaserVelI: f0.chaser.vel_i,
      targetPosI: f0.target.pos_i,
      targetQuatDToI: f0.target.quat_d_to_i,
      interpRangeM: f0.ring.range_m,
      interpClosingMS: f0.ring.closing_m_s,
      thrusterActive: new Array<number>(16).fill(0),
      frame: f0,
      nextFrame: f0,
      alpha: 0,
    };
  }

  // Binary search for largest i with frames[i].tick <= targetTick
  let lo = 0;
  let hi = frames.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (frames[mid].tick <= targetTick) {
      lo = mid;
    } else {
      hi = mid - 1;
    }
  }

  const f0 = frames[lo];
  const f1 = frames[Math.min(frames.length - 1, lo + 1)];
  const spanTicks = f1.tick - f0.tick;
  const alpha = spanTicks > 0 ? Math.min(1, Math.max(0, (targetTick - f0.tick) / spanTicks)) : 0;
  const spanS = spanTicks * dt;

  // During a turn from f0 -> f1, the command that executes is stored on f1
  const executingFrame = spanTicks > 0 && alpha > 0 ? f1 : f0;
  const ticksIntoTurn = spanTicks > 0 && alpha > 0 ? targetTick - f0.tick : 0;
  const displayTurnIdx = alpha >= 0.999 ? Math.min(frames.length - 1, lo + 1) : lo;

  return {
    turnIndex: displayTurnIdx,
    simTimeS: clampedTime,
    tickApprox: targetTick,
    chaserPosI:
      spanS > 0
        ? hermiteVec3(f0.chaser.pos_i, f0.chaser.vel_i, f1.chaser.pos_i, f1.chaser.vel_i, spanS, alpha)
        : f0.chaser.pos_i,
    chaserQuatI: slerpQuat(f0.chaser.quat_i, f1.chaser.quat_i, alpha),
    chaserVelI: lerpVec3(f0.chaser.vel_i, f1.chaser.vel_i, alpha),
    targetPosI: lerpVec3(f0.target.pos_i, f1.target.pos_i, alpha),
    targetQuatDToI: slerpQuat(f0.target.quat_d_to_i, f1.target.quat_d_to_i, alpha),
    interpRangeM: f0.ring.range_m + (f1.ring.range_m - f0.ring.range_m) * alpha,
    interpClosingMS: f0.ring.closing_m_s + (f1.ring.closing_m_s - f0.ring.closing_m_s) * alpha,
    thrusterActive: computeThrusterIntensities(executingFrame, ticksIntoTurn, isPlaying, playbackSpeed),
    frame: frames[displayTurnIdx],
    nextFrame: f1,
    alpha,
  };
}

export function sampleFlightAtTurn(
  flight: SimulatedFlight,
  turnIndex: number,
): InterpolatedSample {
  const idx = Math.max(0, Math.min(flight.frames.length - 1, Math.round(turnIndex)));
  const f = flight.frames[idx];
  return {
    turnIndex: idx,
    simTimeS: f.tick * flight.brief.dt_s,
    tickApprox: f.tick,
    chaserPosI: f.chaser.pos_i,
    chaserQuatI: f.chaser.quat_i,
    chaserVelI: f.chaser.vel_i,
    targetPosI: f.target.pos_i,
    targetQuatDToI: f.target.quat_d_to_i,
    interpRangeM: f.ring.range_m,
    interpClosingMS: f.ring.closing_m_s,
    thrusterActive: computeThrusterIntensities(f, 0, false, 1),
    frame: f,
    nextFrame: f,
    alpha: 0,
  };
}
