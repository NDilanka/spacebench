//! Observation-only pilot boundary (`DESIGN.md` section 4.5).
//!
//! This module imports ONLY [`PublicBrief`], [`PilotDisplay`], and [`Command`].
//! It never imports `Episode`, `EpisodeTruth`, `Scenario`, `FaultState`, or
//! `SensorState`, enforcing the same information boundary as an LLM pilot.
//!
//! **Host guarantee:** Rust module visibility prevents this module from naming
//! private referee fields, while keeping `Episode` instances (including their
//! `Debug` formatting, `metrics()`, and `hashes()`) isolated on the host side
//! is a host-level responsibility.

use crate::actuation::Command;
use crate::scenario::PublicBrief;
use crate::sensor::PilotDisplay;

const NUM_JETS: usize = 16;
const DEG_TO_RAD: f64 = core::f64::consts::PI / 180.0;
const RAD_TO_DEG: f64 = 180.0 / core::f64::consts::PI;

/// Maximum number of samples collected during the Tier 4 stuck-on identification window.
const STUCK_ID_MAX_SAMPLES: usize = 24;

/// Common interface for classical reference pilots and negative-control baselines.
pub trait Pilot {
    /// Chooses the next pulse-and-coast [`Command`] strictly from the public
    /// brief and current quantized [`PilotDisplay`].
    fn decide(&mut self, brief: &PublicBrief, obs: &PilotDisplay) -> Command;
}

/// 2-state scalar-measurement Kalman filter `[x, v]` with `x' = v`, `v' = 0`.
#[derive(Clone, Copy, Debug)]
struct Kalman1D {
    x: f64,
    v: f64,
    p00: f64,
    p01: f64,
    p11: f64,
    init: bool,
}

struct KalmanStep {
    dt: f64,
    dx_known: f64,
    dv_known: f64,
    q_pos: f64,
    q_vel: f64,
    z: f64,
    r_var: f64,
}

impl Kalman1D {
    const fn new() -> Self {
        Self {
            x: 0.0,
            v: 0.0,
            p00: 1.0,
            p01: 0.0,
            p11: 1.0,
            init: false,
        }
    }

    fn reset(&mut self, x0: f64, v0: f64, var_x: f64, var_v: f64) {
        self.x = x0;
        self.v = v0;
        self.p00 = var_x;
        self.p01 = 0.0;
        self.p11 = var_v;
        self.init = true;
    }

    fn predict_and_update(&mut self, s: &KalmanStep) {
        let dt = s.dt;
        let x_pred = self.x + self.v * dt + s.dx_known;
        let v_pred = self.v + s.dv_known;

        let p00 = self.p00 + 2.0 * dt * self.p01 + dt * dt * self.p11 + s.q_pos;
        let p01 = self.p01 + dt * self.p11;
        let p11 = self.p11 + s.q_vel;

        let innov_var = p00 + s.r_var;
        let k0 = p00 / innov_var;
        let k1 = p01 / innov_var;
        let innov = s.z - x_pred;

        self.x = x_pred + k0 * innov;
        self.v = v_pred + k1 * innov;
        self.p00 = (1.0 - k0) * p00;
        self.p01 = (1.0 - k0) * p01;
        self.p11 = max_f64(p11 - k1 * p01, 1e-12);
    }
}

/// 2-state attitude / target-rate Kalman filter `[att_rad, omega_d_rad_s]`
/// where `att' = gyro_rad_s - omega_d_rad_s`.
#[derive(Clone, Copy, Debug)]
struct AttFilter1D {
    att: f64,
    omega_d: f64,
    p00: f64,
    p01: f64,
    p11: f64,
    init: bool,
}

struct AttStep {
    dt: f64,
    d_att_gyro: f64,
    q_att: f64,
    q_wd: f64,
    z_att: f64,
    r_var: f64,
    estimate_wd: bool,
}

impl AttFilter1D {
    const fn new() -> Self {
        Self {
            att: 0.0,
            omega_d: 0.0,
            p00: 1.0,
            p01: 0.0,
            p11: 0.0,
            init: false,
        }
    }

    fn reset(&mut self, att0: f64, omega_d0: f64, var_att: f64, var_wd: f64) {
        self.att = att0;
        self.omega_d = omega_d0;
        self.p00 = var_att;
        self.p01 = 0.0;
        self.p11 = var_wd;
        self.init = true;
    }

    fn predict_and_update(&mut self, s: &AttStep) {
        let dt = s.dt;
        let att_pred = wrap_pi(self.att + s.d_att_gyro - self.omega_d * dt);
        let wd_pred = if s.estimate_wd { self.omega_d } else { 0.0 };

        let (p00, p01, p11) = if s.estimate_wd {
            (
                self.p00 - 2.0 * dt * self.p01 + dt * dt * self.p11 + s.q_att,
                self.p01 - dt * self.p11,
                self.p11 + s.q_wd,
            )
        } else {
            (self.p00 + s.q_att, 0.0, 0.0)
        };

        let innov_var = p00 + s.r_var;
        let k0 = p00 / innov_var;
        let k1 = if s.estimate_wd { p01 / innov_var } else { 0.0 };
        let innov = wrap_pi(s.z_att - att_pred);

        self.att = wrap_pi(att_pred + k0 * innov);
        self.omega_d = if s.estimate_wd {
            wd_pred + k1 * innov
        } else {
            0.0
        };
        self.p00 = (1.0 - k0) * p00;
        self.p01 = if s.estimate_wd { (1.0 - k0) * p01 } else { 0.0 };
        self.p11 = if s.estimate_wd {
            max_f64(p11 - k1 * p01, 1e-12)
        } else {
            0.0
        };
    }
}

#[derive(Clone, Copy, Debug)]
struct StuckIdWindow {
    candidates: [u8; 4],
    count: u8,
    tested_opp: u8,
    start_tick: u64,
    num_samples: usize,
    times: [f64; STUCK_ID_MAX_SAMPLES],
    meas_cg_d: [[f64; 3]; STUCK_ID_MAX_SAMPLES],
    /// Cumulative predicted displacement in `D` for each candidate hypothesis `0..count`
    /// including both the candidate stuck-on jet and `tested_opp` + any steering pulse.
    pred_dp_d: [[[f64; 3]; STUCK_ID_MAX_SAMPLES]; 4],
    /// Running predicted velocity change in `D` for each candidate hypothesis `0..count`.
    pred_dv_d: [[f64; 3]; 4],
}

impl StuckIdWindow {
    const fn empty() -> Self {
        Self {
            candidates: [0; 4],
            count: 0,
            tested_opp: 0,
            start_tick: 0,
            num_samples: 0,
            times: [0.0; STUCK_ID_MAX_SAMPLES],
            meas_cg_d: [[0.0; 3]; STUCK_ID_MAX_SAMPLES],
            pred_dp_d: [[[0.0; 3]; STUCK_ID_MAX_SAMPLES]; 4],
            pred_dv_d: [[0.0; 3]; 4],
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum StuckIdState {
    None,
    Testing,
    Locked {
        jet: u8,
        candidates: [u8; 4],
        count: u8,
        /// Slow residual force estimator in body frame for self-correction.
        res_force_b: [f64; 3],
        res_ticks: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProbeState {
    None,
    /// Disambiguating a suspected failed-off jet with a high-SNR single-jet pulse.
    /// If `jet` proves healthy and `partner` is `Some(p)`, we probe `p` next.
    SingleJet { jet: u8, partner: Option<u8> },
}

/// Phase-based, observation-only classical reference pilot designed to dock all
/// six tiers using only [`PublicBrief`] and [`PilotDisplay`].
#[derive(Clone, Copy, Debug)]
pub struct ClassicalPilot {
    initialized: bool,
    warmup_done: bool,
    last_obs_tick: u64,
    last_meas_tick: u64,
    last_cmd: Command,
    prev_gyro_rad_s: [f64; 3],
    prev_r_rel: [[f64; 3]; 3],
    /// Decoupled 3-axis CG position/velocity Kalman filter in docking frame `D`.
    kf_pos: [Kalman1D; 3],
    /// Decoupled 3-axis attitude / target-rate Kalman filter.
    kf_att: [AttFilter1D; 3],
    /// Per-jet health estimates (`true` = healthy).
    healthy: [bool; NUM_JETS],
    /// Online stuck-on thruster identification state (strictly from observations).
    stuck_state: StuckIdState,
    /// Scratch trajectory window used while `stuck_state` is `StuckIdState::Testing`.
    stuck_win: StuckIdWindow,
    /// Active single-jet probe to confirm/disambiguate a failed-off jet.
    probe_state: ProbeState,
    /// Cooldown ticks after a probe so we don't re-probe healthy jets repeatedly.
    probe_cooldown_until_tick: u64,
}

impl ClassicalPilot {
    /// Constructs a fresh classical pilot initialized solely from `brief`.
    pub fn new(brief: &PublicBrief) -> Self {
        let _ = brief;
        Self {
            initialized: false,
            warmup_done: false,
            last_obs_tick: 0,
            last_meas_tick: 0,
            last_cmd: Command::default(),
            prev_gyro_rad_s: [0.0; 3],
            prev_r_rel: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            kf_pos: [Kalman1D::new(); 3],
            kf_att: [AttFilter1D::new(); 3],
            healthy: [true; NUM_JETS],
            stuck_state: StuckIdState::None,
            stuck_win: StuckIdWindow::empty(),
            probe_state: ProbeState::None,
            probe_cooldown_until_tick: 0,
        }
    }

    /// Tells the pilot which command the host really executed for the turn it last decided.
    /// Replaces the pilot's memory of its own last command. A host that executes exactly what
    /// `decide` returned may skip this call: `decide` already records its own command, and
    /// calling `note_executed` with that same command changes nothing.
    ///
    /// Contract: the only effect is that the next `decide` reads `cmd` as the command of the
    /// previous turn in its estimators. The call does not run `decide` and changes no filter
    /// state. Deterministic: a plain copy of `cmd`.
    pub fn note_executed(&mut self, cmd: Command) {
        let _ = cmd;
        todo!()
    }

    fn stuck_opposite_jet(&self) -> Option<u8> {
        match self.stuck_state {
            StuckIdState::None => None,
            StuckIdState::Testing => Some(self.stuck_win.tested_opp),
            StuckIdState::Locked { jet, .. } => Some(jet ^ 1),
        }
    }

    fn stuck_jet_guess(&self) -> Option<u8> {
        match self.stuck_state {
            StuckIdState::None => None,
            StuckIdState::Testing => Some(self.stuck_win.candidates[0]),
            StuckIdState::Locked { jet, .. } => Some(jet),
        }
    }

    fn update_estimators(&mut self, brief: &PublicBrief, obs: &PilotDisplay) {
        let dt = brief.dt_s;
        let gyro_rad = [
            obs.body_gyro_deg_s[0] * DEG_TO_RAD,
            obs.body_gyro_deg_s[1] * DEG_TO_RAD,
            obs.body_gyro_deg_s[2] * DEG_TO_RAD,
        ];
        let att_meas_rad = [
            obs.roll_deg * DEG_TO_RAD,
            obs.pitch_deg * DEG_TO_RAD,
            obs.yaw_deg * DEG_TO_RAD,
        ];
        let r_rel_meas = euler_321_to_mat(att_meas_rad[0], att_meas_rad[1], att_meas_rad[2]);
        let d_ring_meas = [
            -obs.range_m,
            obs.lateral_offset_d_m[0],
            obs.lateral_offset_d_m[1],
        ];
        let r_ring_d_meas = mat3_vec(&r_rel_meas, &brief.geometry.chaser_ring_body_m);
        let z_cg_d = sub3(&d_ring_meas, &r_ring_d_meas);

        if !self.initialized {
            let (var_los, var_lat) = pos_meas_variances(obs.range_m, obs.idealised);
            let var_p = [var_los, var_lat, var_lat];
            let init_vel = if obs.idealised {
                let rel_rate_rad = [
                    obs.rel_rate_body_deg_s[0] * DEG_TO_RAD,
                    obs.rel_rate_body_deg_s[1] * DEG_TO_RAD,
                    obs.rel_rate_body_deg_s[2] * DEG_TO_RAD,
                ];
                let omega_rel_d = mat3_vec(&r_rel_meas, &rel_rate_rad);
                let v_ring = [
                    obs.closing_speed_m_s,
                    obs.lateral_velocity_d_m_s[0],
                    obs.lateral_velocity_d_m_s[1],
                ];
                sub3(&v_ring, &cross3(&omega_rel_d, &r_ring_d_meas))
            } else {
                [0.0; 3]
            };
            let var_v = if obs.idealised { 1e-6 } else { 0.25 };
            for k in 0..3 {
                self.kf_pos[k].reset(z_cg_d[k], init_vel[k], var_p[k], var_v);
            }

            let var_att = if obs.idealised {
                1e-10
            } else {
                let s = 0.17 * DEG_TO_RAD;
                s * s
            };
            let var_wd = if brief.orbital_dynamics {
                let s = 0.50 * DEG_TO_RAD;
                s * s
            } else {
                0.0
            };
            for k in 0..3 {
                self.kf_att[k].reset(att_meas_rad[k], 0.0, var_att, var_wd);
            }

            self.prev_gyro_rad_s = gyro_rad;
            self.prev_r_rel = r_rel_meas;
            self.last_obs_tick = obs.tick;
            self.last_meas_tick = obs.measurement_tick;
            self.initialized = true;
            return;
        }

        let elapsed = obs.last_turn_ticks;
        if elapsed == 0 {
            self.prev_gyro_rad_s = gyro_rad;
            self.last_obs_tick = obs.tick;
            self.last_meas_tick = obs.measurement_tick;
            return;
        }

        let turn_dt = (elapsed as f64) * dt;
        let obs_dw = sub3(&gyro_rad, &self.prev_gyro_rad_s);
        let (exp_force_imp_b, exp_torque_imp_b, exp_dp_b, exp_abs_tau) =
            self.expected_last_turn_kinematics(brief, elapsed);
        let obs_torque_imp = mat3_vec(&brief.nominal_inertia_kg_m2, &obs_dw);
        let err_tau = sub3(&obs_torque_imp, &exp_torque_imp_b);
        let err_tau_norm = norm3(&err_tau);

        // --- Step A: Update attitude & target-rate Kalman filter ---
        let has_fresh_meas = obs.measurement_tick > self.last_meas_tick;
        let meas_dt = if has_fresh_meas {
            ((obs.measurement_tick - self.last_meas_tick) as f64) * dt
        } else {
            0.0
        };

        if obs.idealised {
            let rel_rate_rad = [
                obs.rel_rate_body_deg_s[0] * DEG_TO_RAD,
                obs.rel_rate_body_deg_s[1] * DEG_TO_RAD,
                obs.rel_rate_body_deg_s[2] * DEG_TO_RAD,
            ];
            let wd_b = sub3(&gyro_rad, &rel_rate_rad);
            let wd_d = mat3_vec(&r_rel_meas, &wd_b);
            for k in 0..3 {
                self.kf_att[k].att = att_meas_rad[k];
                self.kf_att[k].omega_d = if brief.orbital_dynamics { wd_d[k] } else { 0.0 };
            }
        } else if has_fresh_meas {
            // Average body gyro rate during turn (pulses happen at start of turn, so
            // gyro jumps quickly near start and coasts at end value).
            let max_on = max_on_ticks(&self.last_cmd, elapsed);
            let pulse_frac = if elapsed > 0 {
                (max_on as f64) / (elapsed as f64)
            } else {
                0.0
            };
            let w_end_weight = (1.0 - 0.5 * pulse_frac).clamp(0.5, 1.0);
            let avg_gyro = [
                (1.0 - w_end_weight) * self.prev_gyro_rad_s[0] + w_end_weight * gyro_rad[0],
                (1.0 - w_end_weight) * self.prev_gyro_rad_s[1] + w_end_weight * gyro_rad[1],
                (1.0 - w_end_weight) * self.prev_gyro_rad_s[2] + w_end_weight * gyro_rad[2],
            ];
            let euler_rates_gyro =
                euler_321_rates(self.kf_att[0].att, self.kf_att[1].att, &avg_gyro);
            let s_att = 0.17 * DEG_TO_RAD;
            let r_att = s_att * s_att;
            let s_gyro = 0.015 * DEG_TO_RAD;
            let q_att = (s_gyro * meas_dt) * (s_gyro * meas_dt) + 1e-10;
            let s_wd = 0.008 * DEG_TO_RAD;
            let q_wd = s_wd * s_wd * meas_dt;
            for k in 0..3 {
                self.kf_att[k].predict_and_update(&AttStep {
                    dt: meas_dt,
                    d_att_gyro: euler_rates_gyro[k] * meas_dt,
                    q_att,
                    q_wd,
                    z_att: att_meas_rad[k],
                    r_var: r_att,
                    estimate_wd: brief.orbital_dynamics,
                });
            }
        }

        let r_rel_est = euler_321_to_mat(self.kf_att[0].att, self.kf_att[1].att, self.kf_att[2].att);
        let r_ring_d_est = mat3_vec(&r_rel_est, &brief.geometry.chaser_ring_body_m);
        let z_cg_d_clean = sub3(&d_ring_meas, &r_ring_d_est);

        // --- Step B: Update position/velocity Kalman filter ---
        if obs.idealised {
            let rel_rate_rad = [
                obs.rel_rate_body_deg_s[0] * DEG_TO_RAD,
                obs.rel_rate_body_deg_s[1] * DEG_TO_RAD,
                obs.rel_rate_body_deg_s[2] * DEG_TO_RAD,
            ];
            let omega_rel_d = mat3_vec(&r_rel_est, &rel_rate_rad);
            let v_ring = [
                obs.closing_speed_m_s,
                obs.lateral_velocity_d_m_s[0],
                obs.lateral_velocity_d_m_s[1],
            ];
            let v_cg = sub3(&v_ring, &cross3(&omega_rel_d, &r_ring_d_est));
            for k in 0..3 {
                self.kf_pos[k].x = z_cg_d_clean[k];
                self.kf_pos[k].v = v_cg[k];
            }
        } else if has_fresh_meas {
            let r_mid = avg_rot_approx(&self.prev_r_rel, &r_rel_est);
            let dv_cmd_d = scale3(&mat3_vec(&r_mid, &exp_force_imp_b), 1.0 / brief.nominal_mass_kg);
            let dp_cmd_d = mat3_vec(&r_mid, &exp_dp_b);

            let a_env_d = if brief.orbital_dynamics {
                let p_cg_prev = [self.kf_pos[0].x, self.kf_pos[1].x, self.kf_pos[2].x];
                let v_cg_prev = [self.kf_pos[0].v, self.kf_pos[1].v, self.kf_pos[2].v];
                let omega_d_d = [
                    self.kf_att[0].omega_d,
                    self.kf_att[1].omega_d,
                    self.kf_att[2].omega_d,
                ];
                env_accel_in_d(brief, obs, &r_mid, &omega_d_d, &p_cg_prev, &v_cg_prev)
            } else {
                [0.0; 3]
            };

            let (var_los, var_lat) = pos_meas_variances(obs.range_m, false);
            let r_vars = [var_los, var_lat, var_lat];
            let qa_base = if brief.orbital_dynamics {
                6e-4
            } else if matches!(self.stuck_state, StuckIdState::Locked { .. }) {
                3e-3
            } else {
                3e-4
            };
            for k in 0..3 {
                let dx_known = dp_cmd_d[k] + 0.5 * a_env_d[k] * meas_dt * meas_dt;
                let dv_known = dv_cmd_d[k] + a_env_d[k] * meas_dt;
                let q_vel = sq(0.06 * dv_cmd_d[k]) + sq(qa_base * meas_dt);
                let q_pos = 0.25 * q_vel * meas_dt * meas_dt;
                self.kf_pos[k].predict_and_update(&KalmanStep {
                    dt: meas_dt,
                    dx_known,
                    dv_known,
                    q_pos,
                    q_vel,
                    z: z_cg_d_clean[k],
                    r_var: r_vars[k],
                });
            }
        }

        // --- Step C: Fault detection & identification ---
        if let ProbeState::SingleJet { jet, partner } = self.probe_state {
            self.probe_state = ProbeState::None;
            let ticks_used = min_u32(self.last_cmd.on_ticks[jet as usize], elapsed);
            if ticks_used >= brief.min_pulse_ticks {
                let (_, j_tau) = jet_wrench(brief, jet as usize);
                let j_imp = scale3(&j_tau, (ticks_used as f64) * dt);
                let j_imp_norm = norm3(&j_imp);
                // Project observed torque impulse onto expected jet torque impulse.
                let proj = dot3(&obs_torque_imp, &j_imp) / max_f64(j_imp_norm, 1e-9);
                if proj < 0.45 * j_imp_norm {
                    self.healthy[jet as usize] = false;
                } else if let Some(p) = partner {
                    // `jet` proved healthy; immediately verify `partner`.
                    self.probe_state = ProbeState::SingleJet {
                        jet: p,
                        partner: None,
                    };
                }
            }
            self.probe_cooldown_until_tick = obs.tick.saturating_add(40);
        } else if !self.warmup_done {
            self.warmup_done = true;
            // A single stuck-on jet over 0.3 s produces 800 * 0.3 = 240 N m s
            // (>10 sigma above 0.01 deg/s gyro noise).
            if err_tau_norm > 0.45 * 800.0 * turn_dt {
                let (cands, cnt) = candidates_for_torque(&err_tau);
                if cnt > 0 {
                    let mut win = StuckIdWindow::empty();
                    win.candidates = cands;
                    win.count = cnt;
                    win.tested_opp = cands[0] ^ 1;
                    win.start_tick = obs.tick;
                    win.times[0] = 0.0;
                    win.meas_cg_d[0] = z_cg_d_clean;
                    win.num_samples = 1;
                    self.stuck_win = win;
                    self.stuck_state = StuckIdState::Testing;
                }
            }
        } else {
            let mut next_stuck = self.stuck_state;
            if matches!(self.stuck_state, StuckIdState::Testing) {
                let r_mid = avg_rot_approx(&self.prev_r_rel, &r_rel_est);
                // Integrate each candidate's predicted translational kinematics over `turn_dt`.
                let steer_dp_b = self.steering_only_dp_dv(brief, elapsed);
                let steer_dv_d =
                    scale3(&mat3_vec(&r_mid, &steer_dp_b.0), 1.0 / brief.nominal_mass_kg);
                let steer_dp_d = mat3_vec(&r_mid, &steer_dp_b.1);
                let (f_opp_b, _) = jet_wrench(brief, self.stuck_win.tested_opp as usize);
                let opp_ticks =
                    min_u32(self.last_cmd.on_ticks[self.stuck_win.tested_opp as usize], elapsed);
                let opp_dt = (opp_ticks as f64) * dt;

                let idx = self.stuck_win.num_samples;
                if idx < STUCK_ID_MAX_SAMPLES {
                    let prev_idx = idx - 1;
                    let t_now = ((obs.tick.saturating_sub(self.stuck_win.start_tick)) as f64) * dt;
                    self.stuck_win.times[idx] = t_now;
                    self.stuck_win.meas_cg_d[idx] = z_cg_d_clean;

                    for ci in 0..(self.stuck_win.count as usize) {
                        let c_jet = self.stuck_win.candidates[ci] as usize;
                        let (f_c_b, _) = jet_wrench(brief, c_jet);
                        // Stuck jet fires for full `turn_dt`; opposite fires for `opp_dt` from start.
                        let a_c_d =
                            scale3(&mat3_vec(&r_mid, &f_c_b), 1.0 / brief.nominal_mass_kg);
                        let a_opp_d =
                            scale3(&mat3_vec(&r_mid, &f_opp_b), 1.0 / brief.nominal_mass_kg);

                        let dv_c = add3(
                            &scale3(&a_c_d, turn_dt),
                            &add3(&scale3(&a_opp_d, opp_dt), &steer_dv_d),
                        );
                        let dp_opp = scale3(&a_opp_d, opp_dt * (turn_dt - 0.5 * opp_dt));
                        let dp_c = add3(
                            &scale3(&a_c_d, 0.5 * turn_dt * turn_dt),
                            &add3(&dp_opp, &steer_dp_d),
                        );

                        for k in 0..3 {
                            self.stuck_win.pred_dp_d[ci][idx][k] =
                                self.stuck_win.pred_dp_d[ci][prev_idx][k]
                                    + self.stuck_win.pred_dv_d[ci][k] * turn_dt
                                    + dp_c[k];
                            self.stuck_win.pred_dv_d[ci][k] += dv_c[k];
                        }
                    }
                    self.stuck_win.num_samples = idx + 1;
                }

                let test_dt = ((obs.tick.saturating_sub(self.stuck_win.start_tick)) as f64) * dt;
                if test_dt >= 10.0 || self.stuck_win.num_samples >= STUCK_ID_MAX_SAMPLES {
                    // Pick candidate whose subtracted trajectory best fits a straight line p0 + v0*t!
                    let (best_ci, best_p0, best_v0) = best_stuck_candidate(&self.stuck_win);
                    let best_j = self.stuck_win.candidates[best_ci];
                    let last = self.stuck_win.num_samples - 1;
                    let t_end = self.stuck_win.times[last];
                    // Seed Kalman filter directly from the high-SNR 10 s trajectory fit!
                    let (var_los, var_lat) = pos_meas_variances(obs.range_m, false);
                    let var_p = [var_los * 0.25, var_lat * 0.25, var_lat * 0.25];
                    for k in 0..3 {
                        let p_end = best_p0[k]
                            + best_v0[k] * t_end
                            + self.stuck_win.pred_dp_d[best_ci][last][k];
                        let v_end = best_v0[k] + self.stuck_win.pred_dv_d[best_ci][k];
                        self.kf_pos[k].reset(p_end, v_end, var_p[k], 0.0025);
                    }
                    next_stuck = StuckIdState::Locked {
                        jet: best_j,
                        candidates: self.stuck_win.candidates,
                        count: self.stuck_win.count,
                        res_force_b: [0.0; 3],
                        res_ticks: 0,
                    };
                }
            } else if let StuckIdState::Locked {
                jet,
                candidates,
                count,
                mut res_force_b,
                mut res_ticks,
            } = self.stuck_state
            {
                // Self-correcting guard: if Kalman velocity innovation shows persistent >300 N
                // unmodeled force matching another torque-equivalent candidate, switch cleanly.
                if has_fresh_meas && meas_dt > 0.2 {
                    let r_mid = avg_rot_approx(&self.prev_r_rel, &r_rel_est);
                    let z_v_d = sub3(
                        &z_cg_d_clean,
                        &[self.kf_pos[0].x, self.kf_pos[1].x, self.kf_pos[2].x],
                    );
                    // Approximate residual force from position innovation over dt^2:
                    let a_innov_d = scale3(&z_v_d, 2.0 / max_f64(meas_dt * meas_dt, 0.25));
                    let f_innov_b =
                        scale3(&mat3_t_vec(&r_mid, &a_innov_d), brief.nominal_mass_kg);
                    let a = 0.08;
                    for k in 0..3 {
                        res_force_b[k] = (1.0 - a) * res_force_b[k] + a * f_innov_b[k];
                    }
                    res_ticks = res_ticks.saturating_add(u64::from(elapsed));
                    if res_ticks > 2_500 && norm3(&res_force_b) > 320.0 {
                        let (f_cur, _) = jet_wrench(brief, jet as usize);
                        let est_true_f = add3(&f_cur, &res_force_b);
                        let mut best_j = jet;
                        let mut best_d = norm3(&sub3(&est_true_f, &f_cur));
                        for &c in candidates.iter().take(count as usize) {
                            let (fc, _) = jet_wrench(brief, c as usize);
                            let d = norm3(&sub3(&est_true_f, &fc));
                            if d + 120.0 < best_d {
                                best_d = d;
                                best_j = c;
                            }
                        }
                        if best_j != jet {
                            next_stuck = StuckIdState::Locked {
                                jet: best_j,
                                candidates,
                                count,
                                res_force_b: [0.0; 3],
                                res_ticks: 0,
                            };
                        } else {
                            next_stuck = StuckIdState::Locked {
                                jet,
                                candidates,
                                count,
                                res_force_b,
                                res_ticks,
                            };
                        }
                    } else {
                        next_stuck = StuckIdState::Locked {
                            jet,
                            candidates,
                            count,
                            res_force_b,
                            res_ticks,
                        };
                    }
                }
            }
            self.stuck_state = next_stuck;

            // --- Step D: Tier 5 failed-off detection via high-SNR probe ---
            let tau_thresh = max_f64(0.24 * exp_abs_tau, 72.0);
            let suspicious = matches!(self.stuck_state, StuckIdState::None)
                && obs.tick >= self.probe_cooldown_until_tick
                && (err_tau_norm > tau_thresh || (obs.actuator_alarm && err_tau_norm > 42.0));
            if suspicious {
                let mut best_jet: Option<u8> = None;
                let mut best_rem = err_tau_norm;
                let mut second_jet: Option<u8> = None;

                for j in 0..NUM_JETS {
                    if !self.healthy[j] {
                        continue;
                    }
                    let ticks_j = min_u32(self.last_cmd.on_ticks[j], elapsed);
                    if ticks_j < brief.min_pulse_ticks {
                        continue;
                    }
                    let (_, j_tau) = jet_wrench(brief, j);
                    let j_imp = scale3(&j_tau, (ticks_j as f64) * dt);
                    // Only consider jets whose missing impulse is substantial.
                    if norm3(&j_imp) < 28.0 {
                        continue;
                    }
                    let rem = norm3(&add3(&err_tau, &j_imp));
                    if rem < 0.45 * err_tau_norm {
                        if rem + 1e-6 < best_rem {
                            if let Some(prev) = best_jet {
                                if (best_rem - rem).abs() < 18.0 {
                                    second_jet = Some(prev);
                                } else {
                                    second_jet = None;
                                }
                            }
                            best_rem = rem;
                            best_jet = Some(j as u8);
                        } else if (rem - best_rem).abs() < 18.0 {
                            second_jet = Some(j as u8);
                        }
                    }
                }

                if let Some(j) = best_jet {
                    // Always confirm via a clean 30-tick (120 N m s, ~9 sigma) single-jet probe
                    // so noisy Tiers 3/6 NEVER suffer false positives.
                    self.probe_state = ProbeState::SingleJet {
                        jet: j,
                        partner: second_jet,
                    };
                }
            }
        }

        self.prev_gyro_rad_s = gyro_rad;
        self.prev_r_rel = r_rel_est;
        self.last_obs_tick = obs.tick;
        if has_fresh_meas {
            self.last_meas_tick = obs.measurement_tick;
        }
    }

    fn steering_only_dp_dv(&self, brief: &PublicBrief, elapsed: u32) -> ([f64; 3], [f64; 3]) {
        let dt = brief.dt_s;
        let turn_dt = (elapsed as f64) * dt;
        let stuck_opp = self.stuck_opposite_jet();
        let mut f_imp = [0.0; 3];
        let mut dp = [0.0; 3];
        for j in 0..NUM_JETS {
            if stuck_opp == Some(j as u8) || !self.healthy[j] {
                continue;
            }
            let ticks_j = min_u32(self.last_cmd.on_ticks[j], elapsed);
            if ticks_j == 0 {
                continue;
            }
            let dur = (ticks_j as f64) * dt;
            let (fj, _) = jet_wrench(brief, j);
            let lever_t = turn_dt - 0.5 * dur;
            for k in 0..3 {
                let imp_k = fj[k] * dur;
                f_imp[k] += imp_k;
                dp[k] += (imp_k / brief.nominal_mass_kg) * lever_t;
            }
        }
        (f_imp, dp)
    }

    fn expected_last_turn_kinematics(
        &self,
        brief: &PublicBrief,
        elapsed: u32,
    ) -> ([f64; 3], [f64; 3], [f64; 3], f64) {
        let dt = brief.dt_s;
        let turn_dt = (elapsed as f64) * dt;
        let mut f_imp = [0.0; 3];
        let mut t_imp = [0.0; 3];
        let mut dp = [0.0; 3];
        let mut abs_tau_sum = 0.0;
        let stuck_guess = self.stuck_jet_guess();
        for j in 0..NUM_JETS {
            let ticks_j = if stuck_guess == Some(j as u8) {
                elapsed
            } else if !self.healthy[j] {
                0
            } else {
                min_u32(self.last_cmd.on_ticks[j], elapsed)
            };
            if ticks_j == 0 {
                continue;
            }
            let dur = (ticks_j as f64) * dt;
            let (fj, tj) = jet_wrench(brief, j);
            abs_tau_sum += norm3(&tj) * dur;
            let lever_t = turn_dt - 0.5 * dur;
            for k in 0..3 {
                let imp_k = fj[k] * dur;
                f_imp[k] += imp_k;
                t_imp[k] += tj[k] * dur;
                dp[k] += (imp_k / brief.nominal_mass_kg) * lever_t;
            }
        }
        (f_imp, t_imp, dp, abs_tau_sum)
    }

    fn compute_command(&mut self, brief: &PublicBrief, obs: &PilotDisplay) -> Command {
        let dt = brief.dt_s;
        let period = max_u32(brief.sensor_period_ticks, 1);

        // Turn 0: 0.3 s warm-up coast so gyro cleanly detects any Tier 4 stuck-on thruster.
        if !self.warmup_done {
            return Command {
                on_ticks: [0; NUM_JETS],
                coast_ticks: min_u32(60, brief.max_turn_ticks),
            };
        }

        // High-SNR single-jet probe for Tier 5 failed-off confirmation (30 ticks = 120 N m s).
        if let ProbeState::SingleJet { jet, .. } = self.probe_state {
            let mut cmd = Command::default();
            let pulse = max_u32(brief.min_pulse_ticks, 30);
            cmd.on_ticks[jet as usize] = pulse;
            cmd.coast_ticks = align_to_period(pulse + 10, period, brief.max_turn_ticks)
                .saturating_sub(pulse);
            return cmd;
        }

        let stuck_opp = self.stuck_opposite_jet();
        let stuck_jet = self.stuck_jet_guess();
        let is_tier4 = stuck_opp.is_some();

        let mut avail = self.healthy;
        if let Some(j) = stuck_jet {
            avail[j as usize] = false;
            avail[(j ^ 1) as usize] = false;
        }

        let att_est = [self.kf_att[0].att, self.kf_att[1].att, self.kf_att[2].att];
        let r_rel = euler_321_to_mat(att_est[0], att_est[1], att_est[2]);
        let gyro_rad = [
            obs.body_gyro_deg_s[0] * DEG_TO_RAD,
            obs.body_gyro_deg_s[1] * DEG_TO_RAD,
            obs.body_gyro_deg_s[2] * DEG_TO_RAD,
        ];
        let omega_d_d = if brief.orbital_dynamics {
            [
                self.kf_att[0].omega_d,
                self.kf_att[1].omega_d,
                self.kf_att[2].omega_d,
            ]
        } else {
            [0.0; 3]
        };
        let omega_d_b = mat3_t_vec(&r_rel, &omega_d_d);
        let omega_rel_b = sub3(&gyro_rad, &omega_d_b);

        // During Tier 4 identification window (10 s), hold continuous counterburn and
        // gently damp attitude with pure couples (zero translational force) every 0.5 s.
        if matches!(self.stuck_state, StuckIdState::Testing) {
            let turn_ticks = align_to_period(100, period, brief.max_turn_ticks);
            let mut dw = [0.0; 3];
            for k in 0..3 {
                let w_des = (-0.22 * att_est[k]).clamp(-0.025, 0.025);
                dw[k] = 0.75 * (w_des - omega_rel_b[k]);
            }
            let torque_imp = mat3_vec(&brief.nominal_inertia_kg_m2, &dw);
            return build_allocated_command(
                brief,
                &avail,
                stuck_opp,
                [0.0; 3],
                torque_imp,
                turn_ticks,
                period,
            );
        }

        let p_cg_d = [self.kf_pos[0].x, self.kf_pos[1].x, self.kf_pos[2].x];
        let v_cg_d = [self.kf_pos[0].v, self.kf_pos[1].v, self.kf_pos[2].v];
        let r_ring_d = mat3_vec(&r_rel, &brief.geometry.chaser_ring_body_m);
        let d_ring_est = add3(&p_cg_d, &r_ring_d);

        let range = -d_ring_est[0];
        let dy = d_ring_est[1];
        let dz = d_ring_est[2];
        let lat_err = libm::hypot(dy, dz);
        let lat_spd = libm::hypot(v_cg_d[1], v_cg_d[2]);
        let max_att_deg = max3_abs(
            att_est[0] * RAD_TO_DEG,
            att_est[1] * RAD_TO_DEG,
            att_est[2] * RAD_TO_DEG,
        );
        let max_rate_deg_s = max3_abs(
            omega_rel_b[0] * RAD_TO_DEG,
            omega_rel_b[1] * RAD_TO_DEG,
            omega_rel_b[2] * RAD_TO_DEG,
        );

        let hold250_done = obs.holds_completed[0];
        let hold30_done = obs.holds_completed[1];
        let hold10_done = obs.holds_completed[2];

        // On noisy tiers, let the position/velocity Kalman filter settle for 2 seconds
        // before doing large translational burns (while damping attitude immediately).
        let vel_settled = obs.idealised || obs.tick >= 400;

        let (v_close_des, k_lat, v_lat_cap, raw_turn_ticks, in_terminal_glide) =
            if !hold250_done && range > 240.0 {
                // Phase 1: settle at 250 m hold.
                let dist = range - brief.holds[0].range_m;
                let v_x = braking_velocity(dist, 0.70, 0.018, 0.20);
                let in_box = dist.abs() < 1.4
                    && lat_err < 2.2
                    && v_cg_d[0].abs() < 0.06
                    && lat_spd < 0.06
                    && max_rate_deg_s < 0.25;
                let tt = if in_box { 240 } else { 200 };
                (v_x, 0.07, 0.30, tt, false)
            } else if !hold30_done && range > 25.0 {
                // Phase 2: cruise 250 m -> 30 m hold.
                let dist = range - brief.holds[1].range_m;
                let v_max = if is_tier4 {
                    1.15
                } else if brief.orbital_dynamics {
                    0.85
                } else {
                    1.00
                };
                let a_brake = if is_tier4 { 0.022 } else { 0.016 };
                let v_x = if max_att_deg > 7.0 || (range < 220.0 && lat_err > 5.0) {
                    0.0
                } else {
                    braking_velocity(dist, v_max, a_brake, 0.20)
                };
                let in_box = dist.abs() < 0.65
                    && lat_err < 0.65
                    && v_cg_d[0].abs() < 0.045
                    && lat_spd < 0.045
                    && max_rate_deg_s < 0.20;
                let tt = if in_box {
                    240
                } else if dist > 35.0 && max_att_deg < 2.0 && lat_err < 1.5 {
                    if brief.orbital_dynamics { 300 } else { 480 }
                } else {
                    240
                };
                (v_x, 0.09, 0.35, tt, false)
            } else if !hold10_done && range > 8.0 {
                // Phase 3: approach 30 m -> 10 m hold.
                let dist = range - brief.holds[2].range_m;
                let v_max = if is_tier4 { 0.48 } else { 0.38 };
                let v_x = braking_velocity(dist, v_max, 0.010, 0.18);
                let in_box = dist.abs() < 0.30
                    && lat_err < 0.25
                    && v_cg_d[0].abs() < 0.035
                    && lat_spd < 0.035
                    && max_rate_deg_s < 0.15;
                let tt = if in_box { 240 } else { 200 };
                (v_x, 0.12, 0.20, tt, false)
            } else if range > 2.2 {
                // Phase 4: precision alignment from 10 m down to 2.2 m.
                let aligned = max_att_deg < 1.3
                    && max_rate_deg_s < 0.12
                    && lat_err < 0.05
                    && lat_spd < 0.022;
                let v_x = if aligned {
                    (0.075 + 0.03 * (range - 2.2)).clamp(0.075, 0.22)
                } else if range > 4.0 {
                    0.045
                } else {
                    0.0
                };
                (v_x, 0.20, 0.12, 160, false)
            } else {
                // Phase 5: final terminal contact glide (`range <= 2.2 m`).
                let ready_for_contact = max_att_deg < 1.5
                    && max_rate_deg_s < 0.10
                    && lat_err < 0.045
                    && lat_spd < 0.020
                    && (0.062..=0.088).contains(&v_cg_d[0]);
                let glide_now = range < 0.85 && ready_for_contact;
                let tt = if glide_now { 300 } else { 120 };
                (0.075, 0.28, 0.06, tt, glide_now)
            };

        let turn_ticks = align_to_period(raw_turn_ticks, period, brief.max_turn_ticks);

        if in_terminal_glide {
            return pure_coast_or_counterburn(stuck_opp, turn_ticks);
        }

        let v_des_d = [
            v_close_des,
            (-k_lat * dy).clamp(-v_lat_cap, v_lat_cap),
            (-k_lat * dz).clamp(-v_lat_cap, v_lat_cap),
        ];

        let turn_s = (turn_ticks as f64) * dt;
        let a_env_d = if brief.orbital_dynamics {
            env_accel_in_d(brief, obs, &r_rel, &omega_d_d, &p_cg_d, &v_cg_d)
        } else {
            [0.0; 3]
        };

        // Velocity error in D plus half-turn feedforward (midpoint of coast).
        let dv_cmd_d = if vel_settled {
            [
                (v_des_d[0] - v_cg_d[0]) - a_env_d[0] * turn_s,
                (v_des_d[1] - v_cg_d[1]) - a_env_d[1] * turn_s,
                (v_des_d[2] - v_cg_d[2]) - a_env_d[2] * turn_s,
            ]
        } else {
            [0.0; 3]
        };

        // Range-scaled deadband prevents wasting propellant chasing residual filter noise.
        let (dv_db_x, dv_db_lat) = if obs.idealised {
            if range < 12.0 {
                (0.004, 0.003)
            } else {
                (0.015, 0.012)
            }
        } else if range < 12.0 {
            (0.006, 0.005)
        } else if range < 50.0 {
            (0.018, 0.015)
        } else {
            (0.035, 0.030)
        };

        let dv_filtered_d = [
            if dv_cmd_d[0].abs() < dv_db_x {
                0.0
            } else {
                dv_cmd_d[0]
            },
            if dv_cmd_d[1].abs() < dv_db_lat {
                0.0
            } else {
                dv_cmd_d[1]
            },
            if dv_cmd_d[2].abs() < dv_db_lat {
                0.0
            } else {
                dv_cmd_d[2]
            },
        ];

        let dv_body = mat3_t_vec(&r_rel, &dv_filtered_d);
        let force_imp_b = scale3(&dv_body, brief.nominal_mass_kg);

        // Attitude PD controller.
        let (k_att, w_cap_rad, att_db_deg, rate_db_deg_s) = if range < 12.0 {
            (0.28, 0.6 * DEG_TO_RAD, 0.16, 0.025)
        } else {
            (0.22, 1.2 * DEG_TO_RAD, 0.40, 0.045)
        };
        let mut dw_cmd_b = [0.0; 3];
        for k in 0..3 {
            let err_deg = att_est[k] * RAD_TO_DEG;
            let rate_deg_s = omega_rel_b[k] * RAD_TO_DEG;
            if err_deg.abs() < att_db_deg && rate_deg_s.abs() < rate_db_deg_s {
                dw_cmd_b[k] = 0.0;
            } else {
                let w_des = (-k_att * att_est[k]).clamp(-w_cap_rad, w_cap_rad);
                let dw = w_des - omega_rel_b[k];
                dw_cmd_b[k] = 0.85 * dw;
            }
        }
        let iw = mat3_vec(&brief.nominal_inertia_kg_m2, &gyro_rad);
        let gyro_coupling = cross3(&gyro_rad, &iw);
        let mut torque_imp_b = mat3_vec(&brief.nominal_inertia_kg_m2, &dw_cmd_b);
        for k in 0..3 {
            torque_imp_b[k] += gyro_coupling[k] * turn_s;
        }

        build_allocated_command(
            brief,
            &avail,
            stuck_opp,
            force_imp_b,
            torque_imp_b,
            turn_ticks,
            period,
        )
    }
}

impl Pilot for ClassicalPilot {
    fn decide(&mut self, brief: &PublicBrief, obs: &PilotDisplay) -> Command {
        self.update_estimators(brief, obs);
        let cmd = self.compute_command(brief, obs);
        self.last_cmd = cmd;
        cmd
    }
}

/// Deterministic random-command negative-control baseline.
#[derive(Clone, Copy, Debug)]
pub struct RandomPilot {
    rng: u64,
}

impl RandomPilot {
    /// Constructs a deterministic random pilot from `seed`.
    pub fn new(seed: u64) -> Self {
        Self { rng: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.rng = self.rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

impl Pilot for RandomPilot {
    fn decide(&mut self, brief: &PublicBrief, _obs: &PilotDisplay) -> Command {
        let mut cmd = Command::default();
        let num_jets = (self.next_u64() % 4) as usize;
        let max_pulse = min_u32(60, brief.max_turn_ticks);
        let mut max_on: u32 = 0;
        for _ in 0..num_jets {
            let jet = (self.next_u64() % (NUM_JETS as u64)) as usize;
            let span = max_pulse
                .saturating_sub(brief.min_pulse_ticks)
                .saturating_add(1);
            let pulse = brief.min_pulse_ticks + ((self.next_u64() % u64::from(span)) as u32);
            cmd.on_ticks[jet] = pulse;
            if pulse > max_on {
                max_on = pulse;
            }
        }
        let rem = brief.max_turn_ticks.saturating_sub(max_on);
        if rem > 0 {
            let cap = min_u32(rem, 300);
            let coast = 1 + ((self.next_u64() % u64::from(cap)) as u32);
            cmd.coast_ticks = coast;
        } else if max_on == 0 {
            cmd.coast_ticks = min_u32(20, brief.max_turn_ticks);
        }
        cmd
    }
}

fn best_stuck_candidate(win: &StuckIdWindow) -> (usize, [f64; 3], [f64; 3]) {
    let n = win.num_samples;
    let nf = n as f64;
    let mut sum_t = 0.0;
    let mut sum_t2 = 0.0;
    for &t in win.times.iter().take(n) {
        sum_t += t;
        sum_t2 += t * t;
    }
    let denom = max_f64(nf * sum_t2 - sum_t * sum_t, 1e-12);

    let mut best_ci = 0_usize;
    let mut best_sse = f64::INFINITY;
    let mut best_p0 = [0.0; 3];
    let mut best_v0 = [0.0; 3];

    for ci in 0..(win.count as usize) {
        let mut sse = 0.0;
        let mut p0 = [0.0; 3];
        let mut v0 = [0.0; 3];
        for k in 0..3 {
            let mut sum_y = 0.0;
            let mut sum_ty = 0.0;
            for i in 0..n {
                let y = win.meas_cg_d[i][k] - win.pred_dp_d[ci][i][k];
                let t = win.times[i];
                sum_y += y;
                sum_ty += t * y;
            }
            let slope = (nf * sum_ty - sum_t * sum_y) / denom;
            let intercept = (sum_y - slope * sum_t) / nf;
            p0[k] = intercept;
            v0[k] = slope;
            for i in 0..n {
                let y = win.meas_cg_d[i][k] - win.pred_dp_d[ci][i][k];
                let r = y - (intercept + slope * win.times[i]);
                sse += r * r;
            }
        }
        if sse < best_sse {
            best_sse = sse;
            best_ci = ci;
            best_p0 = p0;
            best_v0 = v0;
        }
    }
    (best_ci, best_p0, best_v0)
}

fn env_accel_in_d(
    brief: &PublicBrief,
    obs: &PilotDisplay,
    r_rel: &[[f64; 3]; 3],
    omega_d_d: &[f64; 3],
    p_cg_d: &[f64; 3],
    v_cg_d: &[f64; 3],
) -> [f64; 3] {
    let r_com_d = add3(&brief.geometry.target_ring_in_d_m, p_cg_d);
    let a_coriolis = scale3(&cross3(omega_d_d, v_cg_d), -2.0);
    let a_centrif = scale3(&cross3(omega_d_d, &cross3(omega_d_d, &r_com_d)), -1.0);
    let a_cw = if let Some(hb) = obs.hill_basis_in_body {
        let er_d = mat3_vec(r_rel, &hb.e_r_body);
        let dot = dot3(&er_d, &r_com_d);
        let n2 = brief.orbit_mean_motion_rad_s * brief.orbit_mean_motion_rad_s;
        [
            n2 * (3.0 * er_d[0] * dot - r_com_d[0]),
            n2 * (3.0 * er_d[1] * dot - r_com_d[1]),
            n2 * (3.0 * er_d[2] * dot - r_com_d[2]),
        ]
    } else {
        [0.0; 3]
    };
    add3(&a_cw, &add3(&a_coriolis, &a_centrif))
}

fn pos_meas_variances(range_m: f64, idealised: bool) -> (f64, f64) {
    if idealised {
        return (1e-8, 1e-8);
    }
    let r_eff = if range_m > 1.0 { range_m } else { 1.0 };
    let sig_los = max_f64(-0.033_52 + 0.038_58 * libm::pow(r_eff, 0.24), 0.005) + 0.004;
    let sig_lat = max_f64(0.000_750_2 + 0.000_509_5 * r_eff, 0.002) + 0.006;
    (sig_los * sig_los, sig_lat * sig_lat)
}

fn euler_321_rates(roll: f64, pitch: f64, w_b: &[f64; 3]) -> [f64; 3] {
    let (sr, cr) = (libm::sin(roll), libm::cos(roll));
    let cp = libm::cos(pitch);
    let safe_cp = if cp.abs() < 0.1 {
        if cp >= 0.0 { 0.1 } else { -0.1 }
    } else {
        cp
    };
    let tp = libm::sin(pitch) / safe_cp;
    let term = w_b[1] * sr + w_b[2] * cr;
    [
        w_b[0] + term * tp,
        w_b[1] * cr - w_b[2] * sr,
        term / safe_cp,
    ]
}

fn avg_rot_approx(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut m = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = 0.5 * (a[i][j] + b[i][j]);
        }
    }
    m
}

fn wrap_pi(mut a: f64) -> f64 {
    let two_pi = 2.0 * core::f64::consts::PI;
    while a > core::f64::consts::PI {
        a -= two_pi;
    }
    while a < -core::f64::consts::PI {
        a += two_pi;
    }
    a
}

fn align_to_period(ticks: u32, period: u32, max_turn: u32) -> u32 {
    let p = max_u32(period, 1);
    let clamped = min_u32(ticks, max_turn);
    let aligned = clamped.div_ceil(p) * p;
    if aligned <= max_turn {
        max_u32(aligned, p)
    } else {
        max_u32((max_turn / p) * p, 1)
    }
}

fn sq(x: f64) -> f64 {
    x * x
}

fn max_f64(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

fn min_f64(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}

fn max_on_ticks(cmd: &Command, elapsed: u32) -> u32 {
    let mut m = 0;
    for &t in &cmd.on_ticks {
        let u = min_u32(t, elapsed);
        if u > m {
            m = u;
        }
    }
    m
}

fn pure_coast_or_counterburn(stuck_opp: Option<u8>, turn_ticks: u32) -> Command {
    let mut cmd = Command::default();
    if let Some(opp) = stuck_opp {
        cmd.on_ticks[opp as usize] = turn_ticks;
        cmd.coast_ticks = 0;
    } else {
        cmd.coast_ticks = turn_ticks;
    }
    cmd
}

/// Optimal 1-parameter L1 propellant-minimizing 6-DOF wrench allocator for the
/// 4-pod placeholder layout, respecting unavailable/faulted thrusters and an
/// optional continuous counterburn jet (`stuck_opp`).
fn build_allocated_command(
    brief: &PublicBrief,
    avail: &[bool; NUM_JETS],
    stuck_opp: Option<u8>,
    force_imp_b: [f64; 3],
    torque_imp_b: [f64; 3],
    target_turn_ticks: u32,
    period: u32,
) -> Command {
    let dt = brief.dt_s;
    let f_nom = brief.nominal_thrusters[0].force;
    let min_ticks = brief.min_pulse_ticks;
    let max_turn = brief.max_turn_ticks;

    let max_steer_ticks = min_u32(max_u32(target_turn_ticks, min_ticks), 240);
    let max_pod_imp = (max_steer_ticks as f64) * dt * f_nom;

    // --- Block 1: Axial (Fx, Ty, Tz) via pods 0..4: (0,1), (4,5), (8,9), (12,13) ---
    let axial_pairs: [(usize, usize); 4] = [(0, 1), (4, 5), (8, 9), (12, 13)];
    let mut a_lo = [0.0_f64; 4];
    let mut a_hi = [0.0_f64; 4];
    for (k, &(pos_j, neg_j)) in axial_pairs.iter().enumerate() {
        a_hi[k] = if avail[pos_j] { max_pod_imp } else { 0.0 };
        a_lo[k] = if avail[neg_j] { -max_pod_imp } else { 0.0 };
    }
    let p_imp = solve_axial_block(force_imp_b[0], torque_imp_b[1], torque_imp_b[2], a_lo, a_hi);

    // --- Block 2: Tangential (Fy, Fz, Tx) via pods 0..4: (2,3), (6,7), (10,11), (14,15) ---
    let tang_pairs: [(usize, usize); 4] = [(2, 3), (6, 7), (10, 11), (14, 15)];
    let mut t_lo = [0.0_f64; 4];
    let mut t_hi = [0.0_f64; 4];
    for (k, &(pos_j, neg_j)) in tang_pairs.iter().enumerate() {
        t_hi[k] = if avail[pos_j] { max_pod_imp } else { 0.0 };
        t_lo[k] = if avail[neg_j] { -max_pod_imp } else { 0.0 };
    }
    let q_imp = solve_tangential_block(force_imp_b[1], force_imp_b[2], torque_imp_b[0], t_lo, t_hi);

    let mut cmd = Command::default();
    let tick_imp = f_nom * dt;

    let mut apply_pod = |pos_j: usize, neg_j: usize, imp: f64| {
        let ticks_f = imp.abs() / tick_imp;
        let ticks = quantize_pulse_ticks(ticks_f, min_ticks, max_steer_ticks);
        if ticks > 0 {
            if imp > 0.0 && avail[pos_j] {
                cmd.on_ticks[pos_j] = ticks;
            } else if imp < 0.0 && avail[neg_j] {
                cmd.on_ticks[neg_j] = ticks;
            }
        }
    };

    for (k, &(pos_j, neg_j)) in axial_pairs.iter().enumerate() {
        apply_pod(pos_j, neg_j, p_imp[k]);
    }
    for (k, &(pos_j, neg_j)) in tang_pairs.iter().enumerate() {
        apply_pod(pos_j, neg_j, q_imp[k]);
    }

    let mut max_on: u32 = 0;
    for &t in &cmd.on_ticks {
        if t > max_on {
            max_on = t;
        }
    }

    let raw_total = min_u32(max_u32(target_turn_ticks, max_on), max_turn);
    let total_ticks = align_to_period(raw_total, period, max_turn);
    let total_ticks = max_u32(total_ticks, max_on);

    if let Some(opp) = stuck_opp {
        let dur = max_u32(total_ticks, min_ticks);
        cmd.on_ticks[opp as usize] = min_u32(dur, max_turn);
        cmd.coast_ticks = 0;
    } else if max_on == 0 {
        cmd.coast_ticks = max_u32(1, total_ticks);
    } else {
        cmd.coast_ticks = total_ticks.saturating_sub(max_on);
    }
    cmd
}

/// Solves `p0+p1+p2+p3 = jx`, `2(p2-p3) = ly`, `2(p1-p0) = lz` minimizing L1 norm
/// subject to box bounds `[lo[k], hi[k]]`. Always preserves `(ly, lz)` torque
/// priority and clamps `jx` to the exact torque-feasible range if saturated.
fn solve_axial_block(jx: f64, ly: f64, lz: f64, lo: [f64; 4], hi: [f64; 4]) -> [f64; 4] {
    // First clamp torques (lz, ly) to what pods (0,1) and (2,3) can physically produce.
    let lz_min = 2.0 * (lo[1] - hi[0]);
    let lz_max = 2.0 * (hi[1] - lo[0]);
    let lz = lz.clamp(lz_min, lz_max);

    let ly_min = 2.0 * (lo[2] - hi[3]);
    let ly_max = 2.0 * (hi[2] - lo[3]);
    let ly = ly.clamp(ly_min, ly_max);

    // Feasible alpha = p0 + p1 preserving exact lz.
    let a_lo_01 = max_f64(2.0 * lo[0] + 0.5 * lz, 2.0 * lo[1] - 0.5 * lz);
    let a_hi_01 = min_f64(2.0 * hi[0] + 0.5 * lz, 2.0 * hi[1] - 0.5 * lz);

    // Feasible beta = p2 + p3 preserving exact ly.
    let b_lo_23 = max_f64(2.0 * lo[2] - 0.5 * ly, 2.0 * lo[3] + 0.5 * ly);
    let b_hi_23 = min_f64(2.0 * hi[2] - 0.5 * ly, 2.0 * hi[3] + 0.5 * ly);

    // Clamp axial force impulse jx = alpha + beta to the exact torque-preserving range.
    let jx = jx.clamp(a_lo_01 + b_lo_23, a_hi_01 + b_hi_23);

    let a_min = max_f64(a_lo_01, jx - b_hi_23);
    let a_max = min_f64(a_hi_01, jx - b_lo_23);

    let eval = |alpha: f64| -> [f64; 4] {
        [
            (0.5 * (alpha - 0.5 * lz)).clamp(lo[0], hi[0]),
            (0.5 * (alpha + 0.5 * lz)).clamp(lo[1], hi[1]),
            (0.5 * (jx - alpha + 0.5 * ly)).clamp(lo[2], hi[2]),
            (0.5 * (jx - alpha - 0.5 * ly)).clamp(lo[3], hi[3]),
        ]
    };

    if a_min > a_max {
        return eval(0.5 * (a_min + a_max));
    }

    let cands = [
        a_min,
        a_max,
        (0.5 * jx).clamp(a_min, a_max),
        (0.5 * lz).clamp(a_min, a_max),
        (-0.5 * lz).clamp(a_min, a_max),
        (jx + 0.5 * ly).clamp(a_min, a_max),
        (jx - 0.5 * ly).clamp(a_min, a_max),
    ];
    let mut best_p = eval(cands[0]);
    let mut best_cost = l1_4(&best_p);
    for &a in &cands[1..] {
        let p = eval(a);
        let cost = l1_4(&p);
        if cost < best_cost {
            best_cost = cost;
            best_p = p;
        }
    }
    best_p
}

/// Solves `q0+q1 = jz`, `q2+q3 = jy`, `2(q0-q1) + 2(q3-q2) = lx` minimizing L1 norm
/// subject to box bounds `[lo[k], hi[k]]`. Always preserves roll torque `lx` priority
/// and scales `(jy, jz)` to the maximum exact torque-feasible magnitude if saturated.
fn solve_tangential_block(jy: f64, jz: f64, lx: f64, lo: [f64; 4], hi: [f64; 4]) -> [f64; 4] {
    let lx_min = 2.0 * ((lo[0] - hi[1]) + (lo[3] - hi[2]));
    let lx_max = 2.0 * ((hi[0] - lo[1]) + (hi[3] - lo[2]));
    let lx = lx.clamp(lx_min, lx_max);

    let bounds = |fy: f64, fz: f64| -> (f64, f64) {
        let b_min = max4(
            2.0 * lo[0] - fz,
            fz - 2.0 * hi[1],
            2.0 * lo[2] - fy + 0.5 * lx,
            fy + 0.5 * lx - 2.0 * hi[3],
        );
        let b_max = min4(
            2.0 * hi[0] - fz,
            fz - 2.0 * lo[1],
            2.0 * hi[2] - fy + 0.5 * lx,
            fy + 0.5 * lx - 2.0 * lo[3],
        );
        (b_min, b_max)
    };

    let (mut jy_f, mut jz_f) = (jy, jz);
    let (mut b_min, mut b_max) = bounds(jy_f, jz_f);

    if b_min > b_max {
        // Binary search maximum scale s in [0, 1] keeping exact roll torque lx feasible.
        let mut s_lo = 0.0;
        let mut s_hi = 1.0;
        for _ in 0..16 {
            let s_mid = 0.5 * (s_lo + s_hi);
            let (lo_m, hi_m) = bounds(s_mid * jy, s_mid * jz);
            if lo_m <= hi_m {
                s_lo = s_mid;
            } else {
                s_hi = s_mid;
            }
        }
        jy_f = s_lo * jy;
        jz_f = s_lo * jz;
        let (lo_f, hi_f) = bounds(jy_f, jz_f);
        b_min = lo_f;
        b_max = hi_f;
        if b_min > b_max {
            let mid = 0.5 * (b_min + b_max);
            b_min = mid;
            b_max = mid;
        }
    }

    let eval = |beta: f64| -> [f64; 4] {
        [
            (0.5 * (jz_f + beta)).clamp(lo[0], hi[0]),
            (0.5 * (jz_f - beta)).clamp(lo[1], hi[1]),
            (0.5 * (jy_f - 0.5 * lx + beta)).clamp(lo[2], hi[2]),
            (0.5 * (jy_f + 0.5 * lx - beta)).clamp(lo[3], hi[3]),
        ]
    };

    let cands = [
        b_min,
        b_max,
        (0.25 * lx).clamp(b_min, b_max),
        (-jz_f).clamp(b_min, b_max),
        jz_f.clamp(b_min, b_max),
        (0.5 * lx - jy_f).clamp(b_min, b_max),
        (0.5 * lx + jy_f).clamp(b_min, b_max),
    ];
    let mut best_q = eval(cands[0]);
    let mut best_cost = l1_4(&best_q);
    for &b in &cands[1..] {
        let q = eval(b);
        let cost = l1_4(&q);
        if cost < best_cost {
            best_cost = cost;
            best_q = q;
        }
    }
    best_q
}

fn quantize_pulse_ticks(ticks_f: f64, min_ticks: u32, max_ticks: u32) -> u32 {
    if !ticks_f.is_finite() || ticks_f < 0.55 * (min_ticks as f64) {
        return 0;
    }
    let rounded = libm::round(ticks_f) as u32;
    if rounded < min_ticks {
        min_ticks
    } else if rounded > max_ticks {
        max_ticks
    } else {
        rounded
    }
}

fn braking_velocity(dist: f64, v_max: f64, a_brake: f64, k_near: f64) -> f64 {
    let abs_d = dist.abs();
    let v_sqrt = libm::sqrt(2.0 * a_brake * abs_d);
    let v_lin = k_near * abs_d;
    let mag = if v_sqrt < v_lin { v_sqrt } else { v_lin };
    let clamped = if mag < v_max { mag } else { v_max };
    if dist >= 0.0 { clamped } else { -clamped }
}

fn candidates_for_torque(tau: &[f64; 3]) -> ([u8; 4], u8) {
    let ax = tau[0].abs();
    let ay = tau[1].abs();
    let az = tau[2].abs();
    if ax >= ay && ax >= az {
        if tau[0] >= 0.0 {
            ([2, 7, 11, 14], 4)
        } else {
            ([3, 6, 10, 15], 4)
        }
    } else if ay >= az {
        if tau[1] >= 0.0 {
            ([8, 13, 0, 0], 2)
        } else {
            ([9, 12, 0, 0], 2)
        }
    } else if tau[2] >= 0.0 {
        ([1, 4, 0, 0], 2)
    } else {
        ([0, 5, 0, 0], 2)
    }
}

fn jet_wrench(brief: &PublicBrief, j: usize) -> ([f64; 3], [f64; 3]) {
    let t = &brief.nominal_thrusters[j];
    let f = [
        t.force * t.direction[0],
        t.force * t.direction[1],
        t.force * t.direction[2],
    ];
    let tau = cross3(&t.position, &f);
    (f, tau)
}

fn euler_321_to_mat(roll: f64, pitch: f64, yaw: f64) -> [[f64; 3]; 3] {
    let (sr, cr) = (libm::sin(roll), libm::cos(roll));
    let (sp, cp) = (libm::sin(pitch), libm::cos(pitch));
    let (sy, cy) = (libm::sin(yaw), libm::cos(yaw));
    [
        [cy * cp, cy * sp * sr - sy * cr, cy * sp * cr + sy * sr],
        [sy * cp, sy * sp * sr + cy * cr, sy * sp * cr - cy * sr],
        [-sp, cp * sr, cp * cr],
    ]
}

fn mat3_vec(m: &[[f64; 3]; 3], v: &[f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn mat3_t_vec(m: &[[f64; 3]; 3], v: &[f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2],
        m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2],
        m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2],
    ]
}

fn add3(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub3(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale3(v: &[f64; 3], s: f64) -> [f64; 3] {
    [v[0] * s, v[1] * s, v[2] * s]
}

fn dot3(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm3(v: &[f64; 3]) -> f64 {
    libm::sqrt(dot3(v, v))
}

fn l1_4(v: &[f64; 4]) -> f64 {
    v[0].abs() + v[1].abs() + v[2].abs() + v[3].abs()
}

fn max3_abs(a: f64, b: f64, c: f64) -> f64 {
    let ab = if a.abs() > b.abs() { a.abs() } else { b.abs() };
    if ab > c.abs() { ab } else { c.abs() }
}

fn max4(a: f64, b: f64, c: f64, d: f64) -> f64 {
    let m1 = if a > b { a } else { b };
    let m2 = if c > d { c } else { d };
    if m1 > m2 { m1 } else { m2 }
}

fn min4(a: f64, b: f64, c: f64, d: f64) -> f64 {
    let m1 = if a < b { a } else { b };
    let m2 = if c < d { c } else { d };
    if m1 < m2 { m1 } else { m2 }
}

fn min_u32(a: u32, b: u32) -> u32 {
    if a < b { a } else { b }
}

fn max_u32(a: u32, b: u32) -> u32 {
    if a > b { a } else { b }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axial_allocator_preserves_exact_torque_with_missing_pod_and_saturation() {
        // Pod 0 unavailable (e.g., stuck-on pod reserved).
        let lo = [0.0, -480.0, -480.0, -480.0];
        let hi = [0.0, 480.0, 480.0, 480.0];
        let p = solve_axial_block(10_000.0, 120.0, -80.0, lo, hi);
        let ly = 2.0 * (p[2] - p[3]);
        let lz = 2.0 * (p[1] - p[0]);
        assert!((ly - 120.0).abs() < 1e-9, "pitch torque mismatch: {ly}");
        assert!((lz - (-80.0)).abs() < 1e-9, "yaw torque mismatch: {lz}");
        for k in 0..4 {
            assert!(p[k] >= lo[k] - 1e-9 && p[k] <= hi[k] + 1e-9);
        }
    }

    #[test]
    fn tangential_allocator_preserves_exact_roll_torque_with_missing_pod_and_saturation() {
        // Pod 0 tangential unavailable; huge lateral force + roll torque requested.
        let lo = [0.0, -480.0, -480.0, -480.0];
        let hi = [0.0, 480.0, 480.0, 480.0];
        let q = solve_tangential_block(5_000.0, 5_000.0, 150.0, lo, hi);
        let lx = 2.0 * (q[0] - q[1]) + 2.0 * (q[3] - q[2]);
        assert!((lx - 150.0).abs() < 1e-6, "roll torque mismatch: {lx}");
        for k in 0..4 {
            assert!(q[k] >= lo[k] - 1e-9 && q[k] <= hi[k] + 1e-9);
        }
        // Must still achieve substantial positive lateral impulse rather than zeroing out.
        assert!(q[0] + q[1] > 100.0 && q[2] + q[3] > 100.0);
    }

    #[test]
    fn candidates_for_torque_returns_expected_jet_sets() {
        let (c_pos_x, n_pos_x) = candidates_for_torque(&[800.0, 0.0, 0.0]);
        assert_eq!(n_pos_x, 4);
        assert_eq!(c_pos_x, [2, 7, 11, 14]);
        let (c_neg_z, n_neg_z) = candidates_for_torque(&[0.0, 0.0, -800.0]);
        assert_eq!(n_neg_z, 2);
        assert_eq!(&c_neg_z[..2], &[0, 5]);
    }
}
