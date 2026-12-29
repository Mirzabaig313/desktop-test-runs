//! Finds the tools the commands run.
//!
//! Every lookup returns an absolute path. Relative and empty `PATH` entries are skipped, since they
//! would find programs in the app's own folder.
//!
//! Lookups that mirror a method of `Executables` in `android/build-logic` name it. Both must find
//! the same file. Neither reads `CARGO_HOME` or `PATHEXT`.

pub(crate) mod windows;

#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::exit::Failure;
use crate::pins::BUILD_TOOLS_VERSION;
use crate::system::{Captured, Invocation, Os, System, is_batch_safe};

/// [`crate::system::BATCH_SPECIAL_CHARACTERS`] as the messages write them.
const BATCH_SPECIAL_NAMES: &str = "% \" ^ & | < > ! or a line break";

/// The entries of a `PATH` value, empty ones included.
pub(crate) fn split_path_list(os: Os, value: &str) -> Vec<&str> {
    value.split(path_separator(os)).collect()
}

fn path_separator(os: Os) -> &'static str {
    if os == Os::Windows { ";" } else { ":" }
}

/// On Windows `C:bin` and `\bin` are not absolute: they depend on the current drive or folder.
/// Java's `File.isAbsolute` takes the same forms.
pub(crate) fn is_absolute_entry(os: Os, entry: &str) -> bool {
    if os != Os::Windows {
        return entry.starts_with('/');
    }
    let is_separator = |byte: u8| byte == b'\\' || byte == b'/';
    match entry.as_bytes() {
        [first, second, ..] if is_separator(*first) && is_separator(*second) => true,
        [drive, b':', separator, ..] => drive.is_ascii_alphabetic() && is_separator(*separator),
        _ => false,
    }
}

pub(crate) fn exe_name(os: Os, name: &str) -> String {
    if os == Os::Windows {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}

pub(crate) fn batch_name(os: Os, name: &str) -> String {
    if os == Os::Windows {
        format!("{name}.bat")
    } else {
        name.to_owned()
    }
}

/// `HOME`, or `USERPROFILE` on Windows when there is none. Mirrors the home folder of
/// `Executables.cargo(File)`, which falls back to Java's `user.home`.
pub(crate) fn home(system: &dyn System) -> Option<PathBuf> {
    absolute_variable(system, "HOME").or_else(|| {
        if system.os() == Os::Windows {
            absolute_variable(system, "USERPROFILE")
        } else {
            None
        }
    })
}

/// On `PATH`, else in `<home>/.cargo/bin`. Mirrors `Executables.cargo(File, String, File)`.
pub(crate) fn cargo(system: &dyn System) -> Option<PathBuf> {
    let os = system.os();
    on_path(system, "cargo").or_else(|| {
        let candidate = home(system)?
            .join(".cargo")
            .join("bin")
            .join(exe_name(os, "cargo"));
        runnable(system, candidate)
    })
}

/// Only beside `cargo`, as the version of any other is unknown. Mirrors `Executables.cargoNdk`.
pub(crate) fn cargo_ndk(system: &dyn System, cargo: &Path) -> Option<PathBuf> {
    beside(system, cargo, "cargo-ndk")
}

/// Beside `cargo`, where rustup installs both, else on `PATH`.
pub(crate) fn rustup(system: &dyn System, cargo: Option<&Path>) -> Option<PathBuf> {
    cargo
        .and_then(|cargo| beside(system, cargo, "rustup"))
        .or_else(|| on_path(system, "rustup"))
}

/// Beside `cargo`, else on `PATH`.
pub(crate) fn rustc(system: &dyn System, cargo: Option<&Path>) -> Option<PathBuf> {
    cargo
        .and_then(|cargo| beside(system, cargo, "rustc"))
        .or_else(|| on_path(system, "rustc"))
}

/// In `JAVA_HOME/bin`, else on `PATH`.
pub(crate) fn java(system: &dyn System) -> Option<PathBuf> {
    let os = system.os();
    absolute_variable(system, "JAVA_HOME")
        .and_then(|java_home| runnable(system, java_home.join("bin").join(exe_name(os, "java"))))
        .or_else(|| on_path(system, "java"))
}

pub(crate) fn curl(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "curl")
}

/// The C compiler rustc links a Linux program with.
pub(crate) fn c_compiler(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "cc")
}

/// `fc-list`, which lists fontconfig's fonts.
pub(crate) fn font_list(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "fc-list")
}

pub(crate) fn tar(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "tar")
}

/// GnuPG, which signs the archive of a Linux release.
pub(crate) fn gpg(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "gpg")
}

/// The `host:` line of `rustc -vV`, whose run `captured` is.
pub(crate) fn host_triple(captured: &Captured) -> Option<String> {
    if !captured.status.succeeded() {
        return None;
    }
    captured
        .output_lines()
        .iter()
        .find_map(|line| line.strip_prefix("host: "))
        .map(|host| host.trim().to_owned())
}

/// Looked up in the system's folders, since they are often not on a user's `PATH`.
pub(crate) fn ldconfig(system: &dyn System) -> Option<PathBuf> {
    ["/sbin/ldconfig", "/usr/sbin/ldconfig"]
        .into_iter()
        .find_map(|path| runnable(system, PathBuf::from(path)))
}

/// Found on `PATH` like the other tools, so a test can put another one first.
pub(crate) fn xcode_select(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "xcode-select")
}

pub(crate) fn xcodebuild(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "xcodebuild")
}

pub(crate) fn xcrun(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "xcrun")
}

pub(crate) fn security(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "security")
}

/// One of the system's tools for the Apple build, such as `codesign` or `plutil`.
pub(crate) fn apple_tool(system: &dyn System, name: &str) -> Option<PathBuf> {
    on_path(system, name)
}

/// It is in `/usr/libexec`. One on `PATH` comes first, for the tests.
pub(crate) fn plist_buddy(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "PlistBuddy")
        .or_else(|| runnable(system, PathBuf::from("/usr/libexec/PlistBuddy")))
}

/// In the SDK's `platform-tools`, else on `PATH`.
pub(crate) fn adb(system: &dyn System, sdk: Option<&Path>) -> Option<PathBuf> {
    sdk.and_then(|sdk| adb_of(system, sdk))
        .or_else(|| on_path(system, "adb"))
}

pub(crate) fn adb_of(system: &dyn System, sdk: &Path) -> Option<PathBuf> {
    let name = exe_name(system.os(), "adb");
    runnable(system, sdk.join("platform-tools").join(name))
}

pub(crate) fn zipalign(system: &dyn System, sdk: &Path) -> Option<PathBuf> {
    let name = exe_name(system.os(), "zipalign");
    runnable(
        system,
        sdk.join("build-tools").join(BUILD_TOOLS_VERSION).join(name),
    )
}

/// In the SDK's command-line tools.
pub(crate) fn sdkmanager(system: &dyn System, sdk: &Path) -> Option<PathBuf> {
    let name = batch_name(system.os(), "sdkmanager");
    runnable(
        system,
        sdk.join("cmdline-tools")
            .join("latest")
            .join("bin")
            .join(name),
    )
}

/// The app's Gradle wrapper.
pub(crate) fn gradlew(system: &dyn System, root: &Path) -> Option<PathBuf> {
    runnable(system, root.join(batch_name(system.os(), "gradlew")))
}

/// A run of `cargo` or `rustup` in the environment of `Executables.cargoEnvironment`.
///
/// `PATH` keeps only absolute entries, since cargo starts other programs through it.
/// `RUSTUP_AUTO_INSTALL=0` makes rustup refuse a missing toolchain instead of downloading it.
pub(crate) fn rust_probe(system: &dyn System, program: &Path, folder: &Path) -> Invocation {
    let os = system.os();
    let mut entries: Vec<String> = program
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .into_iter()
        .collect();
    if let Some(inherited) = system.var("PATH") {
        let inherited = inherited.to_string_lossy();
        entries.extend(
            split_path_list(os, &inherited)
                .into_iter()
                .filter(|entry| is_absolute_entry(os, entry))
                .map(str::to_owned),
        );
    }
    Invocation::new(program, folder)
        .set("PATH", entries.join(path_separator(os)))
        .set("RUSTUP_AUTO_INSTALL", "0")
}

/// The folder to run a probe in when no project may decide what runs.
///
/// In a project, cargo reads `.cargo/config.toml` and rustup `rust-toolchain.toml`, and a Windows
/// batch file prefers programs of the current folder.
pub(crate) fn own_folder(program: &Path) -> &Path {
    program.parent().unwrap_or(program)
}

/// An argument a batch file cannot take. The caller knows where it came from, and so which exit
/// code fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BatchRefusal;

impl BatchRefusal {
    /// For an argument after `--` (exit 64).
    pub(crate) fn user_argument(self) -> Failure {
        Failure::bad_arguments(format!(
            "an argument after -- holds a character a batch file cannot take safely \
             ({BATCH_SPECIAL_NAMES})"
        ))
    }

    /// For the path of `what` on this machine (exit 2).
    pub(crate) fn machine_path(self, what: &str) -> Failure {
        Failure::setup(format!(
            "the path of {what} holds a character a batch file cannot take safely \
             ({BATCH_SPECIAL_NAMES}); move it to a path without one"
        ))
    }
}

/// Checks an argument of a batch file early, for a better message. [`System`] refuses such a run in
/// any case.
pub(crate) fn check_batch_argument(argument: &OsStr) -> Result<(), BatchRefusal> {
    if is_batch_safe(argument) {
        Ok(())
    } else {
        Err(BatchRefusal)
    }
}

/// The path in variable `name`, if it is absolute.
pub(crate) fn absolute_variable(system: &dyn System, name: &str) -> Option<PathBuf> {
    let value = system.var(name)?;
    let text = value.to_str()?;
    is_absolute_entry(system.os(), text).then(|| PathBuf::from(value))
}

fn on_path(system: &dyn System, name: &str) -> Option<PathBuf> {
    let os = system.os();
    let value = system.var("PATH")?;
    let value = value.to_string_lossy();
    let file_name = exe_name(os, name);
    split_path_list(os, &value)
        .into_iter()
        .filter(|entry| is_absolute_entry(os, entry))
        .find_map(|entry| runnable(system, Path::new(entry).join(&file_name)))
}

fn beside(system: &dyn System, program: &Path, name: &str) -> Option<PathBuf> {
    let candidate = program.parent()?.join(exe_name(system.os(), name));
    runnable(system, candidate)
}

/// `Executables` checks the same with `isFile() && canExecute()`.
fn runnable(system: &dyn System, candidate: PathBuf) -> Option<PathBuf> {
    (system.is_file(&candidate) && system.is_executable(&candidate)).then_some(candidate)
}
