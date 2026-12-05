//! The handle table at its limit. This is its own test binary, so the global table starts empty.

use spacebench_dock_ffi::{SB_ERR_TABLE_FULL, SB_MAX_HANDLES, SB_OK, sb_free, sb_new};

#[test]
fn table_holds_max_handles_then_refuses_one_more() {
    let mut handles: Vec<u64> = Vec::with_capacity(SB_MAX_HANDLES as usize);
    for seed in 0..SB_MAX_HANDLES {
        let mut handle = 0u64;
        // reason: `handle` is a live local, so the out pointer is valid for one u64 write.
        let status = unsafe { sb_new(1, u64::from(seed), 0, &mut handle) };
        assert_eq!(status, SB_OK, "live handle {seed}");
        handles.push(handle);
    }
    let mut extra = 0u64;
    // reason: `extra` is a live local, so the out pointer is valid for one u64 write.
    let status = unsafe { sb_new(1, 0, 0, &mut extra) };
    assert_eq!(status, SB_ERR_TABLE_FULL, "one more than SB_MAX_HANDLES");
    assert_eq!(extra, 0, "no handle is written on error");

    assert_eq!(sb_free(handles[0]), SB_OK);
    // reason: `extra` is a live local, so the out pointer is valid for one u64 write.
    let status = unsafe { sb_new(1, 0, 0, &mut extra) };
    assert_eq!(status, SB_OK, "a freed slot is reused");
    assert_ne!(extra, handles[0], "the new handle is not the freed one");

    assert_eq!(sb_free(extra), SB_OK);
    for &handle in &handles[1..] {
        assert_eq!(sb_free(handle), SB_OK);
    }
}
