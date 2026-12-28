//! Every call of each Apple route, in the order of `scripts/build-apple.sh`.

use std::path::PathBuf;

use super::{APP, path};
use crate::apple::profile::MAX_PROFILE_TEAMS;

/// One call, what the fake tool answers, and the file it leaves.
#[derive(Clone)]
pub(in crate::apple) struct Step {
    pub(super) program: String,
    pub(super) args: Vec<String>,
    pub(super) out: String,
    pub(super) err: String,
    pub(super) code: i32,
    pub(super) effect: Option<(PathBuf, Vec<u8>)>,
}

pub(super) fn step(program: &str, args: &[&str]) -> Step {
    Step {
        program: program.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        out: String::new(),
        err: String::new(),
        code: 0,
        effect: None,
    }
}

impl Step {
    pub(super) fn out(mut self, text: &str) -> Self {
        text.clone_into(&mut self.out);
        self
    }

    pub(super) fn noisy_err(mut self, text: &str) -> Self {
        text.clone_into(&mut self.err);
        self
    }

    pub(super) fn fails(mut self) -> Self {
        self.code = 1;
        "its error text\n".clone_into(&mut self.err);
        self
    }

    pub(super) fn noisy(mut self, text: &str) -> Self {
        text.clone_into(&mut self.out);
        text.clone_into(&mut self.err);
        self
    }

    pub(super) fn leaves(mut self, file: &str) -> Self {
        self.effect = Some((path(file), b"compiled".to_vec()));
        self
    }

    pub(super) fn line(&self) -> String {
        crate::system::Invocation::new(&self.program, "/")
            .args(&self.args)
            .command_line()
    }
}

/// Replaces the step with the same program and arguments.
pub(super) fn with_answer(steps: &[Step], changed: Step) -> Vec<Step> {
    steps
        .iter()
        .map(|each| {
            if each.program == changed.program && each.args == changed.args {
                changed.clone()
            } else {
                each.clone()
            }
        })
        .collect()
}

pub(super) fn find<'a>(steps: &'a [Step], program_end: &str, first_args: &[&str]) -> &'a Step {
    steps
        .iter()
        .find(|each| {
            each.program.ends_with(program_end)
                && each
                    .args
                    .iter()
                    .map(String::as_str)
                    .take(first_args.len())
                    .eq(first_args.iter().copied())
        })
        .unwrap_or_else(|| panic!("no step {program_end} {first_args:?}"))
}

const NM: &str = "/usr/bin/nm";
const OTOOL: &str = "/usr/bin/otool";
const PLUTIL: &str = "/usr/bin/plutil";
const XCRUN: &str = "/usr/bin/xcrun";
const STRINGS: &str = "/usr/bin/strings";
const CODESIGN: &str = "/usr/bin/codesign";
const BUDDY: &str = "/usr/libexec/PlistBuddy";
const CARGO: &str = "/cargo/bin/cargo";

fn app(relative: &str) -> String {
    format!("{APP}/{relative}")
}

const NM_DEFINED: &str = "hello.o:\n0000000000000010 T _framebind_host_abi_version\n\
                          0000000000000020 T _framebind_host_resize\n";

const NM_UNDEFINED: &str = "_objc_msgSend\n_CACurrentMediaTime\n";

const STRINGS_PRESENT: &str = "processInfo\nsystemUptime\ntimestamp\n";

pub(super) fn build_version(platform: u32, minimum: &str) -> String {
    format!(
        "Load command 11\n      cmd LC_BUILD_VERSION\n  cmdsize 32\n platform {platform}\n    minos {minimum}\n      sdk 27.0\n"
    )
}

pub(super) fn cargo_report(archive: &str) -> String {
    format!(
        "{{\"reason\":\"compiler-artifact\",\"package_id\":\"x\",\"target\":{{\"crate_types\":\
         [\"staticlib\"],\"name\":\"hello_apple\"}},\"filenames\":[\"{archive}\"],\"fresh\":false}}\n\
         {{\"reason\":\"build-finished\",\"success\":true}}\n"
    )
}

pub(super) fn archive(target: &str, profile: &str) -> String {
    app(&format!("target/{target}/{profile}/libhello_apple.a"))
}

fn plist_step(part: &str) -> Step {
    step(
        PLUTIL,
        &[
            "-extract",
            "CFBundleExecutable",
            "raw",
            "-o",
            "-",
            &app(&format!("apple/App/{part}/Info.plist")),
        ],
    )
    .out("hello\n")
}

pub(super) fn rustup_step(targets: &[&str]) -> Step {
    step(
        "/cargo/bin/rustup",
        &["target", "list", "--installed", "--toolchain", "1.101.0"],
    )
    .out(&format!("{}\n", targets.join("\n")))
}

pub(super) fn verify_step(bundle: &str) -> Step {
    step(CODESIGN, &["--verify", "--deep", "--strict", bundle])
}

fn cargo_step(target: &str, profile: &str) -> Step {
    let mut args = vec!["build", "-p", "hello-apple", "--target", target];
    if profile == "release" {
        args.push("--release");
    }
    args.push("--message-format=json-render-diagnostics");
    step(CARGO, &args)
        .out(&cargo_report(&archive(target, profile)))
        .leaves(&archive(target, profile))
}

fn identity_steps(plist: &str) -> Vec<Step> {
    vec![
        step(
            PLUTIL,
            &[
                "-replace",
                "CFBundleIdentifier",
                "-string",
                "com.example.hello-app",
                plist,
            ],
        ),
        step(
            PLUTIL,
            &["-replace", "CFBundleDisplayName", "-string", "Hello", plist],
        ),
        step(
            PLUTIL,
            &["-replace", "CFBundleName", "-string", "Hello", plist],
        ),
    ]
}

fn iphone_key_steps(plist: &str, simulator: bool) -> Vec<Step> {
    let mut steps = Vec::new();
    for (key, value) in crate::apple::bundle::IOS_PLIST_KEYS {
        let json = crate::apple::bundle::SIMULATOR_PLIST_KEYS
            .iter()
            .find(|(name, _)| simulator && *name == key)
            .map_or(value, |(_, json)| json);
        steps.push(step(PLUTIL, &["-replace", key, "-json", json, plist]));
    }
    steps
}

fn icon_steps(
    out: &str,
    resources: &str,
    plist: &str,
    platform: &[&str],
    minimum: &str,
    key: &str,
) -> Vec<Step> {
    let partial = format!("{out}/icon-partial.plist");
    let mut actool = vec![
        "actool",
        "--output-format",
        "human-readable-text",
        "--notices",
        "--warnings",
        "--errors",
    ];
    actool.extend(platform);
    actool.extend([
        "--minimum-deployment-target",
        minimum,
        "--app-icon",
        "AppIcon",
    ]);
    actool.extend([
        "--output-partial-info-plist",
        &partial,
        "--compile",
        resources,
    ]);
    let catalog = app("apple/App/Assets.xcassets");
    actool.push(&catalog);
    let merge = format!("Merge \"{partial}\"");
    let print = format!("Print :{key}");
    vec![
        step(XCRUN, &actool).leaves(&format!("{resources}/Assets.car")),
        step(BUDDY, &["-c", &merge, plist]),
        step(BUDDY, &["-c", &print, plist]),
        step(PLUTIL, &["-lint", plist]),
    ]
}

fn privacy_steps(bundle: &str, executable: &str) -> Vec<Step> {
    let manifest = format!("{bundle}/PrivacyInfo.xcprivacy");
    let entry = "NSPrivacyAccessedAPITypes";
    vec![
        step(PLUTIL, &["-lint", &manifest]),
        step(
            PLUTIL,
            &[
                "-extract",
                &format!("{entry}.0"),
                "xml1",
                "-o",
                "-",
                &manifest,
            ],
        ),
        step(
            PLUTIL,
            &[
                "-extract",
                &format!("{entry}.0.NSPrivacyAccessedAPIType"),
                "raw",
                "-o",
                "-",
                &manifest,
            ],
        )
        .out("NSPrivacyAccessedAPICategorySystemBootTime\n"),
        step(
            PLUTIL,
            &[
                "-extract",
                &format!("{entry}.0.NSPrivacyAccessedAPITypeReasons.0"),
                "raw",
                "-o",
                "-",
                &manifest,
            ],
        )
        .out("35F9.1\n"),
        step(
            PLUTIL,
            &[
                "-extract",
                &format!("{entry}.0.NSPrivacyAccessedAPITypeReasons.1"),
                "raw",
                "-o",
                "-",
                &manifest,
            ],
        )
        .fails(),
        step(
            PLUTIL,
            &[
                "-extract",
                &format!("{entry}.1"),
                "xml1",
                "-o",
                "-",
                &manifest,
            ],
        )
        .fails(),
        step(NM, &["-u", executable]).out(NM_UNDEFINED),
        step(STRINGS, &["-a", executable]).out(STRINGS_PRESENT),
    ]
}

const IOS_FRAMEWORKS: [&str; 12] = [
    "-framework",
    "Metal",
    "-framework",
    "QuartzCore",
    "-framework",
    "UIKit",
    "-framework",
    "Foundation",
    "-framework",
    "ImageIO",
    "-framework",
    "CoreGraphics",
];

fn swiftc_step(
    target: &str,
    sdk: &str,
    files: &[String],
    archive: &str,
    frameworks: &[&str],
    output: &str,
    release: bool,
) -> Step {
    let ffi = app("apple/FramebindHost/Sources/FramebindHostFFI/include");
    let mut args = vec![
        "swiftc",
        "-target",
        target,
        "-sdk",
        sdk,
        "-Xlinker",
        "-dead_strip",
        "-I",
        &ffi,
        "-module-name",
        "App",
        "-parse-as-library",
        "-warnings-as-errors",
        "-enable-upcoming-feature",
        "ConciseMagicFile",
    ];
    let map = format!("{APP}=/src");
    let target_folder = app("target/");
    if release {
        args.extend(["-O", "-file-prefix-map", &map]);
        args.extend(["-Xlinker", "-oso_prefix", "-Xlinker", &target_folder]);
    }
    args.extend(files.iter().map(String::as_str));
    args.push(archive);
    args.extend(frameworks);
    args.extend(["-lobjc", "-o", output]);
    step(XCRUN, &args)
}

fn ios_files() -> Vec<String> {
    let shell = "apple/FramebindHost/Sources/FramebindHost";
    [
        format!("{shell}/Common/A.swift"),
        format!("{shell}/Common/B.swift"),
        format!("{shell}/iOS/C.swift"),
        "apple/App/iOS/AppDelegate.swift".to_owned(),
        "apple/App/iOS/SceneDelegate.swift".to_owned(),
    ]
    .into()
}

fn mac_files() -> Vec<String> {
    let shell = "apple/FramebindHost/Sources/FramebindHost";
    [
        format!("{shell}/Common/A.swift"),
        format!("{shell}/Common/B.swift"),
        format!("{shell}/macOS/D.swift"),
        "apple/App/macOS/AppDelegate.swift".to_owned(),
    ]
    .into()
}

pub(super) fn ios_steps(release: bool) -> Vec<Step> {
    let profile = if release { "release" } else { "debug" };
    let out = app("target/apple/ios");
    let bundle = format!("{out}/Payload/hello.app");
    let executable = format!("{bundle}/hello");
    let plist = format!("{bundle}/Info.plist");
    let sdk = "/Xcode/iPhoneOS.sdk";
    let archive = archive("aarch64-apple-ios", profile);
    let mut steps = vec![
        plist_step("iOS"),
        rustup_step(&["aarch64-apple-ios"]),
        step(XCRUN, &["--sdk", "iphoneos", "--show-sdk-path"]).out(&format!("{sdk}\n")),
        cargo_step("aarch64-apple-ios", profile),
        step(NM, &["-gU", &archive]).out(NM_DEFINED),
        step(NM, &["-u", &archive]).out(NM_UNDEFINED),
        swiftc_step(
            "arm64-apple-ios16.0",
            sdk,
            &ios_files(),
            &archive,
            &IOS_FRAMEWORKS,
            &executable,
            release,
        ),
    ];
    steps.extend(identity_steps(&plist));
    steps.extend(iphone_key_steps(&plist, false));
    let platform = [
        "--platform",
        "iphoneos",
        "--target-device",
        "iphone",
        "--target-device",
        "ipad",
    ];
    steps.extend(icon_steps(
        &out,
        &bundle,
        &plist,
        &platform,
        "16.0",
        "CFBundleIcons:CFBundlePrimaryIcon:CFBundleIconName",
    ));
    steps.extend(privacy_steps(&bundle, &executable));
    steps.push(step(CODESIGN, &["--force", "--sign", "-", &bundle]));
    steps.push(verify_step(&bundle));
    steps.push(step(OTOOL, &["-l", &executable]).out(&build_version(2, "16.0")));
    steps.push(step("/usr/bin/zip", &["-qr", "-X", "hello.ipa", "Payload"]));
    steps
}

pub(super) fn simulator_steps(release: bool) -> Vec<Step> {
    let profile = if release { "release" } else { "debug" };
    let out = app("target/apple/ios-sim");
    let bundle = format!("{out}/hello.app");
    let executable = format!("{bundle}/hello");
    let plist = format!("{bundle}/Info.plist");
    let sdk = "/Xcode/iPhoneSimulator.sdk";
    let target = "aarch64-apple-ios-sim";
    let archive = archive(target, profile);
    let mut steps = vec![
        plist_step("iOS"),
        rustup_step(&[target]),
        step(XCRUN, &["--sdk", "iphonesimulator", "--show-sdk-path"]).out(&format!("{sdk}\n")),
        cargo_step(target, profile),
        step(NM, &["-gU", &archive]).out(NM_DEFINED),
        step(NM, &["-u", &archive]).out(NM_UNDEFINED),
        swiftc_step(
            "arm64-apple-ios16.0-simulator",
            sdk,
            &ios_files(),
            &archive,
            &IOS_FRAMEWORKS,
            &executable,
            release,
        ),
    ];
    steps.extend(identity_steps(&plist));
    steps.extend(iphone_key_steps(&plist, true));
    let platform = [
        "--platform",
        "iphonesimulator",
        "--target-device",
        "iphone",
        "--target-device",
        "ipad",
    ];
    steps.extend(icon_steps(
        &out,
        &bundle,
        &plist,
        &platform,
        "16.0",
        "CFBundleIcons:CFBundlePrimaryIcon:CFBundleIconName",
    ));
    steps.extend(privacy_steps(&bundle, &executable));
    steps.push(step(CODESIGN, &["--force", "--sign", "-", &bundle]));
    steps.push(verify_step(&bundle));
    steps.push(step(OTOOL, &["-l", &executable]).out(&build_version(7, "16.0")));
    steps.push(step(
        "/usr/bin/ditto",
        &[
            "-c",
            "-k",
            "--keepParent",
            "--norsrc",
            "--noextattr",
            &bundle,
            &format!("{out}/hello.zip"),
        ],
    ));
    steps
}

pub(super) fn mac_steps(release: bool) -> Vec<Step> {
    let profile = if release { "release" } else { "debug" };
    let out = app("target/apple/mac");
    let bundle = format!("{out}/hello.app");
    let executable = format!("{bundle}/Contents/MacOS/hello");
    let plist = format!("{bundle}/Contents/Info.plist");
    let sdk = "/Xcode/MacOSX.sdk";
    let archive = archive("aarch64-apple-darwin", profile);
    let frameworks = [
        "-framework",
        "Metal",
        "-framework",
        "QuartzCore",
        "-framework",
        "AppKit",
        "-framework",
        "Foundation",
        "-framework",
        "CoreText",
        "-framework",
        "ImageIO",
        "-framework",
        "CoreGraphics",
    ];
    let mut steps = vec![
        plist_step("macOS"),
        rustup_step(&["aarch64-apple-darwin"]),
        step(XCRUN, &["--sdk", "macosx", "--show-sdk-path"]).out(&format!("{sdk}\n")),
        cargo_step("aarch64-apple-darwin", profile),
        step(NM, &["-gU", &archive]).out(NM_DEFINED),
        swiftc_step(
            "arm64-apple-macos14.0",
            sdk,
            &mac_files(),
            &archive,
            &frameworks,
            &executable,
            release,
        ),
    ];
    steps.extend(identity_steps(&plist));
    let resources = format!("{bundle}/Contents/Resources");
    let platform = ["--platform", "macosx", "--target-device", "mac"];
    steps.extend(icon_steps(
        &out,
        &resources,
        &plist,
        &platform,
        "14.0",
        "CFBundleIconName",
    ));
    steps.push(step(CODESIGN, &["--force", "--sign", "-", &bundle]));
    steps.push(verify_step(&bundle));
    steps.push(step(OTOOL, &["-l", &executable]).out(&build_version(1, "14.0")));
    steps
}

/// Must appear in no output.
pub(super) const TEAM: &str = "TEAMMARK42";
pub(super) const DEVICE: &str = "DEVICEMARK-0001";
pub(super) const PERSON: &str = "Jane Doe";
pub(super) const PROFILE_FILE: &str = "/work/hello/dev.mobileprovision";
pub(super) const DECODED_FILE: &str = "/work/hello/target/apple/ios/.profile.plist";
pub(super) const ENTITLEMENTS_FILE: &str = "/work/hello/target/apple/ios/.entitlements.plist";
const SECURITY: &str = "/usr/bin/security";

pub(super) fn decoded_profile() -> String {
    format!(
        "<plist><dict><key>TeamName</key><string>{PERSON}</string>\
         <key>ProvisionedDevices</key><array><string>{DEVICE}</string></array></dict></plist>"
    )
}

pub(super) fn entitlements_xml(identifier: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?>\n<plist version=\"1.0\">\n<dict>\n\t<key>application-identifier</key>\n\
         \t<string>{identifier}</string>\n\t<key>keychain-access-groups</key>\n\t<array>\n\
         \t\t<string>{identifier}</string>\n\t</array>\n\t<key>com.apple.developer.team-identifier</key>\n\
         \t<string>{TEAM}</string>\n\t<key>get-task-allow</key>\n\t<true/>\n</dict>\n</plist>\n"
    )
}

pub(super) fn profile_calls(identifier: &str) -> Vec<Step> {
    vec![
        step(SECURITY, &["cms", "-D", "-i", PROFILE_FILE])
            .out(&decoded_profile())
            .noisy_err(TEAM),
        step(
            PLUTIL,
            &["-extract", "Entitlements", "xml1", "-o", "-", DECODED_FILE],
        )
        .out(&entitlements_xml(identifier)),
        step(
            PLUTIL,
            &[
                "-extract",
                "Entitlements.application-identifier",
                "raw",
                "-o",
                "-",
                DECODED_FILE,
            ],
        )
        .out(&format!("{identifier}\n")),
    ]
}

/// One call for each team, and one for the index after the last, which fails. With
/// `MAX_PROFILE_TEAMS` teams the last call is not made.
pub(super) fn team_calls(teams: &[&str]) -> Vec<Step> {
    let mut calls: Vec<Step> = teams
        .iter()
        .enumerate()
        .map(|(index, team)| {
            step(
                PLUTIL,
                &[
                    "-extract",
                    &format!("TeamIdentifier.{index}"),
                    "raw",
                    "-o",
                    "-",
                    DECODED_FILE,
                ],
            )
            .out(&format!("{team}\n"))
        })
        .collect();
    if teams.len() < MAX_PROFILE_TEAMS {
        calls.push(
            step(
                PLUTIL,
                &[
                    "-extract",
                    &format!("TeamIdentifier.{}", teams.len()),
                    "raw",
                    "-o",
                    "-",
                    DECODED_FILE,
                ],
            )
            .fails(),
        );
    }
    calls
}

/// The profile is read twice: before the build and at signing.
pub(super) fn ios_profile_steps(identifier: &str, name: &str) -> Vec<Step> {
    ios_profile_steps_of_team(identifier, name, None)
}

/// As [`ios_profile_steps`] with `apple.team` set. Only the first read checks the teams.
pub(super) fn ios_profile_steps_of_team(
    identifier: &str,
    name: &str,
    teams: Option<&[&str]>,
) -> Vec<Step> {
    let base = ios_steps(false);
    let bundle = app("target/apple/ios/Payload/hello.app");
    let mut steps = Vec::new();
    for each in base {
        let is_sign =
            each.program.ends_with("codesign") && each.args.first().is_some_and(|a| a == "--force");
        if is_sign {
            steps.extend(profile_calls(identifier));
            steps.push(
                step(
                    CODESIGN,
                    &[
                        "--force",
                        "--sign",
                        name,
                        "--entitlements",
                        ENTITLEMENTS_FILE,
                        &bundle,
                    ],
                )
                .noisy(name),
            );
        } else {
            steps.push(each.clone());
        }
        if each.program.ends_with("rustup") {
            steps.extend(profile_calls(identifier));
            if let Some(teams) = teams {
                steps.extend(team_calls(teams));
            }
        }
    }
    steps
}
