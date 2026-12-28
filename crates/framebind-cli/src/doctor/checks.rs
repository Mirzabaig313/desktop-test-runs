//! The checks of `framebind doctor`, one function per row.
//!
//! A check that needs a part another row reports missing is a warning, not a second failure. A
//! value from a file or a tool is printed only when it looks like a version or is one of a fixed
//! set.
//!
//! `doctor` may run in a project somebody else wrote, so no file of the project decides which
//! program runs. Tools run in their own folder ([`tools::own_folder`]). An SDK that only
//! `local.properties` names provides no program. `cargo pkgid`, which needs the project's folder,
//! gets its toolchain by name.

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

/// For `curl --max-time`, for each registry.
const REGISTRY_TIMEOUT_MS: u32 = 10_000;

/// Its `channel` names the app's toolchain.
const TOOLCHAIN_FILE: &str = "rust-toolchain.toml";

/// The revision in a package's `source.properties`.
const REVISION_KEY: &str = "Pkg.Revision";

/// Not "valid": the Gradle plugin checks the rest of the file.
const KEYS_READABLE: &str = "app.android.id, app.android.project, app.android.module and \
                             app.rust.workspace are readable";

const APPLE_KEYS_READABLE: &str = "apple.platforms, apple.id, apple.name, apple.team and \
                                   apple.crate are readable";

const DESKTOP_KEYS_READABLE: &str = "desktop.platforms, desktop.crate, desktop.title and \
                                     desktop.id are readable";

/// The machine as the checks see it.
pub(super) struct Machine<'a> {
    pub(super) system: &'a dyn System,
    verbose: bool,
    pub(super) os: Os,
    cargo: Option<PathBuf>,
    rustup: Option<PathBuf>,
    /// The app's platforms. `None` outside an app, where every row runs.
    platforms: Option<Platforms>,
}

impl Machine<'_> {
    /// Whether the app is for Android. This and the next four are true outside an app.
    pub(super) fn android(&self) -> bool {
        self.platforms.is_none_or(|platforms| platforms.android)
    }

    pub(super) fn ios(&self) -> bool {
        self.platforms.is_none_or(|platforms| platforms.ios)
    }

    pub(super) fn mac(&self) -> bool {
        self.platforms.is_none_or(|platforms| platforms.mac)
    }

    pub(super) fn apple(&self) -> bool {
        self.platforms.is_none_or(Platforms::apple)
    }

    pub(super) fn linux(&self) -> bool {
        self.platforms.is_none_or(|platforms| platforms.linux)
    }

    pub(super) fn windows(&self) -> bool {
        self.platforms.is_none_or(|platforms| platforms.windows)
    }

    /// The Apple targets the app needs, or all of them outside an app.
    pub(super) fn apple_targets(&self) -> Vec<&'static str> {
        match self.platforms {
            None => APPLE_TARGETS.to_vec(),
            Some(platforms) => apple_targets(platforms.ios, platforms.mac),
        }
    }

    /// The targets to install with a new toolchain.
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

    /// Runs a Rust tool. `None` when it cannot start.
    fn rust(&self, program: &Path, arguments: &[&str]) -> Option<Captured> {
        self.capture(&self.rust_invocation(program, arguments))
    }

    fn rust_invocation(&self, program: &Path, arguments: &[&str]) -> Invocation {
        tools::rust_probe(self.system, program, tools::own_folder(program))
            .args(arguments.iter().copied())
    }

    /// Runs any other tool. `None` when it cannot start.
    pub(super) fn tool(&self, program: &Path, arguments: &[&str]) -> Option<Captured> {
        let invocation =
            Invocation::new(program, tools::own_folder(program)).args(arguments.iter().copied());
        self.capture(&invocation)
    }

    /// Hands each line of a tool's output to `each`. Returns whether the tool succeeded.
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

/// The app around the current folder.
enum AppState {
    Outside,
    Broken(Failure),
    Found(App),
    /// An app without `framebind-app.properties`.
    NoAndroid(NoAndroid),
}

/// Its Cargo workspace is the app's own folder.
struct NoAndroid {
    rust_workspace: PathBuf,
}

/// What was read from `framebind-apple.properties`.
enum AppleState {
    /// The app has no such file.
    Missing,
    Settings(AppleSettings),
    Broken(Failure),
}

impl AppState {
    /// The app's Cargo workspace, when it is known.
    fn rust_workspace(&self) -> Option<&Path> {
        match self {
            Self::Found(app) => Some(&app.rust_workspace),
            Self::NoAndroid(app) => Some(&app.rust_workspace),
            Self::Outside | Self::Broken(_) => None,
        }
    }
}

impl AppleState {
    /// Both platforms when the file cannot be read, so the Apple rows still run.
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

/// What was read from `framebind-desktop.properties`.
enum DesktopState {
    /// The app has no such file.
    Missing,
    Settings(DesktopSettings),
    Broken(Failure),
}

impl DesktopState {
    /// Both platforms when the file cannot be read, so the desktop rows still run.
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

/// The app's platforms, from the settings files it has. `None` outside an app.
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

/// Runs every check. A problem is a row of the report. Only a current folder that cannot be read is
/// an error.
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

/// The app in the folder `located`. Its workspace and its Gradle root must exist, since the checks
/// run tools there.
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

/// The Rust rows, and what other rows need from them.
struct RustRows {
    rows: Vec<Row>,
    toolchain_ok: bool,
    channel: Channel,
    installed_targets: InstalledTargets,
}

/// The installed targets of the toolchain, or the text of the warning when they were not read.
pub(super) type InstalledTargets = Result<Vec<String>, &'static str>;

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

/// The toolchain the Rust rows check: the one the app's `rust-toolchain.toml` names, else the
/// pinned one. The app's channel is passed to rustup and never printed.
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

    /// `--fix` installs only the pinned toolchain, so no name from a file reaches `rustup toolchain
    /// install`.
    pub(super) fn is_pin(&self) -> bool {
        self.name == RUST_VERSION
    }
}

const MAX_CHANNEL_BYTES: usize = 64;

/// Reads the nearest `rust-toolchain.toml` at or above the workspace, as rustup does. `None` when
/// its `channel` cannot be read.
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

/// The value of a `channel = "..."` line.
///
/// Only the characters of a plain name are taken. rustup reads a path as a folder of programs,
/// which would then run here.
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

/// Whether a line of `rustup toolchain list` names `channel`, alone or followed by a host triple.
/// `nightly-2026-11-15-...` is not `nightly`.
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

/// Printed in place of the channel's name.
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

/// The toolchain's own triple, or the text of the warning when it was not read.
pub(super) type Host = Result<String, &'static str>;

/// Asks `rustc -vV` of the toolchain that is checked. A desktop app is built for this triple.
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

/// The row for the Rust targets `wanted`.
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

/// Runs `cargo ndk --version` on the toolchain of the toolchain row. Otherwise a missing default
/// toolchain would look like a missing cargo-ndk.
fn cargo_ndk_row(machine: &Machine<'_>, channel: &str, toolchain_ok: bool) -> Row {
    let Some(cargo) = &machine.cargo else {
        return Row::warn(Check::CargoNdk, "not checked: needs cargo");
    };
    let pinned = channel == RUST_VERSION;
    // `cargo install` writes to `<home>/.cargo/bin`, and cargo-ndk is looked for beside cargo. It
    // also needs a toolchain that is installed, or that `--fix` installs first.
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

/// Whether `cargo` is in the folder `cargo install` writes to.
fn in_cargo_home(system: &dyn System, cargo: &Path) -> bool {
    tools::home(system)
        .is_some_and(|home| cargo.parent() == Some(home.join(".cargo").join("bin").as_path()))
}

/// The first `x.y.z` in `text`. Version 4.1.2 prints `cargo-ndk 4.1.2`.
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

/// The major version in a line such as `openjdk version "17.0.21.1"`. Java 8 calls itself `1.8.0`.
pub(super) fn jdk_major(line: &str) -> Option<u32> {
    let (_, after) = line.split_once("version \"")?;
    let (quoted, _) = after.split_once('"')?;
    let mut parts = quoted.split(['.', '-', '_', '+']);
    let first = parts.next()?;
    let major = if first == "1" { parts.next()? } else { first };
    major.parse().ok()
}

/// The rows about the Android SDK and the attached devices.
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
    // sdkmanager installs only under an accepted licence, and `--fix` accepts none.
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

/// The SDK is returned when its folder exists.
fn sdk_row(machine: &Machine<'_>, gradle_root: Option<&Path>) -> (Row, Option<Sdk>) {
    let sdk = match project::android_sdk(machine.system, gradle_root) {
        Ok(sdk) => sdk,
        Err(failure) => {
            // When `ANDROID_HOME` alone can be read, `sdk.dir` is at fault.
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

/// `needed`: a fix line of another row runs `sdkmanager`.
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

/// An SDK package. `revision` is `None` when the tool does not pin it.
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

/// `installer` is the `sdkmanager` that `--fix` may run.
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

/// What is wrong with `package`, if anything.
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

/// The attached devices, by state. Serials are not printed.
#[derive(Default)]
struct Devices {
    /// ABI and API level of each device an app runs on.
    ready: Vec<String>,
    /// The same for each device an app does not run on.
    refused: Vec<String>,
    unauthorized: usize,
    /// In another state, such as `offline` or `no permissions`.
    other: usize,
}

/// The adb of an SDK that only `sdk.dir` names is not run, since that is a file of the app. `adb
/// devices` starts a server that outlives the tool.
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

/// ABI and API level of a ready device. An error when an app does not run on it.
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

/// Each registry with its host and the URL `curl` asks for: the crates.io index entry of
/// `framebind-core`, and the POMs of the host and the Gradle plugin. The URLs are not checked
/// against a published version.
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

/// One row for each registry. An unreachable one is a warning, since a build may work offline.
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
                // The Plugin Portal answers with a redirect for a file it does not have.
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

/// The row for `curl`'s exit code.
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

/// `curl --fail` exits with it when the server answers with an error.
const CURL_HTTP_ERROR: i32 = 22;

/// The rows about the app's own files. None outside an app.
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

/// The version check of `build` as a row. `cargo pkgid` fails when there is no lock or the crates
/// are not fetched.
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

/// The plugin is built from the same tree, so only the crate's version is compared.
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

const INCLUDED_PLUGIN: &str =
    "the plugin comes from an included build, so its version is that tree's";

/// On Windows `gradlew.bat` only has to exist.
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
