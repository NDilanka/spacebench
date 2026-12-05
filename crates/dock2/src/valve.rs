//! First-order solenoid valve lag, Minimum Impulse Bit (MIB), and thrust
//! tail-off dynamics with exact analytical per-tick impulse integration.
//!
//! # Dynamics
//! For a thruster valve commanded ON (`u = 1`) or OFF (`u = 0`), normalized
//! chamber thrust fraction `f(t) in [0, 1]` follows the first-order ODE:
//! - Valve ON  (`u = 1`): `tau_rise * df/dt + f = 1`
//! - Valve OFF (`u = 0`): `tau_fall * df/dt + f = 0`
//!
//! Over one simulation tick `[0, dt]`, the analytical end-of-tick state and
//! exact integrated impulse are:
//! - If ON:
//!   `f(dt) = 1 - (1 - f0) * exp(-dt / tau_rise)`
//!   `I_tick = F_nom * (dt - tau_rise * (1 - f0) * (1 - exp(-dt / tau_rise)))`
//! - If OFF:
//!   `f(dt) = f0 * exp(-dt / tau_fall)`
//!   `I_tick = F_nom * tau_fall * f0 * (1 - exp(-dt / tau_fall))`
//!
//! # Exact MIB Conservation Theorem
//! For a single pulse of duration `T_on` starting from `f(0) = 0` followed by
//! tail-off to `t -> infinity`:
//! ```text
//! I_total = F_nom * T_on + F_nom * (tau_fall - tau_rise) * (1 - exp(-T_on / tau_rise))
//! ```
//! When `tau_rise == tau_fall` (calibrated symmetric response), the startup
//! impulse deficit equals the tail-off impulse identically, so
//! `I_total == F_nom * T_on` (`14.0 N s` at `400 N x 0.035 s`) exact to binary64
//! rounding!

use crate::draco::NUM_DRACO;
use spacebench_env::constants::{DRACO_THRUST_VAC_N, ESTIMATE_DRACO_MIN_ON_TIME_S};

/// Solenoid valve & chamber transient parameters (`ESTIMATE`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValveParams {
    /// Nominal steady-state vacuum thrust per Draco (N). `PRIMARY-SOURCED` (`400 N`).
    pub nominal_thrust_n: f64,
    /// First-order opening / chamber rise time constant `tau_rise` (s). `ESTIMATE`.
    pub tau_rise_s: f64,
    /// First-order closing / dribble-volume tail-off time constant `tau_fall` (s). `ESTIMATE`.
    pub tau_fall_s: f64,
    /// Minimum commanded valve on-time (s). `ESTIMATE` (`0.035 s` = 7 ticks).
    pub min_on_time_s: f64,
}

impl ValveParams {
    /// Calibrated symmetric first-order Draco valve model (`tau_rise = tau_fall = 0.005 s`,
    /// exact `14.0 N s` MIB at `0.035 s`). `ESTIMATE` time constants.
    pub const DRACO_CALIBRATED_SYMMETRIC: Self = Self {
        nominal_thrust_n: DRACO_THRUST_VAC_N,
        tau_rise_s: 0.005,
        tau_fall_s: 0.005,
        min_on_time_s: ESTIMATE_DRACO_MIN_ON_TIME_S,
    };

    /// Asymmetric Draco valve model (`tau_rise = 0.004 s`, `tau_fall = 0.006 s`)
    /// modeling propellant dribble-volume tail-off excess. `ESTIMATE`.
    pub const DRACO_ASYMMETRIC_TAILOFF: Self = Self {
        nominal_thrust_n: DRACO_THRUST_VAC_N,
        tau_rise_s: 0.004,
        tau_fall_s: 0.006,
        min_on_time_s: ESTIMATE_DRACO_MIN_ON_TIME_S,
    };

    /// Closed-form total impulse (N s) of an isolated pulse of duration `t_on_s`
    /// starting from rest (`f = 0`) including infinite tail-off.
    pub fn closed_form_pulse_impulse(&self, t_on_s: f64) -> f64 {
        if t_on_s <= 0.0 {
            return 0.0;
        }
        let rise_factor = if self.tau_rise_s > 0.0 {
            1.0 - libm::exp(-t_on_s / self.tau_rise_s)
        } else {
            1.0
        };
        self.nominal_thrust_n * t_on_s
            + self.nominal_thrust_n * (self.tau_fall_s - self.tau_rise_s) * rise_factor
    }
}

/// Instantaneous normalized thrust fraction `f_j in [0, 1]` for all 16 Draco thrusters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValveBankState {
    /// Current chamber thrust fraction `f_j` at tick boundary for each thruster `0..16`.
    pub fraction: [f64; NUM_DRACO],
}

impl Default for ValveBankState {
    fn default() -> Self {
        Self::new()
    }
}

impl ValveBankState {
    /// All 16 valves closed with zero residual chamber pressure.
    pub const fn new() -> Self {
        Self {
            fraction: [0.0; NUM_DRACO],
        }
    }

    /// Advances all 16 valves by one tick `dt` under command bitmask `commanded_mask`,
    /// returning `(effective_throttles, total_impulse_n_s)`.
    ///
    /// `effective_throttles[j] = I_j / (F_nom * dt)` is the exact tick-averaged
    /// normalized thrust fraction so applying `effective_throttles` for `dt`
    /// delivers the exact analytical ODE impulse over the tick.
    pub fn step_tick(
        &mut self,
        commanded_mask: u32,
        params: &ValveParams,
        dt: f64,
    ) -> ([f64; NUM_DRACO], f64) {
        let mut avg_throttles = [0.0_f64; NUM_DRACO];
        let mut total_impulse = 0.0_f64;

        for j in 0..NUM_DRACO {
            let on = (commanded_mask & (1_u32 << j)) != 0;
            let f0 = self.fraction[j];
            let (f1, avg_f) = if on {
                if params.tau_rise_s <= 0.0 {
                    (1.0, 1.0)
                } else {
                    let e = libm::exp(-dt / params.tau_rise_s);
                    let one_minus_e = 1.0 - e;
                    let f_next = 1.0 - (1.0 - f0) * e;
                    let avg = 1.0 - (params.tau_rise_s / dt) * (1.0 - f0) * one_minus_e;
                    (f_next, avg)
                }
            } else if f0 == 0.0 || params.tau_fall_s <= 0.0 {
                (0.0, 0.0)
            } else {
                let e = libm::exp(-dt / params.tau_fall_s);
                let one_minus_e = 1.0 - e;
                let f_next = f0 * e;
                let avg = (params.tau_fall_s / dt) * f0 * one_minus_e;
                // Clamp sub-1e-16 tail to exact zero to avoid denormal float slowdowns:
                let f_clean = if f_next < 1e-16 { 0.0 } else { f_next };
                (f_clean, avg)
            };
            self.fraction[j] = f1;
            avg_throttles[j] = avg_f;
            total_impulse += avg_f * params.nominal_thrust_n * dt;
        }

        (avg_throttles, total_impulse)
    }
}
