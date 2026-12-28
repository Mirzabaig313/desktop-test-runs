//! The three Apple builds: `ios` makes an `.ipa`, `ios-sim` a zip of the app, `mac` an `.app`.
//!
//! The shell and the app's own Swift files are compiled as one module, `App`, a name the iPhone's
//! `Info.plist` uses. The bundle is named after the executable, so no name from the settings
//! reaches a path.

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

/// The targets of a route, for Apple silicon only.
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

const IOS_MINIMUM: &str = "16.0";
const MAC_MINIMUM: &str = "14.0";

/// The frameworks every app links. The host's image decoder needs ImageIO and CoreGraphics, and
/// font discovery on the Mac CoreText.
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

/// The platform numbers of `LC_BUILD_VERSION`.
const PLATFORM_MAC: u32 = 1;
const PLATFORM_IPHONE: u32 = 2;
const PLATFORM_SIMULATOR: u32 = 7;

/// Removes unused code. Unused parts of the standard library and `objc2` would otherwise leave
/// required-reason APIs in the executable.
const DEAD_STRIP: [&str; 2] = ["-Xlinker", "-dead_strip"];

/// `#file` becomes the module and the file's name. Debug builds use it too, so it means the same in
/// both.
const SHORT_FILE_NAMES: [&str; 2] = ["-enable-upcoming-feature", "ConciseMagicFile"];

/// Stands for the app's folder in a release.
const NEUTRAL_FOLDER: &str = "/src";

/// The functions of the shell's header that the Rust archive must define.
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

/// What a route made. `file` is an `.ipa`, a `.zip` or the bundle itself.
pub(super) struct Made {
    pub(super) file: PathBuf,
    pub(super) bundle: PathBuf,
    pub(super) executable: PathBuf,
}

/// Builds, signs and checks the bundle for the iPhone or the simulator. Returns its executable.
fn build_phone_bundle(
    build: &Build<'_>,
    app: &AppleApp,
    signing: &Signing,
    platform: Platform,
    bundle: &Path,
) -> Result<PathBuf, Failure> {
    let simulator = platform == Platform::IosSim;
    let (slice, sdk_name, platform_number) = if simulator {
        (&SIMULATOR, "iphonesimulator", PLATFORM_SIMULATOR)
    } else {
        (&IPHONE, "iphoneos", PLATFORM_IPHONE)
    };
    let executable = bundle.join(&app.executable);
    let sdk = show_sdk(build, sdk_name)?;
    let Compiled { archive, named } = cargo_archive(build, app, slice)?;
    build.ok("cargo")?;
    let needed = needed_functions(build, app)?;
    checks::check_defined(build, &archive, &needed)?;
    checks::check_launch_symbols(build, &archive)?;
    build.ok("nm")?;
    let files = app.swift_files(build.system, "iOS")?;
    make_folder(build, bundle)?;
    let inputs = Inputs {
        sdk: &sdk,
        archive: &archive,
        files: &files,
        named: &named,
    };
    compile(build, app, slice, &inputs, &executable)?;
    build.ok("swiftc")?;
    let plist = bundle.join("Info.plist");
    write_plist(build, app, "iOS", &plist, simulator)?;
    add_privacy_manifest(build, &app.privacy_manifest(), bundle, &executable)?;
    copy_assets(build, app, bundle)?;
    check_paths(build, bundle, &archive)?;
    sign_and_check(build, bundle, platform, signing, &app.settings.id)?;
    checks::check_build_version(build, &executable, platform_number, IOS_MINIMUM)?;
    build.ok("otool")?;
    Ok(executable)
}

pub(super) fn build_ios(
    build: &Build<'_>,
    app: &AppleApp,
    signing: &Signing,
) -> Result<Made, Failure> {
    let bundle = build
        .out
        .join("Payload")
        .join(format!("{}.app", app.executable));
    check_profile(build, signing, &app.settings.id, &app.settings.team)?;
    let executable = build_phone_bundle(build, app, signing, Platform::Ios, &bundle)?;
    let ipa = format!("{}.ipa", app.executable);
    let zip = build
        .tool_invocation_in("zip", &build.out)
        .args(["-qr", "-X", &ipa, "Payload"]);
    build.run_tool("zip", zip)?;
    build.ok("zip")?;
    Ok(Made {
        file: build.out.join(ipa),
        bundle,
        executable,
    })
}

/// Builds for Apple silicon only.
pub(super) fn build_simulator(
    build: &Build<'_>,
    app: &AppleApp,
    signing: &Signing,
) -> Result<Made, Failure> {
    let bundle = build.out.join(format!("{}.app", app.executable));
    let executable = build_phone_bundle(build, app, signing, Platform::IosSim, &bundle)?;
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

/// Copies no privacy manifest, since Macs are not on Apple's required-reason list.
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
    checks::check_defined(build, &archive, &needed)?;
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
    compile(build, app, &MAC, &inputs, &executable)?;
    build.ok("swiftc")?;
    let plist = bundle.join("Contents/Info.plist");
    write_plist(build, app, "macOS", &plist, false)?;
    copy_assets(build, app, &bundle.join("Contents/Resources"))?;
    check_paths(build, &bundle, &archive)?;
    sign_and_check(build, &bundle, Platform::Mac, signing, &app.settings.id)?;
    checks::check_build_version(build, &executable, PLATFORM_MAC, MAC_MINIMUM)?;
    build.ok("otool")?;
    Ok(Made {
        file: bundle.clone(),
        bundle,
        executable,
    })
}

/// Copies the app's pictures into `resources`, where the host reads them. Runs before signing.
fn copy_assets(build: &Build<'_>, app: &AppleApp, resources: &Path) -> Result<(), Failure> {
    let Some(assets) = &app.assets else {
        return Ok(());
    };
    assets.copy_into(build.system, resources, "the bundle")?;
    build.ok("assets")
}

/// Checks a release for paths of this machine. Runs before signing. A debug build keeps the paths
/// for the debugger.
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

/// The archive is at `<target>/<triple>/<profile>/<file>`.
fn target_folder(archive: &Path) -> Option<&Path> {
    archive.ancestors().nth(3)
}

fn make_folder(build: &Build<'_>, folder: &Path) -> Result<(), Failure> {
    build
        .system
        .create_dir_all(folder)
        .map_err(|_| Failure::step_failed(format!("{} cannot be written", build.rel_out)))
}

/// The folder of an SDK.
fn show_sdk(build: &Build<'_>, name: &str) -> Result<PathBuf, Failure> {
    let invocation = build
        .tool_invocation("xcrun")
        .args(["--sdk", name, "--show-sdk-path"]);
    let captured = build.run_tool("xcrun", invocation)?;
    let printed = String::from_utf8_lossy(&captured.output);
    let path = printed.lines().next().unwrap_or_default().trim();
    // The path goes to `swiftc -sdk` and `SDKROOT`.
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

/// What cargo made of the Apple crate.
struct Compiled {
    /// The static library.
    archive: PathBuf,
    /// The frameworks its crates name. Procedural macros and build scripts count too, since cargo
    /// reports them the same way.
    named: BTreeSet<String>,
}

/// Builds the Apple crate for one target. Compiler flags from the environment are removed, as in
/// the other builds: they could turn on code that is only for tests.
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

/// What `swiftc` reads. `named` are the frameworks of the app's crates.
struct Inputs<'a> {
    sdk: &'a Path,
    archive: &'a Path,
    files: &'a [PathBuf],
    named: &'a BTreeSet<String>,
}

/// Compiles the Swift files and links them with the Rust archive.
fn compile(
    build: &Build<'_>,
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
    // `#filePath` is the path `swiftc` is given, so it is relative to the app's folder.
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
        // Without it the link uses the macOS SDK, with a warning.
        invocation = invocation.set("SDKROOT", sdk);
    }
    build.run_tool("swiftc", invocation).map(drop)
}

/// Keeps the folders of this machine out of a release: the app's folder is renamed, and the
/// linker's debugger note leaves out cargo's target folder.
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

/// Writes the bundle's `Info.plist` and compiles the icon.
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

pub(super) fn rust_targets(platform: Platform) -> Vec<&'static str> {
    match platform {
        Platform::Ios => vec![IPHONE.rust_target],
        Platform::IosSim => vec![SIMULATOR.rust_target],
        _ => vec![MAC.rust_target],
    }
}
