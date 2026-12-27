use super::GLIBC;
use crate::test_support::assert_c_compiles;

#[test]
fn the_linux_constants_match_the_headers() {
    // `cc -E` does not expand an enum entry (`_SC_PAGESIZE` is one), so the compiler checks
    // each value with a static assertion instead.
    assert_c_compiles(&format!(
        "#include <sys/resource.h>\n\
         #include <unistd.h>\n\
         _Static_assert(RLIMIT_MEMLOCK == {}, \"RLIMIT_MEMLOCK\");\n\
         _Static_assert(_SC_PAGESIZE == {}, \"_SC_PAGESIZE\");\n\
         _Static_assert(RLIM_INFINITY == {}ULL, \"RLIM_INFINITY\");\n",
        GLIBC.rlimit_memlock, GLIBC.sc_pagesize, GLIBC.rlim_infinity
    ));
}

/// After the host's own step a secret buffer's pages are locked, as `locked_memory` tells an app.
/// The one test of the process that installs the lock; the install happens once.
#[test]
fn the_host_installs_the_page_lock() {
    use framebind_text::{LockedMemory, locked_memory};

    let lines = std::cell::RefCell::new(Vec::new());
    super::install(&|line| lines.borrow_mut().push(line.to_owned()));
    let lines = lines.into_inner();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("memlock_kib="), "{lines:?}");
    assert_ne!(locked_memory(), LockedMemory::NotAvailable);
}
