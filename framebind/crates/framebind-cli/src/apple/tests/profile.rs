//! An iPhone build with an identity and a provisioning profile: `security cms -D` decodes the
//! profile, `plutil` reads its entitlements, `codesign --entitlements` gets them in a private file
//! that is gone after signing, whatever happens, and nothing the profile holds is printed.

use std::path::Path;

use super::steps::{
    DECODED_FILE, DEVICE, ENTITLEMENTS_FILE, PERSON, PROFILE_FILE, Step, TEAM, entitlements_xml,
    find, ios_profile_steps, ios_steps, with_answer,
};
use super::{Mac, options, path};
use crate::arguments::{BuildOptions, Platform};
use crate::exit::Outcome;
use crate::system::System;

const NAME: &str = "ZZ Marker: Jane Doe (TEAMMARK42)";
const APP_ID: &str = "TEAMMARK42.com.example.hello-app";

fn given() -> BuildOptions {
    let mut given = options(Platform::Ios);
    given.sign = Some(NAME.to_owned());
    given.provisioning_profile = Some(path(PROFILE_FILE));
    given
}

fn machine(steps: &[Step]) -> Mac {
    let mut mac = Mac::new();
    mac.fake.file(Path::new(PROFILE_FILE), b"PROFILE-BYTES");
    mac.fake.watch(Path::new(ENTITLEMENTS_FILE));
    mac.fake.watch(Path::new(DECODED_FILE));
    mac.install(steps);
    mac
}

/// Everything the build printed or left, as one text.
fn everything(mac: &Mac, out: &str, err: &str) -> String {
    let mut text = format!("{out}\n{err}\n");
    for file in mac.fake.file_paths() {
        if let Ok(bytes) = mac.fake.read(&file) {
            text.push_str(&String::from_utf8_lossy(&bytes));
        }
        text.push_str(&file.to_string_lossy());
    }
    text
}

fn leaves_no_temporary_file(mac: &Mac) {
    let left: Vec<_> = mac
        .fake
        .file_paths()
        .into_iter()
        .filter(|file| {
            file.file_name()
                .is_some_and(|name| name == ".profile.plist" || name == ".entitlements.plist")
        })
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

fn assert_no_marker(text: &str) {
    for marker in [TEAM, DEVICE, PERSON, "Jane"] {
        assert!(!text.contains(marker), "{marker} leaked");
    }
}

#[test]
fn an_identity_and_a_profile_sign_with_the_entitlements() {
    let steps = ios_profile_steps(APP_ID, NAME);
    let mac = machine(&steps);
    let (outcome, console) = mac.build(&given(), true);
    assert_eq!(outcome, Ok(()), "{}", console.err());
    assert_eq!(
        mac.ran()
            .iter()
            .map(|line| line.replace(NAME, "<identity>"))
            .collect::<Vec<_>>(),
        steps
            .iter()
            .map(|each| each.line().replace(NAME, "<identity>"))
            .collect::<Vec<_>>()
    );
    // The entitlements file a call was given, read as that call started: its bytes, and private.
    let calls = mac.fake.invocations();
    let signing = calls
        .iter()
        .position(|each| {
            each.arguments()
                .iter()
                .any(|argument| argument == "--entitlements")
        })
        .expect("codesign got --entitlements");
    let (bytes, private) = mac.fake.watched_at_runs()[signing][0]
        .clone()
        .expect("the file is there");
    assert_eq!(String::from_utf8_lossy(&bytes), entitlements_xml(APP_ID));
    assert!(private, "the entitlements file is not private");
    let sign_arguments: Vec<_> = calls[signing]
        .arguments()
        .iter()
        .map(|each| each.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        sign_arguments[..4],
        ["--force", "--sign", NAME, "--entitlements"]
    );
    leaves_no_temporary_file(&mac);
    let shown = console.err();
    assert!(
        shown.contains("codesign --force --sign <identity> --entitlements /work"),
        "{shown}"
    );
    assert_no_marker(&everything(&mac, &console.out(), &shown));
    assert!(!everything(&mac, &console.out(), &shown).contains(NAME));
}

#[test]
fn the_decoded_profile_is_private_and_gone_before_the_build_goes_on() {
    let steps = ios_profile_steps(APP_ID, NAME);
    let mac = machine(&steps);
    assert_eq!(mac.build(&given(), false).0, Ok(()));
    let runs = mac.fake.watched_at_runs();
    let calls = mac.fake.invocations();
    let reading = calls
        .iter()
        .position(|each| {
            each.arguments()
                .iter()
                .any(|argument| argument == "Entitlements")
        })
        .expect("plutil read the entitlements");
    let (_, private) = runs[reading][1]
        .clone()
        .expect("the decoded profile was there");
    assert!(private);
    let sdk = calls
        .iter()
        .position(|each| {
            each.arguments()
                .iter()
                .any(|argument| argument == "--show-sdk-path")
        })
        .expect("the SDK was asked");
    assert!(
        runs[sdk][1].is_none(),
        "the decoded profile stayed through the build"
    );
    assert!(runs[sdk][0].is_none());
    // At signing the entitlements are there and the decoded profile is gone: it was removed as
    // soon as its entitlements and identifier were read, not left until the build ended.
    let signing = calls
        .iter()
        .position(|each| {
            each.arguments()
                .iter()
                .any(|argument| argument == "--entitlements")
        })
        .expect("codesign got --entitlements");
    assert!(runs[signing][0].is_some() && runs[signing][1].is_none());
}

#[test]
fn the_profile_is_read_once_and_the_only_security_call_decodes_it() {
    let mac = machine(&ios_profile_steps(APP_ID, NAME));
    assert_eq!(mac.build(&given(), false).0, Ok(()));
    let reads = mac
        .fake
        .reads()
        .into_iter()
        .filter(|file| file == Path::new(PROFILE_FILE))
        .count();
    assert_eq!(reads, 1);
    let embedded = mac
        .fake
        .read(Path::new(
            "/work/hello/target/apple/ios/Payload/hello.app/embedded.mobileprovision",
        ))
        .expect("copied");
    assert_eq!(embedded, b"PROFILE-BYTES");
    for call in mac.fake.invocations() {
        if call.program().ends_with("security") {
            let words: Vec<_> = call
                .arguments()
                .iter()
                .map(|each| each.to_string_lossy().into_owned())
                .collect();
            assert_eq!(words, ["cms", "-D", "-i", PROFILE_FILE]);
        }
    }
}

#[test]
fn another_app_id_is_refused_with_the_fix_and_no_value() {
    let steps = ios_profile_steps("TEAMMARK42.com.other.app", NAME);
    let mac = machine(&steps);
    let (outcome, console) = mac.build(&given(), true);
    let failure = outcome.expect_err("another app id");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.to_string(),
        "the provisioning profile is for another app id than apple.id in \
         framebind-apple.properties; make a profile for that id or change apple.id"
    );
    assert!(mac.ran().iter().all(|line| !line.contains("cargo build")));
    leaves_no_temporary_file(&mac);
    assert_no_marker(&format!("{failure} {} {}", console.out(), console.err()));
}

#[test]
fn a_wildcard_profile_gets_the_bundle_id_in_its_place() {
    for identifier in ["TEAMMARK42.*", "TEAMMARK42.com.example.*"] {
        let steps = ios_profile_steps(identifier, NAME);
        let mac = machine(&steps);
        assert_eq!(mac.build(&given(), false).0, Ok(()), "{identifier}");
        let calls = mac.fake.invocations();
        let signing = calls
            .iter()
            .position(|each| {
                each.arguments()
                    .iter()
                    .any(|argument| argument == "--entitlements")
            })
            .expect("codesign got --entitlements");
        let (bytes, _) = mac.fake.watched_at_runs()[signing][0]
            .clone()
            .expect("the file");
        assert_eq!(
            String::from_utf8_lossy(&bytes),
            entitlements_xml(APP_ID),
            "{identifier}"
        );
    }
}

#[test]
fn a_wildcard_for_another_prefix_is_refused() {
    let steps = ios_profile_steps("TEAMMARK42.org.other.*", NAME);
    let mac = machine(&steps);
    let failure = mac.build(&given(), false).0.expect_err("another prefix");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert!(
        failure
            .to_string()
            .starts_with("the provisioning profile is for another app id")
    );
}

/// A failing call: the exit code and sentence, no temporary file left, no marker anywhere.
fn fails_at(program: &str, first: &[&str], nth: usize, outcome_wanted: Outcome) -> String {
    let steps = ios_profile_steps(APP_ID, NAME);
    let matching: Vec<&Step> = steps
        .iter()
        .filter(|each| {
            each.program.ends_with(program)
                && each
                    .args
                    .iter()
                    .map(String::as_str)
                    .take(first.len())
                    .eq(first.iter().copied())
        })
        .collect();
    let broken = matching[nth].clone();
    let broken = Step {
        code: 1,
        err: format!("{TEAM} {DEVICE} {PERSON} {NAME}\n"),
        out: format!("{TEAM} {NAME}\n"),
        ..broken
    };
    let mut changed = steps.clone();
    let mut seen = 0;
    for each in &mut changed {
        if each.line() == broken.line() {
            if seen == nth {
                *each = broken.clone();
            }
            seen += 1;
        }
    }
    let mac = machine(&changed);
    let (outcome, console) = mac.build(&given(), true);
    let failure = outcome.expect_err("the step fails");
    assert_eq!(
        failure.outcome(),
        outcome_wanted,
        "{program} {first:?} {nth}"
    );
    leaves_no_temporary_file(&mac);
    let all = everything(&mac, &console.out(), &console.err());
    assert_no_marker(&all);
    failure.to_string()
}

#[test]
fn a_profile_that_security_cannot_decode_is_exit_two_without_content() {
    for nth in [0, 1] {
        let sentence = fails_at("security", &["cms"], nth, Outcome::Setup);
        assert_eq!(
            sentence,
            "security cannot decode the file --profile names; give a provisioning profile \
             (.mobileprovision) made by Apple"
        );
    }
}

#[test]
fn a_profile_without_entitlements_or_an_app_id_is_refused() {
    for (first, sentence) in [
        (
            vec!["-extract", "Entitlements", "xml1"],
            "the provisioning profile has no Entitlements; make a new profile in your Apple \
             Developer account",
        ),
        (
            vec!["-extract", "Entitlements.application-identifier"],
            "the provisioning profile has no application identifier; make a new profile in your \
             Apple Developer account",
        ),
    ] {
        for nth in [0, 1] {
            assert_eq!(fails_at("plutil", &first, nth, Outcome::Setup), sentence);
        }
    }
}

#[test]
fn a_failing_codesign_or_check_leaves_no_temporary_file() {
    let sentence = fails_at("codesign", &["--force"], 0, Outcome::StepFailed);
    assert!(sentence.starts_with("codesign failed"), "{sentence}");
    let sentence = fails_at("codesign", &["--verify"], 0, Outcome::StepFailed);
    assert!(
        sentence.starts_with("codesign --verify refused"),
        "{sentence}"
    );
}

#[test]
fn a_later_failure_leaves_no_temporary_file_either() {
    let steps = ios_profile_steps(APP_ID, NAME);
    let broken = find(&steps, "xcrun", &["swiftc"]).clone().fails();
    let mac = machine(&with_answer(&steps, broken));
    let failure = mac.build(&given(), false).0.expect_err("swiftc fails");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    leaves_no_temporary_file(&mac);
}

#[test]
fn security_missing_or_a_profile_that_is_no_file_is_refused_early() {
    let mut mac = Mac::new();
    mac.fake.file(Path::new(PROFILE_FILE), b"PROFILE-BYTES");
    mac.fake.remove(&path("/usr/bin/security"));
    let failure = mac.build(&given(), false).0.expect_err("no security");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.to_string(),
        "security is not on PATH; framebind doctor shows what an Apple build needs"
    );
    assert!(mac.ran().is_empty());
    let mut mac = Mac::new();
    mac.fake.folder(Path::new(PROFILE_FILE));
    let failure = mac
        .build(&given(), false)
        .0
        .expect_err("a folder is no profile");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert!(
        failure
            .to_string()
            .starts_with("the file --profile names cannot be read")
    );
    assert!(mac.ran().is_empty());
    // A folder (or a pipe) is refused before any read: reading a pipe would block.
    assert!(
        mac.fake
            .reads()
            .iter()
            .all(|file| file != Path::new(PROFILE_FILE))
    );
}

#[test]
fn a_profile_build_without_a_profile_runs_no_security() {
    let mut mac = Mac::new();
    mac.install(&ios_steps(false));
    assert_eq!(mac.build(&options(Platform::Ios), false).0, Ok(()));
    assert!(
        mac.fake
            .invocations()
            .iter()
            .all(|call| !call.program().ends_with("security"))
    );
}
