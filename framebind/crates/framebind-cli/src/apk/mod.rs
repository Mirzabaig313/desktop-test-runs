//! `framebind build`: builds the app's APK as `scripts/build-android.sh` does for an app root,
//! and prints `APK: <path>`.
//!
//! [`prepare`] finds the app, the SDK and the tools and refuses what it can before any tool
//! runs; [`assemble`] then makes the lock when there is none, fetches the crates, checks the
//! app's Framebind version, runs the app's own Gradle wrapper and checks the APK with the SDK's
//! `zipalign`. `run` calls the same two steps with its device's ABI.
//!
//! The wrapper runs with the Gradle root as its working folder, never with `-p <root>`: on
//! Windows it is a batch file, and a path in its arguments would reach `cmd.exe`'s own decoding.
//! For the same reason every argument after `--` is checked before a batch wrapper runs
//! (exit 64), and so is the wrapper's own path (exit 2). There is no lock folder, unlike the
//! script's: an app on the published plugin compiles no included `build-logic`. The paths the
//! manifest names are tidied of `.` and `..` as the script's `cd` reads them, so the printed
//! APK path is the script's.

#[cfg(test)]
pub(crate) mod tests;

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use crate::arguments::{Abi, BuildOptions, Profile};
use crate::device::{self, ABI_PROPERTY, NotOne};
use crate::exit::Failure;
use crate::output;
use crate::project::{self, App, Sdk, version};
use crate::system::{Captured, Invocation, Os, System, announce};
use crate::tools::{self, BatchRefusal, check_batch_argument, rust_probe};

/// The settings file the script requires in the Gradle root.
const SETTINGS_FILE: &str = "settings.gradle.kts";

/// The file that makes a folder a Cargo workspace.
const CARGO_MANIFEST: &str = "Cargo.toml";

/// The lock `cargo generate-lockfile` writes; the plugin runs cargo with `--locked`.
const CARGO_LOCK: &str = "Cargo.lock";

/// `zipalign`'s check of 16 KB alignment, before the APK's path.
const ZIPALIGN_CHECK: [&str; 5] = ["-c", "-P", "16", "-v", "4"];

/// What `build` found before running any tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Prepared {
    /// The app, its Gradle root and workspace tidied of `.` and `..`.
    pub(crate) app: App,
    pub(crate) sdk: Sdk,
    pub(crate) cargo: PathBuf,
    pub(crate) zipalign: PathBuf,
    /// `gradlew`, or `gradlew.bat` on Windows, in the Gradle root.
    pub(crate) gradlew: PathBuf,
}

/// Builds the APK and prints its path on standard output.
pub(crate) fn run(
    options: &BuildOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<(), Failure> {
    let apk = build(options, verbose, system)?;
    output::write_out(&format!("APK: {}\n", apk.display()))
}

/// Builds the APK and returns its path.
pub(crate) fn build(
    options: &BuildOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<PathBuf, Failure> {
    let prepared = prepare(system, &options.gradle_arguments)?;
    let abis = abis(system, verbose, &prepared, options.abi)?;
    assemble(system, verbose, &prepared, options, &abis)
}

/// Every check that runs no tool: the arguments after `--` on Windows (exit 64), then the app,
/// its Gradle root's settings file, its workspace's `Cargo.toml`, the SDK, `zipalign`, `cargo`
/// and the wrapper (exit 2).
pub(crate) fn prepare(
    system: &dyn System,
    gradle_arguments: &[String],
) -> Result<Prepared, Failure> {
    if system.os() == Os::Windows {
        for argument in gradle_arguments {
            check_batch_argument(OsStr::new(argument)).map_err(BatchRefusal::user_argument)?;
        }
    }
    let app = find_app(system)?;
    let sdk = project::android_sdk(system, Some(&app.android_project))?.ok_or_else(|| {
        Failure::setup(
            "no Android SDK: set sdk.dir in the local.properties of the folder \
             app.android.project names, or ANDROID_HOME; framebind doctor shows how",
        )
    })?;
    let zipalign = tools::zipalign(system, &sdk.folder).ok_or_else(|| {
        Failure::setup(
            "the SDK has no zipalign of build-tools 36.0.0; framebind doctor shows how to \
             install it",
        )
    })?;
    let cargo = require_cargo(system)?;
    let gradlew = wrapper(system, &app.android_project)?;
    Ok(Prepared {
        app,
        sdk,
        cargo,
        zipalign,
        gradlew,
    })
}

/// The app, its Gradle root and workspace tidied of `.` and `..`; a Gradle root with no
/// `settings.gradle.kts` or a workspace with no `Cargo.toml` is exit 2. `add` finds the app
/// the same way.
pub(crate) fn find_app(system: &dyn System) -> Result<App, Failure> {
    let found = project::find(system)?;
    let app = App {
        android_project: tidy(&found.android_project),
        rust_workspace: tidy(&found.rust_workspace),
        ..found
    };
    if !system.is_file(&app.android_project.join(SETTINGS_FILE)) {
        return Err(Failure::setup(
            "the folder app.android.project names has no settings.gradle.kts",
        ));
    }
    if !system.is_file(&app.rust_workspace.join(CARGO_MANIFEST)) {
        return Err(Failure::setup(
            "the folder app.rust.workspace names has no Cargo.toml",
        ));
    }
    Ok(app)
}

/// cargo, found as the Gradle plugin finds it; none is exit 2.
pub(crate) fn require_cargo(system: &dyn System) -> Result<PathBuf, Failure> {
    tools::cargo(system).ok_or_else(|| {
        Failure::setup(
            "cargo is not on PATH or in ~/.cargo/bin; framebind doctor shows how to install it",
        )
    })
}

/// The app's wrapper in `root`; on Windows its path must pass the batch-file check.
fn wrapper(system: &dyn System, root: &Path) -> Result<PathBuf, Failure> {
    let windows = system.os() == Os::Windows;
    let Some(gradlew) = tools::gradlew(system, root) else {
        return Err(Failure::setup(if windows {
            "the folder app.android.project names has no gradlew.bat"
        } else {
            "the folder app.android.project names has no executable gradlew"
        }));
    };
    if windows {
        check_batch_argument(gradlew.as_os_str())
            .map_err(|refusal| refusal.machine_path("the app's gradlew.bat"))?;
    }
    Ok(gradlew)
}

/// The ABIs `--abi` names; `device` asks the one attached device.
fn abis(
    system: &dyn System,
    verbose: bool,
    prepared: &Prepared,
    abi: Abi,
) -> Result<Vec<&'static str>, Failure> {
    Ok(match abi {
        Abi::Arm64V8a => vec!["arm64-v8a"],
        Abi::X86_64 => vec!["x86_64"],
        Abi::All => device::ABIS.to_vec(),
        Abi::Device => vec![device_abi(system, verbose, prepared)?],
    })
}

/// The ABI of the one device in state `device`. No adb, not exactly one ready device, or an
/// ABI no build makes: exit 2; `adb devices` or `getprop` failing: exit 1. Neither the serial
/// nor an unknown ABI is printed.
fn device_abi(
    system: &dyn System,
    verbose: bool,
    prepared: &Prepared,
) -> Result<&'static str, Failure> {
    let adb = tools::adb(system, Some(&prepared.sdk.folder)).ok_or_else(|| {
        Failure::setup(
            "--abi device needs adb, which is not in the SDK's platform-tools or on PATH",
        )
    })?;
    let folder = &prepared.app.folder;
    let listed = device::list(system, verbose, &adb, folder)
        .ok_or_else(|| Failure::step_failed("adb devices failed"))?;
    let one = device::the_one(&listed).map_err(|not_one| match not_one {
        NotOne::None => Failure::setup(
            "--abi device needs exactly one attached device, and adb lists none ready; \
             connect one or give the ABI with --abi",
        ),
        NotOne::Unauthorized => Failure::setup(
            "the attached device is not authorized: allow USB debugging on the device",
        ),
        NotOne::Several => Failure::setup(
            "--abi device needs exactly one attached device, and adb lists more than one; \
             unplug the others or give the ABI with --abi",
        ),
    })?;
    abi_of_device(system, verbose, &adb, folder, &one.serial)
}

/// The ABI of device `serial`, from `getprop`: no answer is exit 1, an ABI no build makes is
/// exit 2. `run` asks it for the device it chose.
pub(crate) fn abi_of_device(
    system: &dyn System,
    verbose: bool,
    adb: &Path,
    folder: &Path,
    serial: &str,
) -> Result<&'static str, Failure> {
    let text = device::property(system, verbose, adb, folder, serial, ABI_PROPERTY)
        .ok_or_else(|| Failure::step_failed("adb did not report the device's ABI"))?;
    device::abi_of(&text).ok_or_else(|| {
        Failure::setup("the device's ABI is not arm64-v8a or x86_64, the two a build makes")
    })
}

/// The steps that run tools: the lock when there is none, `cargo fetch --locked`, the version
/// check, Gradle, then the APK's alignment. Returns the APK's path.
pub(crate) fn assemble(
    system: &dyn System,
    verbose: bool,
    prepared: &Prepared,
    options: &BuildOptions,
    abis: &[&str],
) -> Result<PathBuf, Failure> {
    ready_workspace(system, verbose, &prepared.app, &prepared.cargo)?;
    let invocation = Invocation::new(&prepared.gradlew, &prepared.app.android_project)
        .args(gradle_arguments(options, abis));
    announce(&invocation, verbose);
    let status = system
        .stream(&invocation)
        .map_err(|_| Failure::step_failed("the app's Gradle wrapper cannot be run"))?;
    if !status.succeeded() {
        return Err(Failure::step_failed(
            "the Gradle build failed; its error is above",
        ));
    }
    let apk = apk_path(&prepared.app, options.profile);
    if !system.is_file(&apk) {
        return Err(Failure::step_failed(format!(
            "the build made no APK at {}",
            apk.display()
        )));
    }
    check_alignment(system, verbose, prepared, &apk)?;
    Ok(apk)
}

/// The lock when there is none, `cargo fetch --locked`, then the version check: what `build`
/// and `add` run before their own step.
pub(crate) fn ready_workspace(
    system: &dyn System,
    verbose: bool,
    app: &App,
    cargo: &Path,
) -> Result<(), Failure> {
    let workspace = &app.rust_workspace;
    if !system.is_file(&workspace.join(CARGO_LOCK)) {
        cargo_step(system, verbose, cargo, workspace, &["generate-lockfile"])?;
    }
    // The build's cargo runs are --locked --offline, so the crates the lock names are fetched
    // here, and `cargo pkgid` in the version check needs them too.
    cargo_step(system, verbose, cargo, workspace, &["fetch", "--locked"])?;
    version::check(system, verbose, app, cargo)
}

/// Streams `cargo <arguments>` in the workspace with the plugin's cargo environment; a failure
/// is exit 1, cargo's own error being on the terminal.
fn cargo_step(
    system: &dyn System,
    verbose: bool,
    cargo: &Path,
    workspace: &Path,
    arguments: &[&str],
) -> Result<(), Failure> {
    let invocation = rust_probe(system, cargo, workspace).args(arguments.iter().copied());
    announce(&invocation, verbose);
    let status = system
        .stream(&invocation)
        .map_err(|_| Failure::step_failed("cargo cannot be run"))?;
    if status.succeeded() {
        return Ok(());
    }
    Err(Failure::step_failed(format!(
        "cargo {} failed in the folder app.rust.workspace names; its error is above",
        arguments.join(" ")
    )))
}

/// The wrapper's arguments in the script's order: the screenshots property when asked, the
/// ABIs, the arguments after `--` unchanged, then the task.
fn gradle_arguments(options: &BuildOptions, abis: &[&str]) -> Vec<String> {
    let mut line = Vec::with_capacity(options.gradle_arguments.len() + 3);
    if options.allow_screenshots {
        line.push("-Pframebind.allowScreenshots=true".to_owned());
    }
    line.push(format!("-Pframebind.abis={}", abis.join(",")));
    line.extend(options.gradle_arguments.iter().cloned());
    line.push(
        match options.profile {
            Profile::Debug => "assembleDebug",
            Profile::Release => "assembleRelease",
        }
        .to_owned(),
    );
    line
}

/// `<root>/<module folders>/build/outputs/apk/<profile>/<module name>-<profile>.apk`, as the
/// script computes it: module `:apps:shell` is folder `apps/shell`, name `shell`.
fn apk_path(app: &App, profile: Profile) -> PathBuf {
    let profile = match profile {
        Profile::Debug => "debug",
        Profile::Release => "release",
    };
    let path = module_folder(app);
    let name = app.android_module.rsplit(':').next().unwrap_or_default();
    path.join("build")
        .join("outputs")
        .join("apk")
        .join(profile)
        .join(format!("{name}-{profile}.apk"))
}

/// The folder of the app's module in the Gradle root, as the script computes it: module
/// `:apps:shell` is folder `apps/shell`.
pub(crate) fn module_folder(app: &App) -> PathBuf {
    let mut path = app.android_project.clone();
    path.extend(
        app.android_module
            .split(':')
            .filter(|name| !name.is_empty()),
    );
    path
}

/// `zipalign -c -P 16 -v 4 <apk>`: every uncompressed library starts on a 16 KB boundary. On
/// failure its `BAD` lines go to standard error and the step fails (exit 1).
fn check_alignment(
    system: &dyn System,
    verbose: bool,
    prepared: &Prepared,
    apk: &Path,
) -> Result<(), Failure> {
    let invocation = Invocation::new(&prepared.zipalign, &prepared.app.folder)
        .args(ZIPALIGN_CHECK)
        .arg(apk);
    announce(&invocation, verbose);
    let captured = system
        .run(&invocation)
        .map_err(|_| Failure::step_failed("zipalign cannot be run"))?;
    if captured.status.succeeded() {
        return Ok(());
    }
    output::write_error(&bad_lines(&captured));
    Err(Failure::step_failed(format!(
        "{} is not aligned for 16 KB pages (zipalign -c -P 16 -v 4)",
        apk.display()
    )))
}

/// The lines of `zipalign`'s output and error that hold `BAD`, each with a line feed: the
/// libraries that are not aligned, as the script's `grep 'BAD'` keeps them.
pub(crate) fn bad_lines(captured: &Captured) -> String {
    captured
        .output_lines()
        .into_iter()
        .chain(captured.error_lines())
        .filter(|line| line.contains("BAD"))
        .map(|line| line + "\n")
        .collect()
}

/// `path` without `.` parts, and with each `..` taking away the name before it, as a shell's
/// `cd` reads a path (`app/../android` is `android`). A `..` with no name before it stays.
pub(crate) fn tidy(path: &Path) -> PathBuf {
    let mut tidied = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir
                if matches!(tidied.components().next_back(), Some(Component::Normal(_))) =>
            {
                tidied.pop();
            }
            other => tidied.push(other),
        }
    }
    tidied
}
