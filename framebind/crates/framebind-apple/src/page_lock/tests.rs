use framebind_host::page_lock::{Kernel, PosixKernel, page_size_and_limit};

use super::*;

#[test]
fn the_kernel_reports_a_page_size_and_a_limit() {
    let (page, limit) = page_size_and_limit(&DARWIN);
    assert!(page.is_power_of_two(), "a page size is a power of two");
    assert!(page >= 4096, "Apple pages are 4 or 16 KiB");
    // Unlimited is mapped to `u64::MAX`; any other value is the environment's own (it can be 0
    // under `ulimit -l 0`), and is read the same way twice.
    assert!(limit == u64::MAX || limit < DARWIN.rlim_infinity);
    assert_eq!(page_size_and_limit(&DARWIN), (page, limit));
}

#[test]
fn a_real_range_locks_as_the_limit_allows() {
    let (page, limit) = page_size_and_limit(&DARWIN);
    let mut buffer = vec![0_u8; 3 * page];
    let start = buffer.as_mut_ptr().addr().next_multiple_of(page);
    let locked = PosixKernel.mlock(start, page);
    if limit == u64::MAX || limit >= u64::try_from(page).expect("a small page size") {
        assert!(locked, "the kernel locks one page the limit allows");
    }
    if locked {
        PosixKernel.munlock(start, page);
    }
}
