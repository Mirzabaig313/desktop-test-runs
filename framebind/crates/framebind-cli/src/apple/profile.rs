//! The entitlements of an iPhone build signed with a provisioning profile.
//!
//! `security cms -D -i <profile>` decodes the profile, a message Apple signed (it also checks that
//! signature; it reads no keychain item), `plutil` reads its `Entitlements`, and `codesign
//! --entitlements <file>` signs with them. That `security` call is the only one a build makes.
//!
//! The decoded profile and the entitlements hold the team id, and the profile also the developer's
//! name and the devices' ids, so they exist only in files made for their owner alone (mode 0600)
//! in the route's folder. [`PrivateFiles`] removes the decoded profile right after it is
//! read and the entitlements when its owner drops, an error or a `?` included. The tool has no
//! signal handler, so a Ctrl-C or a kill while `codesign` runs leaves the entitlements file in
//! the route's folder until the next build of that route empties the folder. Nothing read from
//! the files is printed or kept in a log. The profile's application identifier must be the bundle
//! identifier of `apple.id`, or a wildcard that covers it (`TEAMID.*`, or
//! `TEAMID.com.example.*`), in which case the identifier is put in its place in the entitlements,
//! as Xcode does. When `apple.team` is set it must be one of the profile's `TeamIdentifier`
//! entries; the team is never taken from the application identifier's prefix. A message names the
//! profile and the key by their names, never by what they hold.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use super::signing::Profile;
use super::steps::Build;
use crate::exit::Failure;
use crate::project::apple::is_team_id;
use crate::system::{MAX_CAPTURE_BYTES, System};

/// The decoded profile and the entitlements, in the route's folder.
const DECODED_NAME: &str = ".profile.plist";
const ENTITLEMENTS_NAME: &str = ".entitlements.plist";

const IDENTIFIER_KEY: &str = "Entitlements.application-identifier";

/// The most entries of a profile's `TeamIdentifier` array the check reads; Apple's profiles name
/// one.
pub(super) const MAX_PROFILE_TEAMS: usize = 8;

/// The files made for the owner alone that are removed when this goes out of scope, so no way
/// out of a step (an error, a `?`) leaves one behind; a signal that ends the tool does not run
/// this.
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

/// Decodes the profile and checks its application identifier and, when `team` (`apple.team`) is
/// not empty, its team, to refuse a bad profile before the build starts; nothing it read stays.
pub(super) fn check(
    build: &Build<'_>,
    profile: &Profile,
    apple_id: &str,
    team: &str,
) -> Result<(), Failure> {
    let files = PrivateFiles::new(build.system);
    let wanted = (!team.is_empty()).then_some(team);
    decode(build, profile, apple_id, wanted, &files).map(drop)
}

/// The entitlements file for `codesign`, written for its owner alone and removed with `files`.
pub(super) fn entitlements_file(
    build: &Build<'_>,
    profile: &Profile,
    apple_id: &str,
    files: &PrivateFiles<'_>,
) -> Result<PathBuf, Failure> {
    let entitlements = decode(build, profile, apple_id, None, files)?;
    let file = build.out.join(ENTITLEMENTS_NAME);
    files.write(&file, entitlements.as_bytes())?;
    Ok(file)
}

/// The profile's entitlements as property list text, the application identifier fixed for a
/// wildcard profile. With `team` it also checks that team against the profile's `TeamIdentifier`.
fn decode(
    build: &Build<'_>,
    profile: &Profile,
    apple_id: &str,
    team: Option<&str>,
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
    if let Some(team) = team {
        check_team(build, &file, team)?;
    }
    files.remove(&file);
    let text = String::from_utf8_lossy(&entitlements.output).into_owned();
    with_bundle_identifier(&text, &identifier, apple_id)
}

/// Whether `team` is one of the first [`MAX_PROFILE_TEAMS`] entries of the decoded profile's
/// `TeamIdentifier` array, read one at a time with `plutil`. A profile with no entry is refused
/// with its own sentence. Neither sentence holds a team id.
fn check_team(build: &Build<'_>, decoded: &Path, team: &str) -> Result<(), Failure> {
    let mut seen = 0;
    for index in 0..MAX_PROFILE_TEAMS {
        let key = format!("TeamIdentifier.{index}");
        let Some(entry) = build.plutil_extract_text(&key, decoded) else {
            break;
        };
        if entry == team {
            return Ok(());
        }
        seen += 1;
    }
    if seen == 0 {
        return Err(setup(
            "the provisioning profile names no team (it has no TeamIdentifier); make a new \
             profile in your Apple Developer account",
        ));
    }
    Err(setup(
        "apple.team in framebind-apple.properties is not a team of the provisioning profile; use \
         a profile of that team or change apple.team",
    ))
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
    if !is_team_id(team) {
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
