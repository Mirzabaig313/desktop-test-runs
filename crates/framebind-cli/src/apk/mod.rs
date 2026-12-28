//! `framebind build` for Android: runs the app's Gradle wrapper, checks the APK and prints its
//! path.
//!
//! [`prepare`] refuses what it can before any tool runs, [`assemble`] does the build. `framebind
//! run` uses both.
//!
//! The wrapper runs in the Gradle root, not with `-p <root>`. On Windows it is a batch file, and a
//! path in its arguments would be parsed again by `cmd.exe`.

mod debug_key;
#[cfg(test)]
pub(crate) mod tests;

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use crate::arguments::{Abi, BuildOptions, Profile};
use crate::device::{self, ABI_PROPERTY, NotOne};
use crate::exit::Failure;
use crate::output;
use crate::pins::BUILD_TOOLS_VERSION;
use crate::project::workspace::{Workspace, lock_and_fetch};
use crate::project::{self, App, Sdk, version};
use crate::system::{Captured, Invocation, Os, System, announce};
use crate::tools::{self, BatchRefusal, check_batch_argument};

const SETTINGS_FILE: &str = "settings.gradle.kts";

const CARGO_MANIFEST: &str = "Cargo.toml";

/// Checks 16 KB alignment. The APK's path follows.
const ZIPALIGN_CHECK: [&str; 5] = ["-c", "-P", "16", "-v", "4"];

/// What [`prepare`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Prepared {
    /// With its paths tidied.
    pub(crate) app: App,
    pub(crate) sdk: Sdk,
    pub(crate) cargo: PathBuf,
    pub(crate) zipalign: PathBuf,
    /// `gradlew`, or `gradlew.bat` on Windows.
    pub(crate) gradlew: PathBuf,
}

/// Builds the APK and prints its path. Warns when a release is signed with the debug key.
pub(crate) fn run(
    options: &BuildOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<(), Failure> {
    let apk = build(options, verbose, system)?;
    if options.profile == Profile::Release
        && debug_key::signed_with(system, &apk)
            .map_err(|_| Failure::step_failed("the APK cannot be read"))?
    {
        output::write_error(debug_key::WARNING);
    }
    output::write_out(&format!("APK: {}\n", apk.display()))
}

pub(crate) fn build(
    options: &BuildOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<PathBuf, Failure> {
    let prepared = prepare(system, &options.gradle_arguments)?;
    let abis = abis(system, verbose, &prepared, options.abi)?;
    assemble(system, verbose, &prepared, options, &abis)
}

/// Finds the app and the tools, and checks the arguments after `--` on Windows. Runs no tool.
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
        Failure::setup(format!(
            "the SDK has no zipalign of build-tools {BUILD_TOOLS_VERSION}; framebind doctor shows \
             how to install it"
        ))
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

/// The app with its paths tidied. Its Gradle root and its workspace must exist.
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

pub(crate) fn require_cargo(system: &dyn System) -> Result<PathBuf, Failure> {
    tools::cargo(system).ok_or_else(|| {
        Failure::setup(
            "cargo is not on PATH or in ~/.cargo/bin; framebind doctor shows how to install it",
        )
    })
}

/// The app's wrapper. On Windows its path must be safe for a batch file.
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

/// The ABI of the attached device. Neither the serial nor an unknown ABI is printed.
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

/// Asks device `serial` for its ABI, which must be one a build makes.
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

/// Runs the tools: cargo's lock and fetch, the version check, Gradle, `zipalign`. Returns the APK's
/// path.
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

/// Prepares the Cargo workspace and checks the app's Framebind version.
pub(crate) fn ready_workspace(
    system: &dyn System,
    verbose: bool,
    app: &App,
    cargo: &Path,
) -> Result<(), Failure> {
    // The build runs cargo with `--locked --offline`, and so does the version check, so the crates
    // have to be fetched first.
    let workspace = Workspace {
        cargo,
        folder: &app.rust_workspace,
        place: "the folder app.rust.workspace names",
    };
    lock_and_fetch(system, verbose, &workspace, None)?;
    version::check(system, verbose, app, cargo)
}

/// The developer's own arguments come before the task.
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

/// `<module folder>/build/outputs/apk/<profile>/<module name>-<profile>.apk`.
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

/// The folder of the app's module: `apps/shell` for `:apps:shell`.
pub(crate) fn module_folder(app: &App) -> PathBuf {
    let mut path = app.android_project.clone();
    path.extend(
        app.android_module
            .split(':')
            .filter(|name| !name.is_empty()),
    );
    path
}

/// Checks that every uncompressed library starts on a 16 KB boundary.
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

/// The lines of `zipalign` that name what is not aligned.
pub(crate) fn bad_lines(captured: &Captured) -> String {
    captured
        .output_lines()
        .into_iter()
        .chain(captured.error_lines())
        .filter(|line| line.contains("BAD"))
        .map(|line| line + "\n")
        .collect()
}

/// `path` without `.`, and without `..` where a name comes before it. Does not look at the disk, so
/// links are not followed.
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
