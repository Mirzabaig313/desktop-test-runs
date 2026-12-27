//! The Apple build on a fake Mac: an app made by `framebind create`, the Mac's tools as answers
//! keyed by program and arguments, and the lines a route prints. A route's steps are written out
//! in `steps.rs` as the program and arguments of every call, so a test compares the whole
//! sequence with what the build ran.

mod checks;
mod frameworks;
mod launch;
mod profile;
mod refusals;
mod routes;
mod signing;
mod steps;

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use super::build;
use crate::arguments::{BuildOptions, Platform, Profile, RunOptions};
use crate::exit::Failure;
use crate::output::Console;
use crate::pins::FRAMEWORK_VERSION;
use crate::system::fake::{FakeSystem, in_unix_form};
use crate::system::{Captured, Invocation, Os};
use steps::Step;

/// The app's folder on the fake machine.
pub(super) const APP: &str = "/work/hello";

/// The header the fake app's shell declares: two functions, and the lab's two, which the library
/// of an app does not define.
pub(super) const HEADER: &str = "uint32_t framebind_host_abi_version(void);\n\
                                 int64_t framebind_host_create_lab(const char *lab);\n\
                                 int32_t framebind_host_lab_tick(int64_t host);\n\
                                 void framebind_host_resize(void *host, uint32_t width);\n";

/// What the console got, read with the Mac's `/` in every path, on whatever machine the tests run.
#[derive(Default)]
pub(super) struct Recorder {
    out: RefCell<String>,
    err: RefCell<String>,
}

impl Console for Recorder {
    fn out(&self, text: &str) -> Result<(), Failure> {
        self.out.borrow_mut().push_str(text);
        Ok(())
    }

    fn err(&self, text: &str) {
        self.err.borrow_mut().push_str(text);
    }
}

impl Recorder {
    pub(super) fn out(&self) -> String {
        in_unix_form(&self.out.borrow())
    }

    pub(super) fn err(&self) -> String {
        in_unix_form(&self.err.borrow())
    }
}

/// A Mac with Xcode's tools and an app, and the way to run a build on it.
pub(super) struct Mac {
    pub(super) fake: FakeSystem,
}

pub(super) fn path(text: &str) -> PathBuf {
    PathBuf::from(text)
}

fn put(fake: &mut FakeSystem, relative: &str, text: &str) {
    fake.file(&Path::new(APP).join(relative), text.as_bytes());
}

/// The properties file `create` writes for an app with both Apple platforms.
pub(super) const PROPERTIES: &str = "apple.platforms = ios,mac\n\
                                     apple.id = com.example.hello-app\n\
                                     apple.name = Hello\n\
                                     apple.team =\n\
                                     apple.crate = hello-apple\n";

impl Mac {
    /// A Mac with every tool and an app of both platforms; no answer is queued.
    pub(super) fn new() -> Self {
        Self::on(Os::MacOs)
    }

    pub(super) fn on(os: Os) -> Self {
        let mut fake = FakeSystem::new(os);
        fake.variable("PATH", "/usr/bin:/cargo/bin")
            .variable("HOME", "/home/dev")
            .current_folder(APP);
        for tool in [
            "xcrun", "nm", "otool", "strings", "codesign", "plutil", "zip", "ditto", "security",
            "log",
        ] {
            fake.executable(&path(&format!("/usr/bin/{tool}")));
        }
        fake.executable(&path("/cargo/bin/cargo"))
            .executable(&path("/cargo/bin/rustup"))
            .folder(&path("/Xcode/iPhoneOS.sdk"))
            .folder(&path("/Xcode/iPhoneSimulator.sdk"))
            .folder(&path("/Xcode/MacOSX.sdk"))
            .executable(&path("/usr/libexec/PlistBuddy"));
        put(&mut fake, "framebind-apple.properties", PROPERTIES);
        put(
            &mut fake,
            "apple/FramebindHost/VERSION",
            &format!("{FRAMEWORK_VERSION}\n"),
        );
        let ffi = "apple/FramebindHost/Sources/FramebindHostFFI/include/framebind_host.h";
        put(&mut fake, ffi, HEADER);
        let shell = "apple/FramebindHost/Sources/FramebindHost";
        for file in [
            "Common/A.swift",
            "Common/B.swift",
            "iOS/C.swift",
            "macOS/D.swift",
        ] {
            put(&mut fake, &format!("{shell}/{file}"), "// shell\n");
        }
        put(
            &mut fake,
            &format!("{shell}/Common/NOTES.md"),
            "not Swift\n",
        );
        for file in [
            "App/iOS/AppDelegate.swift",
            "App/iOS/SceneDelegate.swift",
            "App/iOS/Info.plist",
            "App/macOS/AppDelegate.swift",
            "App/macOS/Info.plist",
            "App/PrivacyInfo.xcprivacy",
            "App/Assets.xcassets/Contents.json",
        ] {
            put(&mut fake, &format!("apple/{file}"), "// app\n");
        }
        Self { fake }
    }

    /// Queues each step's answer and effect.
    pub(super) fn install(&mut self, steps: &[Step]) {
        for step in steps {
            let arguments: Vec<&str> = step.args.iter().map(String::as_str).collect();
            self.fake.answer(
                &step.program,
                &arguments,
                Captured::exited(step.code, &step.out, &step.err),
            );
            if let Some((file, bytes)) = &step.effect {
                self.fake.effect(&step.program, &arguments, file, bytes);
            }
        }
    }

    /// Every tool call so far, as the command lines `-v` prints.
    pub(super) fn ran(&self) -> Vec<String> {
        self.fake
            .invocations()
            .iter()
            .map(Invocation::command_line)
            .collect()
    }

    /// Runs a build and returns its outcome and what it printed.
    pub(super) fn build(
        &self,
        options: &BuildOptions,
        verbose: bool,
    ) -> (Result<(), Failure>, Recorder) {
        let console = Recorder::default();
        let outcome = build(options, verbose, &self.fake, &console);
        (outcome, console)
    }
}

impl Mac {
    /// Runs `run` on the machine and returns its outcome and what it printed.
    pub(super) fn launch(
        &self,
        options: &RunOptions,
        verbose: bool,
    ) -> (Result<(), Failure>, Recorder) {
        let console = Recorder::default();
        let outcome = super::launch::launch(options, verbose, &self.fake, &console);
        (outcome, console)
    }
}

/// The options of a debug run for `platform`, ad hoc, with no device.
pub(super) fn run_options(platform: Platform) -> RunOptions {
    RunOptions {
        platform,
        ..RunOptions::default()
    }
}

/// The options of a debug build for `platform`, ad hoc.
pub(super) fn options(platform: Platform) -> BuildOptions {
    BuildOptions {
        platform,
        profile: Profile::Debug,
        ..BuildOptions::default()
    }
}

/// Runs a route on a fresh Mac with the steps installed and returns what it ran.
pub(super) fn run_steps(
    platform: Platform,
    steps: &[Step],
) -> (Mac, Result<(), Failure>, Recorder) {
    let mut mac = Mac::new();
    mac.install(steps);
    let (outcome, console) = mac.build(&options(platform), false);
    (mac, outcome, console)
}
