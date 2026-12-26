//! The half with a fake system, under the driver that runs a half as a host does; Windows' values
//! over a fake registry, and the crate's no-logging scan. Linux's files have their tests in
//! `linux/tests.rs`, the registry itself in `registry/tests.rs`.

use std::path::Path;
use std::sync::Arc;

use framebind_core::plugin::{PermissionState, PlatformHalf, PluginError, Reader};
use framebind_plugin_demo::CHANNEL;
use framebind_plugin_demo::platform::{DEVICE_INFO, FAIL, NOTIFICATIONS_ACCESS, SLOW};
use framebind_test::plugin::assert_no_logging;
use framebind_test::plugin::half::HalfDriver;

use crate::half::DemoHalf;
use crate::source::System;
use crate::windows_values::{Registry, RegistryText, WindowsSystem};

/// A system with these values.
#[derive(Default)]
struct FakeSystem {
    model: Option<String>,
    os_version: Option<String>,
}

impl System for FakeSystem {
    fn model(&self) -> Option<String> {
        self.model.clone()
    }

    fn os_version(&self) -> Option<String> {
        self.os_version.clone()
    }
}

fn driver(system: impl System + 'static, app_version: &str) -> HalfDriver {
    let half = DemoHalf::with_system(Some(Box::new(system)), app_version);
    HalfDriver::new(Arc::new(half))
}

/// The three texts the half answers.
fn device_info(driver: &HalfDriver) -> [String; 3] {
    let reply = driver.call(DEVICE_INFO, Vec::new()).answer();
    let reply = reply.expect("the device's values");
    let mut r = Reader::new(&reply);
    let texts = [(); 3].map(|()| r.str().expect("a text").to_owned());
    r.finish().expect("nothing after them");
    texts
}

#[test]
fn the_values_are_the_systems_and_the_apps() {
    let system = FakeSystem {
        model: Some("ThinkPad X1".to_owned()),
        os_version: Some("24.04".to_owned()),
    };
    let info = device_info(&driver(system, "1.2.3"));
    assert_eq!(info, ["ThinkPad X1", "24.04", "1.2.3"]);
    let info = device_info(&driver(FakeSystem::default(), ""));
    assert_eq!(info, ["", "", ""], "a value the system lacks is empty");
}

#[test]
fn each_long_value_is_cut() {
    // Two bytes a letter after the first byte, so the 256th byte is inside a letter.
    let long = format!("a{}", "é".repeat(200));
    let system = FakeSystem {
        model: Some(long.clone()),
        os_version: Some(long.clone()),
    };
    for text in device_info(&driver(system, &long)) {
        assert_eq!(text.len(), 255);
        assert!(long.starts_with(&text));
    }
}

#[test]
fn notifications_need_no_permission() {
    let driver = driver(FakeSystem::default(), "1");
    let access = |ask: u8| driver.call(NOTIFICATIONS_ACCESS, vec![ask]).answer();
    let granted = vec![PermissionState::Granted.to_wire()];
    assert_eq!(access(0), Ok(granted.clone()));
    assert_eq!(access(1), Ok(granted));
    assert_eq!(access(2), Err(PluginError::BadMessage));
}

/// A registry with these texts, by key and name.
struct FakeRegistry(Vec<(&'static str, &'static str, Vec<u16>)>);

impl Registry for FakeRegistry {
    fn read(&self, text: RegistryText) -> Option<Vec<u16>> {
        let mut found = self.0.iter();
        let found = found.find(|(key, name, _)| (*key, *name) == (text.key, text.name));
        found.map(|(_, _, units)| units.clone())
    }
}

const BIOS: &str = r"HARDWARE\DESCRIPTION\System\BIOS";
const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn windows_values_come_from_the_registry() {
    let registry = FakeRegistry(vec![
        (BIOS, "SystemProductName", units("Surface Laptop \0")),
        (CURRENT_VERSION, "DisplayVersion", units("24H2\0")),
    ]);
    let info = device_info(&driver(WindowsSystem(registry), "1"));
    assert_eq!(info, ["Surface Laptop", "24H2", "1"]);
}

#[test]
fn a_registry_lacking_a_value_gives_it_empty() {
    let info = device_info(&driver(WindowsSystem(FakeRegistry(Vec::new())), "1"));
    assert_eq!(info, ["", "", "1"]);
    let registry = FakeRegistry(vec![(CURRENT_VERSION, "DisplayVersion", units("24H2\0"))]);
    let info = device_info(&driver(WindowsSystem(registry), "1"));
    assert_eq!(info, ["", "24H2", "1"]);
}

#[test]
fn a_stored_text_is_read_leniently() {
    for (stored, shown) in [
        (Vec::new(), ""),
        (units("\0"), ""),
        (units("no nul"), "no nul"),
        (units("a\0b\0"), "a"),
        // Half of a pair.
        (vec![0x61, 0xD800, 0x62, 0], "a\u{fffd}b"),
    ] {
        let registry = FakeRegistry(vec![(BIOS, "SystemProductName", stored)]);
        let [model, ..] = device_info(&driver(WindowsSystem(registry), "1"));
        assert_eq!(model, shown);
    }
}

#[test]
fn the_channel_is_the_rust_halfs() {
    let half = DemoHalf::new("1");
    let channel = half.channel();
    assert_eq!(channel.name(), CHANNEL.name());
    assert_eq!(channel.is_sensitive(), CHANNEL.is_sensitive());
    assert_eq!(channel.message_limit(), CHANNEL.message_limit());
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
#[test]
fn a_new_half_answers_with_the_apps_version() {
    let driver = HalfDriver::new(Arc::new(DemoHalf::new("7.8")));
    assert_eq!(device_info(&driver)[2], "7.8");
}

/// Checks that every call to `half` is answered `Missing` and that it sends nothing.
fn assert_unavailable(half: DemoHalf) {
    let driver = HalfDriver::new(Arc::new(half));
    let log = driver.listen();
    for method in [DEVICE_INFO, FAIL, SLOW, NOTIFICATIONS_ACCESS, 9] {
        let answer = driver.call(method, Vec::new()).answer();
        assert_eq!(answer, Err(PluginError::Missing), "method {method}");
    }
    driver.unlisten();
    driver.close();
    driver.wait_for_hooks();
    assert_eq!(log.take(), Vec::new());
}

#[test]
fn a_half_with_no_system_answers_missing() {
    assert_unavailable(DemoHalf::with_system(None, "1"));
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
#[test]
fn elsewhere_every_call_is_missing() {
    assert_unavailable(DemoHalf::new("1"));
}

#[test]
fn ticks_and_slow_calls_reach_the_engine() {
    let half = DemoHalf::with_system(Some(Box::new(FakeSystem::default())), "1");
    let half = Arc::new(half);
    let driver = HalfDriver::new(Arc::clone(&half) as Arc<dyn PlatformHalf>);
    let _log = driver.listen();
    driver.wait_for_hooks();
    assert!(format!("{half:?}").contains("ticking: true"), "{half:?}");
    driver.unlisten();
    driver.wait_for_hooks();
    assert!(format!("{half:?}").contains("ticking: false"), "{half:?}");
    // The longest wait, 10 s, which the cancel and the close each end at once.
    let longest = 10_000_u32.to_le_bytes().to_vec();
    let cancelled = driver.call(SLOW, longest.clone());
    let closed = driver.call(SLOW, longest);
    driver.cancel(&cancelled);
    driver.close();
    driver.wait_for_hooks();
    driver.wait_for_calls();
    assert_eq!(closed.answer(), Err(PluginError::HostGone));
}

/// The systems' log functions, each built from two pieces so this file does not hold them.
const SYSTEM_LOG: [&str; 3] = [
    concat!("Output", "DebugString"),
    concat!("sys", "log"),
    concat!("sd_", "journal"),
];

#[test]
fn no_source_file_prints_or_logs() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = assert_no_logging(&src, &SYSTEM_LOG);
    for nested in ["src/linux/mod.rs", "src/registry/mod.rs"] {
        assert!(
            files.iter().any(|path| path.ends_with(nested)),
            "the walk reads the crate's nested sources: {files:?}"
        );
    }
}
