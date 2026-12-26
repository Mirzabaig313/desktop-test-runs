//! How long the look through this Windows' registry takes, which every pick with a type does
//! before its dialog comes. It is a program of its own, so its first number is of a process that
//! has not read the registry before, and it holds the crate's own sources, since the filter is not
//! public. Run it on a Windows machine, in a release build:
//! `cargo test --release -p framebind-plugin-file-picker-desktop --test filter_time -- --ignored --nocapture`.
#![cfg(target_os = "windows")]

use std::time::Instant;

use zeroize::Zeroizing;

#[path = "../src/filter/mod.rs"]
mod filter;
#[path = "../src/dialog/registry.rs"]
mod registry;

use filter::{ClassKey, Classes, Filter, MAX_CLASS_KEYS};

struct Registry;

impl Classes for Registry {
    fn key_at(&self, index: u32) -> ClassKey {
        registry::class_key_at(index)
    }

    fn type_of(&self, extension: &[u16]) -> Option<Zeroizing<String>> {
        registry::type_of(extension)
    }

    fn extension_of(&self, mime_type: &str) -> Option<Vec<u16>> {
        registry::extension_of(mime_type)
    }
}

/// It asserts no time: over 100 ms for the first, the half has to keep its last filter.
#[test]
#[ignore = "measures this machine's registry"]
fn the_time_of_a_filter() {
    let [first, second] = [(); 2].map(|()| {
        let start = Instant::now();
        let filter = Filter::of(&["image/jpeg"], &Registry).expect("a filter");
        let time = start.elapsed();
        assert!(String::from_utf16_lossy(&filter.patterns).contains("*.jpg"));
        assert_eq!(filter.name, filter::with_nul("image/jpeg"));
        time
    });
    let keys = (0..MAX_CLASS_KEYS)
        .find(|index| matches!(registry::class_key_at(*index), ClassKey::End))
        .expect("an end of the keys");
    println!("filter_time keys={keys} first={first:?} second={second:?}");
}
