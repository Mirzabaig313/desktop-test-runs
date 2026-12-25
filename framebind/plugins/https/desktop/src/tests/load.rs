//! The steps of the load with a fake loader: what is read, in which order, and what stops it.

use std::cell::RefCell;
use std::ffi::CStr;

use crate::curl_rules::load::{LIBRARIES, Loader, MIN_VERSION, Unavailable, Version, load};

/// A machine with a libcurl as the fields say; `steps` records what the load asked of it.
struct Machine {
    key_log: bool,
    libraries: Vec<(&'static CStr, Version)>,
    threads: Option<usize>,
    init: bool,
    steps: RefCell<Vec<String>>,
}

const MODERN: Version = Version {
    number: 0x08_0e_01,
    is_thread_safe: true,
};

/// Ubuntu 22.04's 7.81.0.
const OLD: Version = Version {
    number: 0x07_51_00,
    is_thread_safe: false,
};

impl Machine {
    fn with(version: Version) -> Machine {
        Machine {
            key_log: false,
            libraries: vec![(LIBRARIES[0], version)],
            threads: Some(1),
            init: true,
            steps: RefCell::default(),
        }
    }

    fn steps(&self) -> Vec<String> {
        self.steps.borrow().clone()
    }

    fn step(&self, step: impl Into<String>) {
        self.steps.borrow_mut().push(step.into());
    }
}

impl Loader for Machine {
    type Library = (&'static CStr, Version);

    fn key_log_is_set(&self) -> bool {
        self.step("variable");
        self.key_log
    }

    fn open(&self, name: &'static CStr) -> Option<Self::Library> {
        self.step(name.to_str().expect("ASCII"));
        self.libraries
            .iter()
            .copied()
            .find(|(found, _)| *found == name)
    }

    fn version(&self, library: &Self::Library) -> Version {
        library.1
    }

    fn threads(&self) -> Option<usize> {
        self.step("threads");
        self.threads
    }

    fn init(&self, _library: &Self::Library) -> bool {
        self.step("init");
        self.init
    }
}

#[test]
fn a_library_is_opened_and_initialised_once() {
    let machine = Machine::with(MODERN);
    assert_eq!(load(&machine), Ok(((LIBRARIES[0], MODERN), MODERN.number)));
    // Thread-safe, so the threads are not counted.
    assert_eq!(machine.steps(), ["variable", "libcurl.so.4", "init"]);
}

#[test]
fn the_variable_set_stops_the_load_before_any_library() {
    let machine = Machine {
        key_log: true,
        ..Machine::with(MODERN)
    };
    assert_eq!(load(&machine), Err(Unavailable::KeyLog));
    assert_eq!(machine.steps(), ["variable"]);
}

#[test]
fn the_second_name_stands_in_for_a_library_that_is_missing_or_too_old() {
    let missing = Machine {
        libraries: vec![(LIBRARIES[1], MODERN)],
        ..Machine::with(MODERN)
    };
    assert_eq!(load(&missing), Ok(((LIBRARIES[1], MODERN), MODERN.number)));
    let too_old = Version {
        number: MIN_VERSION - 1,
        is_thread_safe: false,
    };
    let old_first = Machine {
        libraries: vec![(LIBRARIES[0], too_old), (LIBRARIES[1], MODERN)],
        ..Machine::with(MODERN)
    };
    assert_eq!(
        load(&old_first),
        Ok(((LIBRARIES[1], MODERN), MODERN.number))
    );
}

#[test]
fn no_library_or_only_one_under_the_floor_is_missing() {
    let none = Machine {
        libraries: Vec::new(),
        ..Machine::with(MODERN)
    };
    assert_eq!(load(&none), Err(Unavailable::Missing));
    assert_eq!(
        none.steps(),
        ["variable", "libcurl.so.4", "libcurl-gnutls.so.4"]
    );
    let too_old = Machine::with(Version {
        number: 0x07_35_01,
        is_thread_safe: true,
    });
    assert_eq!(load(&too_old), Err(Unavailable::Missing));
    assert!(!too_old.steps().contains(&"init".to_owned()));
}

#[test]
fn a_library_that_is_not_thread_safe_needs_a_process_with_one_thread() {
    let one = Machine::with(OLD);
    assert_eq!(load(&one), Ok(((LIBRARIES[0], OLD), OLD.number)));
    assert_eq!(one.steps(), ["variable", "libcurl.so.4", "threads", "init"]);
    for threads in [Some(2), Some(0), None] {
        let machine = Machine {
            threads,
            ..Machine::with(OLD)
        };
        assert_eq!(load(&machine), Err(Unavailable::Missing), "{threads:?}");
        assert!(!machine.steps().contains(&"init".to_owned()));
    }
}

#[test]
fn a_failed_init_is_missing() {
    let machine = Machine {
        init: false,
        ..Machine::with(MODERN)
    };
    assert_eq!(load(&machine), Err(Unavailable::Missing));
}
