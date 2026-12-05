//! Helpers at the C boundary: panic capture, null-buffer checks, buffer copies and lock recovery.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, MutexGuard};

use crate::{SB_ERR_BUFFER_TOO_SMALL, SB_ERR_PANIC, SB_OK};

/// Runs the body of one export and turns a panic into `SB_ERR_PANIC`.
pub(crate) fn guard(body: impl FnOnce() -> i32) -> i32 {
    // reason: a panic must not unwind into C, so it is caught here and reported as a status.
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(status) => status,
        Err(_) => SB_ERR_PANIC,
    }
}

/// Locks `mutex`, taking the guard of a poisoned lock as it is.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // reason: a panic inside a call is caught by `guard`, and the protected value is still a whole
    // session or table, so the lock is recovered instead of failing every later call.
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// True when `buf` is null and `cap` is not zero: the contract's `SB_ERR_NULL_POINTER` case.
pub(crate) fn null_buffer(buf: *mut u8, cap: usize) -> bool {
    buf.is_null() && cap > 0
}

/// Writes the byte length of `bytes` to `*out_len`, then copies `bytes` into `buf` if `cap` is
/// large enough. Too small a `cap` gives `SB_ERR_BUFFER_TOO_SMALL` and writes no text.
///
/// # Safety
///
/// `out_len` must be non-null and valid for one `usize` write. `buf` must be null only when `cap`
/// is 0, and otherwise valid for `cap` byte writes.
// SAFETY: callers uphold the `# Safety` contract documented above before this call.
pub(crate) unsafe fn write_bytes(
    bytes: &[u8],
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    let needed = bytes.len();
    // SAFETY: the caller guarantees that out_len is non-null and valid for one usize write.
    unsafe { out_len.write(needed) };
    if cap < needed {
        return SB_ERR_BUFFER_TOO_SMALL;
    }
    if needed > 0 {
        // SAFETY: needed is positive and cap is at least needed, so buf is not null (a null buf
        // has cap 0) and is valid for needed byte writes. bytes is a Rust slice, so it cannot
        // overlap the caller's buffer.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, needed) };
    }
    SB_OK
}
