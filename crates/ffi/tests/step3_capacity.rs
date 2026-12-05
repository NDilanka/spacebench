use spacebench_dock_ffi::{sb_clone, sb_free, sb_new};
use std::ptr::null_mut;

// Separate integration binary: no other tests can occupy slots in this table.
#[test]
fn table_accepts_exactly_65536_live_handles_and_recovers_a_freed_slot() {
    struct Handles(Vec<u64>);
    impl Drop for Handles {
        fn drop(&mut self) {
            for handle in self.0.drain(..) {
                let _ = sb_free(handle);
            }
        }
    }
    let mut live = Handles(Vec::with_capacity(65_536));
    let mut original = 0;
    // reason: original is writable for one handle.
    assert_eq!(unsafe { sb_new(1, 0, 0, &mut original) }, 0);
    live.0.push(original);
    for _ in 1..65_536 {
        let mut clone = 0;
        // reason: clone is writable for one handle.
        assert_eq!(unsafe { sb_clone(original, &mut clone) }, 0);
        assert_ne!(clone, 0);
        live.0.push(clone);
    }
    assert_eq!(
        live.0
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        65_536
    );
    let mut sentinel = u64::MAX;
    // reason: null is a documented input and sentinel is writable for one handle.
    unsafe {
        assert_eq!(sb_new(7, 0, 3, null_mut()), -2);
        assert_eq!(sb_new(7, 0, 3, &mut sentinel), -4);
        assert_eq!(sb_clone(0, &mut sentinel), -1);
        assert_eq!(sb_clone(original, &mut sentinel), -11);
        assert_eq!(sb_new(1, 0, 0, &mut sentinel), -11);
    }
    assert_eq!(sentinel, u64::MAX);
    // reason: the table was just filled with 65,536 distinct handles.
    let stale = live.0.pop().expect("one live clone");
    assert_eq!(sb_free(stale), 0);
    let mut replacement = 0;
    // reason: replacement is writable for one handle.
    assert_eq!(unsafe { sb_clone(original, &mut replacement) }, 0);
    live.0.push(replacement);
    assert_ne!(replacement, stale);
    assert_eq!(sb_free(stale), -1);
}
