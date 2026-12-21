//! The entitlements of an iPhone build signed with a provisioning profile.
//!
//! `security cms -D -i <profile>` decodes the profile, a message Apple signed (it also checks that
//! signature; it reads no keychain item), `plutil` reads its `Entitlements`, and `codesign
//! --entitlements <file>` signs with them. That `security` call is the only one the tool makes.
//!
//! The decoded profile and the entitlements hold the team id, and the profile also the developer's
//! name and the devices' ids, so they exist only in files made for their owner alone (mode 0600)
//! in the route's folder, [`PrivateFiles`] removes them as soon as they have been read or used and
//! on every way out, and nothing read from them is printed or kept in a log. The profile's
//! application identifier must be the bundle identifier of `apple.id`, or a wildcard that covers
//! it (`TEAMID.*`, or `TEAMID.com.example.*`), in which case the identifier is put in its place
//! in the entitlements, as Xcode does. A message names the profile by the option, never by what
//! it holds.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use super::signing::Profile;
use super::steps::Build;
use crate::exit::Failure;
use crate::system::{MAX_CAPTURE_BYTES, System};

/// The decoded profile and the entitlements, in the route's folder.
const DECODED_NAME: &str = ".profile.plist";
const ENTITLEMENTS_NAME: &str = ".entitlements.plist";

const IDENTIFIER_KEY: &str = "Entitlements.application-identifier";

/// The most characters of a team id read from a profile; a team id is ten.
const MAX_TEAM_CHARS: usize = 20;

/// The files made for the owner alone that are removed when this goes out of scope, so no way
/// out of a step (an error, a `?`) leaves one behind.
pub(super) struct PrivateFiles<'a> {
    system: &'a dyn System,
    paths: RefCell<Vec<PathBuf>>,
}

impl<'a> PrivateFiles<'a> {
    pub(super) fn new(system: &'a dyn System) -> Self {
        Self {
            system,
            paths: RefCell::new(Vec::new()),
        }
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), Failure> {
        self.paths.borrow_mut().push(path.to_path_buf());
        self.system.write_private(path, bytes).map_err(|_| {
            Failure::step_failed("a private temporary file cannot be written in the route's folder")
        })
    }

    fn remove(&self, path: &Path) {
        drop(self.system.remove_file(path));
        self.paths.borrow_mut().retain(|kept| kept != path);
    }
}

impl Drop for PrivateFiles<'_> {
    fn drop(&mut self) {
        for path in self.paths.borrow().iter() {
            drop(self.system.remove_file(path));
        }
    }
}

fn setup(sentence: &str) -> Failure {
    Failure::setup(sentence)
}

/// Decodes the profile and checks its application identifier, to refuse a bad profile before the
/// build starts; nothing it read stays.
pub(super) fn check(build: &Build<'_>, profile: &Profile, apple_id: &str) -> Result<(), Failure> {
    let files = PrivateFiles::new(build.system);
    decode(build, profile, apple_id, &files).map(drop)
}

/// The entitlements file for `codesign`, written for its owner alone and removed with `files`.
pub(super) fn entitlements_file(
    build: &Build<'_>,
    profile: &Profile,
    apple_id: &str,
    files: &PrivateFiles<'_>,
) -> Result<PathBuf, Failure> {
    let entitlements = decode(build, profile, apple_id, files)?;
    let file = build.out.join(ENTITLEMENTS_NAME);
    files.write(&file, entitlements.as_bytes())?;
    Ok(file)
}

/// The profile's entitlements as property list text, the application identifier fixed for a
/// wildcard profile.
fn decode(
    build: &Build<'_>,
    profile: &Profile,
    apple_id: &str,
    files: &PrivateFiles<'_>,
) -> Result<String, Failure> {
    let decoded = decoded_profile(build, profile)?;
    let file = build.out.join(DECODED_NAME);
    files.write(&file, &decoded)?;
    let entitlements = build
        .plutil_extract("Entitlements", "xml1", &file)
        .ok_or_else(|| {
            setup(
                "the provisioning profile has no Entitlements; make a new profile in your Apple \
                 Developer account",
            )
        })?;
    let identifier = build.plutil_extract_text(IDENTIFIER_KEY, &file).ok_or_else(|| {
        setup(
            "the provisioning profile has no application identifier; make a new profile in your \
             Apple Developer account",
        )
    })?;
    files.remove(&file);
    let text = String::from_utf8_lossy(&entitlements.output).into_owned();
    with_bundle_identifier(&text, &identifier, apple_id)
}

/// `security cms -D -i <profile>`: the decoded profile's bytes. A tool that fails, or prints
/// more than the port keeps, is refused with a sentence that holds nothing it printed.
fn decoded_profile(build: &Build<'_>, profile: &Profile) -> Result<Vec<u8>, Failure> {
    let invocation = build
        .tool_invocation("security")
        .args(["cms", "-D", "-i"])
        .arg(&profile.path);
    build.announce(&invocation);
    let decoded = build.system.run(&invocation).ok().filter(|captured| {
        captured.status.succeeded() && captured.output.len() < MAX_CAPTURE_BYTES
    });
    decoded.map(|captured| captured.output).ok_or_else(|| {
        setup(
            "security cannot decode the file --profile names; give a provisioning profile \
             (.mobileprovision) made by Apple",
        )
    })
}

/// `entitlements` with the identifier `identifier` of the profile made to be `apple_id`'s:
/// unchanged when it is that id, with the wildcard replaced when it covers it, and a refusal for
/// any other.
fn with_bundle_identifier(
    entitlements: &str,
    identifier: &str,
    apple_id: &str,
) -> Result<String, Failure> {
    let mismatch = || {
        setup(
            "the provisioning profile is for another app id than apple.id in \
             framebind-apple.properties; make a profile for that id or change apple.id",
        )
    };
    let no_identifier = || {
        setup(
            "the provisioning profile has no application identifier; make a new profile in your \
             Apple Developer account",
        )
    };
    let (team, rest) = identifier.split_once('.').ok_or_else(no_identifier)?;
    let team_is_plain = !team.is_empty()
        && team.len() <= MAX_TEAM_CHARS
        && team.chars().all(|c| c.is_ascii_alphanumeric());
    if !team_is_plain {
        return Err(no_identifier());
    }
    if rest == apple_id {
        return Ok(entitlements.to_owned());
    }
    let covers = rest == "*"
        || rest
            .strip_suffix('*')
            .is_some_and(|prefix| prefix.ends_with('.') && apple_id.starts_with(prefix));
    if !covers {
        return Err(mismatch());
    }
    let wildcard = format!("<string>{identifier}</string>");
    if !entitlements.contains(&wildcard) {
        return Err(no_identifier());
    }
    Ok(entitlements.replace(&wildcard, &format!("<string>{team}.{apple_id}</string>")))
}
