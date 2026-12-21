//! `--sign` and `--profile`: one argument each, ad hoc by default, and no identity name in
//! anything the build prints or keeps.

use std::path::Path;

use super::steps::{Step, find, mac_steps, with_answer};
use super::{APP, Mac, options, path};
use crate::arguments::Platform;
use crate::exit::Outcome;
use crate::system::System;

/// An identity name with a team id in it, as a real one looks; no output may hold it.
const MARKER: &str = "ZZ Marker: Jane Doe (TEAMMARK42)";

const MAC_BUNDLE: &str = "/work/hello/target/apple/mac/hello.app";

fn signed_with(steps: &[Step], arguments: &[&str]) -> Vec<Step> {
    let ad_hoc = find(steps, "codesign", &["--force"]).clone();
    let mut changed = ad_hoc.clone();
    changed.args = arguments.iter().map(|each| (*each).to_owned()).collect();
    // `codesign` names the identity on both streams, on success too.
    changed = changed.noisy(&format!("{MARKER}: signed"));
    steps
        .iter()
        .map(|each| {
            if each.line() == ad_hoc.line() {
                changed.clone()
            } else {
                each.clone()
            }
        })
        .collect()
}

/// Everything the build left: the console's two streams and the bytes of every file.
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

#[test]
fn a_mac_identity_adds_the_hardened_runtime() {
    let steps = signed_with(
        &mac_steps(false),
        &[
            "--force",
            "--sign",
            MARKER,
            "--options",
            "runtime",
            MAC_BUNDLE,
        ],
    );
    let mut mac = Mac::new();
    mac.install(&steps);
    let mut given = options(Platform::Mac);
    given.sign = Some(MARKER.to_owned());
    let (outcome, console) = mac.build(&given, true);
    assert_eq!(outcome, Ok(()));
    assert!(!everything(&mac, &console.out(), &console.err()).contains("TEAMMARK42"));
    let ran = mac.ran();
    let count = |word: &str| ran.iter().filter(|line| line.contains(word)).count();
    assert_eq!(
        (count("codesign --force"), count("codesign --verify")),
        (1, 1)
    );
}

#[test]
fn a_dash_is_ad_hoc_and_hardened() {
    let steps = signed_with(
        &mac_steps(false),
        &["--force", "--sign", "-", "--options", "runtime", MAC_BUNDLE],
    );
    let mut mac = Mac::new();
    mac.install(&steps);
    let mut given = options(Platform::Mac);
    given.sign = Some("-".to_owned());
    assert_eq!(mac.build(&given, false).0, Ok(()));
    assert!(mac.ran().iter().any(|line| line.ends_with(
        "codesign --force --sign - --options runtime /work/hello/target/apple/mac/hello.app"
    )));
}

#[test]
fn the_default_is_plain_ad_hoc() {
    let mut mac = Mac::new();
    mac.install(&mac_steps(false));
    assert_eq!(mac.build(&options(Platform::Mac), false).0, Ok(()));
    assert!(mac.ran().iter().any(|line| {
        line.ends_with("codesign --force --sign - /work/hello/target/apple/mac/hello.app")
    }));
}

#[test]
fn a_failed_codesign_leaves_no_name_or_log() {
    let steps = signed_with(
        &mac_steps(false),
        &[
            "--force",
            "--sign",
            MARKER,
            "--options",
            "runtime",
            MAC_BUNDLE,
        ],
    );
    let named = find(&steps, "codesign", &["--force"]).clone();
    let mut failing = named.fails();
    failing = failing.noisy(&format!("{MARKER}: no identity found\n"));
    failing.code = 1;
    let mut mac = Mac::new();
    mac.install(&with_answer(&steps, failing));
    let mut given = options(Platform::Mac);
    given.sign = Some(MARKER.to_owned());
    let (outcome, console) = mac.build(&given, true);
    let failure = outcome.expect_err("codesign fails");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert_eq!(
        failure.to_string(),
        "codesign failed; its output is not kept, because it names the identity; framebind doctor \
         counts your signing identities, and --sign=- signs ad hoc"
    );
    let text = everything(&mac, &console.out(), &console.err());
    assert!(!text.contains("TEAMMARK42") && !text.contains("Jane Doe"));
    assert!(
        !mac.fake
            .exists(Path::new("/work/hello/target/apple/mac/codesign.log"))
    );
}

#[test]
fn a_bad_profile_is_refused_before_any_tool() {
    let mut mac = Mac::new();
    let mut given = options(Platform::Ios);
    given.sign = Some(MARKER.to_owned());
    given.provisioning_profile = Some(path("missing.mobileprovision"));
    let (outcome, console) = mac.build(&given, false);
    let failure = outcome.expect_err("no such profile");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert!(
        failure
            .to_string()
            .starts_with("the file --profile names cannot be read")
    );
    assert!(mac.ran().is_empty());
    assert_eq!(console.out(), "");
    let big = vec![0_u8; usize::try_from(crate::system::MAX_READ_BYTES).expect("fits") + 1];
    mac.fake
        .file(&path(&format!("{APP}/big.mobileprovision")), &big);
    given.provisioning_profile = Some(path("big.mobileprovision"));
    assert_eq!(
        mac.build(&given, false).0.expect_err("too big").outcome(),
        Outcome::Setup
    );
    assert!(mac.ran().is_empty());
}

#[test]
fn a_profile_refusal_names_no_path() {
    let mac = Mac::new();
    let mut given = options(Platform::Ios);
    given.sign = Some(MARKER.to_owned());
    given.provisioning_profile = Some(path("SECRET-PATH.mobileprovision"));
    let failure = mac.build(&given, true).0.expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::Setup);
    let sentence = failure.to_string();
    assert!(
        sentence.starts_with("the file --profile names cannot be read"),
        "{sentence}"
    );
    assert!(!sentence.contains("SECRET") && !sentence.contains("TEAMMARK"));
}

#[test]
fn the_signing_debug_text_names_no_identity() {
    let named = crate::apple::signing::Signing::Identity {
        name: MARKER.to_owned(),
        profile: Some(crate::apple::signing::Profile {
            path: path("p"),
            bytes: b"SECRET-BYTES".to_vec(),
        }),
    };
    let shown = format!("{named:?} {:?}", crate::apple::signing::Signing::AdHoc);
    assert!(
        !shown.contains("TEAMMARK42") && !shown.contains("Jane"),
        "{shown}"
    );
}
