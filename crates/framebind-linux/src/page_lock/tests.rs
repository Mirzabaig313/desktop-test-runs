use super::GLIBC;
use crate::test_support::assert_c_compiles;

#[test]
fn the_linux_constants_match_the_headers() {
    // `_SC_PAGESIZE` is an enum entry, which `cc -E` does not expand, so the compiler checks the
    // values with static assertions.
    assert_c_compiles(&format!(
        "#include <sys/resource.h>\n\
         #include <unistd.h>\n\
         _Static_assert(RLIMIT_MEMLOCK == {}, \"RLIMIT_MEMLOCK\");\n\
         _Static_assert(_SC_PAGESIZE == {}, \"_SC_PAGESIZE\");\n\
         _Static_assert(RLIM_INFINITY == {}ULL, \"RLIM_INFINITY\");\n",
        GLIBC.rlimit_memlock, GLIBC.sc_pagesize, GLIBC.rlim_infinity
    ));
}

/// The variable that makes this test binary, run again as a child, install the lock.
const CHILD: &str = "FRAMEBIND_LINUX_PAGE_LOCK_CHILD";

/// Runs in a process of its own: the lock is per process, and a test of `run` installs it too.
#[test]
fn the_host_installs_the_page_lock() {
    use framebind_text::{LockedMemory, locked_memory};

    if std::env::var_os(CHILD).is_none() {
        let test = "page_lock::tests::the_host_installs_the_page_lock";
        let output = std::process::Command::new(std::env::current_exe().expect("this program"))
            .args(["--exact", test, "--test-threads=1"])
            .env(CHILD, "1")
            .output()
            .expect("the test binary runs again");
        let shown = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{shown}");
        assert!(shown.contains("1 passed"), "the test ran: {shown}");
        return;
    }
    assert_eq!(locked_memory(), LockedMemory::NotAvailable, "no lock yet");
    let lines = std::cell::RefCell::new(Vec::new());
    super::install(&|line| lines.borrow_mut().push(line.to_owned()));
    let lines = lines.into_inner();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("memlock_kib="), "{lines:?}");
    assert_ne!(locked_memory(), LockedMemory::NotAvailable);
}
