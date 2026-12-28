//! The entitlements of an iPhone build that is signed with a provisioning profile.
//!
//! `security cms -D` decodes the profile, and `codesign` gets its entitlements. The decoded profile
//! holds the developer's name and the ids of the devices. It and the entitlements are written for
//! their owner alone (mode 0600) and removed after use ([`PrivateFiles`]). When the tool is killed
//! they stay until the next build of the route.
//!
//! Messages never quote the profile. A wildcard identifier is replaced with the app's own, as Xcode
//! does.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use super::signing::Profile;
use super::steps::Build;
use crate::exit::Failure;
use crate::project::apple::is_team_id;
use crate::system::{MAX_CAPTURE_BYTES, System};

/// In the route's folder.
const DECODED_NAME: &str = ".profile.plist";
const ENTITLEMENTS_NAME: &str = ".entitlements.plist";

const IDENTIFIER_KEY: &str = "Entitlements.application-identifier";

/// Apple's profiles name one team.
pub(super) const MAX_PROFILE_TEAMS: usize = 8;

/// Removes its files when it is dropped.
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

/// Refuses a bad profile before the build starts. `team` is `apple.team` and may be empty.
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

/// Writes the entitlements for `codesign`. The file is removed with `files`.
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

/// The entitlements as property list text, for the app `apple_id`. Checks `team` when it is given.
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

/// Checks that `team` is in the profile's `TeamIdentifier`. The application identifier's prefix is
/// not used, since it can differ from the team.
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

/// Decodes the profile. What `security` prints when it fails is not repeated.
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

/// Puts `apple_id` in place of a wildcard identifier. An identifier for another app is refused.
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
