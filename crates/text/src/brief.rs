//! Brief text, version 1: the public mission brief, the frames and sign conventions of the
//! display, the nominal thrusters, the display legend and the action grammar.

use crate::action::ActionEncoding;
use spacebench_dock::PublicBrief;

/// Writes the brief as version-1 brief text, in the fixed order listed below.
///
/// Each line ends in `\n`. Floats use `core::fmt` `Display`, which is the shortest round trip, so
/// bit-equal values give equal text on native and `wasm32`. The text holds no seed and nothing
/// that is not in, or computed from, `brief`.
///
/// Order of output:
///
/// - `version`: `TEXT_VERSION`.
/// - `brief`: one line per `PublicBrief` field, in declaration order, with its unit. The fields
///   are `contract_version` (count), `tier` (`1` to `6`), `idealised` (`yes` or `no`), `dt_s`
///   (s), `min_pulse_ticks` (ticks), `max_turn_ticks` (ticks), `max_episode_ticks` (ticks),
///   `sensor_period_ticks` (ticks), `nominal_mass_kg` (kg), `nominal_inertia_kg_m2` (kg m^2, one
///   row per matrix row), `nominal_thrusters` (see `thrusters`), `geometry` (one line per
///   `DockGeometry` field: `chaser_ring_body_m` (m), `target_ring_in_d_m` (m),
///   `chaser_hull_radius_m` (m), `ring_capture_aperture_m` (m), `station_hull_radius_m` (m),
///   `keep_out_sphere_radius_m` (m), `corridor_half_angle_rad` (rad),
///   `corridor_terminal_radius_m` (m), `max_range_m` (m)), `holds` (one line per hold rule with
///   `range_m` (m), `range_tol_m` (m), `max_lateral_offset_m` (m), `max_speed_m_s` (m/s),
///   `dwell_ticks` (ticks)), `initial_impulse_budget_n_s` (N s), `orbital_dynamics` (`yes` or
///   `no`), `orbit_mean_motion_rad_s` (rad/s), and `display_precision` (the six quanta).
/// - `frames`: one line per display line, with its sign convention. `range_m` is the axial ring
///   range `-d_ring_d[0]` (m), positive while the active ring is out along negative `x_D`.
///   `closing_m_s` is `+u_ring_d[0]` (m/s), positive when closing. `lateral_m y z` is the ring
///   offset `[d_y, d_z]` in docking frame `D` (m). `lateral_vel_m_s y z` is `[u_y, u_z]` in `D`
///   (m/s). `attitude_deg roll pitch yaw` are the relative 3-2-1 Euler angles (deg).
///   `rel_rate_deg_s` is the relative angular rate in body axes (deg/s). `gyro_deg_s` is the
///   chaser body rate relative to `I`, in body axes (deg/s). `hill e_r e_n` are the measured
///   Hill basis vectors in chaser body coordinates. `corridor_margin_m` is the margin from the
///   approach corridor, from the measured position (m). `impulse_left_n_s` is the remaining
///   impulse (N s). `D` has its origin at the passive ring, and at nominal alignment
///   `(x_D, y_D, z_D)` is `(+T, +N, +R)`.
/// - `thrusters`: 16 lines, one per jet, with `position` (m, body), `direction` (unit, body),
///   `thrust_n` (N), and the nominal body `force_n` (N) and `torque_nm` (N m) of that jet. The
///   force is `thrust * direction` and the torque is `position x force`, both from the nominal
///   brief values only.
/// - `legend`: one line that names each display line and its allowed values: `zone`
///   (`outer_approach`, `keep_out_corridor`, `near_field` or `terminal`), `holds` (`done` or
///   `open`), `alarm` (`on` or `off`), and the interrupt names of the display layout.
/// - `action`: the grammar of the `action` module, and the legal tick values of `encoding`.
///   `Ticks` allows every count the simulator accepts (a pulse of at least the minimum width, and
///   a total of at most `max_turn_ticks`). `Ladder16` allows the values of `ON_LADDER16` for a
///   pulse and of `COAST_LADDER16` for the coast.
pub fn render_brief(
    brief: &PublicBrief,
    encoding: ActionEncoding,
    out: &mut dyn core::fmt::Write,
) -> core::fmt::Result {
    let _ = (brief, encoding, out);
    todo!()
}
