//! The fixture font of this crate's tests, the driver's fixture with the Linux shell's input, and a
//! user's home of a test's own.

#[cfg(target_os = "linux")]
use std::io::Write;
#[cfg(target_os = "linux")]
use std::process::{Command, Stdio};

use framebind_host::AppConfig;
use framebind_text::{Font, FontCollection};

use crate::shell_input::{FIELD_KEYS, LinuxInput};
use framebind_host::driver::testing;

const FONT: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

/// The app id these tests give the process, which takes one.
#[cfg(target_os = "linux")]
pub(crate) const APP_ID: &str = "dev.framebind.hosttest";

/// Held by a test that sets [`APP_ID`] or looks whether it is set.
#[cfg(target_os = "linux")]
pub(crate) static APP_ID_TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Holds that the C `source`, static assertions over the system's headers, compiles: what this
/// crate declares by hand is what the headers say. The compiler is `CC` when set, else `cc`, which
/// a Rust build on `linux-gnu` needs as its linker anyway. Nothing is written to disk.
#[cfg(target_os = "linux")]
pub(crate) fn assert_c_compiles(source: &str) {
    let compiler = std::env::var("CC").unwrap_or_else(|_| String::from("cc"));
    let mut compiler = Command::new(compiler)
        .args(["-x", "c", "-fsyntax-only", "-"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("a C compiler and the C library's headers are installed");
    compiler
        .stdin
        .take()
        .expect("stdin is piped above")
        .write_all(source.as_bytes())
        .expect("the compiler reads its input");
    let output = compiler
        .wait_with_output()
        .expect("the compiler runs to its end");
    assert!(
        output.status.success(),
        "a declaration differs from the headers:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// An empty folder of the test's own, gone when the value drops.
#[cfg(target_os = "linux")]
pub(crate) struct Home(std::path::PathBuf);

#[cfg(target_os = "linux")]
impl Home {
    pub(crate) fn new() -> Home {
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("framebind-home-{}-{count}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).expect("a new folder");
        Home(path)
    }

    pub(crate) fn path(&self) -> &std::path::Path {
        &self.0
    }

    /// The variables of a user whose home this is.
    pub(crate) fn variable(&self) -> impl Fn(&str) -> Option<std::ffi::OsString> {
        let home = self.0.clone();
        move |name| (name == "HOME").then(|| home.clone().into_os_string())
    }
}

#[cfg(target_os = "linux")]
impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The fixture font as the one font of a collection.
pub(crate) fn fonts() -> FontCollection {
    FontCollection::single(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// The driver's fixture with the Linux shell's input.
pub(crate) type Fixture = testing::Fixture<LinuxInput>;

/// A driver of `config`'s app with the Linux shell's input.
pub(crate) fn fixture_of(config: AppConfig) -> Fixture {
    testing::fixture_with(fonts(), config, FIELD_KEYS, LinuxInput::default())
}

/// A driver of the gallery with the Linux shell's input.
pub(crate) fn gallery() -> Fixture {
    fixture_of(AppConfig::new(framebind_gallery::gallery))
}
