//! Modules that `cfg` keeps outside a test build, or in both builds, are not test modules.
#[cfg(not(test))]
mod real {
    pub fn one() -> i32 {
        1
    }
}

#[cfg(any(test, unix))]
mod either {
    pub fn two() -> i32 {
        2
    }
}

#[cfg(all(not(test), unix))]
mod production {
    pub fn three() -> i32 {
        3
    }
}

#[cfg(all(unix, target_pointer_width = "64"))]
mod sixty_four {
    pub fn four() -> i32 {
        4
    }
}
