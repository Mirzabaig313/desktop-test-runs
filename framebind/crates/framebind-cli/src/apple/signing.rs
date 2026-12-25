//! Signing a bundle with `codesign`, and checking the signature.
//!
//! Ad hoc is the default. `--sign` names an identity, which is one argument to `codesign` and is
//! never printed: not in the command line `-v` shows (the name is replaced there), not in a
//! message, and not in a log, since `codesign` repeats the name when it fails, so its output is
//! dropped. The tool never reads a key or a certificate and never touches the Keychain:
//! `codesign` finds the key. An iPhone build with an identity also takes a provisioning profile:
//! the file is copied into the bundle as `embedded.mobileprovision`, and its entitlements, read
//! with `security cms -D` and `plutil` (see `profile`), go to `codesign --entitlements`. Every
//! signature is checked with `codesign --verify --deep --strict`.

use std::path::{Path, PathBuf};

use super::profile::{self, PrivateFiles};
use super::steps::Build;
use crate::arguments::{BuildOptions, Platform};
use crate::exit::Failure;
use crate::system::{Invocation, System};

/// The name `codesign` takes for an ad-hoc signature.
const AD_HOC: &str = "-";

/// What stands in for the identity in the command line `-v` prints.
const IDENTITY_PLACEHOLDER: &str = "<identity>";

/// The name of a provisioning profile inside an iPhone bundle.
const PROFILE_NAME: &str = "embedded.mobileprovision";

/// What a named signature's failure tells the developer to do. `--sign=-` is for a Mac build:
/// an iPhone build takes `--sign` only with `--profile`, and refuses `-`.
fn named_fix(platform: Platform) -> &'static str {
    if platform == Platform::Mac {
        "framebind doctor counts your signing identities, and --sign=- signs ad hoc"
    } else {
        "framebind doctor counts your signing identities"
    }
}

/// A provisioning profile file, read once: where it is (`security` decodes it from there) and
/// its bytes (the bundle gets a copy).
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Profile {
    pub(super) path: PathBuf,
    pub(super) bytes: Vec<u8>,
}

impl Profile {
    /// Reads the file `--profile` names: the path is made absolute against the folder the tool
    /// was started in, and anything but a regular file (a folder, a pipe) or a file over what the
    /// port reads is exit 2. Nothing read from it is printed.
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

/// How the bundle is signed. `Debug` prints no identity name and no profile bytes.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Signing {
    /// `codesign --sign -`.
    AdHoc,
    /// An identity's name, which only `codesign` reads, and for an iPhone its profile.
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
    /// The signing the options ask for, with the profile read once.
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

    /// Whether `codesign` needs a named identity's key (and so a profile's tools).
    pub(super) fn profile(&self) -> Option<&Profile> {
        match self {
            Self::Identity { profile, .. } => profile.as_ref(),
            Self::AdHoc => None,
        }
    }
}

/// Refuses a bad profile before the build starts: it is decoded and its application identifier
/// checked against `apple_id`, and its team against `team` when that is not empty. Nothing without
/// a profile is checked.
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

/// Signs `bundle` and checks the signature, then prints `ok codesign`. `platform` decides the
/// form: a Mac signed with an identity gets the hardened runtime, which notarisation needs (no
/// secure timestamp is added); an iPhone with a profile gets its entitlements.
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
        // Ad hoc under the hardened runtime: nothing in the output names an identity.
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

/// Signs with a named identity: the command line printed for `-v` holds a placeholder, the run's
/// output is dropped, and the failure names no log.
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

/// `codesign --verify --deep --strict` of an ad-hoc signature; a failure keeps its output.
fn verify(build: &Build<'_>, bundle: &Path) -> Result<(), Failure> {
    build
        .run_tool("codesign-verify", verify_invocation(build, bundle))
        .map(drop)
}

/// The same check of a named identity's signature, with its output dropped.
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
