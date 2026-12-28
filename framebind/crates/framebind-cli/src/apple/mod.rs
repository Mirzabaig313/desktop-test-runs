//! `framebind build ios`, `ios-sim` and `mac`.
//!
//! Only `framebind-apple.properties` and the Cargo files are read, so an app with a broken Android
//! half still builds. The Swift shell in `apple/FramebindHost` is the tool's own copy and must have
//! the tool's version.
//!
//! The output of the tools is not printed, except for cargo's messages. When a tool fails, its
//! output is kept in a log in the route's folder, `target/apple/<ios|ios-sim|mac>/`. `security`,
//! and `codesign` with a named identity, leave no log, since their output names the developer.

mod bundle;
mod checks;
mod frameworks;
mod fstat;
mod launch;
mod privacy;
mod profile;
mod routes;
mod signing;
mod steps;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

pub(crate) use launch::run as run_app;

use crate::arguments::{BuildOptions, Platform, Profile};
use crate::assets::Assets;
use crate::exit::Failure;
use crate::output::{Console, Terminal};
use crate::pins::FRAMEWORK_VERSION;
use crate::project::apple::{APPLE_FILE, AppleSettings, read_apple};
use crate::project::targets::check_installed;
use crate::project::workspace::Workspace;
use crate::project::{self, version};
use crate::system::{Os, System};
use routes::Made;
use signing::Signing;
use steps::{Build, Tools};

/// The refusal on another system.
const NEEDS_A_MAC: &str = "Apple builds need a Mac with Xcode; framebind doctor shows what is \
                           missing";

/// The tools of every route. The lists below are added to it.
const COMMON_TOOLS: [&str; 7] = [
    "xcrun",
    "cargo",
    "nm",
    "otool",
    "codesign",
    "plutil",
    "PlistBuddy",
];
const IPHONE_TOOLS: [&str; 2] = ["strings", "zip"];
const SIMULATOR_TOOLS: [&str; 2] = ["strings", "ditto"];

/// The app an Apple build is of.
pub(super) struct AppleApp {
    pub(super) folder: PathBuf,
    pub(super) settings: AppleSettings,
    /// `CFBundleExecutable` of the platform's `Info.plist`.
    pub(super) executable: String,
    pub(super) assets: Option<Assets>,
}

impl AppleApp {
    fn apple_folder(&self) -> PathBuf {
        self.folder.join("apple")
    }

    fn host_folder(&self) -> PathBuf {
        self.apple_folder().join("FramebindHost")
    }

    /// Holds the folders `Common`, `iOS` and `macOS`.
    fn shell_folder(&self) -> PathBuf {
        self.host_folder().join("Sources").join("FramebindHost")
    }

    /// Holds the C header and its module map.
    pub(super) fn ffi_folder(&self) -> PathBuf {
        self.host_folder()
            .join("Sources")
            .join("FramebindHostFFI")
            .join("include")
    }

    pub(super) fn header(&self) -> PathBuf {
        self.ffi_folder().join("framebind_host.h")
    }

    /// The app's own Swift files and `Info.plist`. `part` is `iOS` or `macOS`.
    pub(super) fn part_folder(&self, part: &str) -> PathBuf {
        self.apple_folder().join("App").join(part)
    }

    pub(super) fn catalog(&self) -> PathBuf {
        self.apple_folder().join("App").join("Assets.xcassets")
    }

    pub(super) fn privacy_manifest(&self) -> PathBuf {
        self.apple_folder()
            .join("App")
            .join("PrivacyInfo.xcprivacy")
    }

    /// The Swift files of the app's one module: the shell's, then the app's own.
    pub(super) fn swift_files(
        &self,
        system: &dyn System,
        part: &str,
    ) -> Result<Vec<PathBuf>, Failure> {
        let shell = self.shell_folder();
        let mut files = Vec::new();
        for folder in [
            shell.join("Common"),
            shell.join(part),
            self.part_folder(part),
        ] {
            files.extend(swift_files_in(system, &folder));
        }
        if files.is_empty() {
            return Err(Failure::setup("the app's apple folder holds no Swift file"));
        }
        Ok(files)
    }
}

/// The `.swift` files in `folder`, sorted by name.
fn swift_files_in(system: &dyn System, folder: &Path) -> Vec<PathBuf> {
    let names = system.list_dir(folder).unwrap_or_default();
    names
        .into_iter()
        .map(|name| folder.join(name))
        .filter(|path| path.extension().is_some_and(|ext| ext == "swift") && system.is_file(path))
        .collect()
}

struct Built {
    app: AppleApp,
    made: Made,
}

pub(crate) fn run(
    options: &BuildOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<(), Failure> {
    build(options, verbose, system, &Terminal)
}

/// [`run`] with the console given, for tests.
pub(crate) fn build(
    options: &BuildOptions,
    verbose: bool,
    system: &dyn System,
    console: &dyn Console,
) -> Result<(), Failure> {
    build_app(options, verbose, system, console).map(drop)
}

/// [`build`], returning what was built.
fn build_app(
    options: &BuildOptions,
    verbose: bool,
    system: &dyn System,
    console: &dyn Console,
) -> Result<Built, Failure> {
    if system.os() != Os::MacOs {
        return Err(Failure::setup(NEEDS_A_MAC));
    }
    let app = find_app(system, options.platform)?;
    check_stamp(system, &app.folder)?;
    check_app_path(&app.folder)?;
    let signing = Signing::from_options(system, options)?;
    let (mut names, folder) = route_tools(options.platform);
    if signing.profile().is_some() {
        names.push("security");
    }
    let build = Build {
        system,
        console,
        verbose,
        out: app.folder.join("target").join("apple").join(folder),
        rel_out: format!("target/apple/{folder}"),
        folder: app.folder.clone(),
        release: options.profile == Profile::Release,
        tools: Tools::find(system, &names)?,
    };
    let app = AppleApp {
        executable: executable_name(&build, &app, options.platform)?,
        ..app
    };
    let workspace = Workspace {
        cargo: build.tools.path("cargo"),
        folder: &build.folder,
        place: "the app's folder",
    };
    let wanted = routes::rust_targets(options.platform);
    check_installed(system, &|run| build.announce(run), &workspace, &wanted)?;
    build.clear_out()?;
    let (word, made) = match options.platform {
        Platform::Ios => ("IPA", routes::build_ios(&build, &app, &signing)?),
        Platform::IosSim => ("ZIP", routes::build_simulator(&build, &app, &signing)?),
        Platform::Mac => ("APP", routes::build_mac(&build, &app, &signing)?),
        Platform::Android => unreachable!("an Android build goes to the apk module"),
        Platform::Linux | Platform::Windows => {
            unreachable!("a desktop build goes to the desktop module")
        }
    };
    build.console_line(&format!("{word}: {}", made.file.display()))?;
    Ok(Built { app, made })
}

/// The tools of a route, and the name of its folder in `target/apple/`.
fn route_tools(platform: Platform) -> (Vec<&'static str>, &'static str) {
    let (extra, folder): (&'static [&'static str], &'static str) = match platform {
        Platform::Ios => (&IPHONE_TOOLS, "ios"),
        Platform::IosSim => (&SIMULATOR_TOOLS, "ios-sim"),
        _ => (&[], "mac"),
    };
    let names = COMMON_TOOLS.iter().chain(extra).copied().collect();
    (names, folder)
}

/// Finds the app from the current folder up. Its settings must list the platform.
fn find_app(system: &dyn System, platform: Platform) -> Result<AppleApp, Failure> {
    let Some(folder) = project::locate(system)? else {
        return Err(Failure::setup(
            "no framebind-apple.properties in this folder or above; run framebind create \
             <folder> --platforms ios,mac to start an app",
        ));
    };
    let Some(settings) = read_apple(system, &folder)? else {
        return Err(Failure::setup(format!(
            "{APPLE_FILE} is not in this app's folder, and this build needs it; framebind \
             create writes it for an app with ios or mac"
        )));
    };
    let listed = match platform {
        Platform::Mac => settings.platforms.mac,
        _ => settings.platforms.ios,
    };
    if !listed {
        let word = if platform == Platform::Mac {
            "mac"
        } else {
            "ios"
        };
        return Err(Failure::setup(format!(
            "apple.platforms in {APPLE_FILE} has no {word}; add it to build for it"
        )));
    }
    Ok(AppleApp {
        assets: Assets::find(system, &folder)?,
        folder,
        settings,
        executable: String::new(),
    })
}

/// Checks that the shell has this tool's version. Its C interface to the Rust library may change
/// with a minor version.
pub(crate) fn check_stamp(system: &dyn System, folder: &Path) -> Result<(), Failure> {
    let stamp = folder.join("apple").join("FramebindHost").join("VERSION");
    let bytes = system.read(&stamp).map_err(|_| {
        Failure::setup(
            "apple/FramebindHost/VERSION cannot be read; the shell folder is the tool's copy, so \
             restore it with framebind create or from version control",
        )
    })?;
    let text = String::from_utf8_lossy(&bytes);
    let found = text.trim();
    if found == FRAMEWORK_VERSION {
        return Ok(());
    }
    if version::is_version(found) {
        return Err(Failure::setup(format!(
            "the shell in apple/FramebindHost is Framebind {found}; this tool is \
             {FRAMEWORK_VERSION}: install the matching tool with cargo install framebind-cli \
             --version {found} --locked"
        )));
    }
    Err(Failure::setup(
        "apple/FramebindHost/VERSION holds no version; restore the shell folder from the tool \
         that made it",
    ))
}

/// The path is quoted inside a `PlistBuddy` command.
fn check_app_path(folder: &Path) -> Result<(), Failure> {
    let text = folder.to_string_lossy();
    if text.contains(['"', '\\', '\n', '\r']) {
        return Err(Failure::setup(
            "the app's folder path holds a quote, a backslash or a line break; move the app to \
             a path without one",
        ));
    }
    Ok(())
}

/// Reads `CFBundleExecutable`. It names the executable and the bundle, so it must be a plain file
/// name.
fn executable_name(
    build: &Build<'_>,
    app: &AppleApp,
    platform: Platform,
) -> Result<String, Failure> {
    let part = if platform == Platform::Mac {
        "macOS"
    } else {
        "iOS"
    };
    let plist = app.part_folder(part).join("Info.plist");
    let named = format!("apple/App/{part}/Info.plist");
    let Some(name) = build.plutil_extract_text("CFBundleExecutable", &plist) else {
        return Err(Failure::setup(format!(
            "{named} has no readable CFBundleExecutable; add the key"
        )));
    };
    let mut characters = name.chars();
    let tidy = characters
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && characters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && name.len() <= 64;
    if !tidy {
        return Err(Failure::setup(format!(
            "CFBundleExecutable in {named} is not a name of letters, digits, _, - and . (at most \
             64, starting with a letter or digit)"
        )));
    }
    Ok(name)
}
