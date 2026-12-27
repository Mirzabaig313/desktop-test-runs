//! `framebind build ios`, `ios-sim` and `mac`: builds an app made by `framebind create` for an
//! iPhone, the iOS Simulator or the Mac, with the Mac's own tools, as `scripts/build-apple.sh`
//! builds the gallery.
//!
//! The build reads only `framebind-apple.properties` (through `project::apple::read_apple`, which
//! checks every value) and the app's Cargo files. It never opens `framebind-app.properties`, a
//! Gradle file or anything else Android, so an app whose Android half is broken still builds for
//! Apple. The shell in `apple/FramebindHost` is the tool's own copy and carries a version stamp:
//! another tool's shell is refused before any tool runs. Everything that can be refused without
//! running a tool is refused first: the OS, the app, its settings and platforms, the stamp, the
//! app's path, the tools and the signing options.
//!
//! Each route is in `routes`; the checks of its output are in `checks`, `fstat` and `privacy`;
//! the bundle's files in `bundle`; the frameworks the app's crates name in `frameworks`; signing in
//! `signing`, and a provisioning profile's entitlements in `profile`; the installed Rust targets in
//! `targets`; the shared steps in `steps`. The tools' output is read, never printed, except
//! cargo's diagnostics, which reach the terminal. A failed tool's output is kept in a log under the
//! route's folder, `target/apple/<ios|ios-sim|mac>/` of the app, which only that route clears;
//! `codesign` with a named identity and `security` leave no log, since their output holds what must
//! not be kept.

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

/// The sentence of an Apple route off a Mac.
const NEEDS_A_MAC: &str = "Apple builds need a Mac with Xcode; framebind doctor shows what is \
                           missing";

/// The tools every route runs, and the ones a route adds.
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

/// An app found for an Apple build: its folder, its settings, and the folders and files of the
/// shell and the app's own part that the routes read.
pub(super) struct AppleApp {
    pub(super) folder: PathBuf,
    pub(super) settings: AppleSettings,
    /// `CFBundleExecutable` of the platform's `Info.plist`, a name checked to be one path part.
    pub(super) executable: String,
}

impl AppleApp {
    fn apple_folder(&self) -> PathBuf {
        self.folder.join("apple")
    }

    fn host_folder(&self) -> PathBuf {
        self.apple_folder().join("FramebindHost")
    }

    /// The shell's `Common`, `iOS` and `macOS` folders are under this.
    fn shell_folder(&self) -> PathBuf {
        self.host_folder().join("Sources").join("FramebindHost")
    }

    /// The folder of the C header and its module map.
    pub(super) fn ffi_folder(&self) -> PathBuf {
        self.host_folder()
            .join("Sources")
            .join("FramebindHostFFI")
            .join("include")
    }

    pub(super) fn header(&self) -> PathBuf {
        self.ffi_folder().join("framebind_host.h")
    }

    /// `apple/App/<part>` (`iOS` or `macOS`): the app's own Swift files and `Info.plist`.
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

    /// The Swift files of one module: the shell's `Common` part and its platform part, then the
    /// app's own files of the platform, each folder's files in name order.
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

/// The `.swift` files of `folder`, in name order; none for a folder that cannot be listed.
fn swift_files_in(system: &dyn System, folder: &Path) -> Vec<PathBuf> {
    let names = system.list_dir(folder).unwrap_or_default();
    names
        .into_iter()
        .map(|name| folder.join(name))
        .filter(|path| path.extension().is_some_and(|ext| ext == "swift") && system.is_file(path))
        .collect()
}

/// An app built for a platform: its settings and what the route made.
struct Built {
    app: AppleApp,
    made: Made,
}

/// Builds the app for the platform the options name and prints the result's path.
pub(crate) fn run(
    options: &BuildOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<(), Failure> {
    build(options, verbose, system, &Terminal)
}

/// [`run`] with the lines it prints going to `console`.
pub(crate) fn build(
    options: &BuildOptions,
    verbose: bool,
    system: &dyn System,
    console: &dyn Console,
) -> Result<(), Failure> {
    build_app(options, verbose, system, console).map(drop)
}

/// [`build`] that hands back what it built, for `run`, which installs the bundle.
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

/// The tools a route runs and its folder's name under `target/apple/`.
fn route_tools(platform: Platform) -> (Vec<&'static str>, &'static str) {
    let (extra, folder): (&'static [&'static str], &'static str) = match platform {
        Platform::Ios => (&IPHONE_TOOLS, "ios"),
        Platform::IosSim => (&SIMULATOR_TOOLS, "ios-sim"),
        _ => (&[], "mac"),
    };
    let names = COMMON_TOOLS.iter().chain(extra).copied().collect();
    (names, folder)
}

/// The app from the current folder up: the nearest folder with an Apple or Android file, its
/// Apple settings, and the platform the build is for, which the settings must list.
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
        folder,
        settings,
        executable: String::new(),
    })
}

/// The shell's version stamp, `apple/FramebindHost/VERSION`, must be this tool's version: the
/// shell is the tool's own copy and talks to the Rust library through a C interface that a
/// minor version may change. A missing or unreadable stamp, or another version, is exit 2.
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

/// The app's path goes into a `PlistBuddy` command inside double quotes, so a quote, a
/// backslash or a line break in it is refused.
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

/// `CFBundleExecutable` of the platform's `Info.plist`, read with `plutil`. It names the
/// executable and the bundle, so it must be one path part: a letter or digit, then letters,
/// digits, `_`, `-` or `.`.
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
