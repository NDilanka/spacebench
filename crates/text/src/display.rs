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
//!
//! Lines. A line is the text up to and including its `\n`. Text that stops before the `\n` of
//! line `k` has no line `k`. The tokens of a line are separated by exactly one space.

use spacebench_dock::PilotDisplay;
use spacebench_dock::sensor::DisplayPrecision;

/// Largest magnitude of the integer `libm::round(value / quantum)` that display text carries.
///
/// Below this bound the lossless rule holds for every quantum `1e-k`, `k` in `0..=9`: the product
/// `(integer as f64) * quantum` and the quotient back are exact enough to give the same bits. A
/// numeric probe over those quanta found the first failures at magnitudes of `2^51` and above.
pub const MAX_FIXED_INTEGER: u64 = 1 << 50;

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
    /// A value has no display text: a float that is not finite, a float whose rounded integer
    /// exceeds [`MAX_FIXED_INTEGER`] in magnitude, or a `HoldAcquired` index above `2`.
    /// `build_display` never produces one.
    Unrepresentable {
        /// The label of the value in the layout, for example `range_m`, `y` or `ended`.
        field: &'static str,
    },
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
    /// An unsigned integer that does not fit its type (`u64` for `tick` and `meas_tick`, `u32`
    /// for the ticks of `last_turn`), or a fixed-point number whose digits, read as one integer
    /// without the decimal point, exceed [`MAX_FIXED_INTEGER`].
    Overflow,
}

/// Why [`parse_display`] refused the text.
///
/// What is contractual: whether the text is refused, the variant, and its `line`. For `BadField`,
/// `field` is the label that precedes the bad token on its line (or the label the layout expects
/// at that place, with cause `Label`), and `cause` is the first [`FieldCause`] that applies. Tests
/// written from this documentation should check `field` and `cause` only for a single wrong
/// token in an otherwise valid text.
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
/// The precision and every value are checked before the first byte is written, so an error
/// other than `Fmt` leaves `out` untouched. Each `<s>` value is written as the integer
/// `libm::round(value / quantum)`, with the decimal point placed for the quantum. A value that
/// has no text gives [`DisplayRenderError::Unrepresentable`].
///
/// Lossless: for every `PilotDisplay` whose floats are results of `sensor::quantize` under the
/// same `precision` with rounded integers of at most [`MAX_FIXED_INTEGER`] in magnitude, which
/// covers everything `build_display` produces, [`parse_display`] returns the same value, field
/// for field, with every `f64` equal in its bits.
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
///
/// Canonical form: the parser accepts exactly the texts the renderer writes. If
/// `parse_display(t, p)` is `Ok(d)`, then `render_display(&d, p, out)` writes `t` byte for byte.
pub fn parse_display(
    text: &str,
    precision: &DisplayPrecision,
) -> Result<PilotDisplay, DisplayParseError> {
    let _ = (text, precision);
    todo!()
}
