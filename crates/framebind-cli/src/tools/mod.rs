//! Where each tool is found, by the rules of the system's [`Os`], and the check of an argument
//! bound for a batch file.
//!
//! Every lookup returns an absolute path, so a tool runs by its path and Windows' search of the
//! current executable's folder never applies. `PATH` entries that are not absolute are skipped:
//! a relative or empty entry resolves against the folder the tool runs in, the app's own
//! folder, where a committed executable could sit. Each lookup that the Gradle plugin also
//! makes names the Java method of `android/build-logic`'s `Executables` it mirrors; a change to
//! one changes the other.
//!
//! `CARGO_HOME` is read by neither the plugin nor the tool, and `PATHEXT` is not read: both look
//! for exactly `<name>.exe` on Windows, so both find the same file.

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the commands that use the lookups land in their own tasks"
    )
)]

pub(crate) mod windows;

#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::exit::Failure;
use crate::pins::{BUILD_TOOLS_VERSION, NDK_VERSION};
use crate::system::{Captured, Invocation, Os, System, is_batch_safe};

/// The list the refusal sentences name, in the order of
/// [`crate::system::BATCH_SPECIAL_CHARACTERS`].
const BATCH_SPECIAL_NAMES: &str = "% \" ^ & | < > ! or a line break";

/// The entries of `PATH` value `value`, split on `;` on Windows and `:` elsewhere, empty
/// entries included. A value that is not UTF-8 is read leniently by the caller: an entry with
/// a replaced character names no folder that exists.
pub(crate) fn split_path_list(os: Os, value: &str) -> Vec<&str> {
    value.split(path_separator(os)).collect()
}

/// The separator of `PATH`'s entries on `os`.
fn path_separator(os: Os) -> &'static str {
    if os == Os::Windows { ";" } else { ":" }
}

/// Whether `entry` is an absolute path on `os`: on macOS and Linux one that starts with `/`; on
/// Windows a drive letter, a colon and a separator (`C:\`, `C:/`), or two separators
/// (`\\server\share`, `\\?\C:\`, `//server/share`). Java's `File.isAbsolute` reads the same
/// forms on Windows. A drive-relative entry (`C:bin`) and a rooted one (`\bin`) are not
/// absolute: they resolve against the current drive or folder.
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

/// The file name of program `name` on `os`: `name.exe` on Windows, `name` elsewhere.
pub(crate) fn exe_name(os: Os, name: &str) -> String {
    if os == Os::Windows {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}

/// The file name of script `name` on `os`: `name.bat` on Windows, `name` elsewhere.
pub(crate) fn batch_name(os: Os, name: &str) -> String {
    if os == Os::Windows {
        format!("{name}.bat")
    } else {
        name.to_owned()
    }
}

/// The home folder: `HOME`, else on Windows `USERPROFILE`; an empty or relative value counts as
/// unset. Mirrors the home of `Executables.cargo(File)`, which takes `HOME`, else Java's
/// `user.home`; on macOS and Linux the tool has no account lookup, so a shell without `HOME`
/// has no home folder here.
pub(crate) fn home(system: &dyn System) -> Option<PathBuf> {
    absolute_variable(system, "HOME").or_else(|| {
        if system.os() == Os::Windows {
            absolute_variable(system, "USERPROFILE")
        } else {
            None
        }
    })
}

/// `cargo` from the absolute `PATH` entries, then `<home>/.cargo/bin`. Mirrors
/// `Executables.cargo(File, String, File)`.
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

/// `cargo-ndk` in the folder of `cargo` and nowhere else: the Cargo build puts that folder
/// first on its `PATH`, and one found elsewhere is of an unknown version. Mirrors
/// `Executables.cargoNdk`.
pub(crate) fn cargo_ndk(system: &dyn System, cargo: &Path) -> Option<PathBuf> {
    beside(system, cargo, "cargo-ndk")
}

/// `rustup` in the folder of `cargo` (where rustup installs both), then from the absolute
/// `PATH` entries. The plugin runs no `rustup`.
pub(crate) fn rustup(system: &dyn System, cargo: Option<&Path>) -> Option<PathBuf> {
    cargo
        .and_then(|cargo| beside(system, cargo, "rustup"))
        .or_else(|| on_path(system, "rustup"))
}

/// `rustc` in the folder of `cargo` (where rustup installs both), then from the absolute `PATH`
/// entries. The plugin runs no `rustc`.
pub(crate) fn rustc(system: &dyn System, cargo: Option<&Path>) -> Option<PathBuf> {
    cargo
        .and_then(|cargo| beside(system, cargo, "rustc"))
        .or_else(|| on_path(system, "rustc"))
}

/// `java` in `JAVA_HOME/bin`, then from the absolute `PATH` entries. The plugin runs in Gradle's
/// own JVM and looks for no `java`.
pub(crate) fn java(system: &dyn System) -> Option<PathBuf> {
    let os = system.os();
    absolute_variable(system, "JAVA_HOME")
        .and_then(|java_home| runnable(system, java_home.join("bin").join(exe_name(os, "java"))))
        .or_else(|| on_path(system, "java"))
}

/// `curl` from the absolute `PATH` entries.
pub(crate) fn curl(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "curl")
}

/// `cc`, the C compiler rustc links a Linux program with, from the absolute `PATH` entries.
pub(crate) fn c_compiler(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "cc")
}

/// `fc-list`, fontconfig's list of fonts, from the absolute `PATH` entries.
pub(crate) fn font_list(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "fc-list")
}

/// `tar`, which packs a Linux release, from the absolute `PATH` entries.
pub(crate) fn tar(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "tar")
}

/// The triple a toolchain is itself built for: the `host:` line of `rustc -vV`, whose run
/// `captured` is; none when it failed or printed no such line.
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

/// `ldconfig`, which sits in one of the system's own folders and is often on no `PATH` but the
/// administrator's: from those two folders only.
pub(crate) fn ldconfig(system: &dyn System) -> Option<PathBuf> {
    ["/sbin/ldconfig", "/usr/sbin/ldconfig"]
        .into_iter()
        .find_map(|path| runnable(system, PathBuf::from(path)))
}

/// `xcode-select`, `xcodebuild`, `xcrun` and `security`, the Mac's own tools, from the absolute
/// `PATH` entries like every other lookup, so a test (and a developer) can put another one first.
/// The Gradle plugin runs none of them.
pub(crate) fn xcode_select(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "xcode-select")
}

/// See [`xcode_select`].
pub(crate) fn xcodebuild(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "xcodebuild")
}

/// See [`xcode_select`].
pub(crate) fn xcrun(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "xcrun")
}

/// See [`xcode_select`].
pub(crate) fn security(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "security")
}

/// One of the Mac's own tools the Apple build runs (`nm`, `otool`, `strings`, `codesign`,
/// `plutil`, `zip`, `ditto`), from the absolute `PATH` entries like `xcrun`.
pub(crate) fn apple_tool(system: &dyn System, name: &str) -> Option<PathBuf> {
    on_path(system, name)
}

/// `PlistBuddy`, which sits in `/usr/libexec` and is on no `PATH`: an absolute `PATH` entry
/// that has it comes first, so a test can put another one there.
pub(crate) fn plist_buddy(system: &dyn System) -> Option<PathBuf> {
    on_path(system, "PlistBuddy")
        .or_else(|| runnable(system, PathBuf::from("/usr/libexec/PlistBuddy")))
}

/// `adb` in the SDK's `platform-tools`, then from the absolute `PATH` entries.
pub(crate) fn adb(system: &dyn System, sdk: Option<&Path>) -> Option<PathBuf> {
    sdk.and_then(|sdk| adb_of(system, sdk))
        .or_else(|| on_path(system, "adb"))
}

/// `adb` in the `platform-tools` of the SDK at `sdk`.
pub(crate) fn adb_of(system: &dyn System, sdk: &Path) -> Option<PathBuf> {
    let name = exe_name(system.os(), "adb");
    runnable(system, sdk.join("platform-tools").join(name))
}

/// `zipalign` of the pinned build-tools in the SDK.
pub(crate) fn zipalign(system: &dyn System, sdk: &Path) -> Option<PathBuf> {
    let name = exe_name(system.os(), "zipalign");
    runnable(
        system,
        sdk.join("build-tools").join(BUILD_TOOLS_VERSION).join(name),
    )
}

/// `sdkmanager` of the SDK's command-line tools (`sdkmanager.bat` on Windows).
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

/// The NDK folder at exactly the pinned version, which the Gradle plugin requires.
pub(crate) fn ndk(system: &dyn System, sdk: &Path) -> Option<PathBuf> {
    let folder = sdk.join("ndk").join(NDK_VERSION);
    (system.exists(&folder) && !system.is_file(&folder)).then_some(folder)
}

/// The app's Gradle wrapper in its Gradle root: `gradlew` on macOS and Linux, `gradlew.bat` on
/// Windows.
pub(crate) fn gradlew(system: &dyn System, root: &Path) -> Option<PathBuf> {
    runnable(system, root.join(batch_name(system.os(), "gradlew")))
}

/// A run of a Rust tool (`cargo`, `rustup`) in `folder` with the environment of
/// `Executables.cargoEnvironment`, which it mirrors: `PATH` is the tool's own folder, then the
/// absolute entries of the inherited `PATH` (a relative or empty entry resolves against the
/// folder the tool runs in, the app's own, where a committed executable could sit, and cargo
/// starts other programs through `PATH`), and `RUSTUP_AUTO_INSTALL=0`, so the rustup shim
/// refuses a toolchain the machine lacks instead of downloading it. An inherited `PATH` that is
/// not UTF-8 is read leniently, as the lookups read it.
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

/// The folder a probe runs `program` in when no project's file may decide what runs: the program's
/// own. cargo reads `.cargo/config.toml` (an alias, a compiler) and rustup `rust-toolchain.toml` (a
/// folder of programs) from the folder they run in and those above it, and a Windows batch file starts
/// a program of that folder before one on `PATH`. Every lookup here answers an absolute path, so it has
/// a parent.
pub(crate) fn own_folder(program: &Path) -> &Path {
    program.parent().unwrap_or(program)
}

/// An argument refused for a batch file. The refusal names no argument; the caller picks the
/// exit code by where the argument came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BatchRefusal;

impl BatchRefusal {
    /// The refusal of an argument the developer gave after `--` (exit 64).
    pub(crate) fn user_argument(self) -> Failure {
        Failure::bad_arguments(format!(
            "an argument after -- holds a character a batch file cannot take safely \
             ({BATCH_SPECIAL_NAMES})"
        ))
    }

    /// The refusal of a path from this machine, `what` naming it (exit 2).
    pub(crate) fn machine_path(self, what: &str) -> Failure {
        Failure::setup(format!(
            "the path of {what} holds a character a batch file cannot take safely \
             ({BATCH_SPECIAL_NAMES}); move it to a path without one"
        ))
    }
}

/// Checks one argument bound for a batch file (`gradlew.bat`, `sdkmanager.bat`) with
/// [`is_batch_safe`], so a command refuses it with the exit code its source calls for. The
/// port refuses such a run too (`ErrorKind::InvalidInput`), whatever the caller checked.
pub(crate) fn check_batch_argument(argument: &OsStr) -> Result<(), BatchRefusal> {
    if is_batch_safe(argument) {
        Ok(())
    } else {
        Err(BatchRefusal)
    }
}

/// The value of variable `name` as a path, when it is set, not empty and absolute on the
/// system's OS.
pub(crate) fn absolute_variable(system: &dyn System, name: &str) -> Option<PathBuf> {
    let value = system.var(name)?;
    let text = value.to_str()?;
    is_absolute_entry(system.os(), text).then(|| PathBuf::from(value))
}

/// Program `name` in the first absolute `PATH` entry that has it.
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

/// Program `name` in the folder of `program`.
fn beside(system: &dyn System, program: &Path, name: &str) -> Option<PathBuf> {
    let candidate = program.parent()?.join(exe_name(system.os(), name));
    runnable(system, candidate)
}

/// `candidate` when it is a file that runs, as `Executables` checks `isFile() && canExecute()`.
fn runnable(system: &dyn System, candidate: PathBuf) -> Option<PathBuf> {
    (system.is_file(&candidate) && system.is_executable(&candidate)).then_some(candidate)
}
