export type Vec3 = [number, number, number];
export type Quat = [number, number, number, number]; // [w, x, y, z] Hamilton scalar-first

export interface CanonicalHashes {
  config: string;
  truth: string;
  display: string;
  command: string;
  outcome: string;
}

export interface RejectedAttempt {
  status: string;
  raw_text: string;
  error?: string;
}

export interface TurnEventAnnotation {
  raw_text?: string;
  rejected_before?: RejectedAttempt[];
}

export interface ReplaySummary {
  outcome: string;
  outcome_code: number;
  strict_success: boolean;
  turns_taken: number;
  elapsed_ticks: number;
  total_impulse_n_s: number;
  holds_completed: [boolean, boolean, boolean];
  safety_violations: number;
  invalid_actions?: number;
  termination_reason?: string;
}

export interface ReplayFileV1 {
  schema: 'spacebench.replay.v1';
  id: string;
  label: string;
  model: string;
  pilot_kind: string;
  tier: number;
  tier_name?: string;
  seed: number;
  encoding: 'ticks' | 'ladder16' | string;
  actions: string[];
  summary?: ReplaySummary;
  expected_hashes?: CanonicalHashes | null;
  notes?: string;
  turn_events?: Record<string, TurnEventAnnotation>;
  trailing_rejections?: RejectedAttempt[];
}

export interface ManifestReplayEntry {
  id: string;
  file: string;
  label: string;
  model: string;
  pilot_kind: string;
  tier: number;
  tier_name: string;
  seed: number;
  encoding: string;
  summary: ReplaySummary;
}

export interface ComparisonPreset {
  id: string;
  title: string;
  subtitle: string;
  tier: number;
  seed: number;
  leftId: string;
  rightId: string;
}

export interface ManifestFile {
  schema: string;
  presets: ComparisonPreset[];
  replays: ManifestReplayEntry[];
}

export interface WasmHoldRule {
  range_m: number;
  range_tol_m: number;
  max_lateral_offset_m: number;
  max_speed_m_s: number;
  dwell_ticks: number;
}

export interface WasmThrusterSpec {
  pos: Vec3;
  dir: Vec3;
  force: number;
}

export interface WasmBrief {
  tier: number;
  idealised: boolean;
  orbital_dynamics: boolean;
  dt_s: number;
  min_pulse_ticks: number;
  max_turn_ticks: number;
  max_episode_ticks: number;
  initial_impulse_n_s: number;
  geometry: {
    chaser_ring_body_m: Vec3;
    target_ring_in_d_m: Vec3;
    chaser_hull_radius_m: number;
    ring_capture_aperture_m: number;
    station_hull_radius_m: number;
    keep_out_sphere_radius_m: number;
    corridor_half_angle_rad: number;
    corridor_terminal_radius_m: number;
    max_range_m: number;
  };
  holds: [WasmHoldRule, WasmHoldRule, WasmHoldRule];
  thrusters: WasmThrusterSpec[];
}

export interface WasmContactInfo {
  closing_m_s: number;
  ring_lat_speed_m_s: number;
  cg_lat_speed_m_s: number;
  lat_offset_m: number;
  pitch_deg: number;
  yaw_deg: number;
  roll_deg: number;
  pitch_rate_deg_s: number;
  yaw_rate_deg_s: number;
  roll_rate_deg_s: number;
  passed: boolean;
  failed: string[];
}

export interface WasmFrame {
  turn: number;
  tick: number;
  elapsed_turn_ticks: number;
  interrupt: string;
  actionText: string | null;
  displayText: string;
  chaser: {
    pos_i: Vec3;
    quat_i: Quat;
    vel_i: Vec3;
    ang_vel_b: Vec3;
  };
  target: {
    pos_i: Vec3;
    quat_d_to_i: Quat;
    omega_d_in_d: Vec3;
  };
  ring: {
    d_ring_d: Vec3;
    u_ring_d: Vec3;
    range_m: number;
    lateral_m: [number, number];
    closing_m_s: number;
    roll_deg: number;
    pitch_deg: number;
    yaw_deg: number;
    rel_rate_deg_s: Vec3;
  };
  display: {
    tick: number;
    meas_tick: number;
    idealised: boolean;
    valid: boolean;
    range_m: number;
    lateral_m: [number, number];
    closing_m_s: number;
    lateral_vel_m_s: [number, number];
    roll_deg: number;
    pitch_deg: number;
    yaw_deg: number;
    rel_rate_deg_s: Vec3;
    body_gyro_deg_s: Vec3;
    corridor_margin_m: number;
    remaining_impulse_n_s: number;
    zone: string;
    actuator_alarm: boolean;
  };
  fuel: {
    initial_n_s: number;
    remaining_n_s: number;
    total_n_s: number;
  };
  on_ticks: number[];
  coast_ticks: number;
  outcome: string;
  outcome_code: number;
  strict_success: boolean;
  safety_violations: number;
  holds_completed: [boolean, boolean, boolean];
  hashes: CanonicalHashes;
  contact: WasmContactInfo | null;
}

export interface SimulatedFlight {
  replay: ReplayFileV1;
  brief: WasmBrief;
  frames: WasmFrame[];
  hashVerified: boolean | null;
  hashMismatchFields: string[];
  simDurationMs: number;
  maxSimTimeS: number;
}

export type CameraPreset = 'chase' | 'boresight' | 'corridor' | 'orbit';
export type CameraOpticsMode = 'clean' | 'broadcast' | 'optical_boresight';
export type CompareSyncMode = 'time' | 'turn';

export interface InterpolatedSample {
  turnIndex: number;
  simTimeS: number;
  tickApprox: number;
  chaserPosI: Vec3;
  chaserQuatI: Quat;
  chaserVelI: Vec3;
  targetPosI: Vec3;
  targetQuatDToI: Quat;
  interpRangeM: number;
  interpClosingMS: number;
  thrusterActive: number[]; // length 16, 0..1 intensity
  frame: WasmFrame;
  nextFrame: WasmFrame;
  alpha: number;
}
