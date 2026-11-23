//! Replaceable first-contact pass rule module (`DESIGN.md` sections 4.2 and 11).
//!
//! Default implementation adopts the International Docking System Standard
//! (IDSS), Revision F, Table 3.3.1.1-2 recommended reference contact conditions,
//! including vector-sum pitch/yaw limits and Note 1 (resultant lateral velocity
//! at vehicle CG). These are the standard's design conditions, not verified
//! Dragon flight limits.

use crate::frames::{RelativeKinematics, quat_to_euler_321};

const RAD_TO_DEG: f64 = 180.0 / core::f64::consts::PI;

/// Minimum closing speed at first contact (m/s), inclusive.
pub const IDSS_MIN_CLOSING_SPEED_M_S: f64 = 0.05;

/// Maximum closing speed at first contact (m/s), inclusive.
pub const IDSS_MAX_CLOSING_SPEED_M_S: f64 = 0.10;

/// Maximum resultant lateral speed at vehicle CG (m/s), inclusive (IDSS Note 1).
pub const IDSS_MAX_LATERAL_SPEED_M_S: f64 = 0.04;

/// Maximum vector-sum pitch/yaw angular rate (deg/s), inclusive.
pub const IDSS_MAX_PITCH_YAW_RATE_DEG_S: f64 = 0.20;

/// Maximum absolute roll angular rate (deg/s), inclusive.
pub const IDSS_MAX_ROLL_RATE_DEG_S: f64 = 0.20;

/// Maximum radial lateral offset of active ring centre from passive axis (m),
/// inclusive (IDSS Note 4).
pub const IDSS_MAX_LATERAL_OFFSET_M: f64 = 0.10;

/// Maximum vector-sum 3-2-1 pitch/yaw misalignment angle (deg), inclusive.
pub const IDSS_MAX_PITCH_YAW_ANGLE_DEG: f64 = 4.0;

/// Maximum absolute 3-2-1 roll misalignment angle (deg), inclusive.
pub const IDSS_MAX_ROLL_ANGLE_DEG: f64 = 4.0;

/// True kinematic quantities captured at the instant of first ring contact.
/// Saved in episode metrics so alternative pass rules can be evaluated offline.
///
/// Angular rates `{roll, pitch, yaw}_rate_deg_s` are the components of
/// `omega_rel_d` (relative angular velocity expressed in passive docking frame
/// `D` axes `[x, y, z]`) converted to deg/s. Both ring radial lateral speed
/// and IDSS Note 1 vehicle CG resultant lateral speed are recorded and checked
/// against [`IDSS_MAX_LATERAL_SPEED_M_S`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactSample {
    /// Tick index whose interval `[tick, tick + 1]` contained first contact.
    pub tick: u64,
    /// Deterministic sub-tick fraction in `[0.0, 1.0]` of first contact.
    pub fraction: f64,
    /// Closing speed `+u_ring_d[0]` (m/s).
    pub closing_speed_m_s: f64,
    /// Resultant lateral speed norm `sqrt(u_ring_d[1]^2 + u_ring_d[2]^2)` at active ring (m/s).
    pub ring_lateral_speed_m_s: f64,
    /// Resultant lateral speed norm `sqrt(u_cg_d[1]^2 + u_cg_d[2]^2)` at chaser CG (m/s, IDSS Note 1).
    pub cg_lateral_speed_m_s: f64,
    /// Radial lateral offset norm `sqrt(dy^2 + dz^2)` at active ring centre (m).
    pub ring_lateral_offset_m: f64,
    /// Relative 3-2-1 pitch angle (deg).
    pub pitch_deg: f64,
    /// Relative 3-2-1 yaw angle (deg).
    pub yaw_deg: f64,
    /// Relative 3-2-1 roll angle (deg).
    pub roll_deg: f64,
    /// Relative pitch rate `omega_rel_d[1]` (deg/s).
    pub pitch_rate_deg_s: f64,
    /// Relative yaw rate `omega_rel_d[2]` (deg/s).
    pub yaw_rate_deg_s: f64,
    /// Relative roll rate `omega_rel_d[0]` (deg/s).
    pub roll_rate_deg_s: f64,
}

/// Bit-for-bit record of which IDSS contact limits were violated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FailedLimits {
    pub closing_too_slow: bool,
    pub closing_too_fast: bool,
    pub ring_lateral_speed: bool,
    pub cg_lateral_speed: bool,
    pub lateral_offset: bool,
    pub pitch_yaw_angle: bool,
    pub roll_angle: bool,
    pub pitch_yaw_rate: bool,
    pub roll_rate: bool,
}

/// Pass/fail verdict returned by a [`ContactRule`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContactVerdict {
    /// `true` iff every contact limit passed (and all sample inputs are finite).
    pub passed: bool,
    /// Per-limit violation flags.
    pub failed: FailedLimits,
}

/// Replaceable pass-rule boundary (`DESIGN.md` section 11).
///
/// Implementations used with deterministic replay must be stateless and
/// deterministic, returning a stable `rule_id()` committed into `config_hash`.
pub trait ContactRule {
    /// Stable 64-bit rule identifier committed into episode configuration hashes.
    fn rule_id(&self) -> u64;

    /// Evaluates a true first-contact sample and returns a pass/fail verdict.
    fn evaluate(&self, sample: &ContactSample) -> ContactVerdict;
}

/// Stable identifier for [`IdssRevFRule`].
pub const IDSS_REV_F_RULE_ID: u64 = 0x4944_5353_5245_5646;

/// Default Build Step 2 pass rule implementing IDSS Rev F Table 3.3.1.1-2
/// (vector-sum pitch/yaw limits and both ring and Note 1 CG lateral speed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IdssRevFRule;

impl ContactRule for IdssRevFRule {
    fn rule_id(&self) -> u64 {
        let _ = self;
        IDSS_REV_F_RULE_ID
    }

    fn evaluate(&self, sample: &ContactSample) -> ContactVerdict {
        let _ = self;
        let closing_too_slow =
            !sample.closing_speed_m_s.is_finite() || sample.closing_speed_m_s < IDSS_MIN_CLOSING_SPEED_M_S;
        let closing_too_fast =
            !sample.closing_speed_m_s.is_finite() || sample.closing_speed_m_s > IDSS_MAX_CLOSING_SPEED_M_S;
        let ring_lateral_speed = !sample.ring_lateral_speed_m_s.is_finite()
            || sample.ring_lateral_speed_m_s > IDSS_MAX_LATERAL_SPEED_M_S;
        let cg_lateral_speed = !sample.cg_lateral_speed_m_s.is_finite()
            || sample.cg_lateral_speed_m_s > IDSS_MAX_LATERAL_SPEED_M_S;
        let lateral_offset = !sample.ring_lateral_offset_m.is_finite()
            || sample.ring_lateral_offset_m > IDSS_MAX_LATERAL_OFFSET_M;
        let pitch_yaw_angle = !sample.pitch_deg.is_finite()
            || !sample.yaw_deg.is_finite()
            || libm::hypot(sample.pitch_deg, sample.yaw_deg) > IDSS_MAX_PITCH_YAW_ANGLE_DEG;
        let roll_angle = !sample.roll_deg.is_finite()
            || sample.roll_deg.abs() > IDSS_MAX_ROLL_ANGLE_DEG;
        let pitch_yaw_rate = !sample.pitch_rate_deg_s.is_finite()
            || !sample.yaw_rate_deg_s.is_finite()
            || libm::hypot(sample.pitch_rate_deg_s, sample.yaw_rate_deg_s)
                > IDSS_MAX_PITCH_YAW_RATE_DEG_S;
        let roll_rate = !sample.roll_rate_deg_s.is_finite()
            || sample.roll_rate_deg_s.abs() > IDSS_MAX_ROLL_RATE_DEG_S;

        let failed = FailedLimits {
            closing_too_slow,
            closing_too_fast,
            ring_lateral_speed,
            cg_lateral_speed,
            lateral_offset,
            pitch_yaw_angle,
            roll_angle,
            pitch_yaw_rate,
            roll_rate,
        };
        let passed = sample.fraction.is_finite()
            && !closing_too_slow
            && !closing_too_fast
            && !ring_lateral_speed
            && !cg_lateral_speed
            && !lateral_offset
            && !pitch_yaw_angle
            && !roll_angle
            && !pitch_yaw_rate
            && !roll_rate;

        ContactVerdict { passed, failed }
    }
}

/// Builds a [`ContactSample`] from exact moving-port [`RelativeKinematics`].
pub fn sample_from_kinematics(
    tick: u64,
    fraction: f64,
    kin: &RelativeKinematics,
) -> ContactSample {
    let euler = quat_to_euler_321(&kin.q_rel_body_to_d);
    ContactSample {
        tick,
        fraction,
        closing_speed_m_s: kin.u_ring_d[0],
        ring_lateral_speed_m_s: libm::hypot(kin.u_ring_d[1], kin.u_ring_d[2]),
        cg_lateral_speed_m_s: libm::hypot(
            kin.cg_lateral_velocity_d[0],
            kin.cg_lateral_velocity_d[1],
        ),
        ring_lateral_offset_m: libm::hypot(kin.d_ring_d[1], kin.d_ring_d[2]),
        pitch_deg: euler.pitch_rad * RAD_TO_DEG,
        yaw_deg: euler.yaw_rad * RAD_TO_DEG,
        roll_deg: euler.roll_rad * RAD_TO_DEG,
        pitch_rate_deg_s: kin.omega_rel_d[1] * RAD_TO_DEG,
        yaw_rate_deg_s: kin.omega_rel_d[2] * RAD_TO_DEG,
        roll_rate_deg_s: kin.omega_rel_d[0] * RAD_TO_DEG,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nominal_sample() -> ContactSample {
        ContactSample {
            tick: 100,
            fraction: 0.5,
            closing_speed_m_s: 0.08,
            ring_lateral_speed_m_s: 0.01,
            cg_lateral_speed_m_s: 0.01,
            ring_lateral_offset_m: 0.02,
            pitch_deg: 1.0,
            yaw_deg: 1.0,
            roll_deg: 1.0,
            pitch_rate_deg_s: 0.05,
            yaw_rate_deg_s: 0.05,
            roll_rate_deg_s: 0.05,
        }
    }

    #[test]
    fn idss_vector_sum_fails_when_pitch_and_yaw_are_both_3_deg() {
        let mut sample = nominal_sample();
        sample.pitch_deg = 3.0;
        sample.yaw_deg = 3.0; // vector sum = sqrt(18) = 4.24 deg > 4.0 deg
        let verdict = IdssRevFRule.evaluate(&sample);
        assert!(!verdict.passed);
        assert!(verdict.failed.pitch_yaw_angle);
    }

    #[test]
    fn idss_checks_both_ring_and_cg_lateral_speeds_and_rejects_nan() {
        let mut ring_only_fail = nominal_sample();
        ring_only_fail.ring_lateral_speed_m_s = 0.05;
        ring_only_fail.cg_lateral_speed_m_s = 0.036;
        let v1 = IdssRevFRule.evaluate(&ring_only_fail);
        assert!(!v1.passed);
        assert!(v1.failed.ring_lateral_speed);
        assert!(!v1.failed.cg_lateral_speed);

        let mut nan_sample = nominal_sample();
        nan_sample.pitch_deg = f64::NAN;
        let v2 = IdssRevFRule.evaluate(&nan_sample);
        assert!(!v2.passed);
        assert!(v2.failed.pitch_yaw_angle);
    }
}
