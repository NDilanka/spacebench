//! Photo-calibrated 16-Draco Dragon 2 thruster layout (`ESTIMATE` positions and
//! cant angles) and `#![no_std]` 6-DOF jet-selection thruster dispatcher.
//!
//! # Provenance
//! - Thruster count (`16`) and vacuum thrust (`400 N` / `90 lbf`): `PRIMARY-SOURCED`
//!   from SpaceX Dragon page (https://www.spacex.com/vehicles/dragon) and
//!   NASA-hosted SpaceX CRS-6 press kit (`DESIGN.md` §4.1).
//! - Layout topology (`4` forward nosecone bulkhead + `4 x 3` service-section
//!   thruster cavities): `ESTIMATE` from public NASA/SpaceX Crew Dragon exterior
//!   photographs; exact SpaceX coordinates and scarfed cant angles are proprietary
//!   and NEVER claimed exact.
//! - Jet-selection dispatcher concept: `PRIMARY-SOURCED` methodology from
//!   Madonna et al., *Aerospace* 2025, 12(8):708
//!   (https://www.mdpi.com/2226-4310/12/8/708).

use spacebench_core::{Thruster, Vec3, Wrench};
use spacebench_env::constants::DRACO_THRUST_VAC_N;
use spacebench_env::math::{vec_cross, vec_scale};

/// Number of Draco thrusters on Dragon 2 (`PRIMARY-SOURCED`: SpaceX Dragon page).
pub const NUM_DRACO: usize = 16;

/// Body-frame 6-DOF wrench `[Fx, Fy, Fz, Tx, Ty, Tz]` (N, N m).
pub type Wrench6 = [f64; 6];

/// Builds a `Thruster` from body-frame position and unit push direction.
fn make_draco(pos: Vec3, raw_dir: Vec3) -> Thruster {
    let n = libm::sqrt(raw_dir[0] * raw_dir[0] + raw_dir[1] * raw_dir[1] + raw_dir[2] * raw_dir[2]);
    Thruster {
        position: pos,
        direction: [raw_dir[0] / n, raw_dir[1] / n, raw_dir[2] / n],
        force: DRACO_THRUST_VAC_N,
    }
}

/// Returns the photo-calibrated 16-Draco Dragon 2 thruster table (`ESTIMATE`
/// coordinates & cant angles, `PRIMARY-SOURCED` `400 N` thrust and `16`-jet count).
///
/// Body frame: `+x` forward through active docking ring, `+y` starboard, `+z` dorsal;
/// origin at initial wet vehicle CoM.
///
/// - Indices `0..4`: Forward nosecone bulkhead quad (`x = +2.10 m`, `r = 1.05 m`,
///   azimuths `45, 135, 225, 315 deg`, exhaust canted `30 deg` outward from `+x`
///   for nosecone clearance -> primary `-x` braking + pitch/yaw authority).
/// - Indices `4..16`: Four aft service-section cavities (`x = -0.75 m`, `r = 1.85 m`,
///   quadrants at `0, 90, 180, 270 deg`), each housing 3 scarfed Dracos:
///   - `4 + 3*q + 0`: Aft-axial (`+x` closing push, canted `20 deg` outward for trunk clearance)
///   - `4 + 3*q + 1`: CW tangential/lateral (`-roll` + lateral translation, canted `15 deg` outward)
///   - `4 + 3*q + 2`: CCW tangential/lateral (`+roll` + lateral translation, canted `15 deg` outward)
pub fn dragon2_draco_layout() -> [Thruster; NUM_DRACO] {
    let deg = core::f64::consts::PI / 180.0;
    let zero = Thruster {
        position: [0.0; 3],
        direction: [1.0, 0.0, 0.0],
        force: DRACO_THRUST_VAC_N,
    };
    let mut out = [zero; NUM_DRACO];

    // 0..4: Forward nosecone quad (braking -x + pitch/yaw)
    let x_fwd = 2.10;
    let r_fwd = 1.05;
    let c_fwd = libm::cos(30.0 * deg);
    let s_fwd = libm::sin(30.0 * deg);
    for (idx, &az_deg) in [45.0_f64, 135.0, 225.0, 315.0].iter().enumerate() {
        let phi = az_deg * deg;
        let cp = libm::cos(phi);
        let sp = libm::sin(phi);
        let pos = [x_fwd, r_fwd * cp, r_fwd * sp];
        // Exhaust points (+c_fwd, +s_fwd*cp, +s_fwd*sp) -> push on hull is opposite:
        let push = [-c_fwd, -s_fwd * cp, -s_fwd * sp];
        out[idx] = make_draco(pos, push);
    }

    // 4..16: 4 service-section cavities x 3 Dracos each
    let x_aft = -0.75;
    let r_aft = 1.85;
    let c_ax = libm::cos(20.0 * deg);
    let s_ax = libm::sin(20.0 * deg);
    let c_tan = libm::cos(15.0 * deg);
    let s_tan = libm::sin(15.0 * deg);

    for (q, &az_deg) in [0.0_f64, 90.0, 180.0, 270.0].iter().enumerate() {
        let phi = az_deg * deg;
        let cp = libm::cos(phi);
        let sp = libm::sin(phi);
        // Outward radial unit u_r = (0, cp, sp); CCW tangential unit u_t = (0, -sp, cp)
        let pos = [x_aft, r_aft * cp, r_aft * sp];
        let base = 4 + 3 * q;

        // Aft-axial: exhaust (-c_ax, +s_ax*cp, +s_ax*sp) -> push (+c_ax, -s_ax*cp, -s_ax*sp)
        out[base] = make_draco(pos, [c_ax, -s_ax * cp, -s_ax * sp]);

        // CW thruster: push along (-u_t * c_tan - u_r * s_tan) -> -roll torque about +x
        let push_cw = [0.0, sp * c_tan - cp * s_tan, -cp * c_tan - sp * s_tan];
        out[base + 1] = make_draco(pos, push_cw);

        // CCW thruster: push along (+u_t * c_tan - u_r * s_tan) -> +roll torque about +x
        let push_ccw = [0.0, -sp * c_tan - cp * s_tan, cp * c_tan - sp * s_tan];
        out[base + 2] = make_draco(pos, push_ccw);
    }

    out
}

/// Computes the 6x16 wrench effectiveness matrix `B` about an arbitrary instantaneous
/// vehicle center-of-mass offset `com_offset_body_m` (m).
/// Column `j` is `[F_j; (r_j - com) x F_j]` for full thrust (`u_j = 1.0`).
pub fn effectiveness_matrix(
    thrusters: &[Thruster; NUM_DRACO],
    com_offset_body_m: &Vec3,
) -> [[f64; NUM_DRACO]; 6] {
    let mut b = [[0.0_f64; NUM_DRACO]; 6];
    for j in 0..NUM_DRACO {
        let t = &thrusters[j];
        let f = vec_scale(&t.direction, t.force);
        let arm = [
            t.position[0] - com_offset_body_m[0],
            t.position[1] - com_offset_body_m[1],
            t.position[2] - com_offset_body_m[2],
        ];
        let tau = vec_cross(&arm, &f);
        b[0][j] = f[0];
        b[1][j] = f[1];
        b[2][j] = f[2];
        b[3][j] = tau[0];
        b[4][j] = tau[1];
        b[5][j] = tau[2];
    }
    b
}

/// Evaluates the body-frame [`Wrench`] produced by continuous thruster throttle
/// fractions `u[j] in [0, 1]` about `com_offset_body_m`.
pub fn wrench_from_throttles(
    thrusters: &[Thruster; NUM_DRACO],
    com_offset_body_m: &Vec3,
    throttles: &[f64; NUM_DRACO],
) -> Wrench {
    let b = effectiveness_matrix(thrusters, com_offset_body_m);
    let mut w = [0.0_f64; 6];
    for j in 0..NUM_DRACO {
        let u = throttles[j];
        if u != 0.0 {
            for r in 0..6 {
                w[r] += b[r][j] * u;
            }
        }
    }
    Wrench {
        force: [w[0], w[1], w[2]],
        torque: [w[3], w[4], w[5]],
    }
}

/// Result of 6-DOF jet-selection thruster dispatching.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DispatchResult {
    /// Optimal continuous thruster duty cycles `u_j in [0.0, 1.0]`.
    pub duty_cycles: [f64; NUM_DRACO],
    /// Quantized per-thruster pulse durations in ticks (`0` or `>= min_pulse_ticks`).
    pub on_ticks: [u32; NUM_DRACO],
    /// Achieved continuous 6-DOF wrench `B * u` before MIB quantization.
    pub achieved_wrench: Wrench6,
    /// Relative weighted wrench residual `||W*(B*u - w_des)|| / ||W*w_des||`
    /// (or absolute `||W*(B*u - w_des)||` when `||W*w_des|| <= 1e-12`).
    pub relative_residual: f64,
}

/// Deterministic `#![no_std]` 6-DOF jet-selection thruster dispatcher.
///
/// Solves the bounded non-negative fuel-minimizing Lasso problem:
/// ```text
/// min_{0 <= u_j <= 1, u_j = 0 for failed jets}
///     0.5 * ||W * (B * u - w_des)||_2^2 + reg_l1 * sum(u_j) + 0.5 * reg_l2 * ||u||_2^2
/// ```
/// using deterministic cyclic coordinate descent (exact closed-form 1-D box-projected
/// update per jet, zero heap allocation, guaranteed monotonic objective decrease)
/// followed by Minimum Impulse Bit (`min_pulse_ticks`) pulse-width quantization over
/// `window_ticks`.
pub fn dispatch_wrench_6dof(
    thrusters: &[Thruster; NUM_DRACO],
    com_offset_body_m: &Vec3,
    desired_wrench: &Wrench6,
    failed_off_mask: u32,
    window_ticks: u32,
    min_pulse_ticks: u32,
) -> DispatchResult {
    let b = effectiveness_matrix(thrusters, com_offset_body_m);

    // Balance force (scale ~400 N) and torque (scale ~700 N m) identically in objective:
    let weights: [f64; 6] = [
        1.0 / 400.0,
        1.0 / 400.0,
        1.0 / 400.0,
        1.0 / 700.0,
        1.0 / 700.0,
        1.0 / 700.0,
    ];

    // Precompute weighted columns a_j = W * b_j and target y = W * w_des.
    let mut a = [[0.0_f64; NUM_DRACO]; 6];
    let mut diag = [0.0_f64; NUM_DRACO];
    let mut y = [0.0_f64; 6];
    for r in 0..6 {
        y[r] = weights[r] * desired_wrench[r];
        for j in 0..NUM_DRACO {
            let v = weights[r] * b[r][j];
            a[r][j] = v;
            diag[j] += v * v;
        }
    }

    // Fuel-minimizing L1 (sparse, prevents opposing jets firing) + tiny L2 stabilization:
    let reg_l1 = 1e-5_f64;
    let reg_l2 = 1e-7_f64;
    let mut u = [0.0_f64; NUM_DRACO];
    // Residual res = A * u - y (starts at -y since u = 0)
    let mut res = [-y[0], -y[1], -y[2], -y[3], -y[4], -y[5]];

    // 160 sweeps of cyclic coordinate descent on non-negative Lasso (u_j >= 0 => d/du (reg_l1*u) = reg_l1).
    for _sweep in 0..160_u32 {
        for j in 0..NUM_DRACO {
            if (failed_off_mask & (1_u32 << j)) != 0 {
                continue;
            }
            let denom = diag[j] + reg_l2;
            if denom <= 0.0 {
                continue;
            }
            let mut grad = reg_l1 + reg_l2 * u[j];
            for r in 0..6 {
                grad += a[r][j] * res[r];
            }
            let u_new = (u[j] - grad / denom).clamp(0.0, 1.0);
            let du = u_new - u[j];
            if du != 0.0 {
                u[j] = u_new;
                for r in 0..6 {
                    res[r] += a[r][j] * du;
                }
            }
        }
    }

    let mut achieved = [0.0_f64; 6];
    for j in 0..NUM_DRACO {
        if u[j] != 0.0 {
            for r in 0..6 {
                achieved[r] += b[r][j] * u[j];
            }
        }
    }

    let mut res_norm_sq = 0.0_f64;
    let mut y_norm_sq = 0.0_f64;
    for r in 0..6 {
        let d = weights[r] * (achieved[r] - desired_wrench[r]);
        res_norm_sq += d * d;
        y_norm_sq += y[r] * y[r];
    }
    let y_norm = libm::sqrt(y_norm_sq);
    let relative_residual = if y_norm > 1e-12 {
        libm::sqrt(res_norm_sq) / y_norm
    } else {
        libm::sqrt(res_norm_sq)
    };

    // Quantize continuous duty cycle u_j over window_ticks against MIB (min_pulse_ticks).
    // If window_ticks < min_pulse_ticks, never emit a sub-MIB pulse (leave on_ticks == 0).
    let mut on_ticks = [0_u32; NUM_DRACO];
    let win_f = f64::from(window_ticks);
    let half_mib = 0.5 * f64::from(min_pulse_ticks);
    if window_ticks >= min_pulse_ticks {
    for j in 0..NUM_DRACO {
        if u[j] <= 0.0 {
            continue;
        }
        let raw = u[j] * win_f;
        if raw < half_mib {
            on_ticks[j] = 0;
        } else {
            let rounded = libm::round(raw) as u32;
            let clamped_lo = if rounded < min_pulse_ticks {
                min_pulse_ticks
            } else {
                rounded
            };
            on_ticks[j] = if clamped_lo > window_ticks {
                window_ticks
            } else {
                clamped_lo
            };
        }
    }
    }

    DispatchResult {
        duty_cycles: u,
        on_ticks,
        achieved_wrench: achieved,
        relative_residual,
    }
}
