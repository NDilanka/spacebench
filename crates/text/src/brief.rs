//! Brief text, version 1: the public mission brief, the frames and sign conventions of the
//! display, the nominal thrusters, the display legend and the action grammar.

use crate::TEXT_VERSION;
use crate::action::{ActionEncoding, COAST_LADDER16, ON_LADDER16};
use spacebench_core::{Thruster, Vec3};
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
    writeln!(out, "version {TEXT_VERSION}")?;
    write_brief(brief, out)?;
    write_frames(out)?;
    write_thrusters(brief, out)?;
    write_legend(out)?;
    write_action(brief, encoding, out)
}

// Private helpers. They are not part of the contract.

fn yes_no(flag: bool) -> &'static str {
    if flag { "yes" } else { "no" }
}

/// Writes `label x y z unit` for a three-component value.
fn write_vec3(
    out: &mut dyn core::fmt::Write,
    label: &str,
    v: [f64; 3],
    unit: &str,
) -> core::fmt::Result {
    writeln!(out, "{label} {} {} {} {unit}", v[0], v[1], v[2])
}

/// Writes the `brief` section, one line per field of `PublicBrief` in declaration order.
fn write_brief(brief: &PublicBrief, out: &mut dyn core::fmt::Write) -> core::fmt::Result {
    writeln!(out, "brief")?;
    writeln!(out, "contract_version {} count", brief.contract_version)?;
    writeln!(out, "tier {} of 6", brief.tier as u8)?;
    writeln!(out, "idealised {}", yes_no(brief.idealised))?;
    writeln!(out, "dt_s {} s", brief.dt_s)?;
    writeln!(out, "min_pulse_ticks {} ticks", brief.min_pulse_ticks)?;
    writeln!(out, "max_turn_ticks {} ticks", brief.max_turn_ticks)?;
    writeln!(out, "max_episode_ticks {} ticks", brief.max_episode_ticks)?;
    writeln!(
        out,
        "sensor_period_ticks {} ticks",
        brief.sensor_period_ticks
    )?;
    writeln!(out, "nominal_mass_kg {} kg", brief.nominal_mass_kg)?;
    for (row, values) in brief.nominal_inertia_kg_m2.iter().enumerate() {
        writeln!(
            out,
            "nominal_inertia_kg_m2 row {row} {} {} {} kg m^2",
            values[0], values[1], values[2]
        )?;
    }
    writeln!(
        out,
        "nominal_thrusters {} see thrusters section",
        brief.nominal_thrusters.len()
    )?;
    let g = &brief.geometry;
    write_vec3(
        out,
        "geometry chaser_ring_body_m",
        g.chaser_ring_body_m,
        "m",
    )?;
    write_vec3(
        out,
        "geometry target_ring_in_d_m",
        g.target_ring_in_d_m,
        "m",
    )?;
    writeln!(
        out,
        "geometry chaser_hull_radius_m {} m",
        g.chaser_hull_radius_m
    )?;
    writeln!(
        out,
        "geometry ring_capture_aperture_m {} m",
        g.ring_capture_aperture_m
    )?;
    writeln!(
        out,
        "geometry station_hull_radius_m {} m",
        g.station_hull_radius_m
    )?;
    writeln!(
        out,
        "geometry keep_out_sphere_radius_m {} m",
        g.keep_out_sphere_radius_m
    )?;
    writeln!(
        out,
        "geometry corridor_half_angle_rad {} rad",
        g.corridor_half_angle_rad
    )?;
    writeln!(
        out,
        "geometry corridor_terminal_radius_m {} m",
        g.corridor_terminal_radius_m
    )?;
    writeln!(out, "geometry max_range_m {} m", g.max_range_m)?;
    for (index, hold) in brief.holds.iter().enumerate() {
        writeln!(
            out,
            "holds {index} range_m {} m range_tol_m {} m max_lateral_offset_m {} m max_speed_m_s {} m/s dwell_ticks {} ticks",
            hold.range_m,
            hold.range_tol_m,
            hold.max_lateral_offset_m,
            hold.max_speed_m_s,
            hold.dwell_ticks
        )?;
    }
    writeln!(
        out,
        "initial_impulse_budget_n_s {} N s",
        brief.initial_impulse_budget_n_s
    )?;
    writeln!(out, "orbital_dynamics {}", yes_no(brief.orbital_dynamics))?;
    writeln!(
        out,
        "orbit_mean_motion_rad_s {} rad/s",
        brief.orbit_mean_motion_rad_s
    )?;
    let p = &brief.display_precision;
    writeln!(
        out,
        "display_precision pos_m_quantum {} m vel_m_s_quantum {} m/s angle_deg_quantum {} deg rate_deg_s_quantum {} deg/s unit_vec_quantum {} dimensionless impulse_n_s_quantum {} N s",
        p.pos_m_quantum,
        p.vel_m_s_quantum,
        p.angle_deg_quantum,
        p.rate_deg_s_quantum,
        p.unit_vec_quantum,
        p.impulse_n_s_quantum
    )
}

/// Writes the `frames` section: one line per display line, in the order of the display, with the
/// sign convention and frame of each quantity.
fn write_frames(out: &mut dyn core::fmt::Write) -> core::fmt::Result {
    writeln!(out, "frames")?;
    writeln!(
        out,
        "tick ticks: current simulation tick; meas_tick ticks: when the navigation measurements were taken, at most tick"
    )?;
    writeln!(
        out,
        "range_m m: -d_ring_d[0], positive while the active ring is out along negative x_D"
    )?;
    writeln!(out, "lateral_m y z m: [d_y, d_z] in docking frame D")?;
    writeln!(out, "closing_m_s m/s: +u_ring_d[0], positive when closing")?;
    writeln!(
        out,
        "lateral_vel_m_s y z m/s: [u_y, u_z] in docking frame D"
    )?;
    writeln!(
        out,
        "attitude_deg roll pitch yaw deg: relative 3-2-1 Euler angles"
    )?;
    writeln!(
        out,
        "rel_rate_deg_s x y z deg/s: relative angular rate in body axes"
    )?;
    writeln!(
        out,
        "gyro_deg_s x y z deg/s: chaser body rate relative to I, in body axes"
    )?;
    writeln!(
        out,
        "hill e_r e_n: measured Hill basis vectors in chaser body coordinates; hill none when orbital dynamics are off"
    )?;
    writeln!(out, "impulse_left_n_s N s: remaining impulse")?;
    writeln!(
        out,
        "holds: settled flags for the 250m, 30m and 10m hold points, in that order"
    )?;
    writeln!(out, "zone: current approach zone")?;
    writeln!(
        out,
        "corridor_margin_m m: margin from the approach corridor, from the measured position"
    )?;
    writeln!(
        out,
        "last_turn ticks: ticks run in the previous turn; ended: the interrupt that ended it"
    )?;
    writeln!(
        out,
        "alarm on|off: debounced actuator-response mismatch alarm; it never names a jet"
    )?;
    writeln!(
        out,
        "origin: D has its origin at the passive ring; at nominal alignment (x_D, y_D, z_D) is (+T, +N, +R)"
    )
}

/// Writes the `thrusters` section: one line per jet, from the nominal brief values only.
fn write_thrusters(brief: &PublicBrief, out: &mut dyn core::fmt::Write) -> core::fmt::Result {
    writeln!(out, "thrusters")?;
    for (jet, thruster) in brief.nominal_thrusters.iter().enumerate() {
        let p = thruster.position;
        let d = thruster.direction;
        let force = nominal_force(thruster);
        let torque = cross(p, force);
        writeln!(
            out,
            "thruster {jet} position_m {} {} {} direction {} {} {} thrust_n {} force_n {} {} {} torque_nm {} {} {}",
            p[0],
            p[1],
            p[2],
            d[0],
            d[1],
            d[2],
            thruster.force,
            force[0],
            force[1],
            force[2],
            torque[0],
            torque[1],
            torque[2]
        )?;
    }
    Ok(())
}

/// Writes the `legend` section: one line that names each display line and its allowed values.
fn write_legend(out: &mut dyn core::fmt::Write) -> core::fmt::Result {
    writeln!(out, "legend")?;
    writeln!(
        out,
        "<u> unsigned integer; <s> signed number; tick <u> meas_tick <u> idealised yes|no nav valid|invalid; range_m <s>; lateral_m y <s> z <s>; closing_m_s <s>; lateral_vel_m_s y <s> z <s>; attitude_deg roll <s> pitch <s> yaw <s>; rel_rate_deg_s x <s> y <s> z <s>; gyro_deg_s x <s> y <s> z <s>; hill none|e_r <s> <s> <s> e_n <s> <s> <s>; impulse_left_n_s <s>; holds 250m done|open 30m done|open 10m done|open; zone outer_approach|keep_out_corridor|near_field|terminal; corridor_margin_m <s>; last_turn ticks <u> ended <interrupt>; alarm on|off; interrupt completed|hold_acquired_250m|hold_acquired_30m|hold_acquired_10m|zone_changed_<zone>|actuator_alarm|low_impulse|docked|failed_contact_out_of_limits|failed_hull_collision|failed_corridor_breach|failed_fuel_exhausted|failed_timeout"
    )
}

/// Writes the `action` section: the grammar, the total-tick cap, and the legal ticks of `encoding`.
fn write_action(
    brief: &PublicBrief,
    encoding: ActionEncoding,
    out: &mut dyn core::fmt::Write,
) -> core::fmt::Result {
    writeln!(out, "action")?;
    writeln!(
        out,
        "grammar coast <ticks> | fire <jet>:<ticks> [<jet>:<ticks> ...] coast <ticks>"
    )?;
    writeln!(
        out,
        "jet is 0 to 15 and is named at most once per turn; pulses may come in any order, and are written in ascending jet order"
    )?;
    writeln!(
        out,
        "ticks are unsigned decimal with no sign and no leading zero, and fit in 32 bits"
    )?;
    writeln!(out, "a turn lasts at least one tick")?;
    writeln!(
        out,
        "total is the longest pulse plus the coast, at most {} ticks",
        brief.max_turn_ticks
    )?;
    match encoding {
        ActionEncoding::Ticks => {
            writeln!(out, "encoding ticks")?;
            writeln!(
                out,
                "pulse at least {} ticks, or not written",
                brief.min_pulse_ticks
            )?;
            writeln!(out, "coast any count from 0 ticks")
        }
        ActionEncoding::Ladder16 => {
            writeln!(out, "encoding ladder16")?;
            write!(out, "pulse one of")?;
            for ticks in ON_LADDER16 {
                write!(out, " {ticks}")?;
            }
            writeln!(out, " ticks, or not written")?;
            write!(out, "coast one of")?;
            for ticks in COAST_LADDER16 {
                write!(out, " {ticks}")?;
            }
            writeln!(out, " ticks")
        }
    }
}

/// The nominal body force of a jet, `thrust * direction`, from the nominal brief values.
fn nominal_force(thruster: &Thruster) -> Vec3 {
    let d = thruster.direction;
    [
        thruster.force * d[0],
        thruster.force * d[1],
        thruster.force * d[2],
    ]
}

/// The cross product `a x b`. Each product and difference is a separate operation, with no fused
/// multiply-add, so both targets round the same way.
fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
