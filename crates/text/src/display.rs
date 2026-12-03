//! Display text, version 1: the fifteen-line observation, its renderer and its parser.
//!
//! Layout. Fifteen lines, always in this order, each ending in `\n`, with single spaces and no
//! other text:
//!
//! ```text
//! tick <u> meas_tick <u> idealised <yes|no> nav <valid|invalid>
//! range_m <s>
//! lateral_m y <s> z <s>
//! closing_m_s <s>
//! lateral_vel_m_s y <s> z <s>
//! attitude_deg roll <s> pitch <s> yaw <s>
//! rel_rate_deg_s x <s> y <s> z <s>
//! gyro_deg_s x <s> y <s> z <s>
//! hill e_r <s> <s> <s> e_n <s> <s> <s>
//! impulse_left_n_s <s>
//! holds 250m <done|open> 30m <done|open> 10m <done|open>
//! zone <outer_approach|keep_out_corridor|near_field|terminal>
//! corridor_margin_m <s>
//! last_turn ticks <u> ended <interrupt>
//! alarm <on|off>
//! ```
//!
//! The `hill` line is `hill none` when `hill_basis_in_body` is `None`.
//!
//! `<u>` is an unsigned decimal integer with no sign and no leading zeros. `<s>` is a signed
//! fixed-point number: a `+` or `-`, integer digits with no leading zeros (a lone `0` is allowed),
//! and, when the quantum is `10^-k` with `k > 0`, a `.` and exactly `k` digits. Zero is written
//! `+0`, `+0.0000` and so on. A `-` before an all-zero number is rejected.
//!
//! Quanta come from `DisplayPrecision`: `pos_m_quantum` for `range_m`, `lateral_m` and
//! `corridor_margin_m`; `vel_m_s_quantum` for `closing_m_s` and `lateral_vel_m_s`;
//! `angle_deg_quantum` for `attitude_deg`; `rate_deg_s_quantum` for `rel_rate_deg_s` and
//! `gyro_deg_s`; `unit_vec_quantum` for the `hill` vectors; `impulse_n_s_quantum` for
//! `impulse_left_n_s`.
//!
//! `<interrupt>` is one of `completed`, `hold_acquired_250m`, `hold_acquired_30m`,
//! `hold_acquired_10m`, `zone_changed_<zone>`, `actuator_alarm`, `low_impulse`, `docked`,
//! `failed_contact_out_of_limits`, `failed_hull_collision`, `failed_corridor_breach`,
//! `failed_fuel_exhausted` or `failed_timeout`.
//!
//! The display text contains no value that is not a field of `PilotDisplay`.

use spacebench_dock::PilotDisplay;
use spacebench_dock::sensor::DisplayPrecision;

/// A quantum that cannot be used to write or read fixed-point display text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrecisionError {
    /// The quantum of the named `DisplayPrecision` field is not `10^-k` for `k` in `0..=9`.
    ///
    /// A quantum is accepted only when it is bit-equal to the `f64` literal `1e-k`.
    NotDecimalQuantum {
        /// Name of the `DisplayPrecision` field, for example `pos_m_quantum`.
        field: &'static str,
    },
}

/// Why [`render_display`] failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayRenderError {
    /// The output sink returned an error.
    Fmt,
    /// A quantum in the precision cannot be used.
    Precision(PrecisionError),
}

/// What is wrong with one field of a display line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldCause {
    /// A fixed word or label is not the one the layout requires.
    Label,
    /// Not an unsigned decimal integer in canonical form.
    Unsigned,
    /// Not a signed fixed-point number with exactly the digits the quantum requires.
    Fixed,
    /// A `-` before an all-zero number.
    NegativeZero,
    /// A value outside the allowed set (zone, interrupt, `done`/`open`, `yes`/`no`, `on`/`off`).
    Enum,
    /// An integer that does not fit its type.
    Overflow,
}

/// Why [`parse_display`] refused the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayParseError {
    /// The text ended before line `line` (1-based, in `1..=15`).
    MissingLine {
        /// The first line that is missing.
        line: u8,
    },
    /// Text follows the fifteenth line, or line `line` has text after its last field.
    TrailingText {
        /// The line with the extra text. Line 16 is the first line after the fifteenth.
        line: u8,
    },
    /// A field of line `line` is wrong. `field` names the token from the layout, for example
    /// `range_m` or `e_r`, and `cause` says how it is wrong.
    BadField {
        /// The 1-based line number.
        line: u8,
        /// Name of the token in the layout.
        field: &'static str,
        /// What is wrong with the token.
        cause: FieldCause,
    },
    /// The precision cannot be used to read this text.
    Precision(PrecisionError),
}

/// Writes `display` as the fifteen lines of the layout in the module documentation.
///
/// The precision is checked before the first byte is written. Each `<s>` value is written as
/// `libm::round(value / quantum)` times the quantum, with the decimal point and digits that the
/// quantum needs. The lossless rule below is the contract for the rounded integer; this doc does
/// not assert exactness for any particular value.
///
/// Lossless: for every `PilotDisplay` that `build_display` produces under the same `precision`,
/// [`parse_display`] returns the same value, field for field, with every `f64` equal in its bits.
pub fn render_display(
    display: &PilotDisplay,
    precision: &DisplayPrecision,
    out: &mut dyn core::fmt::Write,
) -> Result<(), DisplayRenderError> {
    let _ = (display, precision, out);
    todo!()
}

/// Reads display text written by [`render_display`] under the same `precision`.
///
/// Errors are reported at the first failing line, read left to right, field by field. A value is
/// read as `(integer as f64) * quantum`, the same expression that `sensor::quantize` yields for a
/// quantized value. Text after the fifteenth line gives [`DisplayParseError::TrailingText`].
pub fn parse_display(
    text: &str,
    precision: &DisplayPrecision,
) -> Result<PilotDisplay, DisplayParseError> {
    let _ = (text, precision);
    todo!()
}
