//! What goes into an app bundle besides the executable: the `Info.plist`, the icon and the
//! privacy manifest.
//!
//! The bundle identifier and the name come from `framebind-apple.properties` and nowhere else:
//! the build writes them into the bundle's copy of the `Info.plist` (the file in `apple/App` is
//! the template of the rest), so the two places that name an app cannot disagree in what ships.
//! The iPhone keys are those `scripts/build-apple.sh` lists as `ios_plist_keys`.

use std::path::Path;

use super::privacy;
use super::steps::Build;
use crate::exit::Failure;
use crate::project::apple::AppleSettings;

/// The keys an Xcode build writes into an iPhone app's `Info.plist`, as key and JSON value.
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

/// The values the simulator build sets in place of the list's for the same keys.
pub(super) const SIMULATOR_PLIST_KEYS: [(&str, &str); 2] = [
    ("CFBundleSupportedPlatforms", "[\"iPhoneSimulator\"]"),
    ("DTPlatformName", "\"iphonesimulator\""),
];

/// Where `actool` writes the icon's name: inside `CFBundleIcons` for an iPhone, at the top for a
/// Mac.
pub(super) const IPHONE_ICON_KEY: &str = "CFBundleIcons:CFBundlePrimaryIcon:CFBundleIconName";
pub(super) const MAC_ICON_KEY: &str = "CFBundleIconName";

/// The files `actool` and the merge leave behind in a bundle.
const ASSET_CATALOG: &str = "Assets.car";

/// Copies a small file (a plist, a manifest) through the port; a file the port refuses to read
/// whole is a failed step naming the file by its place in the app.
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

/// Sets `key` to the JSON `value` in the bundle's `Info.plist`.
fn replace_json(build: &Build<'_>, plist: &Path, key: &str, value: &str) -> Result<(), Failure> {
    let invocation = build
        .tool_invocation("plutil")
        .args(["-replace", key, "-json", value])
        .arg(plist);
    build.run_tool("plutil", invocation).map(drop)
}

/// Sets `key` to the string `value` in the bundle's `Info.plist`; the value is one argument.
fn replace_string(build: &Build<'_>, plist: &Path, key: &str, value: &str) -> Result<(), Failure> {
    let invocation = build
        .tool_invocation("plutil")
        .args(["-replace", key, "-string", value])
        .arg(plist);
    build.run_tool("plutil", invocation).map(drop)
}

/// Writes the bundle's name and identifier from the Apple settings.
pub(super) fn write_identity(
    build: &Build<'_>,
    plist: &Path,
    settings: &AppleSettings,
) -> Result<(), Failure> {
    replace_string(build, plist, "CFBundleIdentifier", &settings.id)?;
    replace_string(build, plist, "CFBundleDisplayName", &settings.name)?;
    replace_string(build, plist, "CFBundleName", &settings.name)
}

/// Sets the iPhone keys, with the simulator's values for the keys it overrides.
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

/// `plutil -lint` of a plist.
pub(super) fn lint(build: &Build<'_>, plist: &Path) -> Result<(), Failure> {
    let invocation = build.tool_invocation("plutil").arg("-lint").arg(plist);
    build.run_tool("plutil", invocation).map(drop)
}

/// The app icon: `actool` compiles the asset catalog into `resources`, and the partial
/// `Info.plist` it writes, which holds the icon's keys, is merged into the bundle's `plist`
/// before signing. `actool` exits 0 when the catalog holds no image for the platform, writing no
/// `Assets.car` and no keys, so both are checked after the merge. The partial plist is written
/// to the route's folder, which is empty when the route starts.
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

/// The privacy manifest of an iPhone bundle: copied to the bundle's root, where Apple's page
/// puts it, checked by `plutil`, and the executable checked against it. `slices` are the
/// architectures of a universal executable, none for a thin one.
pub(super) fn add_privacy_manifest(
    build: &Build<'_>,
    source: &Path,
    bundle: &Path,
    executable: &Path,
    slices: &[&str],
) -> Result<(), Failure> {
    let manifest = bundle.join("PrivacyInfo.xcprivacy");
    copy_file(build, source, &manifest, "apple/App/PrivacyInfo.xcprivacy")?;
    let invocation = build.tool_invocation("plutil").arg("-lint").arg(&manifest);
    build.run_tool("plutil", invocation)?;
    let declared = privacy::declared_categories(build, &manifest)?;
    if slices.is_empty() {
        privacy::check_required_reasons(build, executable, &declared, None)?;
    }
    for slice in slices {
        privacy::check_required_reasons(build, executable, &declared, Some(slice))?;
    }
    build.ok("privacy")
}
