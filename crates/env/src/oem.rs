//! Keplerian classical orbital elements (`rv <-> coe`) and `#![no_std]`
//! CCSDS OEM J2000 state-vector line parser for NASA ISS ephemeris validation.

use crate::math::{vec_cross, vec_dot, vec_norm, vec_norm_sq, vec_scale, vec_sub};
use spacebench_core::Vec3;

/// Classical Keplerian orbital elements derived from an ECI state `(r, v)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeplerianElements {
    /// Semi-major axis `a` (m).
    pub semi_major_axis_m: f64,
    /// Eccentricity `e` (dimensionless).
    pub eccentricity: f64,
    /// Inclination `i` (rad, in `[0, pi]`).
    pub inclination_rad: f64,
    /// Right Ascension of the Ascending Node `Omega` (rad, in `[0, 2*pi)`).
    pub raan_rad: f64,
    /// Argument of perigee `omega` (rad, in `[0, 2*pi)`).
    pub arg_perigee_rad: f64,
    /// True anomaly `nu` (rad, in `[0, 2*pi)`).
    pub true_anomaly_rad: f64,
    /// Specific mechanical energy `v^2 / 2 - mu / r` (J/kg).
    pub specific_energy_j_kg: f64,
    /// Specific angular momentum magnitude `|r x v|` (m^2/s).
    pub angular_momentum_m2_s: f64,
    /// Keplerian orbital period `2*pi * sqrt(a^3 / mu)` (s).
    pub period_s: f64,
}

/// Converts ECI position `r` (m) and velocity `v` (m/s) into classical Keplerian elements.
pub fn rv_to_keplerian(r: &Vec3, v: &Vec3, mu: f64) -> KeplerianElements {
    let r_mag = vec_norm(r);
    let v2 = vec_norm_sq(v);
    let h = vec_cross(r, v);
    let h_mag = vec_norm(&h);

    let energy = 0.5 * v2 - mu / r_mag;
    let a = -mu / (2.0 * energy);

    // Eccentricity vector: e = (v x h)/mu - r/|r|
    let vxh = vec_cross(v, &h);
    let e_vec = vec_sub(&vec_scale(&vxh, 1.0 / mu), &vec_scale(r, 1.0 / r_mag));
    let ecc = vec_norm(&e_vec);

    let inc = libm::acos((h[2] / h_mag).clamp(-1.0, 1.0));

    // Node vector n = k x h = [-h_y, h_x, 0]
    let n_vec = [-h[1], h[0], 0.0];
    let n_mag = vec_norm(&n_vec);
    let two_pi = 2.0 * core::f64::consts::PI;

    let mut raan = if n_mag > 1e-12 {
        libm::atan2(n_vec[1], n_vec[0])
    } else {
        0.0
    };
    if raan < 0.0 {
        raan += two_pi;
    }

    let mut argp = if n_mag > 1e-12 && ecc > 1e-12 {
        let c = (vec_dot(&n_vec, &e_vec) / (n_mag * ecc)).clamp(-1.0, 1.0);
        let ang = libm::acos(c);
        if e_vec[2] < 0.0 { two_pi - ang } else { ang }
    } else {
        0.0
    };
    if argp >= two_pi {
        argp -= two_pi;
    }

    let mut nu = if ecc > 1e-12 {
        let c = (vec_dot(&e_vec, r) / (ecc * r_mag)).clamp(-1.0, 1.0);
        let ang = libm::acos(c);
        if vec_dot(r, v) < 0.0 { two_pi - ang } else { ang }
    } else if n_mag > 1e-12 {
        let c = (vec_dot(&n_vec, r) / (n_mag * r_mag)).clamp(-1.0, 1.0);
        let ang = libm::acos(c);
        if r[2] < 0.0 { two_pi - ang } else { ang }
    } else {
        0.0
    };
    if nu >= two_pi {
        nu -= two_pi;
    }

    let period_s = if a > 0.0 {
        two_pi * libm::sqrt(a * a * a / mu)
    } else {
        0.0
    };

    KeplerianElements {
        semi_major_axis_m: a,
        eccentricity: ecc,
        inclination_rad: inc,
        raan_rad: raan,
        arg_perigee_rad: argp,
        true_anomaly_rad: nu,
        specific_energy_j_kg: energy,
        angular_momentum_m2_s: h_mag,
        period_s,
    }
}

/// Converts classical Keplerian elements `(a, e, i, raan, argp, nu)` into ECI `(r, v)` (m, m/s).
pub fn keplerian_to_rv(
    a_m: f64,
    ecc: f64,
    inc_rad: f64,
    raan_rad: f64,
    argp_rad: f64,
    nu_rad: f64,
    mu: f64,
) -> (Vec3, Vec3) {
    let p = a_m * (1.0 - ecc * ecc);
    let cn = libm::cos(nu_rad);
    let sn = libm::sin(nu_rad);
    let r_mag = p / (1.0 + ecc * cn);

    // Perifocal frame
    let r_pqw = [r_mag * cn, r_mag * sn, 0.0];
    let v_fac = libm::sqrt(mu / p);
    let v_pqw = [-v_fac * sn, v_fac * (ecc + cn), 0.0];

    let c_o = libm::cos(raan_rad);
    let s_o = libm::sin(raan_rad);
    let c_w = libm::cos(argp_rad);
    let s_w = libm::sin(argp_rad);
    let c_i = libm::cos(inc_rad);
    let s_i = libm::sin(inc_rad);

    // Rotation matrix PQW -> ECI: R_z(raan) * R_x(inc) * R_z(argp)
    let r00 = c_o * c_w - s_o * s_w * c_i;
    let r01 = -c_o * s_w - s_o * c_w * c_i;
    let r10 = s_o * c_w + c_o * s_w * c_i;
    let r11 = -s_o * s_w + c_o * c_w * c_i;
    let r20 = s_w * s_i;
    let r21 = c_w * s_i;

    let r_eci = [
        r00 * r_pqw[0] + r01 * r_pqw[1],
        r10 * r_pqw[0] + r11 * r_pqw[1],
        r20 * r_pqw[0] + r21 * r_pqw[1],
    ];
    let v_eci = [
        r00 * v_pqw[0] + r01 * v_pqw[1],
        r10 * v_pqw[0] + r11 * v_pqw[1],
        r20 * v_pqw[0] + r21 * v_pqw[1],
    ];
    (r_eci, v_eci)
}

/// Closed-form secular `J2` nodal regression rate `dOmega/dt` (rad/s):
/// `dOmega/dt = -1.5 * n * J2 * (R_E / p)^2 * cos(i)`.
pub fn closed_form_j2_raan_rate_rad_s(
    a_m: f64,
    ecc: f64,
    inc_rad: f64,
    mu: f64,
    r_earth_m: f64,
    j2: f64,
) -> f64 {
    let n = libm::sqrt(mu / (a_m * a_m * a_m));
    let p = a_m * (1.0 - ecc * ecc);
    let ratio = r_earth_m / p;
    -1.5 * n * j2 * ratio * ratio * libm::cos(inc_rad)
}

/// One parsed CCSDS OEM EME2000 state vector converted from km & km/s to SI (m, m/s).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OemStateVector {
    /// Seconds since `2000-01-01T00:00:00 UTC` (exact integer-day + fractional-day formula).
    pub epoch_s: f64,
    /// ECI (EME2000) position in meters.
    pub position_m: Vec3,
    /// ECI (EME2000) velocity in meters per second.
    pub velocity_m_s: Vec3,
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    // Howard Hinnant's civil-from-days inverse algorithm (proleptic Gregorian, epoch 1970-01-01).
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = (y_adj - era * 400) as u64;
    let m_u64 = u64::from(m);
    let d_u64 = u64::from(d);
    let doy = (153 * (if m_u64 > 2 { m_u64 - 3 } else { m_u64 + 9 }) + 2) / 5 + d_u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

/// Parses an ISO-8601 CCSDS OEM timestamp `YYYY-MM-DDTHH:MM:SS.fff` into seconds
/// since `2000-01-01T00:00:00 UTC`.
pub fn parse_oem_epoch_s(ts: &str) -> Option<f64> {
    let b = ts.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let year: i64 = ts.get(0..4)?.parse().ok()?;
    let month: u32 = ts.get(5..7)?.parse().ok()?;
    let day: u32 = ts.get(8..10)?.parse().ok()?;
    let hour: f64 = ts.get(11..13)?.parse().ok()?;
    let min: f64 = ts.get(14..16)?.parse().ok()?;
    let sec: f64 = ts.get(17..)?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !hour.is_finite()
        || !min.is_finite()
        || !sec.is_finite()
        || !(0.0..24.0).contains(&hour)
        || !(0.0..60.0).contains(&min)
        || !(0.0..=60.0).contains(&sec)
    {
        return None;
    }

    let days_2000 = days_from_civil(year, month, day) - days_from_civil(2000, 1, 1);
    Some((days_2000 as f64) * 86_400.0 + hour * 3_600.0 + min * 60.0 + sec)
}

/// Parses one whitespace-delimited CCSDS OEM data line:
/// `YYYY-MM-DDTHH:MM:SS.fff x_km y_km z_km vx_km_s vy_km_s vz_km_s`
/// and converts km -> m and km/s -> m/s.
pub fn parse_oem_line(line: &str) -> Option<OemStateVector> {
    let mut it = line.split_whitespace();
    let ts = it.next()?;
    let epoch_s = parse_oem_epoch_s(ts)?;
    let x: f64 = it.next()?.parse().ok()?;
    let y: f64 = it.next()?.parse().ok()?;
    let z: f64 = it.next()?.parse().ok()?;
    let vx: f64 = it.next()?.parse().ok()?;
    let vy: f64 = it.next()?.parse().ok()?;
    let vz: f64 = it.next()?.parse().ok()?;
    if !(x.is_finite()
        && y.is_finite()
        && z.is_finite()
        && vx.is_finite()
        && vy.is_finite()
        && vz.is_finite())
    {
        return None;
    }
    Some(OemStateVector {
        epoch_s,
        position_m: [x * 1_000.0, y * 1_000.0, z * 1_000.0],
        velocity_m_s: [vx * 1_000.0, vy * 1_000.0, vz * 1_000.0],
    })
}
