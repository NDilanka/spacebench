//! C ABI over SpaceBench Dock for a Python host that loads the library with `ctypes`.
//!
//! `unsafe` appears only in this crate and in the wasm exports. Each `unsafe` attribute carries a
//! one-line reason comment.
//!
//! # C header
//!
//! ```c
//! #include <stddef.h>
//! #include <stdint.h>
//!
//! #define SB_ABI_VERSION 1
//!
//! /* status codes: 0 ok, negative error. Exact numbers are frozen here. */
//! #define SB_OK 0
//! #define SB_ERR_BAD_HANDLE -1
//! #define SB_ERR_NULL_POINTER -2
//! #define SB_ERR_BUFFER_TOO_SMALL -3   /* *out_len holds the needed length */
//! #define SB_ERR_BAD_ARGUMENT -4       /* tier, encoding, teacher or flag out of range */
//! #define SB_ERR_NOT_UTF8 -5
//! #define SB_ERR_ACTION_PARSE -6       /* time did not advance; detail in SbTurn.detail */
//! #define SB_ERR_COMMAND -7            /* time did not advance; detail in SbTurn.detail */
//! #define SB_ERR_NO_TEACHER -8
//! #define SB_ERR_NO_REFERENCE -9       /* oracle asked for, but the reference flight is not strict */
//! #define SB_ERR_PANIC -10
//! #define SB_ERR_TABLE_FULL -11
//! #define SB_ERR_EPISODE_ENDED -12     /* teacher asked for after the terminal outcome */
//!
//! #define SB_MAX_HANDLES 65536u        /* live handles; one more gives SB_ERR_TABLE_FULL */
//!
//! #define SB_FLAG_TEACHER 1u           /* keep a classical pilot in step with this flight */
//!
//! #define SB_ENCODING_TICKS 0u
//! #define SB_ENCODING_LADDER16 1u
//!
//! #define SB_TEACHER_CLASSICAL 0u      /* param ignored */
//! #define SB_TEACHER_COAST_RULE 1u     /* param = multiplier */
//! #define SB_TEACHER_BUDGET_ORACLE 2u  /* param = budget in percent, 110 = 1.10 */
//!
//! typedef struct { uint64_t config, truth, display, command, outcome; } SbHashes;
//!
//! typedef struct {
//!   uint64_t elapsed_ticks;
//!   double   total_impulse_n_s;
//!   double   remaining_impulse_n_s;
//!   uint32_t turns_taken;
//!   uint32_t safety_violations;
//!   int32_t  outcome;            /* 0 in flight, 1 docked, 2 contact_out_of_limits, 3 hull_collision,
//!                                   4 corridor_breach, 5 fuel_exhausted, 6 timeout */
//!   uint8_t  holds_completed[3];
//!   uint8_t  strict_success;     /* docked, three holds, zero violations */
//! } SbMetrics;
//!
//! typedef struct {
//!   uint32_t elapsed_turn_ticks;
//!   int32_t  interrupt;          /* 0 completed, 1 terminal, 2 hold_acquired, 3 zone_changed,
//!                                   4 actuator_alarm, 5 low_impulse */
//!   int32_t  interrupt_arg;      /* hold index, zone index (0 outer .. 3 terminal), or outcome code */
//!   int32_t  outcome;            /* as SbMetrics.outcome */
//!   int32_t  detail;             /* on SB_ERR_ACTION_PARSE / SB_ERR_COMMAND: which error, numbered
//!                                   in the order of the Rust enum's variants, starting at 1 */
//! } SbTurn;
//!
//! uint32_t sb_abi_version(void);
//! int32_t  sb_new(uint32_t tier, uint64_t seed, uint32_t flags, uint64_t *out_handle);
//! int32_t  sb_free(uint64_t handle);
//! int32_t  sb_clone(uint64_t handle, uint64_t *out_handle);
//! int32_t  sb_brief_text(uint64_t handle, uint32_t encoding, uint8_t *buf, size_t cap, size_t *out_len);
//! int32_t  sb_display_text(uint64_t handle, uint8_t *buf, size_t cap, size_t *out_len);
//! int32_t  sb_step_text(uint64_t handle, uint32_t encoding, const uint8_t *action, size_t len, SbTurn *out);
//! int32_t  sb_metrics(uint64_t handle, SbMetrics *out);
//! int32_t  sb_hashes(uint64_t handle, SbHashes *out);
//! int32_t  sb_teacher_action_text(uint64_t handle, uint32_t teacher, uint32_t param, uint32_t encoding,
//!                                 uint8_t *buf, size_t cap, size_t *out_len);
//! int32_t  sb_status_text(int32_t status, int32_t detail, uint8_t *buf, size_t cap, size_t *out_len);
//! ```
//!
//! # Handles and threads
//!
//! A handle is an opaque `u64` from a table of at most `SB_MAX_HANDLES` live handles. It is built
//! from a slot index and a generation, so a freed or unknown handle is detected and gives
//! `SB_ERR_BAD_HANDLE`. Handle `0` is never valid. The table is behind a lock that is held only
//! to find, add or remove a slot. Each slot has its own lock, held for the work of one call, so
//! calls on different handles from different threads are safe and run in parallel, and calls on
//! one handle run one after another. A panic inside a call is caught and reported as
//! `SB_ERR_PANIC`, and a poisoned lock is recovered so that the table stays usable. Catching
//! panics requires the default `panic = "unwind"` profile.
//!
//! # Teacher semantics
//!
//! - With `SB_FLAG_TEACHER`, the handle owns a `ClassicalPilot`. The pilot's `decide` runs exactly
//!   once per accepted turn, on the display from before that turn's step: at the first teacher
//!   query of that turn, or inside `sb_step_text` if no query was made. `sb_step_text` then calls
//!   `note_executed` with the command that was really executed, whoever chose it.
//! - The classical decision of the turn is cached. Each teacher query applies its own transform
//!   to that cached decision, so repeated queries with the same arguments return the same text and
//!   no query advances the pilot.
//! - A teacher query after the terminal outcome gives `SB_ERR_EPISODE_ENDED`.
//! - `SB_TEACHER_COAST_RULE` and `SB_TEACHER_BUDGET_ORACLE` transform the classical decision through
//!   `spacebench_labels::stretch_pure_coast` and `spacebench_labels::oracle_coast` without changing
//!   the pilot's state. `param` must be at least 1 for the coast rule, and at least 100 for the
//!   oracle, which gives both factors `param / 100`. Smaller values give `SB_ERR_BAD_ARGUMENT`.
//! - The reference flight is computed at the first oracle request on the handle, not in `sb_new`.
//!   It is then kept, and `sb_clone` copies it. An oracle request on a handle whose reference
//!   flight is not strict gives `SB_ERR_NO_REFERENCE`.
//! - Under `SB_ENCODING_LADDER16` the teacher's command goes through `project_to_ladder16` before
//!   it is rendered. The brief's `max_turn_ticks` is the cap.
//! - `sb_clone` copies the episode, the pilot and the cached decision, so the two handles are then
//!   independent.
//! - A rejected action (`SB_ERR_ACTION_PARSE`, `SB_ERR_COMMAND`) advances nothing: not the
//!   simulator, not the pilot, not a hash. If no teacher query was made in that turn, the pilot's
//!   `decide` has still not run.
//!
//! # Buffers
//!
//! Text buffers are not NUL-terminated. `*out_len` is the byte length. A null `buf` with `cap` 0
//! is allowed and reports the needed length. If `cap` is too small, the call returns
//! `SB_ERR_BUFFER_TOO_SMALL`, writes nothing, sets `*out_len` to the length needed, and changes no
//! state that a caller can observe, so the caller can retry with a larger buffer. A null `buf`
//! with a non-zero `cap`, a null `out_len`, a null `out` and a null `action` (whatever `len` is)
//! each give `SB_ERR_NULL_POINTER`.
//!
//! # Error precedence
//!
//! `SB_ERR_PANIC` is returned for a caught panic whatever else applies. Otherwise, when several
//! errors apply, the first one in this list is returned: `SB_ERR_NULL_POINTER`, `SB_ERR_BAD_HANDLE`,
//! `SB_ERR_BAD_ARGUMENT`, `SB_ERR_NOT_UTF8`, `SB_ERR_NO_TEACHER`, `SB_ERR_EPISODE_ENDED`,
//! `SB_ERR_NO_REFERENCE`, `SB_ERR_ACTION_PARSE`, `SB_ERR_COMMAND`, `SB_ERR_BUFFER_TOO_SMALL`,
//! `SB_ERR_TABLE_FULL`.
//!
//! # Detail numbers
//!
//! `SbTurn.detail` for `SB_ERR_ACTION_PARSE` is the variant of `spacebench_text::ActionParseError`,
//! numbered in declaration order from 1: `Empty` 1, `UnknownKeyword` 2, `MissingPulse` 3,
//! `BadPulse` 4, `BadJet` 5, `DuplicateJet` 6, `BadTicks` 7, `ZeroPulse` 8, `MissingCoast` 9,
//! `TrailingText` 10, `PulseOffLadder` 11, `CoastOffLadder` 12.
//!
//! For `SB_ERR_COMMAND` it is the variant of `spacebench_dock::CommandError`: `ZeroDuration` 1,
//! `PulseBelowMinimum` 2, `DurationOverflow` 3, `ExceedsTurnCap` 4, `EpisodeAlreadyEnded` 5.
//!
//! `sb_status_text` uses the same numbers. An out-of-range detail gives `SB_ERR_BAD_ARGUMENT`.
//!
//! # Safety of the exports
//!
//! Every export that takes a pointer is an `unsafe fn`, because the library cannot check that a
//! non-null pointer is valid. The caller must pass pointers that are null or valid for the
//! stated length for the whole call.

mod boundary;
mod codes;
mod messages;
mod session;
mod table;

use crate::boundary::{guard, lock, null_buffer, write_bytes};
use crate::codes::{encoding_from_code, teacher_from_code, tier_from_code};
use crate::messages::status_line;
use crate::session::Session;

/// `SB_ABI_VERSION`: the version of this C ABI. The Python wrapper checks it after loading.
pub const SB_ABI_VERSION: u32 = 1;

/// `SB_OK`: the call succeeded.
pub const SB_OK: i32 = 0;
/// `SB_ERR_BAD_HANDLE`: the handle is freed, unknown, or `0`.
pub const SB_ERR_BAD_HANDLE: i32 = -1;
/// `SB_ERR_NULL_POINTER`: a required pointer argument is null.
pub const SB_ERR_NULL_POINTER: i32 = -2;
/// `SB_ERR_BUFFER_TOO_SMALL`: the buffer is too small. `*out_len` holds the needed length.
pub const SB_ERR_BUFFER_TOO_SMALL: i32 = -3;
/// `SB_ERR_BAD_ARGUMENT`: the tier, encoding, teacher, flag or parameter is out of range.
pub const SB_ERR_BAD_ARGUMENT: i32 = -4;
/// `SB_ERR_NOT_UTF8`: the action bytes are not UTF-8.
pub const SB_ERR_NOT_UTF8: i32 = -5;
/// `SB_ERR_ACTION_PARSE`: the action text did not parse. Detail is in `SbTurn.detail`.
pub const SB_ERR_ACTION_PARSE: i32 = -6;
/// `SB_ERR_COMMAND`: the simulator refused the command. Detail is in `SbTurn.detail`.
pub const SB_ERR_COMMAND: i32 = -7;
/// `SB_ERR_NO_TEACHER`: the handle was not created with `SB_FLAG_TEACHER`.
pub const SB_ERR_NO_TEACHER: i32 = -8;
/// `SB_ERR_NO_REFERENCE`: the oracle was asked for, but the reference flight is not strict.
pub const SB_ERR_NO_REFERENCE: i32 = -9;
/// `SB_ERR_PANIC`: a panic was caught at the boundary.
pub const SB_ERR_PANIC: i32 = -10;
/// `SB_ERR_TABLE_FULL`: the handle table has no free slot.
pub const SB_ERR_TABLE_FULL: i32 = -11;
/// `SB_ERR_EPISODE_ENDED`: a teacher action was asked for after the terminal outcome.
pub const SB_ERR_EPISODE_ENDED: i32 = -12;

/// `SB_MAX_HANDLES`: the largest number of live handles. One more gives `SB_ERR_TABLE_FULL`.
pub const SB_MAX_HANDLES: u32 = 65_536;

/// `SB_FLAG_TEACHER`: keep a classical pilot in step with this flight.
pub const SB_FLAG_TEACHER: u32 = 1;

/// `SB_ENCODING_TICKS`: action text with any tick count the simulator accepts.
pub const SB_ENCODING_TICKS: u32 = 0;
/// `SB_ENCODING_LADDER16`: action text restricted to the `Ladder16` values.
pub const SB_ENCODING_LADDER16: u32 = 1;

/// `SB_TEACHER_CLASSICAL`: the classical decision. `param` is ignored.
pub const SB_TEACHER_CLASSICAL: u32 = 0;
/// `SB_TEACHER_COAST_RULE`: the classical decision with the coast rule. `param` is the multiplier.
pub const SB_TEACHER_COAST_RULE: u32 = 1;
/// `SB_TEACHER_BUDGET_ORACLE`: the classical decision with the budget oracle. `param` is the budget
/// in percent, so `110` means `1.10`.
pub const SB_TEACHER_BUDGET_ORACLE: u32 = 2;

/// The five canonical hashes of an episode, as in `spacebench_dock::EpisodeHashes`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SbHashes {
    /// Configuration hash.
    pub config: u64,
    /// Truth hash.
    pub truth: u64,
    /// Display hash.
    pub display: u64,
    /// Command hash.
    pub command: u64,
    /// Outcome hash.
    pub outcome: u64,
}

/// Episode metrics, read by `sb_metrics`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SbMetrics {
    /// Elapsed simulation ticks.
    pub elapsed_ticks: u64,
    /// Total delivered impulse (N s).
    pub total_impulse_n_s: f64,
    /// Remaining impulse budget (N s): the referee's exact value, not the display's rounded one.
    pub remaining_impulse_n_s: f64,
    /// Accepted turns.
    pub turns_taken: u32,
    /// Recorded safety violations.
    pub safety_violations: u32,
    /// Terminal outcome: `0` in flight, `1` docked, `2` contact_out_of_limits, `3` hull_collision,
    /// `4` corridor_breach, `5` fuel_exhausted, `6` timeout.
    pub outcome: i32,
    /// Hold points completed, for `[250 m, 30 m, 10 m]`, one byte each, `0` or `1`.
    pub holds_completed: [u8; 3],
    /// `1` when the flight is a strict success: docked, three holds, zero violations.
    pub strict_success: u8,
}

/// One accepted or rejected turn, written by `sb_step_text`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SbTurn {
    /// Ticks executed in the turn.
    pub elapsed_turn_ticks: u32,
    /// Interrupt: `0` completed, `1` terminal, `2` hold_acquired, `3` zone_changed,
    /// `4` actuator_alarm, `5` low_impulse.
    pub interrupt: i32,
    /// Hold index, zone index (`0` outer approach .. `3` terminal), or outcome code.
    pub interrupt_arg: i32,
    /// Terminal outcome code, as in [`SbMetrics::outcome`].
    pub outcome: i32,
    /// On `SB_ERR_ACTION_PARSE` and `SB_ERR_COMMAND`, the error number. See the crate documentation.
    pub detail: i32,
}

/// Returns `SB_ABI_VERSION`.
// reason: the exported symbol name must stay fixed so the host can find it.
#[unsafe(no_mangle)]
pub extern "C" fn sb_abi_version() -> u32 {
    SB_ABI_VERSION
}

/// Creates an episode for `tier` (`1` to `6`) and `seed`, with `flags` (`0` or `SB_FLAG_TEACHER`).
///
/// Writes the new handle to `*out_handle` on `SB_OK`. Any flag bit other than `SB_FLAG_TEACHER`
/// gives `SB_ERR_BAD_ARGUMENT`. A full table gives `SB_ERR_TABLE_FULL`.
///
/// # Safety
///
/// `out_handle` must be null or valid for one `u64` write.
// reason: the exported symbol name must stay fixed so the host can find it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_new(tier: u32, seed: u64, flags: u32, out_handle: *mut u64) -> i32 {
    guard(|| {
        if out_handle.is_null() {
            return SB_ERR_NULL_POINTER;
        }
        let Some(tier) = tier_from_code(tier) else {
            return SB_ERR_BAD_ARGUMENT;
        };
        if flags & !SB_FLAG_TEACHER != 0 {
            return SB_ERR_BAD_ARGUMENT;
        }
        match table::insert(Session::new(tier, seed, flags & SB_FLAG_TEACHER != 0)) {
            Ok(handle) => {
                // SAFETY: out_handle is non-null, and the contract makes it valid for one u64 write.
                unsafe { out_handle.write(handle) };
                SB_OK
            }
            Err(status) => status,
        }
    })
}

/// Frees `handle`. The slot is released and its generation changes, so the old handle is invalid.
///
/// A freed or unknown handle gives `SB_ERR_BAD_HANDLE`.
// reason: the exported symbol name must stay fixed so the host can find it.
#[unsafe(no_mangle)]
pub extern "C" fn sb_free(handle: u64) -> i32 {
    guard(|| match table::remove(handle) {
        Ok(_session) => SB_OK,
        Err(status) => status,
    })
}

/// Copies `handle` into a new handle, written to `*out_handle` on `SB_OK`.
///
/// The copy has the episode, the pilot, the cached decision and the reference flight. The two
/// handles are independent afterwards.
///
/// # Safety
///
/// `out_handle` must be null or valid for one `u64` write.
// reason: the exported symbol name must stay fixed so the host can find it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_clone(handle: u64, out_handle: *mut u64) -> i32 {
    guard(|| {
        if out_handle.is_null() {
            return SB_ERR_NULL_POINTER;
        }
        let slot = match table::get(handle) {
            Ok(slot) => slot,
            Err(status) => return status,
        };
        let copy = lock(&slot).clone();
        match table::insert(copy) {
            Ok(handle) => {
                // SAFETY: out_handle is non-null, and the contract makes it valid for one u64 write.
                unsafe { out_handle.write(handle) };
                SB_OK
            }
            Err(status) => status,
        }
    })
}

/// Writes the brief text of `handle`, with the action grammar in `encoding`, into `buf`.
///
/// Sets `*out_len` to the byte length on `SB_OK`. See the crate documentation for the buffer rule.
///
/// # Safety
///
/// `buf` must be null or valid for `cap` byte writes, and `out_len` null or valid for one `usize`
/// write.
// reason: the exported symbol name must stay fixed so the host can find it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_brief_text(
    handle: u64,
    encoding: u32,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    guard(|| {
        if out_len.is_null() || null_buffer(buf, cap) {
            return SB_ERR_NULL_POINTER;
        }
        let slot = match table::get(handle) {
            Ok(slot) => slot,
            Err(status) => return status,
        };
        let Some(encoding) = encoding_from_code(encoding) else {
            return SB_ERR_BAD_ARGUMENT;
        };
        let text = lock(&slot).brief_text(encoding);
        match text {
            // SAFETY: buf and out_len passed the checks above, and the contract makes them valid.
            Ok(text) => unsafe { write_bytes(text.as_bytes(), buf, cap, out_len) },
            Err(status) => status,
        }
    })
}

/// Writes the current display text of `handle` into `buf`.
///
/// The display is the one `Episode::observe` returns. Sets `*out_len` on `SB_OK`.
///
/// # Safety
///
/// `buf` must be null or valid for `cap` byte writes, and `out_len` null or valid for one `usize`
/// write.
// reason: the exported symbol name must stay fixed so the host can find it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_display_text(
    handle: u64,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    guard(|| {
        if out_len.is_null() || null_buffer(buf, cap) {
            return SB_ERR_NULL_POINTER;
        }
        let slot = match table::get(handle) {
            Ok(slot) => slot,
            Err(status) => return status,
        };
        let text = lock(&slot).display_text();
        match text {
            // SAFETY: buf and out_len passed the checks above, and the contract makes them valid.
            Ok(text) => unsafe { write_bytes(text.as_bytes(), buf, cap, out_len) },
            Err(status) => status,
        }
    })
}

/// Parses `len` bytes at `action` as one action in `encoding` and steps the episode with it.
///
/// On `SB_OK`, `*out` holds the turn. A rejected action (`SB_ERR_ACTION_PARSE` or `SB_ERR_COMMAND`)
/// advances nothing: not the simulator, not the pilot, and not a hash. On those two errors `*out`
/// is written with `detail` set, `elapsed_turn_ticks` 0, `interrupt` 0, `interrupt_arg` 0, and
/// `outcome` set to the episode's current outcome. Other errors leave `*out` untouched. The text
/// need not be NUL-terminated. Bytes that are not UTF-8 give `SB_ERR_NOT_UTF8`.
///
/// # Safety
///
/// `action` must be null or valid for `len` byte reads, and `out` null or valid for one `SbTurn`
/// write.
// reason: the exported symbol name must stay fixed so the host can find it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_step_text(
    handle: u64,
    encoding: u32,
    action: *const u8,
    len: usize,
    out: *mut SbTurn,
) -> i32 {
    guard(|| {
        if action.is_null() || out.is_null() {
            return SB_ERR_NULL_POINTER;
        }
        let slot = match table::get(handle) {
            Ok(slot) => slot,
            Err(status) => return status,
        };
        let Some(encoding) = encoding_from_code(encoding) else {
            return SB_ERR_BAD_ARGUMENT;
        };
        // SAFETY: action is non-null, and the contract makes it valid for len byte reads.
        let bytes = unsafe { std::slice::from_raw_parts(action, len) };
        let Ok(text) = std::str::from_utf8(bytes) else {
            return SB_ERR_NOT_UTF8;
        };
        let result = lock(&slot).step(encoding, text);
        match result {
            Ok(turn) => {
                // SAFETY: out is non-null, and the contract makes it valid for one SbTurn write.
                unsafe { out.write(turn) };
                SB_OK
            }
            Err(rejected) => {
                // SAFETY: out is non-null, and the contract makes it valid for one SbTurn write.
                unsafe { out.write(rejected.turn) };
                rejected.status
            }
        }
    })
}

/// Writes the metrics of `handle` to `*out` on `SB_OK`.
///
/// # Safety
///
/// `out` must be null or valid for one `SbMetrics` write.
// reason: the exported symbol name must stay fixed so the host can find it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_metrics(handle: u64, out: *mut SbMetrics) -> i32 {
    guard(|| {
        if out.is_null() {
            return SB_ERR_NULL_POINTER;
        }
        let slot = match table::get(handle) {
            Ok(slot) => slot,
            Err(status) => return status,
        };
        let metrics = lock(&slot).metrics();
        // SAFETY: out is non-null, and the contract makes it valid for one SbMetrics write.
        unsafe { out.write(metrics) };
        SB_OK
    })
}

/// Writes the five canonical hashes of `handle` to `*out` on `SB_OK`.
///
/// # Safety
///
/// `out` must be null or valid for one `SbHashes` write.
// reason: the exported symbol name must stay fixed so the host can find it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_hashes(handle: u64, out: *mut SbHashes) -> i32 {
    guard(|| {
        if out.is_null() {
            return SB_ERR_NULL_POINTER;
        }
        let slot = match table::get(handle) {
            Ok(slot) => slot,
            Err(status) => return status,
        };
        let hashes = lock(&slot).hashes();
        // SAFETY: out is non-null, and the contract makes it valid for one SbHashes write.
        unsafe { out.write(hashes) };
        SB_OK
    })
}

/// Writes the action text of the teacher's command for the current turn into `buf`.
///
/// `teacher` is one of the `SB_TEACHER_*` values, and `param` is as listed in the header. The
/// classical decision runs once per turn, as described in the teacher semantics. The result is
/// projected by `project_to_ladder16` first when `encoding` is `SB_ENCODING_LADDER16`. Sets
/// `*out_len` on `SB_OK`. Without `SB_FLAG_TEACHER` on the handle this gives `SB_ERR_NO_TEACHER`.
/// After the terminal outcome it gives `SB_ERR_EPISODE_ENDED`. The oracle on a handle without a
/// strict reference flight gives `SB_ERR_NO_REFERENCE`.
///
/// # Safety
///
/// `buf` must be null or valid for `cap` byte writes, and `out_len` null or valid for one `usize`
/// write.
// reason: the exported symbol name must stay fixed so the host can find it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_teacher_action_text(
    handle: u64,
    teacher: u32,
    param: u32,
    encoding: u32,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    guard(|| {
        if out_len.is_null() || null_buffer(buf, cap) {
            return SB_ERR_NULL_POINTER;
        }
        let slot = match table::get(handle) {
            Ok(slot) => slot,
            Err(status) => return status,
        };
        let Some(kind) = teacher_from_code(teacher, param) else {
            return SB_ERR_BAD_ARGUMENT;
        };
        let Some(encoding) = encoding_from_code(encoding) else {
            return SB_ERR_BAD_ARGUMENT;
        };
        let mut session = lock(&slot);
        let staged = match session.teacher_stage(kind, encoding) {
            Ok(staged) => staged,
            Err(status) => return status,
        };
        // SAFETY: buf and out_len passed the checks above, and the contract makes them valid.
        let status = unsafe { write_bytes(staged.text.as_bytes(), buf, cap, out_len) };
        if status == SB_OK {
            session.teacher_apply(staged);
        }
        status
    })
}

/// Writes a one-line English description of `status` into `buf`, and sets `*out_len`.
///
/// For `SB_ERR_ACTION_PARSE` and `SB_ERR_COMMAND`, `detail` selects the variant by the numbers in
/// the crate documentation. Other statuses ignore `detail`. `SB_OK` is a known status. An unknown
/// status, or an out-of-range detail, gives `SB_ERR_BAD_ARGUMENT`. The call needs no handle.
///
/// # Safety
///
/// `buf` must be null or valid for `cap` byte writes, and `out_len` null or valid for one `usize`
/// write.
// reason: the exported symbol name must stay fixed so the host can find it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sb_status_text(
    status: i32,
    detail: i32,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    guard(|| {
        if out_len.is_null() || null_buffer(buf, cap) {
            return SB_ERR_NULL_POINTER;
        }
        let Some(line) = status_line(status, detail) else {
            return SB_ERR_BAD_ARGUMENT;
        };
        // SAFETY: buf and out_len passed the checks above, and the contract makes them valid.
        unsafe { write_bytes(line.as_bytes(), buf, cap, out_len) }
    })
}
