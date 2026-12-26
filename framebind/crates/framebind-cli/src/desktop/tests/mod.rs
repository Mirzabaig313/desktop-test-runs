//! The desktop builds. For Linux: a fake machine with an app of `framebind create`, an answer for each
//! tool of its build and a program made of the bytes the ELF reader reads, so every test runs anywhere.
//! `windows` has the same for Windows, with the PE reader's bytes.

mod entry;
mod launch;
mod linux;
mod machine_paths;
mod resources;
mod windows;

use std::cell::RefCell;
use std::path::Path;

use super::route::{Built, Purpose, Request};
use super::{launch as start, linux as route};
use crate::arguments::{BuildOptions, Platform, Profile, RunOptions};
use crate::binary::tests::elf::linux_program;
use crate::exit::Failure;
use crate::output::Console;
use crate::pins::FRAMEWORK_VERSION;
use crate::system::fake::{FakeSystem, in_unix_form};
use crate::system::{Captured, Invocation, Os};

/// The dynamic loader of x86-64.
const LOADER: &str = "/lib64/ld-linux-x86-64.so.2";

const SETTINGS: &str = "desktop.platforms = linux,windows\n\
                        desktop.crate = hello-desktop\n\
                        desktop.title = Hello App\n\
                        desktop.id = com.example.hello_app\n";

const CARGO: &str = "/cargo/bin/cargo";
const RUSTC: &str = "/cargo/bin/rustc";
const TAR: &str = "/usr/bin/tar";
const TRIPLE: &str = "x86_64-unknown-linux-gnu";

/// What the console got.
#[derive(Default)]
struct Recorder {
    out: RefCell<String>,
    err: RefCell<String>,
    /// Whether the reader stopped reading.
    is_closed: bool,
}

impl Console for Recorder {
    fn out(&self, text: &str) -> Result<(), Failure> {
        self.out.borrow_mut().push_str(text);
        if self.is_closed {
            return Err(Failure::output_closed());
        }
        Ok(())
    }

    fn err(&self, text: &str) {
        self.err.borrow_mut().push_str(text);
    }
}

impl Recorder {
    fn out(&self) -> String {
        in_unix_form(&self.out.borrow())
    }

    fn err(&self) -> String {
        self.err.borrow().clone()
    }
}

/// A Linux machine with an app in `folder` and an answer for every tool of its build.
struct Machine {
    fake: FakeSystem,
    folder: String,
}

/// The program the fake cargo makes: what the template's app needs.
fn good_program() -> Vec<u8> {
    linux_program(
        &["libgcc_s.so.1", "libm.so.6", "libc.so.6"],
        &[],
        Some(LOADER),
    )
}

/// The arguments of `cargo build` of the desktop crate.
fn cargo_build(profile: Profile) -> Vec<&'static str> {
    let mut line = vec![
        "build",
        "--locked",
        "-p",
        "hello-desktop",
        "--target",
        TRIPLE,
    ];
    if profile == Profile::Release {
        line.push("--release");
    }
    line.push("--message-format=json-render-diagnostics");
    line
}

impl Machine {
    fn new() -> Self {
        Self::at(Os::Linux, "/work/hello")
    }

    fn at(os: Os, folder: &str) -> Self {
        let mut fake = FakeSystem::new(os);
        fake.variable("PATH", "/usr/bin:relative:/cargo/bin")
            .variable("HOME", "/home/dev")
            .current_folder(&format!("{folder}/crates"))
            .executable(Path::new(CARGO))
            .executable(Path::new(RUSTC))
            .executable(Path::new(TAR));
        for (file, text) in [
            ("framebind-desktop.properties", SETTINGS),
            ("Cargo.toml", "[workspace]\n"),
            ("Cargo.lock", "version = 4\n"),
            ("crates/hello-desktop/Cargo.toml", "[package]\n"),
            ("crates/hello-desktop/icon.svg", "<svg/>"),
        ] {
            fake.file(&Path::new(folder).join(file), text.as_bytes());
        }
        let ok = || Captured::exited(0, "", "");
        fake.answer(
            RUSTC,
            &["-vV"],
            Captured::exited(0, &format!("rustc 1.101.0\nhost: {TRIPLE}\n"), ""),
        )
        .answer(CARGO, &["generate-lockfile"], ok())
        .answer(CARGO, &["fetch", "--locked", "--target", TRIPLE], ok())
        .answer(
            CARGO,
            &["pkgid", "--locked", "--offline", "framebind-desktop"],
            Captured::exited(
                0,
                &format!("registry+https://x#framebind-desktop@{FRAMEWORK_VERSION}\n"),
                "",
            ),
        );
        let mut machine = Self {
            fake,
            folder: folder.to_owned(),
        };
        for profile in [Profile::Debug, Profile::Release] {
            let report = machine.report("hello", profile);
            machine.fake.answer(
                CARGO,
                &cargo_build(profile),
                Captured::exited(0, &report, ""),
            );
        }
        machine.makes(&good_program());
        machine
    }

    /// Where cargo leaves the program `name`.
    fn built(&self, name: &str, profile: Profile) -> String {
        let folder = match profile {
            Profile::Debug => "debug",
            Profile::Release => "release",
        };
        format!("{}/target/{TRIPLE}/{folder}/{name}", self.folder)
    }

    /// cargo's line for the program `name`.
    fn report(&self, name: &str, profile: Profile) -> String {
        let folder = &self.folder;
        let built = self.built(name, profile);
        format!(
            "{{\"reason\":\"compiler-artifact\",\"package_id\":\"path+file://{folder}/crates/\
             hello-desktop#0.2.0\",\"manifest_path\":\"{folder}/crates/hello-desktop/Cargo.toml\",\
             \"target\":{{\"kind\":[\"bin\"],\"crate_types\":[\"bin\"],\"name\":\"{name}\"}},\
             \"filenames\":[\"{built}\"],\"executable\":\"{built}\",\"fresh\":false}}\n"
        )
    }

    /// Makes cargo leave `bytes` as the program.
    fn makes(&mut self, bytes: &[u8]) {
        for profile in [Profile::Debug, Profile::Release] {
            let built = self.built("hello", profile);
            self.fake
                .effect(CARGO, &cargo_build(profile), Path::new(&built), bytes);
        }
    }

    /// Replaces the app's settings.
    fn settings(&mut self, text: &str) {
        let file = Path::new(&self.folder).join("framebind-desktop.properties");
        self.fake.file(&file, text.as_bytes());
    }

    fn build_for(
        &self,
        options: &BuildOptions,
        purpose: Purpose,
    ) -> (Result<Built, Failure>, Recorder) {
        let console = Recorder::default();
        let request = Request {
            options,
            purpose,
            verbose: false,
            system: &self.fake,
            console: &console,
        };
        let outcome = route::build(&request);
        (outcome, console)
    }

    /// `framebind build linux` with `options`, which must succeed: what it printed.
    fn builds(&self, options: &BuildOptions) -> Recorder {
        let (outcome, console) = self.build_for(options, Purpose::Ship);
        if let Err(failure) = outcome {
            panic!("{failure}");
        }
        console
    }

    /// The failure of `framebind build linux` with `options`.
    fn refuses(&self, options: &BuildOptions) -> Failure {
        let (outcome, _) = self.build_for(options, Purpose::Ship);
        outcome.map(drop).expect_err("refused")
    }

    /// `framebind run linux` with `options`.
    fn runs(&self, options: &RunOptions) -> (Result<(), Failure>, Recorder) {
        let console = Recorder::default();
        let outcome = start::run(options, false, &self.fake, &console);
        (outcome, console)
    }

    /// Every tool call so far, as `-v` prints them.
    fn ran(&self) -> Vec<String> {
        let calls = self.fake.invocations();
        calls.iter().map(Invocation::command_line).collect()
    }

    /// The text of the file at `path`, below the app's folder.
    fn text(&self, path: &str) -> String {
        use crate::system::System;
        let bytes = self.fake.read(&Path::new(&self.folder).join(path));
        String::from_utf8(bytes.unwrap_or_else(|_| panic!("no {path}"))).expect("UTF-8")
    }

    /// Whether the app has the folder `path`.
    fn has_folder(&self, path: &str) -> bool {
        use crate::system::System;
        self.fake.exists(&Path::new(&self.folder).join(path))
    }

    /// The files below `path` of the app's folder, relative to it.
    fn files_in(&self, path: &str) -> Vec<String> {
        let folder = Path::new(&self.folder).join(path);
        let files = self.fake.file_paths();
        files
            .iter()
            .filter_map(|file| file.strip_prefix(&folder).ok())
            .map(|file| in_unix_form(&file.to_string_lossy()))
            .collect()
    }
}

/// The options of a Linux build.
fn options(profile: Profile) -> BuildOptions {
    BuildOptions {
        platform: Platform::Linux,
        profile,
        ..BuildOptions::default()
    }
}

/// `options` with `--exec`.
fn installed_at(profile: Profile, path: &str) -> BuildOptions {
    BuildOptions {
        exec: Some(path.to_owned()),
        ..options(profile)
    }
}
