//! The three routes: `ios` (an `.ipa`), `ios-sim` (a zip of the simulator app, both slices) and
//! `mac` (an `.app`), each the sequence of `scripts/build-apple.sh`'s `ipa`, `sim` and `mac`
//! routes for an app made by `framebind create`. The shell and the app's own Swift files are one
//! Swift module, `App`, which the scene delegate of the iPhone `Info.plist` names.
//!
//! Each route empties and writes its own folder under `target/apple/` only. The bundle is named
//! after the executable (`CFBundleExecutable`), a name the build checks, so no name from the
//! Apple settings reaches a path.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::AppleApp;
use super::bundle::{
    self, IPHONE_ICON_KEY, MAC_ICON_KEY, add_icon, add_privacy_manifest, write_iphone_keys,
};
use super::checks;
use super::frameworks;
use super::signing::{Signing, check_profile, sign_and_check};
use super::steps::Build;
use crate::arguments::Platform;
use crate::cargo_report;
use crate::exit::Failure;
use crate::machine_paths;
use crate::system::ErrorTo;
use crate::tools::{is_absolute_entry, rust_probe};

/// The Rust target and the Swift target of a route (all three are Apple silicon only).
struct Slice {
    rust_target: &'static str,
    swift_target: &'static str,
}

const IPHONE: Slice = Slice {
    rust_target: "aarch64-apple-ios",
    swift_target: "arm64-apple-ios16.0",
};

const SIMULATOR: Slice = Slice {
    rust_target: "aarch64-apple-ios-sim",
    swift_target: "arm64-apple-ios16.0-simulator",
};

const MAC: Slice = Slice {
    rust_target: "aarch64-apple-darwin",
    swift_target: "arm64-apple-macos14.0",
};

/// The minimum versions: iOS 16.0 for the iPhone and its simulator, macOS 14.0.
const IOS_MINIMUM: &str = "16.0";
const MAC_MINIMUM: &str = "14.0";

/// The frameworks every app of the iPhone family links, and of the Mac (AppKit, with CoreText for
/// the font discovery). The host's image decoder calls ImageIO and CoreGraphics. What the app's
/// crates name comes after them ([`frameworks`]).
const IOS_FRAMEWORKS: [&str; 6] = [
    "Metal",
    "QuartzCore",
    "UIKit",
    "Foundation",
    "ImageIO",
    "CoreGraphics",
];
const MAC_FRAMEWORKS: [&str; 7] = [
    "Metal",
    "QuartzCore",
    "AppKit",
    "Foundation",
    "CoreText",
    "ImageIO",
    "CoreGraphics",
];

/// `otool`'s platform numbers.
const PLATFORM_MAC: u32 = 1;
const PLATFORM_IPHONE: u32 = 2;
const PLATFORM_SIMULATOR: u32 = 7;

/// The link flag that takes out what nothing calls: a Rust library has parts of std and `objc2`
/// whose required-reason APIs would otherwise stay in the executable.
const DEAD_STRIP: [&str; 2] = ["-Xlinker", "-dead_strip"];

/// `#file` is the module and the file's name, in the text of a `fatalError` too, and not the path
/// `swiftc` was given. In debug builds as well, so that a file means the same in both.
const SHORT_FILE_NAMES: [&str; 2] = ["-enable-upcoming-feature", "ConciseMagicFile"];

/// The name the app's folder has in a release.
const NEUTRAL_FOLDER: &str = "/src";

/// The shell's function names the Rust archive must define, read from the header.
fn needed_functions(build: &Build<'_>, app: &AppleApp) -> Result<Vec<String>, Failure> {
    let bytes = build
        .system
        .read(&app.header())
        .map_err(|_| Failure::setup("apple/FramebindHost's framebind_host.h cannot be read"))?;
    let names = checks::needed_functions(&String::from_utf8_lossy(&bytes));
    if names.is_empty() {
        return Err(Failure::step_failed(
            "the header declares no framebind_host_ function",
        ));
    }
    Ok(names)
}

/// What a route made: the file it prints (an `.ipa`, a `.zip` or an `.app`), the app bundle that
/// file holds or is, and the executable inside the bundle, for `run`.
pub(super) struct Made {
    pub(super) file: PathBuf,
    pub(super) bundle: PathBuf,
    pub(super) executable: PathBuf,
}

/// The iPhone route: the `.ipa`.
pub(super) fn build_ios(
    build: &Build<'_>,
    app: &AppleApp,
    signing: &Signing,
) -> Result<Made, Failure> {
    let bundle = build
        .out
        .join("Payload")
        .join(format!("{}.app", app.executable));
    let executable = bundle.join(&app.executable);
    check_profile(build, signing, &app.settings.id, &app.settings.team)?;
    let sdk = show_sdk(build, "iphoneos")?;
    let Compiled { archive, named } = cargo_archive(build, app, &IPHONE)?;
    build.ok("cargo")?;
    let needed = needed_functions(build, app)?;
    checks::check_defined(build, &archive, "", &needed)?;
    checks::check_launch_symbols(build, &archive, "")?;
    build.ok("nm")?;
    let files = app.swift_files(build.system, "iOS")?;
    make_folder(build, &bundle)?;
    let inputs = Inputs {
        sdk: &sdk,
        archive: &archive,
        files: &files,
        named: &named,
    };
    compile(build, "swiftc", app, &IPHONE, &inputs, &executable)?;
    build.ok("swiftc")?;
    let plist = bundle.join("Info.plist");
    write_plist(build, app, "iOS", &plist, false)?;
    add_privacy_manifest(build, &app.privacy_manifest(), &bundle, &executable, &[])?;
    check_paths(build, &bundle, &archive)?;
    sign_and_check(build, &bundle, Platform::Ios, signing, &app.settings.id)?;
    checks::check_build_version(build, &executable, PLATFORM_IPHONE, IOS_MINIMUM, None)?;
    build.ok("otool")?;
    let ipa = build.out.join(format!("{}.ipa", app.executable));
    let zip = build
        .tool_invocation_in("zip", &build.out)
        .args(["-qr", "-X"])
        .arg(format!("{}.ipa", app.executable))
        .arg("Payload");
    build.run_tool("zip", zip)?;
    build.ok("zip")?;
    Ok(Made {
        file: ipa,
        bundle,
        executable,
    })
}

/// The simulator route: one arm64 slice, in one `.app`, and its zip. The Mac build is Apple
/// silicon only too, so an Intel slice would double the build and the targets to install for
/// the Macs this project does not run on.
pub(super) fn build_simulator(
    build: &Build<'_>,
    app: &AppleApp,
    signing: &Signing,
) -> Result<Made, Failure> {
    let bundle = build.out.join(format!("{}.app", app.executable));
    let executable = bundle.join(&app.executable);
    let sdk = show_sdk(build, "iphonesimulator")?;
    let Compiled { archive, named } = cargo_archive(build, app, &SIMULATOR)?;
    build.ok("cargo")?;
    let needed = needed_functions(build, app)?;
    checks::check_defined(build, &archive, "", &needed)?;
    checks::check_launch_symbols(build, &archive, "")?;
    build.ok("nm")?;
    let files = app.swift_files(build.system, "iOS")?;
    make_folder(build, &bundle)?;
    let inputs = Inputs {
        sdk: &sdk,
        archive: &archive,
        files: &files,
        named: &named,
    };
    compile(build, "swiftc", app, &SIMULATOR, &inputs, &executable)?;
    build.ok("swiftc")?;
    let plist = bundle.join("Info.plist");
    write_plist(build, app, "iOS", &plist, true)?;
    add_privacy_manifest(build, &app.privacy_manifest(), &bundle, &executable, &[])?;
    check_paths(build, &bundle, &archive)?;
    sign_and_check(build, &bundle, Platform::IosSim, signing, &app.settings.id)?;
    checks::check_build_version(build, &executable, PLATFORM_SIMULATOR, IOS_MINIMUM, None)?;
    build.ok("otool")?;
    let zip = build.out.join(format!("{}.zip", app.executable));
    let ditto = build
        .tool_invocation("ditto")
        .args(["-c", "-k", "--keepParent", "--norsrc", "--noextattr"])
        .arg(&bundle)
        .arg(&zip);
    build.run_tool("ditto", ditto)?;
    build.ok("zip")?;
    Ok(Made {
        file: zip,
        bundle,
        executable,
    })
}

/// The Mac route: the `.app`. A Mac is not on Apple's required-reason list, so no manifest is
/// copied or checked.
pub(super) fn build_mac(
    build: &Build<'_>,
    app: &AppleApp,
    signing: &Signing,
) -> Result<Made, Failure> {
    let bundle = build.out.join(format!("{}.app", app.executable));
    let executable = bundle.join("Contents/MacOS").join(&app.executable);
    let sdk = show_sdk(build, "macosx")?;
    let Compiled { archive, named } = cargo_archive(build, app, &MAC)?;
    build.ok("cargo")?;
    let needed = needed_functions(build, app)?;
    checks::check_defined(build, &archive, "", &needed)?;
    build.ok("nm")?;
    let files = app.swift_files(build.system, "macOS")?;
    make_folder(build, &bundle.join("Contents/MacOS"))?;
    make_folder(build, &bundle.join("Contents/Resources"))?;
    let inputs = Inputs {
        sdk: &sdk,
        archive: &archive,
        files: &files,
        named: &named,
    };
    compile(build, "swiftc", app, &MAC, &inputs, &executable)?;
    build.ok("swiftc")?;
    let plist = bundle.join("Contents/Info.plist");
    write_plist(build, app, "macOS", &plist, false)?;
    check_paths(build, &bundle, &archive)?;
    sign_and_check(build, &bundle, Platform::Mac, signing, &app.settings.id)?;
    checks::check_build_version(build, &executable, PLATFORM_MAC, MAC_MINIMUM, None)?;
    build.ok("otool")?;
    Ok(Made {
        file: bundle.clone(),
        bundle,
        executable,
    })
}

/// A release's bundle names no folder of whoever built it, checked before the signature, which would
/// cover it. A debug build keeps the paths for the debugger.
fn check_paths(build: &Build<'_>, bundle: &Path, archive: &Path) -> Result<(), Failure> {
    if !build.release {
        return Ok(());
    }
    let own: Vec<&Path> = std::iter::once(build.folder.as_path())
        .chain(target_folder(archive))
        .collect();
    let folders = machine_paths::folders(build.system, &own);
    checks::check_no_machine_paths(build, bundle, &folders)?;
    build.ok("paths")
}

/// Cargo's target folder, which holds the library as `<target>/<triple>/<profile>/<file>`.
fn target_folder(archive: &Path) -> Option<&Path> {
    archive.ancestors().nth(3)
}

fn make_folder(build: &Build<'_>, folder: &Path) -> Result<(), Failure> {
    build
        .system
        .create_dir_all(folder)
        .map_err(|_| Failure::step_failed(format!("{} cannot be written", build.rel_out)))
}

/// `xcrun --sdk <name> --show-sdk-path`, the SDK folder it prints.
fn show_sdk(build: &Build<'_>, name: &str) -> Result<PathBuf, Failure> {
    let invocation = build
        .tool_invocation("xcrun")
        .args(["--sdk", name, "--show-sdk-path"]);
    let captured = build.run_tool("xcrun", invocation)?;
    let printed = String::from_utf8_lossy(&captured.output);
    let path = printed.lines().next().unwrap_or_default().trim();
    // The path goes to `swiftc -sdk` and `SDKROOT`, so it must be a folder, written absolute.
    if !is_absolute_entry(build.system.os(), path)
        || !build.system.exists(Path::new(path))
        || build.system.is_file(Path::new(path))
    {
        build.keep_log("xcrun", &captured);
        return Err(build.failed("xcrun"));
    }
    build.ok("sdk")?;
    Ok(PathBuf::from(path))
}

/// What `cargo build` of the Apple crate gives a route.
struct Compiled {
    /// The static library cargo reported.
    archive: PathBuf,
    /// The frameworks the crates of the build name, each once. Cargo reports every crate it
    /// built, so a procedural macro's names and a build script's dependencies' are among them.
    named: BTreeSet<String>,
}

/// `cargo build` of the Apple crate for one target, with the deployment target the minimum
/// version names: the static library it reports and the frameworks its crates name. Compiler flags
/// left in the developer's shell do not reach it, as in the Android and desktop builds: one of them
/// could turn on code that is for tests only.
fn cargo_archive(build: &Build<'_>, app: &AppleApp, slice: &Slice) -> Result<Compiled, Failure> {
    let deployment = if slice.rust_target == MAC.rust_target {
        ("MACOSX_DEPLOYMENT_TARGET", MAC_MINIMUM)
    } else {
        ("IPHONEOS_DEPLOYMENT_TARGET", IOS_MINIMUM)
    };
    let triple = slice.rust_target.to_uppercase().replace('-', "_");
    let mut invocation = rust_probe(build.system, build.tools.path("cargo"), &build.folder)
        .set(deployment.0, deployment.1)
        .remove("RUSTFLAGS")
        .remove("CARGO_ENCODED_RUSTFLAGS")
        .remove("CARGO_BUILD_RUSTFLAGS")
        .remove(&format!("CARGO_TARGET_{triple}_RUSTFLAGS"))
        .args([
            "build",
            "-p",
            &app.settings.crate_name,
            "--target",
            slice.rust_target,
        ]);
    if build.release {
        invocation = invocation.arg("--release");
    }
    invocation = invocation.arg("--message-format=json-render-diagnostics");
    build.announce(&invocation);
    let mut archive = None;
    let mut manifests = BTreeSet::new();
    let status = build
        .system
        .run_lines(&invocation, ErrorTo::Terminal, &mut |line| {
            if let Some(found) = cargo_report::staticlib_in(line, &app.settings.crate_name) {
                archive = Some(found);
            }
            manifests.extend(cargo_report::manifest_in(line));
        })
        .map_err(|_| Failure::step_failed("cargo cannot be run"))?
        .status;
    if !status.succeeded() {
        return Err(Failure::step_failed(format!(
            "cargo build of the Apple crate for {} failed; its error is above (cargo looks for \
             the app's workspace in the app's folder and above, and framebind doctor --fix \
             installs a missing Rust target)",
            slice.rust_target
        )));
    }
    let archive = archive
        .filter(|path| build.system.is_file(path))
        .ok_or_else(|| {
            Failure::step_failed(
                "cargo made no static library for the Apple crate; apple.crate must name a package \
             whose library has the crate type staticlib and is named like it with _ for -",
            )
        })?;
    let named = frameworks::named_in(build, &manifests)?;
    Ok(Compiled { archive, named })
}

/// What `swiftc` reads: the SDK, the Rust archive, the Swift files and the frameworks the app's
/// crates name.
struct Inputs<'a> {
    sdk: &'a Path,
    archive: &'a Path,
    files: &'a [PathBuf],
    named: &'a BTreeSet<String>,
}

/// `swiftc` over the shell and the app's files and the Rust archive into `output`.
fn compile(
    build: &Build<'_>,
    label: &str,
    app: &AppleApp,
    slice: &Slice,
    inputs: &Inputs<'_>,
    output: &Path,
) -> Result<(), Failure> {
    let Inputs {
        sdk,
        archive,
        files,
        named,
    } = *inputs;
    let mac = slice.rust_target == MAC.rust_target;
    let every_app: &[&str] = if mac {
        &MAC_FRAMEWORKS
    } else {
        &IOS_FRAMEWORKS
    };
    let mut invocation = build
        .tool_invocation("xcrun")
        .args(["swiftc", "-target", slice.swift_target, "-sdk"])
        .arg(sdk)
        .args(DEAD_STRIP)
        .arg("-I")
        .arg(app.ffi_folder())
        .args([
            "-module-name",
            "App",
            "-parse-as-library",
            "-warnings-as-errors",
        ])
        .args(SHORT_FILE_NAMES);
    if build.release {
        invocation = invocation.arg("-O").args(neutral_names(build, archive));
    }
    // As paths from the app's folder, where swiftc runs: `#filePath` is the path it is given.
    let files = files
        .iter()
        .map(|file| file.strip_prefix(&build.folder).unwrap_or(file));
    invocation = invocation.args(files).arg(archive);
    let named = named.iter().map(String::as_str);
    let further = named.filter(|name| !every_app.contains(name));
    for framework in every_app.iter().copied().chain(further) {
        invocation = invocation.args(["-framework", framework]);
    }
    invocation = invocation.arg("-lobjc").arg("-o").arg(output);
    if !mac {
        // Without SDKROOT the link step uses the macOS sysroot and clang warns about it.
        invocation = invocation.set("SDKROOT", sdk);
    }
    build.run_tool(label, invocation).map(drop)
}

/// The arguments that keep the builder's folders out of what `swiftc` and the linker write: the app's
/// folder has a neutral name, and the linker's note of the library for a debugger leaves out cargo's
/// target folder.
fn neutral_names(build: &Build<'_>, archive: &Path) -> Vec<OsString> {
    let mut map = build.folder.clone().into_os_string();
    map.push("=");
    map.push(NEUTRAL_FOLDER);
    let mut arguments = vec!["-file-prefix-map".into(), map];
    if let Some(folder) = target_folder(archive) {
        let mut prefix = folder.as_os_str().to_owned();
        prefix.push("/");
        arguments.extend([
            "-Xlinker".into(),
            "-oso_prefix".into(),
            "-Xlinker".into(),
            prefix,
        ]);
    }
    arguments
}

/// The bundle's `Info.plist`: the app's own file for the platform, its name and identifier from
/// the Apple settings, the iPhone keys, the icon and a `plutil -lint`.
fn write_plist(
    build: &Build<'_>,
    app: &AppleApp,
    part: &str,
    plist: &Path,
    simulator: bool,
) -> Result<(), Failure> {
    let source = app.part_folder(part).join("Info.plist");
    let named = format!("apple/App/{part}/Info.plist");
    bundle::copy_file(build, &source, plist, &named)?;
    bundle::write_identity(build, plist, &app.settings)?;
    let catalog = app.catalog();
    if part == "iOS" {
        write_iphone_keys(build, plist, simulator)?;
        let platform = if simulator {
            "iphonesimulator"
        } else {
            "iphoneos"
        };
        let bundle_folder = plist.parent().unwrap_or(plist);
        add_icon(
            build,
            &catalog,
            bundle_folder,
            plist,
            &[
                "--platform",
                platform,
                "--target-device",
                "iphone",
                "--target-device",
                "ipad",
            ],
            IOS_MINIMUM,
            IPHONE_ICON_KEY,
        )?;
    } else {
        let resources = plist.parent().unwrap_or(plist).join("Resources");
        add_icon(
            build,
            &catalog,
            &resources,
            plist,
            &["--platform", "macosx", "--target-device", "mac"],
            MAC_MINIMUM,
            MAC_ICON_KEY,
        )?;
    }
    bundle::lint(build, plist)?;
    build.ok("plist")
}

/// The Rust targets a route builds for.
pub(super) fn rust_targets(platform: Platform) -> Vec<&'static str> {
    match platform {
        Platform::Ios => vec![IPHONE.rust_target],
        Platform::IosSim => vec![SIMULATOR.rust_target],
        _ => vec![MAC.rust_target],
    }
}
