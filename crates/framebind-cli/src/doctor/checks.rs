//! The checks of `framebind doctor`, one function per row of the report.
//!
//! Each lookup is the one the Gradle plugin makes (`tools`), so `doctor` passing means the
//! plugin finds the same tools; every `cargo` and `rustup` probe runs with
//! `RUSTUP_AUTO_INSTALL=0` (`tools::rust_probe`), so a probe never downloads a toolchain. A row
//! whose check needs a part another row reports missing (rustup, the toolchain, cargo, the
//! SDK) is a `warn` that says so, never a second `fail` with a fix that cannot work while that
//! part is missing. A value read from a file or a tool reaches a row only when it has a
//! version's shape (`version::is_version`), or is one of a fixed set (a device's ABI); the
//! app's toolchain channel is passed to rustup and never printed.
//!
//! `doctor` may be the first command run in a project somebody else wrote, so no file of the project
//! decides what runs: each tool runs in its own folder ([`tools::own_folder`]), no program comes from
//! an SDK that only the app's `local.properties` names, and the one probe that needs the project's
//! folder, `cargo pkgid`, is given its toolchain by name.

use std::path::{Path, PathBuf};

use super::{Check, Install, Level, Report, Row, apple, hints, linux, windows};
use crate::device::{self, State};
use crate::exit::Failure;
use crate::pins::{
    ANDROID_TARGETS, APPLE_TARGETS, BUILD_TOOLS_VERSION, CARGO_NDK_VERSION, FRAMEWORK_VERSION,
    JDK_MAJOR, MIN_SDK, NDK_VERSION, PLATFORM_LEVEL, RUST_VERSION, apple_targets,
};
use crate::project::apple::AppleSettings;
use crate::project::desktop::DesktopSettings;
use crate::project::platforms::Platforms;
use crate::project::version::{self, PluginVersion, is_version};
use crate::project::{self, App, Sdk, SdkSource, properties};
use crate::system::{Captured, ErrorTo, Invocation, Os, System, announce};
use crate::tools;

/// How long `curl` may take for one registry: its `--max-time`, which takes seconds.
const REGISTRY_TIMEOUT_MS: u32 = 10_000;

/// The file whose `channel` names an app's Rust toolchain.
const TOOLCHAIN_FILE: &str = "rust-toolchain.toml";

/// The key of a package's revision in its `source.properties`.
const REVISION_KEY: &str = "Pkg.Revision";

/// What the manifest row says when the four keys read: readable, never valid, since the Gradle
/// plugin checks the rest of the file.
const KEYS_READABLE: &str = "app.android.id, app.android.project, app.android.module and \
                             app.rust.workspace are readable";

/// What the Apple settings row says when the file reads: every value is checked as it is read.
const APPLE_KEYS_READABLE: &str = "apple.platforms, apple.id, apple.name, apple.team and \
                                   apple.crate are readable";

/// What the desktop settings row says when the file reads, as the Apple settings row does.
const DESKTOP_KEYS_READABLE: &str = "desktop.platforms, desktop.crate, desktop.title and \
                                     desktop.id are readable";

/// The machine as the checks see it: the port, and the Rust tools every Rust row shares.
pub(super) struct Machine<'a> {
    pub(super) system: &'a dyn System,
    verbose: bool,
    pub(super) os: Os,
    cargo: Option<PathBuf>,
    rustup: Option<PathBuf>,
    /// The platforms of the app the current folder is in; none outside an app and in one whose
    /// manifest cannot be read, where every row runs.
    platforms: Option<Platforms>,
}

impl Machine<'_> {
    /// Whether the Android rows apply: outside an app, or in one that builds for Android.
    pub(super) fn android(&self) -> bool {
        self.platforms.is_none_or(|platforms| platforms.android)
    }

    /// Whether the app builds for the iPhone (outside an app: yes).
    pub(super) fn ios(&self) -> bool {
        self.platforms.is_none_or(|platforms| platforms.ios)
    }

    /// Whether the app builds for the Mac (outside an app: yes).
    pub(super) fn mac(&self) -> bool {
        self.platforms.is_none_or(|platforms| platforms.mac)
    }

    /// Whether the Apple rows apply on a Mac: outside an app, or in one that builds for the
    /// iPhone or the Mac.
    pub(super) fn apple(&self) -> bool {
        self.platforms.is_none_or(Platforms::apple)
    }

    /// Whether the app builds for Linux (outside an app: yes).
    pub(super) fn linux(&self) -> bool {
        self.platforms.is_none_or(|platforms| platforms.linux)
    }

    /// Whether the app builds for Windows (outside an app: yes).
    pub(super) fn windows(&self) -> bool {
        self.platforms.is_none_or(|platforms| platforms.windows)
    }

    /// The Apple Rust targets the app needs: all three outside an app, else those of its
    /// platforms.
    pub(super) fn apple_targets(&self) -> Vec<&'static str> {
        match self.platforms {
            None => APPLE_TARGETS.to_vec(),
            Some(platforms) => apple_targets(platforms.ios, platforms.mac),
        }
    }

    /// The targets a new pinned toolchain is given: Android's when the app builds for Android,
    /// and on a Mac the Apple targets of its platforms.
    fn new_toolchain_targets(&self) -> Vec<&'static str> {
        let mut targets = Vec::new();
        if self.android() {
            targets.extend(ANDROID_TARGETS);
        }
        if self.os == Os::MacOs && self.apple() {
            targets.extend(self.apple_targets());
        }
        targets
    }

    /// Runs a Rust tool with the plugin's environment and captures what it prints; none when it
    /// cannot start.
    fn rust(&self, program: &Path, arguments: &[&str]) -> Option<Captured> {
        self.capture(&self.rust_invocation(program, arguments))
    }

    fn rust_invocation(&self, program: &Path, arguments: &[&str]) -> Invocation {
        tools::rust_probe(self.system, program, tools::own_folder(program))
            .args(arguments.iter().copied())
    }

    /// Runs another tool (`java`, `adb`, `curl`) and captures what it prints.
    pub(super) fn tool(&self, program: &Path, arguments: &[&str]) -> Option<Captured> {
        let invocation =
            Invocation::new(program, tools::own_folder(program)).args(arguments.iter().copied());
        self.capture(&invocation)
    }

    /// Runs a tool as [`Self::tool`] does and hands each line of its standard output to `each`, so
    /// a list of any length is read whole; false when it cannot start or fails.
    pub(super) fn each_line(
        &self,
        program: &Path,
        arguments: &[&str],
        each: &mut dyn FnMut(&str),
    ) -> bool {
        let invocation =
            Invocation::new(program, tools::own_folder(program)).args(arguments.iter().copied());
        announce(&invocation, self.verbose);
        self.system
            .run_lines(&invocation, ErrorTo::Kept, each)
            .is_ok_and(|captured| captured.status.succeeded())
    }

    fn capture(&self, invocation: &Invocation) -> Option<Captured> {
        announce(invocation, self.verbose);
        self.system.run(invocation).ok()
    }
}

/// Whether the current folder is in an app, and whether its four keys read.
enum AppState {
    Outside,
    Broken(Failure),
    Found(App),
    /// An app with no `framebind-app.properties`: it has no Android half, and its Cargo
    /// workspace is its own folder.
    NoAndroid(NoAndroid),
}

/// What `doctor` reads of an app with no Android half.
struct NoAndroid {
    rust_workspace: PathBuf,
}

/// The app's Apple settings, `framebind-apple.properties`.
enum AppleState {
    /// The app has no such file: no Apple half.
    Missing,
    Settings(AppleSettings),
    Broken(Failure),
}

impl AppState {
    /// The app's Cargo workspace, when the app is known.
    fn rust_workspace(&self) -> Option<&Path> {
        match self {
            Self::Found(app) => Some(&app.rust_workspace),
            Self::NoAndroid(app) => Some(&app.rust_workspace),
            Self::Outside | Self::Broken(_) => None,
        }
    }
}

impl AppleState {
    /// The Apple platforms the file names; both when it cannot be read, so that its own row
    /// fails and the Apple rows still run.
    fn platforms(&self) -> Platforms {
        match self {
            Self::Missing => Platforms::NONE,
            Self::Settings(settings) => settings.platforms,
            Self::Broken(_) => Platforms {
                ios: true,
                mac: true,
                ..Platforms::NONE
            },
        }
    }
}

/// The app's desktop settings, `framebind-desktop.properties`.
enum DesktopState {
    /// The app has no such file: no desktop half.
    Missing,
    Settings(DesktopSettings),
    Broken(Failure),
}

impl DesktopState {
    /// The desktop platforms the file names; both when it cannot be read, as
    /// [`AppleState::platforms`] answers.
    fn platforms(&self) -> Platforms {
        match self {
            Self::Missing => Platforms::NONE,
            Self::Settings(settings) => settings.platforms,
            Self::Broken(_) => Platforms {
                linux: true,
                windows: true,
                ..Platforms::NONE
            },
        }
    }
}

/// The platforms an app builds for, from the files it holds: android with
/// `framebind-app.properties`, the rest from the Apple and the desktop settings; none outside an
/// app.
fn layout_platforms(
    system: &dyn System,
    located: Option<&Path>,
    apple: &AppleState,
    desktop: &DesktopState,
) -> Option<Platforms> {
    let folder = located?;
    let (apple, desktop) = (apple.platforms(), desktop.platforms());
    Some(Platforms {
        android: system.is_file(&folder.join(project::MANIFEST_FILE)),
        ios: apple.ios,
        mac: apple.mac,
        linux: desktop.linux,
        windows: desktop.windows,
    })
}

/// Runs every check, in the report's order. Only a current folder that cannot be read stops it
/// (exit 2); every other problem is a row.
pub(super) fn report(system: &dyn System, verbose: bool, offline: bool) -> Result<Report, Failure> {
    let located = project::locate(system)?;
    let app = app_state(system, located.as_deref())?;
    let apple = apple_state(system, located.as_deref());
    let desktop = desktop_state(system, located.as_deref());
    let cargo = tools::cargo(system);
    let machine = Machine {
        system,
        verbose,
        os: system.os(),
        rustup: tools::rustup(system, cargo.as_deref()),
        cargo,
        platforms: layout_platforms(system, located.as_deref(), &apple, &desktop),
    };
    let rust = rust_rows(&machine, &app);
    let mut rows = rust.rows;
    rows.push(if machine.android() {
        jdk_row(&machine)
    } else {
        Row::not_in_platforms(Check::Jdk, "android")
    });
    rows.extend(android_rows(&machine, &app));
    rows.extend(apple::rows(
        &machine,
        &rust.channel,
        &rust.installed_targets,
    ));
    rows.extend(linux::rows(&machine, || {
        toolchain_host(&machine, &rust.channel, rust.toolchain_ok)
    }));
    rows.extend(windows::rows(
        &machine,
        &rust.channel,
        &rust.installed_targets,
        || toolchain_host(&machine, &rust.channel, rust.toolchain_ok),
    ));
    rows.extend(registry_rows(&machine, offline));
    rows.extend(app_rows(&machine, &app, &rust.channel, rust.toolchain_ok));
    rows.extend(apple_settings_row(&apple));
    rows.extend(desktop_settings_row(&desktop));
    Ok(Report { rows })
}

/// The app's Apple settings, read where the app's files are.
fn apple_state(system: &dyn System, located: Option<&Path>) -> AppleState {
    let Some(folder) = located else {
        return AppleState::Missing;
    };
    match project::apple::read_apple(system, folder) {
        Ok(Some(settings)) => AppleState::Settings(settings),
        Ok(None) => AppleState::Missing,
        Err(failure) => AppleState::Broken(failure),
    }
}

/// The Apple settings row, for an app that has the file.
fn apple_settings_row(apple: &AppleState) -> Option<Row> {
    match apple {
        AppleState::Missing => None,
        AppleState::Settings(_) => Some(Row::ok(Check::AppleSettings, APPLE_KEYS_READABLE)),
        AppleState::Broken(failure) => Some(Row::fail(
            Check::AppleSettings,
            failure
                .message()
                .unwrap_or("framebind-apple.properties cannot be read"),
            hints::apple_settings(),
        )),
    }
}

/// The app's desktop settings, read where the app's files are.
fn desktop_state(system: &dyn System, located: Option<&Path>) -> DesktopState {
    let Some(folder) = located else {
        return DesktopState::Missing;
    };
    match project::desktop::read_desktop(system, folder) {
        Ok(Some(settings)) => DesktopState::Settings(settings),
        Ok(None) => DesktopState::Missing,
        Err(failure) => DesktopState::Broken(failure),
    }
}

/// The desktop settings row, for an app that has the file.
fn desktop_settings_row(desktop: &DesktopState) -> Option<Row> {
    match desktop {
        DesktopState::Missing => None,
        DesktopState::Settings(_) => Some(Row::ok(Check::DesktopSettings, DESKTOP_KEYS_READABLE)),
        DesktopState::Broken(failure) => Some(Row::fail(
            Check::DesktopSettings,
            failure
                .message()
                .unwrap_or("framebind-desktop.properties cannot be read"),
            hints::desktop_settings(),
        )),
    }
}

/// The app at or above the current folder (`located`: the folder of its first file). Its two
/// folders must exist: a tool cannot run in a Rust workspace that is not there, and the Gradle
/// root's files would read as missing, so a missing folder is the manifest row's failure and no
/// row runs a tool in it. An app with no `framebind-app.properties` has no Android half.
fn app_state(system: &dyn System, located: Option<&Path>) -> Result<AppState, Failure> {
    let Some(folder) = located else {
        return Ok(AppState::Outside);
    };
    if !system.is_file(&folder.join(project::MANIFEST_FILE)) {
        return Ok(AppState::NoAndroid(NoAndroid {
            rust_workspace: folder.to_path_buf(),
        }));
    }
    let app = match project::find(system) {
        Ok(app) => app,
        Err(failure) => return Ok(AppState::Broken(failure)),
    };
    for (folder, key) in [
        (&app.rust_workspace, "app.rust.workspace"),
        (&app.android_project, "app.android.project"),
    ] {
        if !is_folder(system, folder) {
            let sentence =
                format!("the folder {key} names in framebind-app.properties does not exist");
            return Ok(AppState::Broken(Failure::setup(sentence)));
        }
    }
    Ok(AppState::Found(app))
}

/// What the Rust rows found: the rows, whether the toolchain is installed (the app's version
/// check needs it too), the toolchain checked, and its installed targets, which the Android and
/// the Apple rows both read.
struct RustRows {
    rows: Vec<Row>,
    toolchain_ok: bool,
    channel: Channel,
    installed_targets: InstalledTargets,
}

/// The targets `rustup target list --installed` printed for the toolchain checked, or the
/// sentence of the warning that says why they were not read. One call serves every row that
/// needs them.
pub(super) type InstalledTargets = Result<Vec<String>, &'static str>;

/// The rustup, toolchain, Android targets, cargo and cargo-ndk rows.
fn rust_rows(machine: &Machine<'_>, app: &AppState) -> RustRows {
    let channel = channel(machine.system, app);
    let rustup = rustup_row(machine);
    let toolchain = toolchain_row(machine, channel.as_ref());
    let toolchain_ok = toolchain.level == Level::Ok;
    let channel = channel.unwrap_or_else(Channel::pin);
    let installed_targets = installed_targets(machine, &channel, toolchain_ok);
    let (targets, cargo_ndk) = if machine.android() {
        (
            targets_row(
                machine,
                Check::Targets,
                &channel,
                &installed_targets,
                &ANDROID_TARGETS,
            ),
            cargo_ndk_row(machine, &channel.name, toolchain_ok),
        )
    } else {
        (
            Row::not_in_platforms(Check::Targets, "android"),
            Row::not_in_platforms(Check::CargoNdk, "android"),
        )
    };
    let cargo = cargo_row(machine);
    RustRows {
        rows: vec![rustup, toolchain, targets, cargo, cargo_ndk],
        toolchain_ok,
        channel,
        installed_targets,
    }
}

/// The toolchain the Rust rows check: the tool's pin, or the one an app's
/// `rust-toolchain.toml` names. The app's channel is passed to rustup and never printed, so a
/// custom or host-suffixed name works as rustup and the build accept it.
pub(super) struct Channel {
    name: String,
    from_app: bool,
}

impl Channel {
    fn pin() -> Self {
        Self {
            name: RUST_VERSION.to_owned(),
            from_app: false,
        }
    }

    /// Whether this is the tool's pin, by name, wherever it was read: `--fix` installs the pin
    /// alone, passing the tool's own constant, so a channel read from a file never reaches
    /// rustup's arguments.
    pub(super) fn is_pin(&self) -> bool {
        self.name == RUST_VERSION
    }
}

/// The longest channel name the tool passes to rustup.
const MAX_CHANNEL_BYTES: usize = 64;

/// The toolchain the app's `rust-toolchain.toml` names (the nearest at or above its Rust
/// workspace, as rustup finds it), else the tool's pin; none when the file has no `channel`
/// line the tool reads (see [`channel_in`]).
fn channel(system: &dyn System, app: &AppState) -> Option<Channel> {
    let Some(workspace) = app.rust_workspace() else {
        return Some(Channel::pin());
    };
    let Some(file) = workspace
        .ancestors()
        .map(|folder| folder.join(TOOLCHAIN_FILE))
        .find(|file| system.is_file(file))
    else {
        return Some(Channel::pin());
    };
    let bytes = system.read(&file).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    text.lines().find_map(channel_in).map(|name| Channel {
        name: name.to_owned(),
        from_app: true,
    })
}

/// The value of a `channel = "<value>"` or `channel = '<value>'` line; a line scan, since the
/// tool parses no TOML. A value is read when it is 1 to [`MAX_CHANNEL_BYTES`] of rustup's
/// toolchain-name characters (ASCII letters, digits, `.`, `_` and `-`) and starts with a letter
/// or a digit, so it reaches rustup as one plain name: never a path, which rustup reads as a
/// custom toolchain's folder (a `RUSTUP_TOOLCHAIN` probe would then run that folder's `cargo`),
/// and never an option.
fn channel_in(line: &str) -> Option<&str> {
    let after_key = line.trim().strip_prefix("channel")?;
    let after_equals = after_key.trim_start().strip_prefix('=')?.trim_start();
    let quote = after_equals
        .chars()
        .next()
        .filter(|quote| matches!(quote, '"' | '\''))?;
    let (value, _) = after_equals[1..].split_once(quote)?;
    let plain = value.len() <= MAX_CHANNEL_BYTES
        && value.starts_with(|first: char| first.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
    plain.then_some(value)
}

/// Whether a line of `rustup toolchain list` names `channel`'s toolchain: its first word is
/// the channel, or the channel and a host triple (`1.101.0-aarch64-apple-darwin`). A word whose
/// rest starts with a digit is another toolchain (`nightly-2026-11-15-...` is not `nightly`).
fn names_toolchain(line: &str, channel: &str) -> bool {
    let Some(name) = line.split_whitespace().next() else {
        return false;
    };
    if name == channel {
        return true;
    }
    name.strip_prefix(channel)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|host| {
            host.contains('-') && host.starts_with(|first: char| first.is_ascii_alphabetic())
        })
}

fn rustup_row(machine: &Machine<'_>) -> Row {
    let Some(rustup) = &machine.rustup else {
        return Row::fail(Check::Rustup, "not found", hints::rustup(machine.os));
    };
    match machine.rust(rustup, &["--version"]) {
        Some(captured) if captured.status.succeeded() => {
            let lines = captured.output_lines();
            let version = lines
                .first()
                .and_then(|line| line.split_whitespace().nth(1))
                .filter(|version| is_version(version));
            Row::ok(Check::Rustup, version.unwrap_or("found"))
        }
        _ => Row::fail(
            Check::Rustup,
            "rustup --version failed",
            hints::rustup(machine.os),
        ),
    }
}

/// The app's channel is named by where it comes from, never by its value.
const APP_CHANNEL: &str = "the channel the app's rust-toolchain.toml names";

fn toolchain_row(machine: &Machine<'_>, channel: Option<&Channel>) -> Row {
    let Some(rustup) = &machine.rustup else {
        return Row::warn(Check::Toolchain, "not checked: needs rustup");
    };
    let Some(channel) = channel else {
        return Row::fail(
            Check::Toolchain,
            "the app's rust-toolchain.toml names no channel this tool reads",
            hints::toolchain_file(),
        );
    };
    let Some(captured) = machine
        .rust(rustup, &["toolchain", "list"])
        .filter(|captured| captured.status.succeeded())
    else {
        return Row::warn(
            Check::Toolchain,
            "not checked: rustup toolchain list failed",
        );
    };
    let installed = captured
        .output_lines()
        .iter()
        .any(|line| names_toolchain(line, &channel.name));
    let shown = if channel.from_app {
        APP_CHANNEL
    } else {
        channel.name.as_str()
    };
    if installed {
        return Row::ok(Check::Toolchain, shown);
    }
    let fix = if channel.from_app {
        hints::app_toolchain()
    } else {
        hints::toolchain(&channel.name)
    };
    let row = Row::fail(Check::Toolchain, format!("{shown} is not installed"), fix);
    if !channel.is_pin() {
        return row;
    }
    row.with_install(Install::Toolchain {
        rustup: rustup.clone(),
        targets: machine.new_toolchain_targets(),
    })
}

fn installed_targets(
    machine: &Machine<'_>,
    channel: &Channel,
    toolchain_ok: bool,
) -> InstalledTargets {
    let Some(rustup) = &machine.rustup else {
        return Err("not checked: needs rustup");
    };
    if !toolchain_ok {
        return Err("not checked: needs the Rust toolchain");
    }
    let arguments = [
        "target",
        "list",
        "--installed",
        "--toolchain",
        &channel.name,
    ];
    machine
        .rust(rustup, &arguments)
        .filter(|captured| captured.status.succeeded())
        .map(|captured| {
            captured
                .output_lines()
                .iter()
                .map(|line| line.trim().to_owned())
                .collect()
        })
        .ok_or("not checked: rustup target list failed")
}

/// The triple a toolchain is itself built for, or the sentence of the warning that says why it was
/// not read.
pub(super) type Host = Result<String, &'static str>;

/// The `host:` line of `rustc -vV` on the toolchain checked (`RUSTUP_TOOLCHAIN`, as the cargo-ndk
/// row's probe). A desktop app is built for this triple.
fn toolchain_host(machine: &Machine<'_>, channel: &Channel, toolchain_ok: bool) -> Host {
    if !toolchain_ok {
        return Err("not checked: needs the Rust toolchain");
    }
    let rustc = tools::rustc(machine.system, machine.cargo.as_deref())
        .ok_or("not checked: rustc not found")?;
    let invocation = machine
        .rust_invocation(&rustc, &["-vV"])
        .set("RUSTUP_TOOLCHAIN", &channel.name);
    machine
        .capture(&invocation)
        .and_then(|captured| tools::host_triple(&captured))
        .ok_or("not checked: rustc -vV named no host")
}

/// The row of the Rust targets `wanted` (Android's, Apple's or the MSVC one) of the toolchain
/// checked, read from `installed`.
pub(super) fn targets_row(
    machine: &Machine<'_>,
    check: Check,
    channel: &Channel,
    installed: &InstalledTargets,
    wanted: &[&'static str],
) -> Row {
    let installed = match installed {
        Ok(installed) => installed,
        Err(why) => return Row::warn(check, *why),
    };
    let missing: Vec<&'static str> = wanted
        .iter()
        .copied()
        .filter(|target| !installed.iter().any(|line| line == target))
        .collect();
    if missing.is_empty() {
        return Row::ok(check, names_list(wanted));
    }
    let fix = if channel.from_app {
        hints::app_targets(&missing)
    } else {
        hints::targets(&channel.name, &missing)
    };
    let row = Row::fail(check, format!("missing: {}", missing.join(", ")), fix);
    let rustup = match (&machine.rustup, channel.is_pin()) {
        (Some(rustup), true) => rustup,
        _ => return row,
    };
    row.with_install(Install::Targets {
        rustup: rustup.clone(),
        missing,
    })
}

/// `a and b`, or `a, b and c`.
pub(super) fn names_list(names: &[&str]) -> String {
    match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

fn cargo_row(machine: &Machine<'_>) -> Row {
    if machine.cargo.is_some() {
        Row::ok(Check::Cargo, "found")
    } else {
        Row::fail(Check::Cargo, "not found", hints::cargo(machine.os))
    }
}

/// cargo-ndk, asked through `cargo ndk --version` on the toolchain the toolchain row checked
/// (`RUSTUP_TOOLCHAIN`), so a missing default or override toolchain does not read as a missing
/// cargo-ndk.
fn cargo_ndk_row(machine: &Machine<'_>, channel: &str, toolchain_ok: bool) -> Row {
    let Some(cargo) = &machine.cargo else {
        return Row::warn(Check::CargoNdk, "not checked: needs cargo");
    };
    let pinned = channel == RUST_VERSION;
    // `cargo install` works only on a toolchain that is there or that `--fix` installs first
    // (the pin), and it writes to `<home>/.cargo/bin` (`CARGO_HOME` is read by neither this
    // tool nor the plugin), where cargo-ndk is found only when this cargo sits there too.
    let installable = (toolchain_ok || pinned) && in_cargo_home(machine.system, cargo);
    let fail = |found: String| {
        let row = Row::fail(Check::CargoNdk, found, hints::cargo_ndk());
        if !installable {
            return row;
        }
        row.with_install(Install::CargoNdk {
            cargo: cargo.clone(),
            toolchain: channel.to_owned(),
        })
    };
    if tools::cargo_ndk(machine.system, cargo).is_none() {
        return fail("not in cargo's folder".to_owned());
    }
    if !toolchain_ok {
        return Row::warn(Check::CargoNdk, "not checked: needs the Rust toolchain");
    }
    let invocation = machine
        .rust_invocation(cargo, &["ndk", "--version"])
        .set("RUSTUP_TOOLCHAIN", channel);
    let found = match machine.capture(&invocation) {
        Some(captured) if captured.status.succeeded() => {
            cargo_ndk_version(&String::from_utf8_lossy(&captured.output))
        }
        _ => return fail("cargo ndk --version failed".to_owned()),
    };
    match found {
        Some(version) if version == CARGO_NDK_VERSION => Row::ok(Check::CargoNdk, version),
        Some(version) => fail(format!("{version}; needs {CARGO_NDK_VERSION}")),
        None => fail("cargo ndk --version printed no version this tool reads".to_owned()),
    }
}

/// Whether `cargo` is in `<home>/.cargo/bin`, the folder `cargo install` writes to.
fn in_cargo_home(system: &dyn System, cargo: &Path) -> bool {
    tools::home(system)
        .is_some_and(|home| cargo.parent() == Some(home.join(".cargo").join("bin").as_path()))
}

/// The first `x.y.z` (three runs of digits joined by dots) in `text`: `cargo ndk --version`'s
/// output form is unchecked, and this Mac's cargo-ndk 4.1.2 prints `cargo-ndk 4.1.2`.
pub(super) fn cargo_ndk_version(text: &str) -> Option<String> {
    text.split(|character: char| !character.is_ascii_digit() && character != '.')
        .find_map(|token| {
            let parts: Vec<&str> = token.split('.').take(3).collect();
            let numeric = parts.len() == 3
                && parts
                    .iter()
                    .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
            numeric.then(|| parts.join("."))
        })
}

fn jdk_row(machine: &Machine<'_>) -> Row {
    let Some(java) = tools::java(machine.system) else {
        return Row::fail(Check::Jdk, "not found", hints::jdk(machine.os));
    };
    let Some(captured) = machine
        .tool(&java, &["-version"])
        .filter(|captured| captured.status.succeeded())
    else {
        return Row::fail(Check::Jdk, "java -version failed", hints::jdk(machine.os));
    };
    let major = captured
        .error_lines()
        .iter()
        .chain(captured.output_lines().iter())
        .find_map(|line| jdk_major(line));
    match major {
        Some(major) if major >= JDK_MAJOR => Row::ok(Check::Jdk, major.to_string()),
        Some(major) => Row::fail(
            Check::Jdk,
            format!("{major}; needs {JDK_MAJOR} or later"),
            hints::jdk(machine.os),
        ),
        None => Row::fail(
            Check::Jdk,
            "java -version printed no version this tool reads",
            hints::jdk(machine.os),
        ),
    }
}

/// The JDK's major version from a `java -version` line (`openjdk version "17.0.21.1"`): the
/// first number of the quoted version, or its second after `1.` (`"1.8.0_391"` is 8).
pub(super) fn jdk_major(line: &str) -> Option<u32> {
    let (_, after) = line.split_once("version \"")?;
    let (quoted, _) = after.split_once('"')?;
    let mut parts = quoted.split(['.', '-', '_', '+']);
    let first = parts.next()?;
    let major = if first == "1" { parts.next()? } else { first };
    major.parse().ok()
}

/// The SDK, command-line tools, packages, licences and device rows.
fn android_rows(machine: &Machine<'_>, app: &AppState) -> Vec<Row> {
    if !machine.android() {
        return [
            Check::Sdk,
            Check::CommandLineTools,
            Check::Packages,
            Check::Licences,
            Check::Device,
        ]
        .map(|check| Row::not_in_platforms(check, "android"))
        .into();
    }
    let gradle_root = match app {
        AppState::Found(app) => Some(app.android_project.as_path()),
        AppState::Outside | AppState::Broken(_) | AppState::NoAndroid(_) => None,
    };
    let (sdk_row, sdk) = sdk_row(machine, gradle_root);
    let Some(sdk) = sdk else {
        let not_checked = |check| Row::warn(check, "not checked: needs the Android SDK");
        return vec![
            sdk_row,
            not_checked(Check::CommandLineTools),
            not_checked(Check::Packages),
            not_checked(Check::Licences),
            device_row(machine, None),
        ];
    };
    let licences = licences_row(machine, &sdk);
    // sdkmanager installs a package only under an accepted licence, and `--fix` never accepts
    // one, so it offers no package while the licence row fails.
    let installer =
        tools::sdkmanager(machine.system, &sdk.folder).filter(|_| licences.level == Level::Ok);
    let packages = packages_row(machine, &sdk, installer);
    let needed = packages.level == Level::Fail || licences.level == Level::Fail;
    vec![
        sdk_row,
        command_line_tools_row(machine, &sdk.folder, needed),
        packages,
        licences,
        device_row(machine, Some(&sdk)),
    ]
}

/// The SDK row, and the SDK when its folder exists.
fn sdk_row(machine: &Machine<'_>, gradle_root: Option<&Path>) -> (Row, Option<Sdk>) {
    let sdk = match project::android_sdk(machine.system, gradle_root) {
        Ok(sdk) => sdk,
        Err(failure) => {
            // The fault is `sdk.dir` when `ANDROID_HOME` alone reads.
            let fix = if gradle_root.is_some() && project::android_sdk(machine.system, None).is_ok()
            {
                hints::sdk_dir().to_owned()
            } else {
                hints::sdk(machine.os)
            };
            let found = failure
                .message()
                .unwrap_or("the SDK's setting cannot be read");
            return (Row::fail(Check::Sdk, found, fix), None);
        }
    };
    let Some(sdk) = sdk else {
        let found = if gradle_root.is_some() {
            "neither sdk.dir in local.properties nor ANDROID_HOME is set"
        } else {
            "ANDROID_HOME is not set"
        };
        return (Row::fail(Check::Sdk, found, hints::sdk(machine.os)), None);
    };
    let (named, fix) = match sdk.source {
        SdkSource::AndroidHome => ("ANDROID_HOME", hints::sdk(machine.os)),
        SdkSource::LocalProperties => ("sdk.dir in local.properties", hints::sdk_dir().to_owned()),
    };
    if !is_folder(machine.system, &sdk.folder) {
        let found = format!("the folder {named} names does not exist");
        return (Row::fail(Check::Sdk, found, fix), None);
    }
    (Row::ok(Check::Sdk, format!("from {named}")), Some(sdk))
}

pub(super) fn is_folder(system: &dyn System, path: &Path) -> bool {
    system.exists(path) && !system.is_file(path)
}

/// `sdkmanager`: a warning when missing, a failure when a fix line of the packages or the
/// licences needs it.
fn command_line_tools_row(machine: &Machine<'_>, sdk: &Path, needed: bool) -> Row {
    if tools::sdkmanager(machine.system, sdk).is_some() {
        return Row::ok(
            Check::CommandLineTools,
            "sdkmanager is in the SDK's cmdline-tools/latest/bin; each sdkmanager line below \
             means that one",
        );
    }
    if needed {
        Row::fail(
            Check::CommandLineTools,
            "sdkmanager is missing, and a fix line below needs it",
            hints::command_line_tools(),
        )
    } else {
        Row::warn(
            Check::CommandLineTools,
            "sdkmanager is missing; only a missing SDK package or licence needs it",
        )
    }
}

/// One SDK package: `sdkmanager`'s name, its folder in the SDK, and the revision it must have
/// (none for the platform, whose revision is not its level, and platform-tools, which the tool
/// does not pin).
struct Package {
    name: String,
    folder: PathBuf,
    revision: Option<&'static str>,
}

fn sdk_packages() -> [Package; 4] {
    let platform = format!("android-{PLATFORM_LEVEL}");
    [
        Package {
            name: format!("platforms;{platform}"),
            folder: Path::new("platforms").join(&platform),
            revision: None,
        },
        Package {
            name: format!("build-tools;{BUILD_TOOLS_VERSION}"),
            folder: Path::new("build-tools").join(BUILD_TOOLS_VERSION),
            revision: Some(BUILD_TOOLS_VERSION),
        },
        Package {
            name: "platform-tools".to_owned(),
            folder: PathBuf::from("platform-tools"),
            revision: None,
        },
        Package {
            name: format!("ndk;{NDK_VERSION}"),
            folder: Path::new("ndk").join(NDK_VERSION),
            revision: Some(NDK_VERSION),
        },
    ]
}

/// The packages row; `installer` is the `sdkmanager` that `--fix` may run for the missing ones.
fn packages_row(machine: &Machine<'_>, sdk: &Sdk, installer: Option<PathBuf>) -> Row {
    let packages = sdk_packages();
    let mut problems = Vec::new();
    let mut to_install = Vec::new();
    for package in &packages {
        if let Some(problem) = package_problem(machine.system, &sdk.folder, package) {
            problems.push(problem);
            to_install.push(package.name.as_str());
        }
    }
    if problems.is_empty() {
        let names: Vec<&str> = packages
            .iter()
            .map(|package| package.name.as_str())
            .collect();
        return Row::ok(Check::Packages, names.join(", "));
    }
    let row = Row::fail(
        Check::Packages,
        problems.join("; "),
        hints::packages(&to_install),
    );
    let Some(sdkmanager) = installer else {
        return row;
    };
    row.with_install(Install::Packages {
        sdkmanager,
        source: sdk.source,
        names: to_install.into_iter().map(str::to_owned).collect(),
    })
}

/// What is wrong with `package` in the SDK at `sdk`, as a sentence; none when it is there at
/// its revision. The revision is `Pkg.Revision` of its `source.properties`, read with
/// `Properties`' rules, so `Pkg.Revision = x` (the NDK's) and `Pkg.Revision=x` (build-tools')
/// both read; a value without a version's shape is never printed.
fn package_problem(system: &dyn System, sdk: &Path, package: &Package) -> Option<String> {
    let name = &package.name;
    let file = sdk.join(&package.folder).join("source.properties");
    if !system.is_file(&file) {
        return Some(format!("{name} is missing"));
    }
    let revision = system.read(&file).ok().and_then(|bytes| {
        let text = String::from_utf8_lossy(&bytes);
        let properties = properties::parse(text.trim_start_matches('\u{feff}')).ok()?;
        properties
            .get(REVISION_KEY)
            .map(str::trim)
            .filter(|revision| is_version(revision))
            .map(str::to_owned)
    });
    match (revision, package.revision) {
        (None, _) => Some(format!("{name} has no revision this tool reads")),
        (Some(found), Some(pin)) if found != pin => Some(format!("{name} is revision {found}")),
        (Some(_), _) => None,
    }
}

fn licences_row(machine: &Machine<'_>, sdk: &Sdk) -> Row {
    let file = sdk.folder.join("licenses").join("android-sdk-license");
    if machine.system.is_file(&file) {
        Row::ok(Check::Licences, "licenses/android-sdk-license is there")
    } else {
        Row::fail(
            Check::Licences,
            "licenses/android-sdk-license is missing",
            hints::licences(),
        )
    }
}

/// What `adb devices` lists, by state; a device's serial is used to ask it and is never in the
/// report (`-v` shows each command line).
#[derive(Default)]
struct Devices {
    /// Each ready device's ABI and API level, as the row prints them.
    ready: Vec<String>,
    /// Each ready device the template does not run on, as the row prints it.
    refused: Vec<String>,
    unauthorized: usize,
    /// Devices in another state (`offline`, `no permissions`).
    other: usize,
}

/// The device row. `adb devices` starts an adb server when none runs, and that server keeps
/// running after the tool exits. The SDK's own adb runs only when `ANDROID_HOME` names the SDK:
/// `sdk.dir` is a line of the app's folder, and could name a program of whoever wrote the app.
fn device_row(machine: &Machine<'_>, sdk: Option<&Sdk>) -> Row {
    let from_app = sdk.filter(|sdk| sdk.source == SdkSource::LocalProperties);
    let own = if from_app.is_some() {
        project::android_sdk(machine.system, None).ok().flatten()
    } else {
        sdk.cloned()
    };
    let folder = own.as_ref().map(|sdk| sdk.folder.as_path());
    let Some(adb) = tools::adb(machine.system, folder) else {
        if from_app.is_some_and(|sdk| tools::adb_of(machine.system, &sdk.folder).is_some()) {
            return Row::warn(
                Check::Device,
                "not checked: only sdk.dir in local.properties names an adb, and doctor runs no \
                 program the app's folder names; set ANDROID_HOME or put adb on PATH",
            );
        }
        return Row::warn(
            Check::Device,
            "not checked: adb is not in the SDK's platform-tools or on PATH",
        );
    };
    let Some(listed) = device::list(
        machine.system,
        machine.verbose,
        &adb,
        tools::own_folder(&adb),
    ) else {
        return Row::warn(Check::Device, "not checked: adb devices failed");
    };
    let mut devices = Devices::default();
    for listed in listed {
        match listed.state {
            State::Ready => match ready_device(machine, &adb, &listed.serial) {
                Ok(text) => devices.ready.push(text),
                Err(text) => devices.refused.push(text),
            },
            State::Unauthorized => devices.unauthorized += 1,
            State::Other => devices.other += 1,
        }
    }
    device_verdict(&devices)
}

/// A device in state `device`: `Ok` with its ABI and API level when the template runs on it,
/// `Err` with what is wrong otherwise. Only an ABI of [`device::ABIS`] and a number are
/// printed.
fn ready_device(machine: &Machine<'_>, adb: &Path, serial: &str) -> Result<String, String> {
    let property = |name: &str| {
        device::property(
            machine.system,
            machine.verbose,
            adb,
            tools::own_folder(adb),
            serial,
            name,
        )
    };
    let abi = property(device::ABI_PROPERTY).and_then(|abi| device::abi_of(&abi));
    let api = property("ro.build.version.sdk").and_then(|api| api.parse::<u32>().ok());
    let abi_text = abi.unwrap_or("an ABI other than arm64-v8a or x86_64");
    match api {
        Some(level) if abi.is_some() && level >= MIN_SDK => Ok(format!("{abi_text}, API {level}")),
        Some(level) if level < MIN_SDK => Err(format!("{abi_text}, API {level} (below {MIN_SDK})")),
        Some(level) => Err(format!("{abi_text}, API {level}")),
        None => Err(format!("{abi_text}, an API level adb did not report")),
    }
}

fn device_verdict(devices: &Devices) -> Row {
    let mut parts = Vec::new();
    if !devices.ready.is_empty() {
        parts.push(format!(
            "{} ready: {}",
            devices.ready.len(),
            devices.ready.join("; ")
        ));
    }
    parts.extend(devices.refused.iter().cloned());
    if devices.unauthorized > 0 {
        parts.push(format!("{} unauthorized", devices.unauthorized));
    }
    if devices.other > 0 {
        parts.push(format!("{} offline or without permission", devices.other));
    }
    if devices.unauthorized > 0 {
        return Row::fail(
            Check::Device,
            parts.join("; "),
            hints::device_unauthorized(),
        );
    }
    if !devices.refused.is_empty() {
        return Row::fail(Check::Device, parts.join("; "), hints::device());
    }
    if parts.is_empty() {
        return Row::warn(
            Check::Device,
            "none connected (only framebind run needs one)",
        );
    }
    if devices.ready.is_empty() {
        parts.push("only framebind run needs one".to_owned());
        return Row::warn(Check::Device, parts.join("; "));
    }
    Row::ok(Check::Device, parts.join("; "))
}

/// One registry: its row, its host, and the URL `curl --head` asks at the tool's version. The
/// three URL forms (the crates.io sparse index entry of `framebind-core`, the host's POM on
/// Maven Central, the plugin marker's POM on the Plugin Portal) are unchecked: nothing is
/// published when this is written.
fn registries() -> [(Check, &'static str, String); 3] {
    let version = FRAMEWORK_VERSION;
    [
        (
            Check::CratesIo,
            "index.crates.io",
            "https://index.crates.io/fr/am/framebind-core".to_owned(),
        ),
        (
            Check::MavenCentral,
            "repo1.maven.org",
            format!(
                "https://repo1.maven.org/maven2/dev/framebind/host/{version}/host-{version}.pom"
            ),
        ),
        (
            Check::PluginPortal,
            "plugins.gradle.org",
            format!(
                "https://plugins.gradle.org/m2/dev/framebind/app/dev.framebind.app.gradle.plugin/\
                 {version}/dev.framebind.app.gradle.plugin-{version}.pom"
            ),
        ),
    ]
}

/// Each registry is a warning when not reachable (a proxy or an offline machine); skipped by
/// `--offline`, and "not checked" without `curl`.
fn registry_rows(machine: &Machine<'_>, offline: bool) -> Vec<Row> {
    if offline {
        return vec![Row::warn(Check::Registries, "not checked (--offline)")];
    }
    let Some(curl) = tools::curl(machine.system) else {
        return vec![Row::warn(
            Check::Registries,
            "not checked: curl is not on PATH",
        )];
    };
    let timeout = (REGISTRY_TIMEOUT_MS / 1000).to_string();
    registries()
        .into_iter()
        .map(|(check, host, url)| {
            let arguments = [
                "--head",
                "--fail",
                // The Plugin Portal answers for a file it does not have with a redirect.
                "--location",
                "--max-time",
                timeout.as_str(),
                url.as_str(),
            ];
            let code = machine
                .tool(&curl, &arguments)
                .and_then(|captured| captured.status.code);
            registry_row(check, host, code)
        })
        .collect()
}

/// The row of one registry from `curl`'s exit code: 0 reached; 22 (`--fail` on an HTTP error,
/// such as a 404 before publication) the host answered without the file; any other code or
/// none, not reached.
fn registry_row(check: Check, host: &str, code: Option<i32>) -> Row {
    match code {
        Some(0) => Row::ok(check, "reachable"),
        Some(CURL_HTTP_ERROR) => Row::warn(
            check,
            format!("{host} answered, but has no Framebind {FRAMEWORK_VERSION}"),
        ),
        _ => Row::warn(
            check,
            format!(
                "not reachable: Gradle and Cargo need to reach {host}; check the proxy settings \
                 of both"
            ),
        ),
    }
}

/// `curl`'s exit code when `--fail` meets an HTTP error status.
const CURL_HTTP_ERROR: i32 = 22;

/// The version, manifest and wrapper rows inside an app; none outside one.
fn app_rows(
    machine: &Machine<'_>,
    app: &AppState,
    channel: &Channel,
    toolchain_ok: bool,
) -> Vec<Row> {
    match app {
        AppState::Outside => Vec::new(),
        AppState::Broken(failure) => {
            let not_checked = |check| {
                Row::warn(
                    check,
                    "not checked: needs the four keys of framebind-app.properties",
                )
            };
            let found = failure
                .message()
                .unwrap_or("framebind-app.properties cannot be read");
            vec![
                not_checked(Check::AppVersion),
                Row::fail(Check::AppManifest, found, hints::manifest()),
                not_checked(Check::AppWrapper),
            ]
        }
        AppState::Found(app) => vec![
            app_version_row(machine, app, channel, toolchain_ok),
            Row::ok(Check::AppManifest, KEYS_READABLE),
            wrapper_row(machine, app),
        ],
        AppState::NoAndroid(_) => [Check::AppVersion, Check::AppManifest, Check::AppWrapper]
            .map(|check| Row::not_in_platforms(check, "android"))
            .into(),
    }
}

/// The version check of `build`, as a row: a failed `cargo pkgid` (no lock, crates not
/// fetched) is a row with `cargo fetch` as its fix, never the end of the report.
fn app_version_row(machine: &Machine<'_>, app: &App, channel: &Channel, toolchain_ok: bool) -> Row {
    let Some(cargo) = &machine.cargo else {
        return Row::warn(Check::AppVersion, "not checked: needs cargo");
    };
    if !toolchain_ok {
        return Row::warn(Check::AppVersion, "not checked: needs the Rust toolchain");
    }
    let crate_found = match version::crate_version(
        machine.system,
        machine.verbose,
        cargo,
        &app.rust_workspace,
        Some(&channel.name),
    ) {
        Ok(found) => found,
        Err(failure) => {
            let found = failure.message().unwrap_or("cargo pkgid failed");
            return Row::fail(Check::AppVersion, found, hints::cargo_fetch());
        }
    };
    let plugin_found =
        match version::plugin_version_or_included(machine.system, &app.android_project) {
            Ok(PluginVersion::Line(found)) => found,
            Ok(PluginVersion::Included) => return included_plugin_row(&crate_found),
            Err(failure) => {
                let found = failure
                    .message()
                    .unwrap_or("the plugin line cannot be read");
                return Row::fail(Check::AppVersion, found, hints::plugin_line());
            }
        };
    let tool = FRAMEWORK_VERSION;
    if crate_found == tool && plugin_found == tool {
        Row::ok(Check::AppVersion, format!("Framebind {tool}"))
    } else if crate_found == plugin_found {
        Row::fail(
            Check::AppVersion,
            format!("this app uses Framebind {crate_found}; this tool is {tool}"),
            hints::tool_version(&crate_found),
        )
    } else {
        Row::fail(
            Check::AppVersion,
            format!("framebind-android is {crate_found} and the plugin line names {plugin_found}"),
            hints::one_version(),
        )
    }
}

/// The version row of an app whose Gradle root builds the plugin from an included build (the
/// framework's own apps): the plugin's version is that tree's, so only the crate's is compared.
fn included_plugin_row(crate_found: &str) -> Row {
    let tool = FRAMEWORK_VERSION;
    if crate_found == tool {
        Row::ok(Check::AppVersion, INCLUDED_PLUGIN)
    } else {
        Row::fail(
            Check::AppVersion,
            format!("this app uses Framebind {crate_found}; this tool is {tool}"),
            hints::tool_version(crate_found),
        )
    }
}

/// The version row's text when the plugin comes from an included build.
const INCLUDED_PLUGIN: &str =
    "the plugin comes from an included build, so its version is that tree's";

/// `gradlew` that runs on macOS and Linux, `gradlew.bat` that exists on Windows.
fn wrapper_row(machine: &Machine<'_>, app: &App) -> Row {
    let name = tools::batch_name(machine.os, "gradlew");
    if tools::gradlew(machine.system, &app.android_project).is_some() {
        let found = if machine.os == Os::Windows {
            format!("{name} is there")
        } else {
            format!("{name} is executable")
        };
        return Row::ok(Check::AppWrapper, found);
    }
    let path = app.android_project.join(&name);
    if machine.os != Os::Windows && machine.system.is_file(&path) {
        return Row::fail(
            Check::AppWrapper,
            "gradlew in the folder app.android.project names is not executable",
            hints::wrapper_mode(),
        );
    }
    Row::fail(
        Check::AppWrapper,
        format!("the folder app.android.project names has no {name}"),
        hints::wrapper_missing(machine.os),
    )
}
