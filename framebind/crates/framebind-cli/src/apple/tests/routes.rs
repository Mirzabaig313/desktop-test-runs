use super::steps::{Step, cargo_report, find, ios_steps, mac_steps, simulator_steps, with_answer};
use super::{APP, Mac, options, path, run_steps};
use crate::arguments::{Platform, Profile};
use crate::exit::Outcome;
use crate::system::System;
use crate::system::fake::in_unix_form;

fn lines(steps: &[Step]) -> Vec<String> {
    steps.iter().map(Step::line).collect()
}

#[test]
fn the_ios_route_runs_the_scripts_calls() {
    let steps = ios_steps(false);
    let (mac, outcome, console) = run_steps(Platform::Ios, &steps);
    assert_eq!(outcome, Ok(()), "{}", console.out());
    assert_eq!(mac.ran(), lines(&steps));
    assert_eq!(
        console.out(),
        "ok sdk\nok cargo\nok nm\nok swiftc\nok icon\nok plist\nok privacy\nok codesign\n\
         ok otool\nok zip\nIPA: /work/hello/target/apple/ios/hello.ipa\n"
    );
}

#[test]
fn the_simulator_route_runs_the_scripts_calls() {
    let steps = simulator_steps(false);
    let (mac, outcome, console) = run_steps(Platform::IosSim, &steps);
    assert_eq!(outcome, Ok(()), "{}", console.out());
    assert_eq!(mac.ran(), lines(&steps));
    assert_eq!(
        console.out(),
        "ok sdk\nok cargo\nok nm\nok swiftc\nok icon\nok plist\nok privacy\n\
         ok codesign\nok otool\nok zip\nZIP: /work/hello/target/apple/ios-sim/hello.zip\n"
    );
}

#[test]
fn the_mac_route_runs_the_scripts_calls() {
    let steps = mac_steps(false);
    let (mac, outcome, console) = run_steps(Platform::Mac, &steps);
    assert_eq!(outcome, Ok(()), "{}", console.out());
    assert_eq!(mac.ran(), lines(&steps));
    assert_eq!(
        console.out(),
        "ok sdk\nok cargo\nok nm\nok swiftc\nok icon\nok plist\nok codesign\nok otool\n\
         APP: /work/hello/target/apple/mac/hello.app\n"
    );
}

#[test]
fn a_release_build_adds_release_and_the_optimiser() {
    for (platform, steps) in [
        (Platform::Ios, ios_steps(true)),
        (Platform::IosSim, simulator_steps(true)),
        (Platform::Mac, mac_steps(true)),
    ] {
        let mut mac = Mac::new();
        mac.install(&steps);
        let mut release = options(platform);
        release.profile = Profile::Release;
        let (outcome, console) = mac.build(&release, false);
        assert_eq!(outcome, Ok(()), "{platform:?}");
        assert_eq!(mac.ran(), lines(&steps), "{platform:?}");
        assert!(console.out().contains("\nok paths\nok codesign\n"));
        let ran = mac.ran().join("\n");
        assert!(ran.contains(" --release --message-format"), "{platform:?}");
        assert!(
            ran.contains(" ConciseMagicFile -O -file-prefix-map /work/hello=/src "),
            "{platform:?}"
        );
    }
}

fn release_holding(platform: Platform, steps: &[Step], text: &str) -> (Mac, Option<String>) {
    let mut swiftc = find(steps, "xcrun", &["swiftc"]).clone();
    let program = swiftc.args.last().expect("the output").clone();
    swiftc.effect = Some((program.into(), text.as_bytes().to_vec()));
    let mut mac = Mac::new();
    mac.fake.variable("CARGO_HOME", "/opt/cargo");
    mac.install(&with_answer(steps, swiftc));
    let mut release = options(platform);
    release.profile = Profile::Release;
    let failure = mac.build(&release, false).0.err();
    (mac, failure.map(|failure| failure.to_string()))
}

#[test]
fn a_release_that_names_the_builder_is_not_signed() {
    for (platform, steps, file) in [
        (Platform::Ios, ios_steps(true), "hello"),
        (Platform::IosSim, simulator_steps(true), "hello"),
        (Platform::Mac, mac_steps(true), "Contents/MacOS/hello"),
    ] {
        for path in [
            "/home/dev/notes.swift",
            "/opt/cargo/registry/src/x.rs",
            "/work/hello/apple/App/iOS/AppDelegate.swift",
        ] {
            let (mac, failure) = release_holding(platform, &steps, &format!("\0{path}\0"));
            let failure = failure.expect("the path is found").replace('\\', "/");
            assert!(
                failure.starts_with(&format!(
                    "{file} in the release holds a path of this machine"
                )),
                "{failure}"
            );
            assert!(!failure.contains(path), "{failure}");
            assert!(mac.ran().iter().all(|line| !line.contains("codesign")));
        }
        let (_, failure) = release_holding(platform, &steps, "App/HostView.swift /src/apple/x");
        assert_eq!(failure, None, "{platform:?}");
    }
}

#[test]
fn a_debug_build_is_not_searched() {
    let steps = mac_steps(false);
    let mut swiftc = find(&steps, "xcrun", &["swiftc"]).clone();
    let program = swiftc.args.last().expect("the output").clone();
    swiftc.effect = Some((program.into(), b"/home/dev/x".to_vec()));
    let (_, outcome, console) = run_steps(Platform::Mac, &with_answer(&steps, swiftc));
    assert_eq!(outcome, Ok(()));
    assert!(!console.out().contains("ok paths"));
}

#[test]
fn cargo_and_swiftc_get_the_deployment_variables() {
    let cases = [
        (
            Platform::Ios,
            ios_steps(false),
            "IPHONEOS_DEPLOYMENT_TARGET",
            "16.0",
            true,
            "CARGO_TARGET_AARCH64_APPLE_IOS_RUSTFLAGS",
        ),
        (
            Platform::Mac,
            mac_steps(false),
            "MACOSX_DEPLOYMENT_TARGET",
            "14.0",
            false,
            "CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS",
        ),
    ];
    for (platform, steps, variable, version, sdkroot, target_flags) in cases {
        let mut mac = Mac::new();
        mac.install(&steps);
        assert_eq!(mac.build(&options(platform), false).0, Ok(()));
        let cargo = mac
            .fake
            .invocations()
            .into_iter()
            .find(|each| each.program().ends_with("cargo"))
            .expect("cargo ran");
        let set: Vec<_> = cargo
            .variables_set()
            .iter()
            .map(|(name, value)| (name.as_str(), value.to_string_lossy().into_owned()))
            .collect();
        assert!(set.contains(&(variable, version.to_owned())), "{set:?}");
        assert_eq!(
            cargo.variables_removed(),
            [
                "RUSTFLAGS",
                "CARGO_ENCODED_RUSTFLAGS",
                "CARGO_BUILD_RUSTFLAGS",
                target_flags
            ],
            "flags in the developer's shell do not reach the build"
        );
        assert_eq!(cargo.folder(), std::path::Path::new(APP));
        let swiftc = mac
            .fake
            .invocations()
            .into_iter()
            .find(|each| {
                each.arguments()
                    .first()
                    .is_some_and(|first| first == "swiftc")
            })
            .expect("swiftc ran");
        let has_sdkroot = swiftc
            .variables_set()
            .iter()
            .any(|(name, _)| name == "SDKROOT");
        assert_eq!(has_sdkroot, sdkroot, "{platform:?}");
    }
}

#[test]
fn every_route_clears_only_its_own_folder() {
    for (platform, steps, folder, other) in [
        (Platform::Ios, ios_steps(false), "ios", "mac"),
        (Platform::Mac, mac_steps(false), "mac", "ios"),
        (Platform::IosSim, simulator_steps(false), "ios-sim", "ios"),
    ] {
        let mut mac = Mac::new();
        mac.install(&steps);
        let stale = format!("{APP}/target/apple/{folder}/stale.txt");
        let neighbour = format!("{APP}/target/apple/{other}/kept.txt");
        mac.fake
            .file(std::path::Path::new(&stale), b"old")
            .file(std::path::Path::new(&neighbour), b"new");
        assert_eq!(
            mac.build(&options(platform), false).0,
            Ok(()),
            "{platform:?}"
        );
        assert!(
            !mac.fake.exists(std::path::Path::new(&stale)),
            "{platform:?}"
        );
        assert!(
            mac.fake.exists(std::path::Path::new(&neighbour)),
            "{platform:?}"
        );
    }
}

#[test]
fn a_stale_icon_does_not_pass() {
    let steps = ios_steps(false);
    let without_effect: Vec<Step> = steps
        .iter()
        .map(|each| {
            let is_actool = each.args.first().is_some_and(|first| first == "actool");
            Step {
                effect: if is_actool { None } else { each.effect.clone() },
                ..each.clone()
            }
        })
        .collect();
    let mut mac = Mac::new();
    mac.install(&without_effect);
    mac.fake.file(
        std::path::Path::new("/work/hello/target/apple/ios/Payload/hello.app/Assets.car"),
        b"old",
    );
    let (outcome, _) = mac.build(&options(Platform::Ios), false);
    assert!(mac.fake.is_file(std::path::Path::new(
        "/work/hello/target/apple/ios/actool.log"
    )));
    let failure = outcome.expect_err("actool left no Assets.car");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert_eq!(
        failure.to_string(),
        "actool wrote no Assets.car; its output is in target/apple/ios/actool.log"
    );
}

#[test]
fn the_bundle_gets_the_names_the_settings_give() {
    let steps = ios_steps(false);
    let (mac, outcome, _) = run_steps(Platform::Ios, &steps);
    assert_eq!(outcome, Ok(()));
    let ran = mac.ran().join("\n");
    for expected in [
        "-replace CFBundleIdentifier -string com.example.hello-app /work",
        "-replace CFBundleDisplayName -string Hello /work",
        "-replace CFBundleName -string Hello /work",
    ] {
        assert!(ran.contains(expected), "{expected}");
    }
    let copied = mac
        .fake
        .read(std::path::Path::new(
            "/work/hello/target/apple/ios/Payload/hello.app/Info.plist",
        ))
        .expect("the plist is copied");
    assert_eq!(copied, b"// app\n");
}

#[test]
fn the_manifest_goes_to_an_iphone_only() {
    let (ios, outcome, _) = run_steps(Platform::Ios, &ios_steps(false));
    assert_eq!(outcome, Ok(()));
    let manifest = std::path::Path::new(
        "/work/hello/target/apple/ios/Payload/hello.app/PrivacyInfo.xcprivacy",
    );
    assert!(ios.fake.is_file(manifest));
    let (macos, outcome, _) = run_steps(Platform::Mac, &mac_steps(false));
    assert_eq!(outcome, Ok(()));
    let leaked = macos
        .fake
        .file_paths()
        .iter()
        .any(|file| file.to_string_lossy().contains("PrivacyInfo"));
    assert!(!leaked || macos.ran().iter().all(|line| !line.contains("xcprivacy")));
    assert!(macos.ran().iter().all(|line| !line.contains("strings")));
}

/// `program` fails: checks the message, the log and that nothing runs after it.
fn stops_at(platform: Platform, steps: Vec<Step>, program: &str, first: &[&str], sentence: &str) {
    let broken = find(&steps, program, first).clone().fails();
    let changed = with_answer(&steps, broken.clone());
    let mut mac = Mac::new();
    mac.install(&changed);
    let (outcome, _) = mac.build(&options(platform), false);
    let failure = outcome.expect_err("the step fails");
    assert_eq!(
        failure.outcome(),
        Outcome::StepFailed,
        "{program} {first:?}"
    );
    assert_eq!(failure.to_string(), sentence, "{program} {first:?}");
    let position = changed
        .iter()
        .position(|each| each.line() == broken.line())
        .expect("listed");
    assert_eq!(
        mac.ran().len(),
        position + 1,
        "{program} {first:?}: later calls ran"
    );
}

#[test]
fn a_failing_tool_stops_the_ios_route() {
    let steps = ios_steps(false);
    stops_at(
        Platform::Ios,
        steps.clone(),
        "xcrun",
        &["--sdk"],
        "xcrun failed; its output is in target/apple/ios/xcrun.log",
    );
    stops_at(
        Platform::Ios,
        steps.clone(),
        "xcrun",
        &["swiftc"],
        "swiftc failed; its output is in target/apple/ios/swiftc.log",
    );
    stops_at(
        Platform::Ios,
        steps.clone(),
        "xcrun",
        &["actool"],
        "actool failed; its output is in target/apple/ios/actool.log",
    );
    stops_at(
        Platform::Ios,
        steps.clone(),
        "codesign",
        &["--force"],
        "codesign failed; its output is in target/apple/ios/codesign.log",
    );
    stops_at(
        Platform::Ios,
        steps,
        "zip",
        &["-qr"],
        "zip failed; its output is in target/apple/ios/zip.log",
    );
}

#[test]
fn a_failed_tools_text_goes_to_its_log() {
    let steps = ios_steps(false);
    let broken = find(&steps, "xcrun", &["swiftc"]).clone().fails();
    let mut mac = Mac::new();
    mac.install(&with_answer(&steps, broken));
    let (outcome, console) = mac.build(&options(Platform::Ios), false);
    assert!(outcome.is_err());
    assert!(!console.out().contains("its error text"));
    assert!(!console.err().contains("its error text"));
    let log = mac
        .fake
        .read(std::path::Path::new(
            "/work/hello/target/apple/ios/swiftc.log",
        ))
        .expect("the log is kept");
    assert_eq!(String::from_utf8_lossy(&log), "its error text\n");
}

#[test]
fn cargo_failing_says_its_error_is_above() {
    let steps = ios_steps(false);
    let broken = find(&steps, "cargo", &["build"]).clone().fails();
    let mut mac = Mac::new();
    mac.install(&with_answer(&steps, broken));
    let failure = mac
        .build(&options(Platform::Ios), false)
        .0
        .expect_err("cargo fails");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert!(failure.to_string().starts_with(
        "cargo build of the Apple crate for aarch64-apple-ios failed; its error is above"
    ));
}

#[test]
fn cargo_reporting_no_library_is_refused() {
    let steps = ios_steps(false);
    let silent = find(&steps, "cargo", &["build"])
        .clone()
        .out("{\"reason\":\"build-finished\",\"success\":true}\n");
    let mut mac = Mac::new();
    mac.install(&with_answer(&steps, silent));
    let failure = mac
        .build(&options(Platform::Ios), false)
        .0
        .expect_err("no library");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert!(
        failure
            .to_string()
            .starts_with("cargo made no static library")
    );
}

#[test]
fn an_unwritten_archive_is_refused() {
    let steps = ios_steps(false);
    let elsewhere = find(&steps, "cargo", &["build"])
        .clone()
        .out(&cargo_report("/work/hello/target/nowhere/libhello_apple.a"));
    let mut mac = Mac::new();
    mac.install(&with_answer(&steps, elsewhere));
    let failure = mac
        .build(&options(Platform::Ios), false)
        .0
        .expect_err("no such file");
    assert!(
        failure
            .to_string()
            .starts_with("cargo made no static library")
    );
}

#[test]
fn a_missing_defined_function_fails_the_nm_check() {
    let steps = ios_steps(false);
    let partial = find(&steps, "nm", &["-gU"])
        .clone()
        .out("0000 T _framebind_host_abi_version\n");
    let mut mac = Mac::new();
    mac.install(&with_answer(&steps, partial));
    let failure = mac
        .build(&options(Platform::Ios), false)
        .0
        .expect_err("one is missing");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert_eq!(
        failure.to_string(),
        "nm: framebind_host_resize is not defined in the archive"
    );
}

#[test]
fn a_wrong_build_version_fails_otool() {
    for (text, sentence) in [
        (
            super::steps::build_version(6, "16.0"),
            "otool: platform is '6', expected 2",
        ),
        (
            super::steps::build_version(2, "15.0"),
            "otool: the minimum version is '15.0', expected 16.0",
        ),
        (
            "no build version here\n".to_owned(),
            "otool: platform is missing, expected 2",
        ),
    ] {
        let steps = ios_steps(false);
        let wrong = find(&steps, "otool", &["-l"]).clone().out(&text);
        let mut mac = Mac::new();
        mac.install(&with_answer(&steps, wrong));
        let failure = mac
            .build(&options(Platform::Ios), false)
            .0
            .expect_err("wrong build version");
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        assert_eq!(failure.to_string(), sentence);
    }
}

#[test]
fn verbose_prints_every_call_on_standard_error() {
    let steps = mac_steps(false);
    let mut mac = Mac::new();
    mac.install(&steps);
    let (outcome, console) = mac.build(&options(Platform::Mac), true);
    assert_eq!(outcome, Ok(()));
    // The console text cannot tell an escaped quote from a Windows separator, so both sides are
    // converted.
    let expected = in_unix_form(&lines(&steps).join("\n"));
    assert_eq!(console.err(), expected + "\n");
}

#[test]
fn a_bundle_with_no_icon_name_fails() {
    let steps = ios_steps(false);
    let print = find(
        &steps,
        "PlistBuddy",
        &[
            "-c",
            "Print :CFBundleIcons:CFBundlePrimaryIcon:CFBundleIconName",
        ],
    )
    .clone()
    .fails();
    let mut mac = Mac::new();
    mac.install(&with_answer(&steps, print));
    let failure = mac
        .build(&options(Platform::Ios), false)
        .0
        .expect_err("no icon name");
    assert!(mac.fake.is_file(std::path::Path::new(
        "/work/hello/target/apple/ios/actool.log"
    )));
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert_eq!(
        failure.to_string(),
        "the bundle's Info.plist has no CFBundleIconName after actool; its output is in \
         target/apple/ios/actool.log"
    );
}

#[test]
fn an_sdk_path_that_is_empty_fails() {
    let steps = mac_steps(false);
    let blank = find(&steps, "xcrun", &["--sdk"]).clone().out("\n");
    let mut mac = Mac::new();
    mac.install(&with_answer(&steps, blank));
    let failure = mac
        .build(&options(Platform::Mac), false)
        .0
        .expect_err("no SDK path");
    assert!(mac.fake.is_file(std::path::Path::new(
        "/work/hello/target/apple/mac/xcrun.log"
    )));
    assert_eq!(
        failure.to_string(),
        "xcrun failed; its output is in target/apple/mac/xcrun.log"
    );
}

#[test]
fn a_good_build_keeps_no_log() {
    for (platform, steps) in [
        (Platform::Ios, ios_steps(false)),
        (Platform::IosSim, simulator_steps(false)),
        (Platform::Mac, mac_steps(false)),
    ] {
        let (mac, outcome, _) = run_steps(platform, &steps);
        assert_eq!(outcome, Ok(()));
        let logs: Vec<_> = mac
            .fake
            .file_paths()
            .into_iter()
            .filter(|file| file.extension().is_some_and(|ext| ext == "log"))
            .collect();
        assert!(logs.is_empty(), "{platform:?}: {logs:?}");
    }
}

#[test]
fn the_simulator_builds_one_arm64_slice() {
    let steps = simulator_steps(false);
    let (mac, outcome, _) = run_steps(Platform::IosSim, &steps);
    assert_eq!(outcome, Ok(()));
    let ran = mac.ran().join("\n");
    assert!(!ran.contains("x86_64") && !ran.contains("lipo"), "{ran}");
    assert!(ran.contains("-target arm64-apple-ios16.0-simulator"));
    assert!(!mac.fake.exists(std::path::Path::new(
        "/work/hello/target/apple/ios-sim/slices"
    )));
}

#[test]
fn a_missing_rust_target_is_refused_with_the_fix_before_cargo() {
    for (platform, steps, target) in [
        (Platform::Ios, ios_steps(false), "aarch64-apple-ios"),
        (
            Platform::IosSim,
            simulator_steps(false),
            "aarch64-apple-ios-sim",
        ),
        (Platform::Mac, mac_steps(false), "aarch64-apple-darwin"),
    ] {
        let listed = find(&steps, "rustup", &["target"])
            .clone()
            .out("aarch64-linux-android\n");
        let mut mac = Mac::new();
        mac.install(&with_answer(&steps, listed));
        let stale = std::path::Path::new("/work/hello/target/apple/stale");
        mac.fake.file(stale, b"old");
        let (outcome, console) = mac.build(&options(platform), false);
        let failure = outcome.expect_err("the target is not installed");
        assert_eq!(failure.outcome(), Outcome::Setup, "{platform:?}");
        assert_eq!(
            failure.to_string(),
            format!(
                "the Rust target {target} is not installed for 1.101.0; run framebind doctor --fix to install it"
            )
        );
        assert_eq!(console.out(), "");
        assert!(
            mac.ran().iter().all(|line| !line.contains("cargo build")),
            "{platform:?}"
        );
        assert!(mac.fake.exists(stale), "the folder was cleared");
    }
}

#[test]
fn without_rustup_or_its_list_cargo_gives_the_error() {
    let steps = mac_steps(false);
    let mut mac = Mac::new();
    mac.fake.remove(std::path::Path::new("/cargo/bin/rustup"));
    let without: Vec<Step> = steps
        .iter()
        .filter(|each| !each.program.ends_with("rustup"))
        .cloned()
        .collect();
    mac.install(&without);
    assert_eq!(mac.build(&options(Platform::Mac), false).0, Ok(()));
    let failing = find(&steps, "rustup", &["target"]).clone().fails();
    let mut mac = Mac::new();
    mac.install(&with_answer(&steps, failing));
    assert_eq!(mac.build(&options(Platform::Mac), false).0, Ok(()));
}

#[test]
fn a_bad_signature_check_fails_each_route() {
    for (platform, steps, folder) in [
        (Platform::Ios, ios_steps(false), "ios"),
        (Platform::IosSim, simulator_steps(false), "ios-sim"),
        (Platform::Mac, mac_steps(false), "mac"),
    ] {
        stops_at(
            platform,
            steps,
            "codesign",
            &["--verify"],
            &format!("codesign failed; its output is in target/apple/{folder}/codesign-verify.log"),
        );
    }
}

#[test]
fn an_sdk_path_that_is_no_folder_fails() {
    for printed in [
        "/Xcode/missing.sdk\n",
        "relative.sdk\n",
        "/Xcode/a-file.sdk\n",
    ] {
        let steps = mac_steps(false);
        let wrong = find(&steps, "xcrun", &["--sdk"]).clone().out(printed);
        let mut mac = Mac::new();
        mac.fake
            .file(std::path::Path::new("/Xcode/a-file.sdk"), b"x");
        mac.install(&with_answer(&steps, wrong));
        let failure = mac
            .build(&options(Platform::Mac), false)
            .0
            .expect_err("not a folder");
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        assert_eq!(
            failure.to_string(),
            "xcrun failed; its output is in target/apple/mac/xcrun.log"
        );
        assert!(mac.fake.is_file(std::path::Path::new(
            "/work/hello/target/apple/mac/xcrun.log"
        )));
    }
}

#[test]
fn the_assets_are_in_the_bundle_before_it_is_signed() {
    for (platform, steps, resources, before) in [
        (
            Platform::Ios,
            ios_steps(true),
            "ios/Payload/hello.app",
            "ok privacy",
        ),
        (
            Platform::IosSim,
            simulator_steps(true),
            "ios-sim/hello.app",
            "ok privacy",
        ),
        (
            Platform::Mac,
            mac_steps(true),
            "mac/hello.app/Contents/Resources",
            "ok plist",
        ),
    ] {
        let mut mac = Mac::new();
        mac.install(&steps);
        let source = path(APP).join("assets/images/beach.jpg");
        let shipped = path(APP)
            .join("target/apple")
            .join(resources)
            .join("assets/images/beach.jpg");
        mac.fake.file(&source, b"a beach").watch(&shipped);
        let mut release = options(platform);
        release.profile = Profile::Release;
        let (outcome, console) = mac.build(&release, false);
        assert_eq!(outcome, Ok(()), "{platform:?}");
        let order = format!("\n{before}\nok assets\nok paths\nok codesign\n");
        assert!(console.out().contains(&order), "{}", console.out());
        assert_eq!(mac.fake.read(&shipped).expect("copied"), b"a beach");
        let sign = find(&steps, "codesign", &["--force"]).line();
        let at = mac.ran().iter().position(|line| *line == sign);
        let held = &mac.fake.watched_at_runs()[at.expect("codesign ran")];
        assert!(held[0].is_some(), "{platform:?}");

        mac.fake.remove(&path(APP).join("assets"));
        let (outcome, console) = mac.build(&release, false);
        assert_eq!(outcome, Ok(()), "{platform:?}");
        assert!(!console.out().contains("ok assets"));
        assert!(!mac.fake.exists(&shipped), "left from the last build");
    }
}

#[test]
fn a_refused_asset_stops_before_any_tool() {
    let mut mac = Mac::new();
    let beach = path(APP).join("assets/beach.jpg");
    mac.fake
        .file(&beach, b"")
        .link(&beach, &path("/home/dev/beach.jpg"));
    let failure = mac.build(&options(Platform::Mac), false).0;
    let failure = failure.expect_err("a link");
    assert!(failure.to_string().starts_with("assets/beach.jpg is a"));
    assert!(mac.ran().is_empty());
}
