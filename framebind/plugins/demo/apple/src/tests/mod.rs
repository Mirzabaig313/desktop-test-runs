//! The half with a fake system, under the driver that runs a half as a host does; what each value
//! means, and the crate's no-logging scan.

use std::collections::HashMap;
use std::ffi::CStr;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use framebind_core::plugin::{PermissionState, PlatformHalf, PluginError, Reader};
use framebind_plugin_demo::CHANNEL;
use framebind_plugin_demo::platform::{DEVICE_INFO, FAIL, NOTIFICATIONS_ACCESS, SLOW};
use framebind_test::plugin::assert_no_logging;
use framebind_test::plugin::half::HalfDriver;

use crate::half::DemoHalf;
use crate::source::{OLDER_MODEL, PRODUCT, System, state_of};

/// A hang guard only: every wait ends by the event it waits for.
const LONG: Duration = Duration::from_secs(10);

/// A system with these values.
#[derive(Default)]
struct FakeSystem {
    kernel: HashMap<&'static CStr, String>,
    version: [isize; 3],
    app_version: Option<String>,
    status: Option<isize>,
    /// The status after the user was asked.
    status_after: Mutex<Option<isize>>,
    /// Told when the user is asked, and waited for as their answer.
    dialog: Option<(Sender<()>, Mutex<Receiver<()>>)>,
}

impl System for FakeSystem {
    fn kernel_text(&self, name: &CStr) -> Option<String> {
        self.kernel.get(name).cloned()
    }

    fn os_version(&self) -> [isize; 3] {
        self.version
    }

    fn app_version(&self) -> Option<String> {
        self.app_version.clone()
    }

    fn ask_for_notifications(&self) {
        if let Some((asked_to, answer)) = &self.dialog {
            let _ = asked_to.send(());
            let answer = answer.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = answer.recv_timeout(LONG);
        }
        let mut after = self
            .status_after
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *after = Some(2);
    }

    fn authorization_status(&self) -> Option<isize> {
        let after = self
            .status_after
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        after.or(self.status)
    }
}

fn driver(system: FakeSystem) -> HalfDriver {
    HalfDriver::new(Arc::new(DemoHalf::with_system(Some(Box::new(system)))))
}

/// The three texts `system` answers.
fn device_info(system: FakeSystem) -> [String; 3] {
    let reply = driver(system)
        .call(DEVICE_INFO, Vec::new())
        .answer()
        .expect("the device's values");
    let mut r = Reader::new(&reply);
    let texts = [(); 3].map(|()| r.str().expect("a text").to_owned());
    r.finish().expect("nothing after them");
    texts
}

fn kernel(values: &[(&'static CStr, &str)]) -> HashMap<&'static CStr, String> {
    values
        .iter()
        .map(|(name, value)| (*name, (*value).to_owned()))
        .collect()
}

#[test]
fn the_product_names_the_model() {
    let info = device_info(FakeSystem {
        kernel: kernel(&[(PRODUCT, "Mac16,12"), (OLDER_MODEL, "older")]),
        version: [27, 3, 0],
        app_version: Some("1.2".to_owned()),
        ..FakeSystem::default()
    });
    assert_eq!(info, ["Mac16,12", "27.3", "1.2"]);
}

#[test]
fn an_older_system_names_its_model() {
    let info = device_info(FakeSystem {
        kernel: kernel(&[(OLDER_MODEL, "Mac14,2")]),
        version: [14, 6, 1],
        ..FakeSystem::default()
    });
    assert_eq!(info, ["Mac14,2", "14.6.1", ""]);
    let info = device_info(FakeSystem::default());
    assert_eq!(info[0], "", "a system that names none");
}

#[test]
fn a_long_model_is_cut() {
    // Two bytes a letter after the first byte, so the 256th byte is inside a letter.
    let long = format!("a{}", "é".repeat(200));
    let info = device_info(FakeSystem {
        kernel: kernel(&[(PRODUCT, &long)]),
        ..FakeSystem::default()
    });
    assert_eq!(info[0].len(), 255);
    assert!(long.starts_with(&info[0]));
}

#[test]
fn each_status_has_its_state() {
    for (status, state) in [
        (-1, None),
        (0, Some(PermissionState::Denied)),
        (1, Some(PermissionState::Blocked)),
        (2, Some(PermissionState::Granted)),
        (3, Some(PermissionState::Granted)),
        (4, Some(PermissionState::Granted)),
        (5, None),
    ] {
        assert_eq!(state_of(status), state, "{status}");
    }
}

#[test]
fn access_reads_and_a_request_asks_first() {
    let driver = driver(FakeSystem {
        status: Some(0),
        ..FakeSystem::default()
    });
    let access = |ask: u8| driver.call(NOTIFICATIONS_ACCESS, vec![ask]).answer();
    assert_eq!(access(0), Ok(vec![PermissionState::Denied.to_wire()]));
    assert_eq!(access(1), Ok(vec![PermissionState::Granted.to_wire()]));
    assert_eq!(access(2), Err(PluginError::BadMessage));
}

#[test]
fn an_unknown_status_is_missing() {
    for status in [None, Some(9)] {
        let driver = driver(FakeSystem {
            status,
            ..FakeSystem::default()
        });
        let answer = driver.call(NOTIFICATIONS_ACCESS, vec![0]).answer();
        assert_eq!(answer, Err(PluginError::Missing), "{status:?}");
    }
}

#[test]
fn a_dialog_holds_no_hook_and_no_call() {
    let (asked_to, asked) = channel();
    let (answer_to, answer) = channel();
    let driver = driver(FakeSystem {
        dialog: Some((asked_to, Mutex::new(answer))),
        ..FakeSystem::default()
    });
    let request = driver.call(NOTIFICATIONS_ACCESS, vec![1]);
    asked.recv_timeout(LONG).expect("the user is asked");
    assert!(driver.call(DEVICE_INFO, Vec::new()).answer().is_ok());
    driver.cancel(&request);
    driver.close();
    driver.wait_for_hooks();
    answer_to.send(()).expect("the dialog still shows");
    driver.wait_for_calls();
}

#[test]
fn the_channel_is_the_rust_halfs() {
    let half = DemoHalf::new();
    let channel = half.channel();
    assert_eq!(channel.name(), CHANNEL.name());
    assert_eq!(channel.is_sensitive(), CHANNEL.is_sensitive());
    assert_eq!(channel.message_limit(), CHANNEL.message_limit());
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
    assert_unavailable(DemoHalf::with_system(None));
}

#[cfg(not(target_vendor = "apple"))]
#[test]
fn off_apple_every_call_is_missing() {
    assert_unavailable(DemoHalf::new());
}

#[test]
fn a_listener_gets_ticks() {
    let half = Arc::new(DemoHalf::with_system(Some(Box::new(FakeSystem::default()))));
    let driver = HalfDriver::new(Arc::clone(&half) as Arc<dyn PlatformHalf>);
    let _log = driver.listen();
    driver.wait_for_hooks();
    assert!(format!("{half:?}").contains("ticking: true"), "{half:?}");
    driver.unlisten();
    driver.wait_for_hooks();
    assert!(format!("{half:?}").contains("ticking: false"), "{half:?}");
}

/// The system's log functions on Apple systems, each built from two pieces so this file does
/// not hold them.
const SYSTEM_LOG: [&str; 2] = [concat!("NS", "Log"), concat!("os_", "log")];

#[test]
fn no_source_file_prints_or_logs() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = assert_no_logging(&src, &SYSTEM_LOG);
    assert!(
        files.iter().any(|path| path.ends_with("src/info/mod.rs")),
        "the walk reads the crate's nested sources: {files:?}"
    );
}
