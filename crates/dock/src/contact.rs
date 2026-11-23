//! Replaceable first-contact pass rule module (`DESIGN.md` sections 4.2 and 11).
//!
//! Default implementation adopts the International Docking System Standard
//! (IDSS), Revision F, Table 3.3.1.1-2 recommended reference contact conditions,
//! including vector-sum pitch/yaw limits and Note 1 (resultant lateral velocity
//! at vehicle CG). These are the standard's design conditions, not verified
//! Dragon flight limits.

use crate::frames::RelativeKinematics;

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
        let _ = (self, sample);
        todo!("order 2.2: implement IdssRevFRule::evaluate")
    }
}

/// Builds a [`ContactSample`] from exact moving-port [`RelativeKinematics`].
pub fn sample_from_kinematics(
    tick: u64,
    fraction: f64,
    kin: &RelativeKinematics,
) -> ContactSample {
    let _ = (tick, fraction, kin);
    todo!("order 2.2: implement sample_from_kinematics")
}
