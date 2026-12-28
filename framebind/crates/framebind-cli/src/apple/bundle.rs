//! The files of an app bundle beside the executable: `Info.plist`, icon and privacy manifest.
//!
//! The bundle identifier and the name come from `framebind-apple.properties` only. The build writes
//! them into the bundle's copy of the `Info.plist`.

use std::path::Path;

use super::privacy;
use super::steps::Build;
use crate::exit::Failure;
use crate::project::apple::AppleSettings;

/// What Xcode would write into an iPhone app's `Info.plist`, as key and JSON value.
/// `scripts/build-apple.sh` has the same list (`ios_plist_keys`).
pub(super) const IOS_PLIST_KEYS: [(&str, &str); 9] = [
    ("UIDeviceFamily", "[1, 2]"),
    ("MinimumOSVersion", "\"16.0\""),
    ("CFBundleSupportedPlatforms", "[\"iPhoneOS\"]"),
    ("DTPlatformName", "\"iphoneos\""),
    ("LSRequiresIPhoneOS", "true"),
    ("UIRequiredDeviceCapabilities", "[\"arm64\"]"),
    ("UILaunchScreen", "{}"),
    (
        "UISupportedInterfaceOrientations",
        "[\"UIInterfaceOrientationPortrait\", \"UIInterfaceOrientationLandscapeLeft\", \
         \"UIInterfaceOrientationLandscapeRight\"]",
    ),
    (
        "UISupportedInterfaceOrientations~ipad",
        "[\"UIInterfaceOrientationPortrait\", \"UIInterfaceOrientationPortraitUpsideDown\", \
         \"UIInterfaceOrientationLandscapeLeft\", \"UIInterfaceOrientationLandscapeRight\"]",
    ),
];

/// The simulator's values for keys of [`IOS_PLIST_KEYS`].
pub(super) const SIMULATOR_PLIST_KEYS: [(&str, &str); 2] = [
    ("CFBundleSupportedPlatforms", "[\"iPhoneSimulator\"]"),
    ("DTPlatformName", "\"iphonesimulator\""),
];

/// Where `actool` writes the icon's name, for the iPhone and the Mac.
pub(super) const IPHONE_ICON_KEY: &str = "CFBundleIcons:CFBundlePrimaryIcon:CFBundleIconName";
pub(super) const MAC_ICON_KEY: &str = "CFBundleIconName";

/// The compiled asset catalog.
const ASSET_CATALOG: &str = "Assets.car";

/// Copies a small file. `named` is how a message calls it.
pub(super) fn copy_file(
    build: &Build<'_>,
    from: &Path,
    to: &Path,
    named: &str,
) -> Result<(), Failure> {
    let bytes = build
        .system
        .read(from)
        .map_err(|_| Failure::setup(format!("{named} cannot be read")))?;
    build
        .system
        .write(to, &bytes)
        .map_err(|_| Failure::step_failed(format!("{named} cannot be copied into the bundle")))
}

/// Sets `key` of a property list to a JSON value.
fn replace_json(build: &Build<'_>, plist: &Path, key: &str, value: &str) -> Result<(), Failure> {
    let invocation = build
        .tool_invocation("plutil")
        .args(["-replace", key, "-json", value])
        .arg(plist);
    build.run_tool("plutil", invocation).map(drop)
}

/// Sets `key` of a property list to a string.
fn replace_string(build: &Build<'_>, plist: &Path, key: &str, value: &str) -> Result<(), Failure> {
    let invocation = build
        .tool_invocation("plutil")
        .args(["-replace", key, "-string", value])
        .arg(plist);
    build.run_tool("plutil", invocation).map(drop)
}

pub(super) fn write_identity(
    build: &Build<'_>,
    plist: &Path,
    settings: &AppleSettings,
) -> Result<(), Failure> {
    replace_string(build, plist, "CFBundleIdentifier", &settings.id)?;
    replace_string(build, plist, "CFBundleDisplayName", &settings.name)?;
    replace_string(build, plist, "CFBundleName", &settings.name)
}

/// Writes [`IOS_PLIST_KEYS`], with the simulator's values when `simulator` is set.
pub(super) fn write_iphone_keys(
    build: &Build<'_>,
    plist: &Path,
    simulator: bool,
) -> Result<(), Failure> {
    for (key, value) in IOS_PLIST_KEYS {
        let overridden = simulator
            .then(|| SIMULATOR_PLIST_KEYS.iter().find(|(name, _)| *name == key))
            .flatten();
        replace_json(
            build,
            plist,
            key,
            overridden.map_or(value, |(_, json)| json),
        )?;
    }
    Ok(())
}

pub(super) fn lint(build: &Build<'_>, plist: &Path) -> Result<(), Failure> {
    let invocation = build.tool_invocation("plutil").arg("-lint").arg(plist);
    build.run_tool("plutil", invocation).map(drop)
}

/// Compiles the icon into `resources` and merges its keys into `plist`.
///
/// `actool` exits with 0 and writes nothing when the catalog has no image for the platform, so the
/// results are checked.
pub(super) fn add_icon(
    build: &Build<'_>,
    catalog: &Path,
    resources: &Path,
    plist: &Path,
    platform_arguments: &[&str],
    minimum: &str,
    name_key: &str,
) -> Result<(), Failure> {
    let partial = build.out.join("icon-partial.plist");
    let actool = build
        .tool_invocation("xcrun")
        .args([
            "actool",
            "--output-format",
            "human-readable-text",
            "--notices",
            "--warnings",
            "--errors",
        ])
        .args(platform_arguments)
        .args([
            "--minimum-deployment-target",
            minimum,
            "--app-icon",
            "AppIcon",
        ])
        .arg("--output-partial-info-plist")
        .arg(&partial)
        .arg("--compile")
        .arg(resources)
        .arg(catalog);
    let compiled = build.run_tool("actool", actool)?;
    let merge = build
        .tool_invocation("PlistBuddy")
        .arg("-c")
        .arg(format!("Merge \"{}\"", partial.display()))
        .arg(plist);
    build.run_tool("plistbuddy", merge)?;
    if !build.system.is_file(&resources.join(ASSET_CATALOG)) {
        build.keep_log("actool", &compiled);
        return Err(Failure::step_failed(format!(
            "actool wrote no Assets.car; its output is in {}/actool.log",
            build.rel_out
        )));
    }
    let read_name = build
        .tool_invocation("PlistBuddy")
        .arg("-c")
        .arg(format!("Print :{name_key}"))
        .arg(plist);
    if build.run_tool("plistbuddy-icon", read_name).is_err() {
        build.keep_log("actool", &compiled);
        return Err(Failure::step_failed(format!(
            "the bundle's Info.plist has no CFBundleIconName after actool; its output is in \
             {}/actool.log",
            build.rel_out
        )));
    }
    build.ok("icon")
}

/// Copies the privacy manifest to the root of an iPhone bundle and checks the executable against
/// it.
pub(super) fn add_privacy_manifest(
    build: &Build<'_>,
    source: &Path,
    bundle: &Path,
    executable: &Path,
) -> Result<(), Failure> {
    let manifest = bundle.join("PrivacyInfo.xcprivacy");
    copy_file(build, source, &manifest, "apple/App/PrivacyInfo.xcprivacy")?;
    let invocation = build.tool_invocation("plutil").arg("-lint").arg(&manifest);
    build.run_tool("plutil", invocation)?;
    let declared = privacy::declared_categories(build, &manifest)?;
    privacy::check_required_reasons(build, executable, &declared)?;
    build.ok("privacy")
}
