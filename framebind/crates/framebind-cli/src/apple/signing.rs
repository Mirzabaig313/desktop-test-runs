//! Signs a bundle with `codesign` and checks the signature.
//!
//! Ad hoc is the default. The name of an identity is passed to `codesign` and never printed: `-v`
//! shows a placeholder, and since `codesign` repeats the name when it fails, its output is dropped.
//! The tool never reads a key or a certificate.
//!
//! An iPhone build with an identity also needs a provisioning profile, which is copied into the
//! bundle. Its entitlements go to `codesign`.

use std::path::{Path, PathBuf};

use super::profile::{self, PrivateFiles};
use super::steps::Build;
use crate::arguments::{BuildOptions, Platform};
use crate::exit::Failure;
use crate::system::{Invocation, System};

/// The identity of an ad-hoc signature.
const AD_HOC: &str = "-";

/// Printed in place of the identity.
const IDENTITY_PLACEHOLDER: &str = "<identity>";

/// The profile's name in an iPhone bundle.
const PROFILE_NAME: &str = "embedded.mobileprovision";

/// An iPhone build does not take `--sign=-`.
fn named_fix(platform: Platform) -> &'static str {
    if platform == Platform::Mac {
        "framebind doctor counts your signing identities, and --sign=- signs ad hoc"
    } else {
        "framebind doctor counts your signing identities"
    }
}

/// A provisioning profile. `security` reads the file, the bundle gets the bytes.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Profile {
    pub(super) path: PathBuf,
    pub(super) bytes: Vec<u8>,
}

impl Profile {
    /// Reads the file `--profile` names. The path is relative to the folder the tool was started
    /// in.
    pub(super) fn read(system: &dyn System, path: &Path) -> Result<Self, Failure> {
        let refused = || {
            Failure::setup(
                "the file --profile names cannot be read; give the path of a provisioning \
                 profile (.mobileprovision) of 1 MiB or less",
            )
        };
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            system.current_dir().map_err(|_| refused())?.join(path)
        };
        if !system.is_file(&absolute) {
            return Err(refused());
        }
        let bytes = system.read(&absolute).map_err(|_| refused())?;
        Ok(Self {
            path: absolute,
            bytes,
        })
    }
}

/// How to sign. `Debug` leaves out the identity and the profile's content.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Signing {
    AdHoc,
    /// `profile` is for an iPhone build.
    Identity {
        name: String,
        profile: Option<Profile>,
    },
}

impl std::fmt::Debug for Signing {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AdHoc => formatter.write_str("AdHoc"),
            Self::Identity { profile, .. } => formatter
                .debug_struct("Identity")
                .field("name", &"<identity>")
                .field("profile", &profile.as_ref().map(|profile| &profile.path))
                .finish(),
        }
    }
}

impl Signing {
    /// Reads the profile, if there is one.
    pub(super) fn from_options(
        system: &dyn System,
        options: &BuildOptions,
    ) -> Result<Self, Failure> {
        let Some(name) = &options.sign else {
            return Ok(Self::AdHoc);
        };
        let profile = options
            .provisioning_profile
            .as_deref()
            .map(|path| Profile::read(system, path))
            .transpose()?;
        Ok(Self::Identity {
            name: name.clone(),
            profile,
        })
    }

    /// The provisioning profile, if there is one.
    pub(super) fn profile(&self) -> Option<&Profile> {
        match self {
            Self::Identity { profile, .. } => profile.as_ref(),
            Self::AdHoc => None,
        }
    }
}

/// Refuses a bad profile before the build starts.
pub(super) fn check_profile(
    build: &Build<'_>,
    signing: &Signing,
    apple_id: &str,
    team: &str,
) -> Result<(), Failure> {
    match signing.profile() {
        Some(profile) => profile::check(build, profile, apple_id, team),
        None => Ok(()),
    }
}

/// Signs the bundle and checks it. A Mac app signed with an identity gets the hardened runtime,
/// which notarisation needs. No secure timestamp is added.
pub(super) fn sign_and_check(
    build: &Build<'_>,
    bundle: &Path,
    platform: Platform,
    signing: &Signing,
    apple_id: &str,
) -> Result<(), Failure> {
    let named = match signing {
        Signing::Identity { name, .. } if name != AD_HOC => Some(name.as_str()),
        _ => None,
    };
    sign(build, bundle, platform, signing, apple_id)?;
    match named {
        Some(_) => verify_named(build, bundle, platform)?,
        None => verify(build, bundle)?,
    }
    build.ok("codesign")
}

fn sign(
    build: &Build<'_>,
    bundle: &Path,
    platform: Platform,
    signing: &Signing,
    apple_id: &str,
) -> Result<(), Failure> {
    let Signing::Identity { name, profile } = signing else {
        return run_codesign(build, bundle, AD_HOC, false);
    };
    if let Some(profile) = profile {
        build
            .system
            .write(&bundle.join(PROFILE_NAME), &profile.bytes)
            .map_err(|_| {
                Failure::step_failed("the provisioning profile cannot be copied into the bundle")
            })?;
    }
    let hardened = platform == Platform::Mac;
    if name == AD_HOC {
        // `--sign=-`: ad hoc, with the hardened runtime on a Mac.
        return run_codesign(build, bundle, AD_HOC, hardened);
    }
    let files = PrivateFiles::new(build.system);
    let entitlements = match profile {
        Some(profile) => Some(profile::entitlements_file(
            build, profile, apple_id, &files,
        )?),
        None => None,
    };
    sign_named(
        build,
        bundle,
        platform,
        name,
        hardened,
        entitlements.as_deref(),
    )
}

fn codesign_invocation(
    build: &Build<'_>,
    bundle: &Path,
    identity: &str,
    hardened: bool,
    entitlements: Option<&Path>,
) -> Invocation {
    let mut invocation = build
        .tool_invocation("codesign")
        .args(["--force", "--sign", identity]);
    if hardened {
        invocation = invocation.args(["--options", "runtime"]);
    }
    if let Some(entitlements) = entitlements {
        invocation = invocation.arg("--entitlements").arg(entitlements);
    }
    invocation.arg(bundle)
}

fn run_codesign(
    build: &Build<'_>,
    bundle: &Path,
    identity: &str,
    hardened: bool,
) -> Result<(), Failure> {
    let invocation = codesign_invocation(build, bundle, identity, hardened, None);
    build.run_tool("codesign", invocation).map(drop)
}

/// Drops the output and prints a placeholder, since both would name the identity.
fn sign_named(
    build: &Build<'_>,
    bundle: &Path,
    platform: Platform,
    name: &str,
    hardened: bool,
    entitlements: Option<&Path>,
) -> Result<(), Failure> {
    build.announce(&codesign_invocation(
        build,
        bundle,
        IDENTITY_PLACEHOLDER,
        hardened,
        entitlements,
    ));
    let invocation = codesign_invocation(build, bundle, name, hardened, entitlements);
    let signed = build
        .system
        .run(&invocation)
        .is_ok_and(|captured| captured.status.succeeded());
    if signed {
        return Ok(());
    }
    Err(Failure::step_failed(format!(
        "codesign failed; its output is not kept, because it names the identity; {}",
        named_fix(platform)
    )))
}

fn verify_invocation(build: &Build<'_>, bundle: &Path) -> Invocation {
    build
        .tool_invocation("codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(bundle)
}

/// Checks an ad-hoc signature.
fn verify(build: &Build<'_>, bundle: &Path) -> Result<(), Failure> {
    build
        .run_tool("codesign-verify", verify_invocation(build, bundle))
        .map(drop)
}

/// As [`verify`], with the output dropped.
fn verify_named(build: &Build<'_>, bundle: &Path, platform: Platform) -> Result<(), Failure> {
    let invocation = verify_invocation(build, bundle);
    build.announce(&invocation);
    let valid = build
        .system
        .run(&invocation)
        .is_ok_and(|captured| captured.status.succeeded());
    if valid {
        return Ok(());
    }
    Err(Failure::step_failed(format!(
        "codesign --verify refused the signature; its output is not kept, because it can name \
         the identity; {}",
        named_fix(platform)
    )))
}
