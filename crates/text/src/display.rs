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

use spacebench_dock::sensor::DisplayPrecision;
use spacebench_dock::{
    FailureReason, HillBasisBody, InterruptReason, PilotDisplay, TerminalOutcome, Zone,
};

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
    emit(display, precision, &mut Discard)?;
    emit(display, precision, out)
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
    let s = scales(precision).map_err(DisplayParseError::Precision)?;
    let parsers: [LineParser; 15] = [
        line_1, line_2, line_3, line_4, line_5, line_6, line_7, line_8, line_9, line_10, line_11,
        line_12, line_13, line_14, line_15,
    ];
    let mut d = blank_display();
    let mut rest = text;
    for (index, parse) in parsers.iter().enumerate() {
        let number = index as u8 + 1;
        let (line, after) = next_line(rest, number)?;
        parse(line, &s, &mut d)?;
        rest = after;
    }
    if !rest.is_empty() {
        return Err(DisplayParseError::TrailingText { line: 16 });
    }
    Ok(d)
}

// Private helpers. They are not part of the contract.

/// Decimal quanta `10^-k` for `k` in `0..=9`, as the `f64` literals a caller writes for them.
const DECIMAL_QUANTA: [f64; 10] = [1e0, 1e-1, 1e-2, 1e-3, 1e-4, 1e-5, 1e-6, 1e-7, 1e-8, 1e-9];

/// [`MAX_FIXED_INTEGER`] as a float, for comparing rounded values with it.
const FIXED_LIMIT: f64 = MAX_FIXED_INTEGER as f64;

/// A quantum `10^-digits`, with its number of decimal places.
#[derive(Clone, Copy)]
struct Scale {
    digits: u32,
    quantum: f64,
}

/// The six quanta of a `DisplayPrecision`, one per field group of the layout.
#[derive(Clone, Copy)]
struct Scales {
    pos: Scale,
    vel: Scale,
    angle: Scale,
    rate: Scale,
    unit: Scale,
    impulse: Scale,
}

/// Parses one line of the layout into the display being built.
type LineParser = fn(&str, &Scales, &mut PilotDisplay) -> Result<(), DisplayParseError>;

const YES_NO: [(&str, bool); 2] = [("yes", true), ("no", false)];
const VALID_INVALID: [(&str, bool); 2] = [("valid", true), ("invalid", false)];
const DONE_OPEN: [(&str, bool); 2] = [("done", true), ("open", false)];
const ON_OFF: [(&str, bool); 2] = [("on", true), ("off", false)];
const ZONE_NAMES: [(&str, Zone); 4] = [
    ("outer_approach", Zone::OuterApproach),
    ("keep_out_corridor", Zone::KeepOutCorridor),
    ("near_field", Zone::NearField),
    ("terminal", Zone::Terminal),
];

/// Matches `quantum` to `10^-k` for `k` in `0..=9`. Only a bit-equal literal is accepted.
fn decimal_scale(quantum: f64, field: &'static str) -> Result<Scale, PrecisionError> {
    for (digits, literal) in DECIMAL_QUANTA.iter().enumerate() {
        if quantum.to_bits() == literal.to_bits() {
            return Ok(Scale {
                digits: digits as u32,
                quantum,
            });
        }
    }
    Err(PrecisionError::NotDecimalQuantum { field })
}

/// Checks the six quanta of `precision`, in the order of its fields.
fn scales(precision: &DisplayPrecision) -> Result<Scales, PrecisionError> {
    Ok(Scales {
        pos: decimal_scale(precision.pos_m_quantum, "pos_m_quantum")?,
        vel: decimal_scale(precision.vel_m_s_quantum, "vel_m_s_quantum")?,
        angle: decimal_scale(precision.angle_deg_quantum, "angle_deg_quantum")?,
        rate: decimal_scale(precision.rate_deg_s_quantum, "rate_deg_s_quantum")?,
        unit: decimal_scale(precision.unit_vec_quantum, "unit_vec_quantum")?,
        impulse: decimal_scale(precision.impulse_n_s_quantum, "impulse_n_s_quantum")?,
    })
}

/// The integer that `value` is written as, `libm::round(value / quantum)`, when it has text.
fn fixed_integer(value: f64, scale: Scale, field: &'static str) -> Result<i64, DisplayRenderError> {
    if !value.is_finite() {
        return Err(DisplayRenderError::Unrepresentable { field });
    }
    let rounded = libm::round(value / scale.quantum);
    if !(-FIXED_LIMIT..=FIXED_LIMIT).contains(&rounded) {
        return Err(DisplayRenderError::Unrepresentable { field });
    }
    Ok(rounded as i64)
}

/// A sink that keeps nothing. `render_display` writes the whole text to it first, so every check
/// runs before the caller's sink receives a byte.
struct Discard;

impl core::fmt::Write for Discard {
    fn write_str(&mut self, _text: &str) -> core::fmt::Result {
        Ok(())
    }
}

/// Writes the text of `display` to `out`, checking every value as it goes.
fn emit(
    display: &PilotDisplay,
    precision: &DisplayPrecision,
    out: &mut dyn core::fmt::Write,
) -> Result<(), DisplayRenderError> {
    let s = scales(precision).map_err(DisplayRenderError::Precision)?;
    put(out, "tick ")?;
    put_unsigned(out, display.tick)?;
    put(out, " meas_tick ")?;
    put_unsigned(out, display.measurement_tick)?;
    put(out, " idealised ")?;
    put(out, if display.idealised { "yes" } else { "no" })?;
    put(out, " nav ")?;
    put(out, if display.valid { "valid" } else { "invalid" })?;
    put(out, "\n")?;
    put_value_line(out, "range_m", display.range_m, s.pos)?;
    put_named_line(
        out,
        "lateral_m",
        &["y", "z"],
        &display.lateral_offset_d_m,
        s.pos,
    )?;
    put_value_line(out, "closing_m_s", display.closing_speed_m_s, s.vel)?;
    put_named_line(
        out,
        "lateral_vel_m_s",
        &["y", "z"],
        &display.lateral_velocity_d_m_s,
        s.vel,
    )?;
    let attitude = [display.roll_deg, display.pitch_deg, display.yaw_deg];
    put_named_line(
        out,
        "attitude_deg",
        &["roll", "pitch", "yaw"],
        &attitude,
        s.angle,
    )?;
    put_named_line(
        out,
        "rel_rate_deg_s",
        &["x", "y", "z"],
        &display.rel_rate_body_deg_s,
        s.rate,
    )?;
    put_named_line(
        out,
        "gyro_deg_s",
        &["x", "y", "z"],
        &display.body_gyro_deg_s,
        s.rate,
    )?;
    put_hill_line(out, display.hill_basis_in_body.as_ref(), s.unit)?;
    put_value_line(
        out,
        "impulse_left_n_s",
        display.remaining_impulse_n_s,
        s.impulse,
    )?;
    put(out, "holds 250m ")?;
    put(out, done_or_open(display.holds_completed[0]))?;
    put(out, " 30m ")?;
    put(out, done_or_open(display.holds_completed[1]))?;
    put(out, " 10m ")?;
    put(out, done_or_open(display.holds_completed[2]))?;
    put(out, "\n")?;
    put(out, "zone ")?;
    put(out, zone_name(display.zone))?;
    put(out, "\n")?;
    put_value_line(
        out,
        "corridor_margin_m",
        display.measured_corridor_margin_m,
        s.pos,
    )?;
    put(out, "last_turn ticks ")?;
    put_unsigned(out, u64::from(display.last_turn_ticks))?;
    put(out, " ended ")?;
    put_interrupt(out, display.last_interrupt)?;
    put(out, "\n")?;
    put(out, "alarm ")?;
    put(out, if display.actuator_alarm { "on" } else { "off" })?;
    put(out, "\n")
}

fn put(out: &mut dyn core::fmt::Write, text: &str) -> Result<(), DisplayRenderError> {
    out.write_str(text).map_err(|_| DisplayRenderError::Fmt)
}

fn put_unsigned(out: &mut dyn core::fmt::Write, value: u64) -> Result<(), DisplayRenderError> {
    out.write_fmt(format_args!("{value}"))
        .map_err(|_| DisplayRenderError::Fmt)
}

/// Writes one fixed-point value: a sign, the whole part, and for a decimal quantum the point and
/// exactly `digits` fraction digits.
fn put_fixed(
    out: &mut dyn core::fmt::Write,
    value: f64,
    scale: Scale,
    field: &'static str,
) -> Result<(), DisplayRenderError> {
    let integer = fixed_integer(value, scale, field)?;
    let sign = if integer < 0 { '-' } else { '+' };
    let magnitude = integer.unsigned_abs();
    let result = if scale.digits == 0 {
        out.write_fmt(format_args!("{sign}{magnitude}"))
    } else {
        let divisor = 10u64.pow(scale.digits);
        let whole = magnitude / divisor;
        let fraction = magnitude % divisor;
        let width = scale.digits as usize;
        out.write_fmt(format_args!("{sign}{whole}.{fraction:0width$}"))
    };
    result.map_err(|_| DisplayRenderError::Fmt)
}

/// Writes `label value` and a line end.
fn put_value_line(
    out: &mut dyn core::fmt::Write,
    label: &'static str,
    value: f64,
    scale: Scale,
) -> Result<(), DisplayRenderError> {
    put(out, label)?;
    put(out, " ")?;
    put_fixed(out, value, scale, label)?;
    put(out, "\n")
}

/// Writes `label name value name value ...` and a line end.
fn put_named_line(
    out: &mut dyn core::fmt::Write,
    label: &str,
    names: &[&'static str],
    values: &[f64],
    scale: Scale,
) -> Result<(), DisplayRenderError> {
    put(out, label)?;
    for (&name, &value) in names.iter().zip(values) {
        put(out, " ")?;
        put(out, name)?;
        put(out, " ")?;
        put_fixed(out, value, scale, name)?;
    }
    put(out, "\n")
}

/// Writes the `hill` line: `hill none`, or the two basis vectors.
fn put_hill_line(
    out: &mut dyn core::fmt::Write,
    basis: Option<&HillBasisBody>,
    scale: Scale,
) -> Result<(), DisplayRenderError> {
    let Some(basis) = basis else {
        return put(out, "hill none\n");
    };
    put(out, "hill e_r")?;
    for &value in &basis.e_r_body {
        put(out, " ")?;
        put_fixed(out, value, scale, "e_r")?;
    }
    put(out, " e_n")?;
    for &value in &basis.e_n_body {
        put(out, " ")?;
        put_fixed(out, value, scale, "e_n")?;
    }
    put(out, "\n")
}

/// Writes an interrupt name. A hold index above 2 and an unknown zone cannot be written.
fn put_interrupt(
    out: &mut dyn core::fmt::Write,
    reason: InterruptReason,
) -> Result<(), DisplayRenderError> {
    let name = match reason {
        InterruptReason::Completed => "completed",
        InterruptReason::Terminal(TerminalOutcome::Docked) => "docked",
        InterruptReason::Terminal(TerminalOutcome::Failed(failure)) => match failure {
            FailureReason::ContactOutOfLimits => "failed_contact_out_of_limits",
            FailureReason::HullCollision => "failed_hull_collision",
            FailureReason::CorridorBreach => "failed_corridor_breach",
            FailureReason::FuelExhausted => "failed_fuel_exhausted",
            FailureReason::Timeout => "failed_timeout",
        },
        InterruptReason::HoldAcquired(0) => "hold_acquired_250m",
        InterruptReason::HoldAcquired(1) => "hold_acquired_30m",
        InterruptReason::HoldAcquired(2) => "hold_acquired_10m",
        InterruptReason::HoldAcquired(_) => {
            return Err(DisplayRenderError::Unrepresentable { field: "ended" });
        }
        InterruptReason::ZoneChanged(zone) => {
            put(out, "zone_changed_")?;
            zone_name(zone)
        }
        InterruptReason::ActuatorAlarm => "actuator_alarm",
        InterruptReason::LowImpulse => "low_impulse",
    };
    put(out, name)
}

fn zone_name(zone: Zone) -> &'static str {
    match zone {
        Zone::OuterApproach => "outer_approach",
        Zone::KeepOutCorridor => "keep_out_corridor",
        Zone::NearField => "near_field",
        Zone::Terminal => "terminal",
    }
}

fn done_or_open(done: bool) -> &'static str {
    if done { "done" } else { "open" }
}

/// Splits `text` into its first line (the text before the `\n`) and the text after that `\n`.
/// Without a `\n` the line is missing.
fn next_line(text: &str, line: u8) -> Result<(&str, &str), DisplayParseError> {
    match text.find('\n') {
        Some(end) => Ok((&text[..end], &text[end + 1..])),
        None => Err(DisplayParseError::MissingLine { line }),
    }
}

/// A display with every field at its zero value, to be filled in line by line.
fn blank_display() -> PilotDisplay {
    PilotDisplay {
        tick: 0,
        measurement_tick: 0,
        idealised: false,
        valid: false,
        range_m: 0.0,
        lateral_offset_d_m: [0.0; 2],
        closing_speed_m_s: 0.0,
        lateral_velocity_d_m_s: [0.0; 2],
        roll_deg: 0.0,
        pitch_deg: 0.0,
        yaw_deg: 0.0,
        rel_rate_body_deg_s: [0.0; 3],
        body_gyro_deg_s: [0.0; 3],
        hill_basis_in_body: None,
        remaining_impulse_n_s: 0.0,
        holds_completed: [false; 3],
        zone: Zone::OuterApproach,
        measured_corridor_margin_m: 0.0,
        last_turn_ticks: 0,
        last_interrupt: InterruptReason::Completed,
        actuator_alarm: false,
    }
}

/// The tokens of one line. A line is split at every single space, so a missing token reads as the
/// empty string and a double space gives an empty token.
struct Tokens<'a> {
    line: u8,
    parts: core::str::Split<'a, char>,
}

impl<'a> Tokens<'a> {
    fn new(line: u8, text: &'a str) -> Self {
        Self {
            line,
            parts: text.split(' '),
        }
    }

    fn next_token(&mut self) -> &'a str {
        self.parts.next().unwrap_or("")
    }

    fn bad(&self, field: &'static str, cause: FieldCause) -> DisplayParseError {
        DisplayParseError::BadField {
            line: self.line,
            field,
            cause,
        }
    }

    /// Reads the fixed word `label`.
    fn label(&mut self, label: &'static str) -> Result<(), DisplayParseError> {
        if self.next_token() == label {
            Ok(())
        } else {
            Err(self.bad(label, FieldCause::Label))
        }
    }

    /// Refuses any token after the last field of the line.
    fn end(&mut self) -> Result<(), DisplayParseError> {
        if self.parts.next().is_some() {
            Err(DisplayParseError::TrailingText { line: self.line })
        } else {
            Ok(())
        }
    }

    fn unsigned<T: core::str::FromStr>(
        &mut self,
        field: &'static str,
    ) -> Result<T, DisplayParseError> {
        let token = self.next_token();
        if !is_canonical_unsigned(token) {
            return Err(self.bad(field, FieldCause::Unsigned));
        }
        token
            .parse::<T>()
            .map_err(|_| self.bad(field, FieldCause::Overflow))
    }

    fn fixed(&mut self, scale: Scale, field: &'static str) -> Result<f64, DisplayParseError> {
        let token = self.next_token();
        read_fixed(token, scale).map_err(|cause| self.bad(field, cause))
    }

    /// Reads `name value name value ...` for the given names, in order.
    fn labelled_pairs<const N: usize>(
        &mut self,
        names: [&'static str; N],
        scale: Scale,
    ) -> Result<[f64; N], DisplayParseError> {
        let mut values = [0.0; N];
        for (slot, name) in values.iter_mut().zip(names) {
            self.label(name)?;
            *slot = self.fixed(scale, name)?;
        }
        Ok(values)
    }

    /// Reads one of the listed words.
    fn choice<T: Copy>(
        &mut self,
        field: &'static str,
        choices: &[(&str, T)],
    ) -> Result<T, DisplayParseError> {
        let token = self.next_token();
        match choices.iter().find(|choice| choice.0 == token) {
            Some(choice) => Ok(choice.1),
            None => Err(self.bad(field, FieldCause::Enum)),
        }
    }

    fn interrupt(&mut self, field: &'static str) -> Result<InterruptReason, DisplayParseError> {
        let token = self.next_token();
        interrupt_from_name(token).ok_or_else(|| self.bad(field, FieldCause::Enum))
    }
}

/// A canonical unsigned decimal: digits only, and no leading zero unless it is a lone `0`.
fn is_canonical_unsigned(token: &str) -> bool {
    !token.is_empty() && all_digits(token) && (token.len() == 1 || !token.starts_with('0'))
}

fn all_digits(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Reads a signed fixed-point token of the given scale. The first failing rule gives the cause:
/// shape, then `-` on zero, then size.
fn read_fixed(token: &str, scale: Scale) -> Result<f64, FieldCause> {
    let (negative, body) = if let Some(body) = token.strip_prefix('+') {
        (false, body)
    } else if let Some(body) = token.strip_prefix('-') {
        (true, body)
    } else {
        return Err(FieldCause::Fixed);
    };
    let (integer, fraction) = if scale.digits == 0 {
        (body, "")
    } else {
        body.split_once('.').ok_or(FieldCause::Fixed)?
    };
    let integer_ok = !integer.is_empty()
        && all_digits(integer)
        && (integer.len() == 1 || !integer.starts_with('0'));
    let fraction_ok =
        scale.digits == 0 || (fraction.len() == scale.digits as usize && all_digits(fraction));
    if !(integer_ok && fraction_ok) {
        return Err(FieldCause::Fixed);
    }
    let mut magnitude: u64 = 0;
    for byte in integer.bytes().chain(fraction.bytes()) {
        magnitude = magnitude * 10 + u64::from(byte - b'0');
        if magnitude > MAX_FIXED_INTEGER {
            return Err(FieldCause::Overflow);
        }
    }
    if negative && magnitude == 0 {
        return Err(FieldCause::NegativeZero);
    }
    let value = magnitude as f64 * scale.quantum;
    Ok(if negative { -value } else { value })
}

fn zone_from_name(name: &str) -> Option<Zone> {
    ZONE_NAMES
        .iter()
        .find(|entry| entry.0 == name)
        .map(|entry| entry.1)
}

/// Reads an interrupt name, including `zone_changed_<zone>`.
fn interrupt_from_name(token: &str) -> Option<InterruptReason> {
    let reason = match token {
        "completed" => InterruptReason::Completed,
        "docked" => InterruptReason::Terminal(TerminalOutcome::Docked),
        "failed_contact_out_of_limits" => {
            InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::ContactOutOfLimits))
        }
        "failed_hull_collision" => {
            InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::HullCollision))
        }
        "failed_corridor_breach" => {
            InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::CorridorBreach))
        }
        "failed_fuel_exhausted" => {
            InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::FuelExhausted))
        }
        "failed_timeout" => {
            InterruptReason::Terminal(TerminalOutcome::Failed(FailureReason::Timeout))
        }
        "hold_acquired_250m" => InterruptReason::HoldAcquired(0),
        "hold_acquired_30m" => InterruptReason::HoldAcquired(1),
        "hold_acquired_10m" => InterruptReason::HoldAcquired(2),
        "actuator_alarm" => InterruptReason::ActuatorAlarm,
        "low_impulse" => InterruptReason::LowImpulse,
        _ => {
            let zone = token.strip_prefix("zone_changed_")?;
            InterruptReason::ZoneChanged(zone_from_name(zone)?)
        }
    };
    Some(reason)
}

fn line_1(text: &str, _s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(1, text);
    t.label("tick")?;
    d.tick = t.unsigned("tick")?;
    t.label("meas_tick")?;
    d.measurement_tick = t.unsigned("meas_tick")?;
    t.label("idealised")?;
    d.idealised = t.choice("idealised", &YES_NO)?;
    t.label("nav")?;
    d.valid = t.choice("nav", &VALID_INVALID)?;
    t.end()
}

fn line_2(text: &str, s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(2, text);
    t.label("range_m")?;
    d.range_m = t.fixed(s.pos, "range_m")?;
    t.end()
}

fn line_3(text: &str, s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(3, text);
    t.label("lateral_m")?;
    d.lateral_offset_d_m = t.labelled_pairs(["y", "z"], s.pos)?;
    t.end()
}

fn line_4(text: &str, s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(4, text);
    t.label("closing_m_s")?;
    d.closing_speed_m_s = t.fixed(s.vel, "closing_m_s")?;
    t.end()
}

fn line_5(text: &str, s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(5, text);
    t.label("lateral_vel_m_s")?;
    d.lateral_velocity_d_m_s = t.labelled_pairs(["y", "z"], s.vel)?;
    t.end()
}

fn line_6(text: &str, s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(6, text);
    t.label("attitude_deg")?;
    let [roll, pitch, yaw] = t.labelled_pairs(["roll", "pitch", "yaw"], s.angle)?;
    d.roll_deg = roll;
    d.pitch_deg = pitch;
    d.yaw_deg = yaw;
    t.end()
}

fn line_7(text: &str, s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(7, text);
    t.label("rel_rate_deg_s")?;
    d.rel_rate_body_deg_s = t.labelled_pairs(["x", "y", "z"], s.rate)?;
    t.end()
}

fn line_8(text: &str, s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(8, text);
    t.label("gyro_deg_s")?;
    d.body_gyro_deg_s = t.labelled_pairs(["x", "y", "z"], s.rate)?;
    t.end()
}

fn line_9(text: &str, s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(9, text);
    t.label("hill")?;
    match t.next_token() {
        "none" => {
            t.end()?;
            d.hill_basis_in_body = None;
            Ok(())
        }
        "e_r" => {
            let mut e_r_body = [0.0; 3];
            for slot in &mut e_r_body {
                *slot = t.fixed(s.unit, "e_r")?;
            }
            t.label("e_n")?;
            let mut e_n_body = [0.0; 3];
            for slot in &mut e_n_body {
                *slot = t.fixed(s.unit, "e_n")?;
            }
            t.end()?;
            d.hill_basis_in_body = Some(HillBasisBody { e_r_body, e_n_body });
            Ok(())
        }
        _ => Err(t.bad("e_r", FieldCause::Label)),
    }
}

fn line_10(text: &str, s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(10, text);
    t.label("impulse_left_n_s")?;
    d.remaining_impulse_n_s = t.fixed(s.impulse, "impulse_left_n_s")?;
    t.end()
}

fn line_11(text: &str, _s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(11, text);
    t.label("holds")?;
    t.label("250m")?;
    d.holds_completed[0] = t.choice("250m", &DONE_OPEN)?;
    t.label("30m")?;
    d.holds_completed[1] = t.choice("30m", &DONE_OPEN)?;
    t.label("10m")?;
    d.holds_completed[2] = t.choice("10m", &DONE_OPEN)?;
    t.end()
}

fn line_12(text: &str, _s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(12, text);
    t.label("zone")?;
    d.zone = t.choice("zone", &ZONE_NAMES)?;
    t.end()
}

fn line_13(text: &str, s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(13, text);
    t.label("corridor_margin_m")?;
    d.measured_corridor_margin_m = t.fixed(s.pos, "corridor_margin_m")?;
    t.end()
}

fn line_14(text: &str, _s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(14, text);
    t.label("last_turn")?;
    t.label("ticks")?;
    d.last_turn_ticks = t.unsigned("ticks")?;
    t.label("ended")?;
    d.last_interrupt = t.interrupt("ended")?;
    t.end()
}

fn line_15(text: &str, _s: &Scales, d: &mut PilotDisplay) -> Result<(), DisplayParseError> {
    let mut t = Tokens::new(15, text);
    t.label("alarm")?;
    d.actuator_alarm = t.choice("alarm", &ON_OFF)?;
    t.end()
}
