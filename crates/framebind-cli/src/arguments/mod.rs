//! The command line, `framebind [-v] <command> [options]`.
//!
//! `-v`, `--help` and `--version` work anywhere before `--`. What follows `--` goes to Gradle
//! unchanged, and only `build` takes it. A refusal never quotes the argument, so nothing the user
//! typed is printed back.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::slice;

use crate::exit::Failure;

/// Printed below every refusal of the arguments.
pub(crate) const USAGE: &str = "usage: framebind [-v] <doctor|create|build|run|add> [options]; \
                                framebind --help lists the options of each command";

pub(crate) const HELP: &str = concat!(
    "framebind ",
    env!("CARGO_PKG_VERSION"),
    ": creates, checks, builds and runs a Framebind app\n",
    "\n",
    "usage: framebind [-v] <doctor|create|build|run|add> [options]\n",
    "\n",
    "commands:\n",
    "  doctor [--fix] [--offline]\n",
    "      checks this machine and, inside an app's folder, the app\n",
    "  create <folder> [--id <application id>] [--name <label>] [--platforms <list>] [--offline]\n",
    "      writes a new app into <folder>; --platforms takes android, ios, mac, linux and windows",
    " joined by commas (all five by default)\n",
    "  build [debug|release] [--abi arm64-v8a|x86_64|all|device] [--allow-screenshots]",
    " [-- <Gradle arguments>]\n",
    "      builds the app's APK\n",
    "  build ios|ios-sim|mac [debug|release] [--sign <identity> [--profile <file>]]\n",
    "      builds the app for an iPhone (.ipa), the iOS Simulator (.zip) or the Mac (.app), on a Mac;",
    " ad hoc signed unless --sign is given (an iPhone takes --sign with --profile, a Mac --sign",
    " alone)\n",
    "  build linux [debug|release] [--exec <path>] [--sign <key>] [--allow-screenshots]\n",
    "      builds the app for Linux, on Linux: a folder with the program and its desktop entry, and for a",
    " release an archive of it; --exec is the path the program will be installed at (without it",
    " a release names the program alone); --sign writes a release's signature beside the archive, with",
    " your GnuPG key of that name\n",
    "  build windows [debug|release] [--sign <certificate>] [--allow-screenshots]\n",
    "      builds the app for Windows, on Windows: a folder with the program, and for a release a .zip of",
    " it; --sign signs a release with the certificate of that name, or with that thumbprint, in your",
    " certificate store\n",
    "  run [debug|release] [--device <serial>]\n",
    "      builds, installs and starts the app on an Android device, then follows its log\n",
    "  run ios|ios-sim|mac [debug|release] [--device <id>] [--sign <identity> [--profile <file>]]\n",
    "      builds the app and runs it on a connected iPhone (needs --sign and --profile), in the booted",
    " iOS Simulator, or on this Mac, then follows its log; --device names an iPhone or a simulator\n",
    "  run linux|windows [debug|release] [--check]\n",
    "      builds the app and starts it on this machine with its log on the terminal; --check starts it,",
    " waits for a frame and for rest, and ends\n",
    "  add <crate> [cargo add options]\n",
    "  add --plugin <folder>\n",
    "      adds a Rust package, or a plugin package from a local folder; a package whose name ends in\n",
    "      -apple or -desktop goes to the app's crate of that platform\n",
    "\n",
    "options:\n",
    "  -v           prints each command line before it runs\n",
    "  --version    prints the tool's version and the versions it pins\n",
    "  --help       prints this text\n",
    "\n",
    "exit codes: 0 done, 1 a step failed, 2 setup is missing or wrong, 64 bad arguments\n",
);

const SEPARATOR: &str = "--";
const VERBOSE: &str = "-v";
const HELP_OPTION: &str = "--help";
const VERSION_OPTION: &str = "--version";
const PLUGIN_OPTION: &str = "--plugin";

/// In the order of `--help`.
const COMMANDS: [&str; 5] = ["doctor", "create", "build", "run", "add"];

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Request {
    /// `-v`: print each command line before it runs.
    pub(crate) verbose: bool,
    pub(crate) action: Action,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Help,
    Version,
    Command(Command),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Doctor(DoctorOptions),
    Create(CreateOptions),
    Build(BuildOptions),
    Run(RunOptions),
    Add(AddOptions),
}

/// `doctor [--fix] [--offline]`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct DoctorOptions {
    /// Offer to install what is missing.
    pub(crate) fix: bool,
    /// Skip the registry checks.
    pub(crate) offline: bool,
}

/// `create <folder> [--id <id>] [--name <label>] [--platforms <list>] [--offline]`. `create` checks
/// the values.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CreateOptions {
    pub(crate) folder: PathBuf,
    pub(crate) id: Option<String>,
    pub(crate) name: Option<String>,
    /// As given: words such as `ios`, joined by commas.
    pub(crate) platforms: Option<String>,
    /// Leave `Cargo.lock` to the first build.
    pub(crate) offline: bool,
}

/// The build type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Profile {
    #[default]
    Debug,
    Release,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Abi {
    #[default]
    Arm64V8a,
    X86_64,
    /// Both of the above.
    All,
    /// The one the attached device has.
    Device,
}

impl Abi {
    fn from_word(word: &str) -> Option<Self> {
        match word {
            "arm64-v8a" => Some(Self::Arm64V8a),
            "x86_64" => Some(Self::X86_64),
            "all" => Some(Self::All),
            "device" => Some(Self::Device),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Platform {
    #[default]
    Android,
    /// An `.ipa` for the iPhone.
    Ios,
    /// A `.zip` for the iOS Simulator.
    IosSim,
    /// A Mac `.app`.
    Mac,
    /// A folder, and for a release an archive of it.
    Linux,
    /// A folder, and for a release a `.zip` of it.
    Windows,
}

impl Platform {
    fn from_word(word: &str) -> Option<Self> {
        match word {
            "ios" => Some(Self::Ios),
            "ios-sim" => Some(Self::IosSim),
            "mac" => Some(Self::Mac),
            "linux" => Some(Self::Linux),
            "windows" => Some(Self::Windows),
            _ => None,
        }
    }
}

/// The options of `build`. [`check_platform_options`] says which go with which platform. `Debug`
/// leaves out the identity's name.
#[derive(Default, PartialEq, Eq)]
pub(crate) struct BuildOptions {
    pub(crate) platform: Platform,
    pub(crate) profile: Profile,
    pub(crate) abi: Abi,
    pub(crate) allow_screenshots: bool,
    /// Everything after `--`.
    pub(crate) gradle_arguments: Vec<String>,
    /// `--sign`: the name of the signing identity, the certificate or the key.
    pub(crate) sign: Option<String>,
    pub(crate) provisioning_profile: Option<PathBuf>,
    /// `--exec`: where a Linux package installs the program. Checked by [`is_exec_path`].
    pub(crate) exec: Option<String>,
}

/// The options of `run`. `Debug` leaves out the names of the device and the identity.
#[derive(Default, PartialEq, Eq)]
pub(crate) struct RunOptions {
    pub(crate) platform: Platform,
    pub(crate) profile: Profile,
    /// `--device`: an Android serial, an iPhone's name or identifier, or a simulator's UDID.
    pub(crate) device: Option<String>,
    /// As in [`BuildOptions`].
    pub(crate) sign: Option<String>,
    /// As in [`BuildOptions`].
    pub(crate) provisioning_profile: Option<PathBuf>,
    /// `--check`: end once the app has drawn a frame and come to rest.
    pub(crate) check: bool,
}

impl RunOptions {
    /// The build a run starts with.
    pub(crate) fn build_options(&self) -> BuildOptions {
        BuildOptions {
            platform: self.platform,
            profile: self.profile,
            sign: self.sign.clone(),
            provisioning_profile: self.provisioning_profile.clone(),
            ..BuildOptions::default()
        }
    }
}

impl std::fmt::Debug for RunOptions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RunOptions")
            .field("platform", &self.platform)
            .field("profile", &self.profile)
            .field("device", &self.device.as_ref().map(|_| "<device>"))
            .field("sign", &self.sign.as_ref().map(|_| "<identity>"))
            .field("provisioning_profile", &self.provisioning_profile)
            .field("check", &self.check)
            .finish()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AddOptions {
    /// The options go to `cargo add` unchanged, except for the tool's own `-v`, `--help` and
    /// `--version`.
    Crate {
        name: String,
        cargo_arguments: Vec<String>,
    },
    Plugin {
        folder: PathBuf,
    },
}

impl std::fmt::Debug for BuildOptions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BuildOptions")
            .field("platform", &self.platform)
            .field("profile", &self.profile)
            .field("abi", &self.abi)
            .field("allow_screenshots", &self.allow_screenshots)
            .field("gradle_arguments", &self.gradle_arguments)
            .field("sign", &self.sign.as_ref().map(|_| "<identity>"))
            .field("provisioning_profile", &self.provisioning_profile)
            .field("exec", &self.exec)
            .finish()
    }
}

pub(crate) fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Request, Failure> {
    let (before, after) = split_at_separator(utf8(arguments)?);
    let mut verbose = false;
    let mut help = false;
    let mut version = false;
    let mut rest = Vec::with_capacity(before.len());
    for word in before {
        match word.as_str() {
            VERBOSE => verbose = true,
            HELP_OPTION => help = true,
            VERSION_OPTION => version = true,
            _ => rest.push(word),
        }
    }
    let action = if help {
        Action::Help
    } else if version {
        Action::Version
    } else {
        Action::Command(command(&rest, after)?)
    };
    Ok(Request { verbose, action })
}

fn utf8(arguments: impl IntoIterator<Item = OsString>) -> Result<Vec<String>, Failure> {
    arguments
        .into_iter()
        .map(|argument| {
            argument
                .into_string()
                .map_err(|_| Failure::bad_arguments("arguments must be UTF-8"))
        })
        .collect()
}

fn split_at_separator(mut words: Vec<String>) -> (Vec<String>, Option<Vec<String>>) {
    match words.iter().position(|word| word == SEPARATOR) {
        Some(index) => {
            let after = words.split_off(index + 1);
            words.truncate(index);
            (words, Some(after))
        }
        None => (words, None),
    }
}

fn command(words: &[String], after: Option<Vec<String>>) -> Result<Command, Failure> {
    let Some((name, options)) = words.split_first() else {
        return Err(Failure::bad_arguments("no command given"));
    };
    match (name.as_str(), after) {
        ("build", after) => build(options, after.unwrap_or_default()).map(Command::Build),
        (name, Some(_)) if COMMANDS.contains(&name) => Err(Failure::bad_arguments(format!(
            "framebind {name} takes no arguments after --"
        ))),
        ("doctor", None) => doctor(options).map(Command::Doctor),
        ("create", None) => create(options).map(Command::Create),
        ("run", None) => run(options).map(Command::Run),
        ("add", None) => add(options).map(Command::Add),
        _ => Err(Failure::bad_arguments(
            "the command is not one of doctor, create, build, run or add",
        )),
    }
}

struct Spec {
    command: &'static str,
    flags: &'static [&'static str],
    values: &'static [&'static str],
}

/// One argument. The option names come from the [`Spec`].
enum Word {
    Flag(&'static str),
    Value(&'static str, String),
    Positional(String),
}

const DOCTOR: Spec = Spec {
    command: "doctor",
    flags: &["--fix", "--offline"],
    values: &[],
};

const CREATE: Spec = Spec {
    command: "create",
    flags: &["--offline"],
    values: &["--id", "--name", "--platforms"],
};

const BUILD: Spec = Spec {
    command: "build",
    flags: &["--allow-screenshots"],
    values: &["--abi", "--sign", "--profile", "--exec"],
};

const RUN: Spec = Spec {
    command: "run",
    flags: &["--check"],
    values: &["--device", "--sign", "--profile"],
};

/// The refusal of `framebind create ""`.
fn empty_argument() -> Failure {
    Failure::bad_arguments("an argument is empty")
}

/// Names only the command, never the argument.
fn not_taken(command: &str) -> Failure {
    Failure::bad_arguments(format!("an argument is not one framebind {command} takes"))
}

/// Splits a command's arguments by its [`Spec`] and refuses unknown, empty and repeated ones.
fn words(spec: &Spec, options: &[String]) -> Result<Vec<Word>, Failure> {
    let mut found = Vec::with_capacity(options.len());
    let mut seen: Vec<&'static str> = Vec::new();
    let mut rest = options.iter();
    while let Some(option) = rest.next() {
        let word = if option.starts_with('-') {
            option_word(spec, option, &mut rest)?
        } else if option.is_empty() {
            return Err(empty_argument());
        } else {
            Word::Positional(option.clone())
        };
        if let Word::Flag(name) | Word::Value(name, _) = word {
            if seen.contains(&name) {
                return Err(Failure::bad_arguments(format!(
                    "{name} is given more than once"
                )));
            }
            seen.push(name);
        }
        found.push(word);
    }
    Ok(found)
}

/// Reads `--name`, `--name value` or `--name=value`.
///
/// A separate value may not start with `-`, so `--id --offline` is a missing value. A bare `-` is
/// allowed, as `codesign` takes it for ad hoc signing. An identity that starts with `--` would
/// become an option of `codesign`, so `--sign` refuses it in either form.
fn option_word(
    spec: &Spec,
    option: &str,
    rest: &mut slice::Iter<'_, String>,
) -> Result<Word, Failure> {
    let (name, inline) = match option.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (option, None),
    };
    if let Some(flag) = spec.flags.iter().find(|flag| **flag == name) {
        return match inline {
            None => Ok(Word::Flag(flag)),
            Some(_) => Err(Failure::bad_arguments(format!("{flag} takes no value"))),
        };
    }
    let Some(key) = spec.values.iter().find(|key| **key == name) else {
        return Err(not_taken(spec.command));
    };
    let value = match inline {
        Some(value) => value,
        None => match rest.next() {
            Some(value) if !value.starts_with('-') || value == "-" => value.as_str(),
            _ => "",
        },
    };
    if value.is_empty() {
        return Err(Failure::bad_arguments(format!("{key} needs a value")));
    }
    if *key == "--sign" && value.starts_with("--") {
        return Err(Failure::bad_arguments(
            "--sign takes an identity, not an option",
        ));
    }
    Ok(Word::Value(key, value.to_owned()))
}

fn doctor(options: &[String]) -> Result<DoctorOptions, Failure> {
    let mut parsed = DoctorOptions::default();
    for word in words(&DOCTOR, options)? {
        match word {
            Word::Flag("--fix") => parsed.fix = true,
            Word::Flag("--offline") => parsed.offline = true,
            _ => return Err(not_taken(DOCTOR.command)),
        }
    }
    Ok(parsed)
}

fn create(options: &[String]) -> Result<CreateOptions, Failure> {
    let mut folder = None;
    let mut id = None;
    let mut name = None;
    let mut platforms = None;
    let mut offline = false;
    for word in words(&CREATE, options)? {
        match word {
            Word::Positional(given) if folder.is_none() => folder = Some(folder_argument(&given)?),
            Word::Value("--id", value) => id = Some(value),
            Word::Value("--name", value) => name = Some(value),
            Word::Value("--platforms", value) => platforms = Some(value),
            Word::Flag("--offline") => offline = true,
            _ => return Err(not_taken(CREATE.command)),
        }
    }
    let folder = folder.ok_or_else(|| Failure::bad_arguments("framebind create needs a folder"))?;
    Ok(CreateOptions {
        folder,
        id,
        name,
        platforms,
        offline,
    })
}

/// Reads the build type, which may be given once.
fn set_profile(profile: &mut Option<Profile>, word: &str, command: &str) -> Result<(), Failure> {
    let given = match word {
        "debug" => Profile::Debug,
        "release" => Profile::Release,
        _ => return Err(not_taken(command)),
    };
    match profile.replace(given) {
        None => Ok(()),
        Some(_) => Err(Failure::bad_arguments(
            "the build type is given more than once",
        )),
    }
}

fn build(options: &[String], gradle_arguments: Vec<String>) -> Result<BuildOptions, Failure> {
    let mut profile = None;
    let mut platform = None;
    let mut abi_given = false;
    let mut parsed = BuildOptions {
        gradle_arguments,
        ..BuildOptions::default()
    };
    for word in words(&BUILD, options)? {
        match word {
            Word::Positional(given) => {
                platform_or_profile(&given, &mut platform, &mut profile, BUILD.command)?;
            }
            Word::Value("--abi", value) => {
                abi_given = true;
                parsed.abi = Abi::from_word(&value).ok_or_else(|| {
                    Failure::bad_arguments("--abi takes arm64-v8a, x86_64, all or device")
                })?;
            }
            Word::Value("--sign", value) => parsed.sign = Some(value),
            Word::Value("--profile", value) => {
                parsed.provisioning_profile = Some(PathBuf::from(value));
            }
            Word::Value("--exec", value) => parsed.exec = Some(value),
            Word::Flag("--allow-screenshots") => parsed.allow_screenshots = true,
            _ => return Err(not_taken(BUILD.command)),
        }
    }
    parsed.platform = platform.unwrap_or_default();
    parsed.profile = profile.unwrap_or_default();
    check_platform_options(&parsed, abi_given)?;
    Ok(parsed)
}

/// Reads the platform or the build type, each of which may be given once.
fn platform_or_profile(
    word: &str,
    platform: &mut Option<Platform>,
    profile: &mut Option<Profile>,
    command: &str,
) -> Result<(), Failure> {
    let Some(given) = Platform::from_word(word) else {
        return set_profile(profile, word, command);
    };
    match platform.replace(given) {
        None => Ok(()),
        Some(_) => Err(Failure::bad_arguments(
            "the platform is given more than once",
        )),
    }
}

/// Refuses options that do not go with the platform. An iPhone build takes `--sign` and `--profile`
/// together, a Mac build `--sign` alone, a simulator build neither.
fn check_platform_options(parsed: &BuildOptions, abi_given: bool) -> Result<(), Failure> {
    let signing = parsed.sign.is_some() || parsed.provisioning_profile.is_some();
    let refused = match parsed.platform {
        Platform::Linux | Platform::Windows => {
            let others = abi_given || parsed.provisioning_profile.is_some();
            return check_desktop_options(parsed, others);
        }
        _ if parsed.exec.is_some() => "--exec is for the Linux build",
        Platform::Android if signing => "--sign and --profile are not for the Android build",
        Platform::Android => return Ok(()),
        _ if abi_given || parsed.allow_screenshots || !parsed.gradle_arguments.is_empty() => {
            "--abi, --allow-screenshots and the arguments after -- are for the Android build"
        }
        Platform::IosSim if signing => {
            "the simulator build is signed ad hoc and takes no --sign or --profile"
        }
        Platform::Ios
            if parsed.sign.as_deref() == Some("-") && parsed.provisioning_profile.is_some() =>
        {
            "--profile needs --sign with a named identity, not -"
        }
        Platform::Ios if parsed.sign.is_some() != parsed.provisioning_profile.is_some() => {
            "an iPhone build takes --sign and --profile together"
        }
        Platform::Mac if parsed.provisioning_profile.is_some() => {
            "a Mac build takes --sign and no --profile"
        }
        _ => return Ok(()),
    };
    Err(Failure::bad_arguments(refused))
}

/// As [`check_platform_options`], for Linux and Windows. `others` says that an Android or an Apple
/// option was given.
fn check_desktop_options(parsed: &BuildOptions, others: bool) -> Result<(), Failure> {
    let is_windows = parsed.platform == Platform::Windows;
    let refused = if others || !parsed.gradle_arguments.is_empty() {
        if is_windows {
            "--abi, --profile and the arguments after -- are not for the Windows build"
        } else {
            "--abi, --profile and the arguments after -- are not for the Linux build"
        }
    } else if is_windows && parsed.exec.is_some() {
        "--exec is for the Linux build"
    } else if parsed.allow_screenshots && parsed.profile == Profile::Release {
        "a release build refuses --allow-screenshots (local test builds only)"
    } else if !parsed.exec.as_deref().is_none_or(is_exec_path) {
        "--exec takes the installed program's absolute path in plain ASCII, with no = and no %"
    } else if parsed.sign.is_some() && parsed.profile == Profile::Debug {
        "--sign goes with a release build on Linux and Windows"
    } else if !parsed.sign.as_deref().is_none_or(is_signer_name) {
        "--sign takes the name of a certificate or a key, not starting with - or /"
    } else {
        return Ok(());
    };
    Err(Failure::bad_arguments(refused))
}

/// Whether `name` can go to `signtool` or `gpg`. `signtool` takes a word that starts with `/` or `-`
/// as an option, and `gpg` one with `-`.
fn is_signer_name(name: &str) -> bool {
    !name.trim().is_empty() && !name.starts_with(['-', '/']) && !name.contains(char::is_control)
}

/// Whether `path` can be the `Exec` key of a desktop entry.
///
/// The Desktop Entry Specification forbids `=` in it. GLib looks the program up before it turns
/// `%%` into `%`, so a path with `%` is never found. Same rule as `is_exec_path` in
/// `scripts/build-desktop.sh`.
pub(crate) fn is_exec_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.ends_with('/')
        && path.bytes().all(|byte| matches!(byte, b' '..=b'~'))
        && !path.contains(['=', '%'])
}

fn run(options: &[String]) -> Result<RunOptions, Failure> {
    let mut parsed = RunOptions::default();
    let mut profile = None;
    let mut platform = None;
    for word in words(&RUN, options)? {
        match word {
            Word::Positional(given) => {
                platform_or_profile(&given, &mut platform, &mut profile, RUN.command)?;
            }
            Word::Value("--device", value) => parsed.device = Some(value),
            Word::Value("--sign", value) => parsed.sign = Some(value),
            Word::Value("--profile", value) => {
                parsed.provisioning_profile = Some(PathBuf::from(value));
            }
            Word::Flag("--check") => parsed.check = true,
            _ => return Err(not_taken(RUN.command)),
        }
    }
    parsed.platform = platform.unwrap_or_default();
    parsed.profile = profile.unwrap_or_default();
    if parsed.platform == Platform::Mac && parsed.device.is_some() {
        return Err(Failure::bad_arguments(
            "a Mac run has no device; --device is for an iPhone or a simulator",
        ));
    }
    if parsed.platform == Platform::Linux && parsed.device.is_some() {
        return Err(Failure::bad_arguments(
            "a Linux run has no device; --device is for a phone or a simulator",
        ));
    }
    if parsed.platform == Platform::Windows && parsed.device.is_some() {
        return Err(Failure::bad_arguments(
            "a Windows run has no device; --device is for a phone or a simulator",
        ));
    }
    let is_desktop = matches!(parsed.platform, Platform::Linux | Platform::Windows);
    if !is_desktop && parsed.check {
        return Err(Failure::bad_arguments(
            "--check is for the Linux and the Windows run",
        ));
    }
    if is_desktop && parsed.sign.is_some() {
        return Err(Failure::bad_arguments(
            "--sign is for framebind build; a Linux or a Windows run is not signed",
        ));
    }
    check_platform_options(&parsed.build_options(), false)?;
    Ok(parsed)
}

fn is_plugin_option(word: &str) -> bool {
    word == PLUGIN_OPTION || word.starts_with("--plugin=")
}

/// `add <crate> [cargo add options]` or `add --plugin <folder>`.
fn add(options: &[String]) -> Result<AddOptions, Failure> {
    let Some((first, rest)) = options.split_first() else {
        return Err(add_needs_a_crate());
    };
    if is_plugin_option(first) {
        return plugin(options);
    }
    if first.is_empty() {
        return Err(empty_argument());
    }
    if first.starts_with('-') {
        return Err(add_needs_a_crate());
    }
    if rest.iter().any(|word| is_plugin_option(word)) {
        return Err(Failure::bad_arguments(
            "framebind add takes a crate or --plugin <folder>, not both",
        ));
    }
    if let Some(option) = rest.iter().find_map(|word| retargeting_option(word)) {
        return Err(Failure::bad_arguments(format!(
            "framebind add chooses the crate cargo add changes, so it does not pass {option} on \
             to cargo add"
        )));
    }
    Ok(AddOptions::Crate {
        name: first.clone(),
        cargo_arguments: rest.to_vec(),
    })
}

/// Options of `cargo add` that would point it at another crate or another configuration.
const RETARGETING_OPTIONS: [&str; 3] = ["--manifest-path", "--package", "--config"];

/// The retargeting option `word` gives, in any spelling cargo takes: `--package`, `--package=x`,
/// `-p`, `-px` or in a cluster such as `-qp`. `-F` and `-Z` take the rest of a cluster as their
/// value, so `-Fmp` names features.
fn retargeting_option(word: &str) -> Option<&'static str> {
    if let Some(long) = word.strip_prefix("--") {
        let name = long.split('=').next().unwrap_or_default();
        return RETARGETING_OPTIONS
            .into_iter()
            .find(|option| option.strip_prefix("--") == Some(name));
    }
    let cluster = word.strip_prefix('-')?;
    for short in cluster.chars() {
        match short {
            'm' => return Some(RETARGETING_OPTIONS[0]),
            'p' => return Some(RETARGETING_OPTIONS[1]),
            'F' | 'Z' => return None,
            _ => {}
        }
    }
    None
}

fn add_needs_a_crate() -> Failure {
    Failure::bad_arguments("framebind add needs a crate or --plugin <folder> first")
}

fn plugin(options: &[String]) -> Result<AddOptions, Failure> {
    let needs_a_value = || Failure::bad_arguments("--plugin needs a value");
    let folder = match options {
        [option, folder]
            if option == PLUGIN_OPTION && !folder.is_empty() && !folder.starts_with('-') =>
        {
            folder.as_str()
        }
        [option] | [option, _] if option == PLUGIN_OPTION => return Err(needs_a_value()),
        [option] => match option.strip_prefix("--plugin=") {
            Some(folder) if !folder.is_empty() => folder,
            _ => return Err(needs_a_value()),
        },
        _ => {
            return Err(Failure::bad_arguments(
                "framebind add --plugin takes one folder and nothing else",
            ));
        }
    };
    Ok(AddOptions::Plugin {
        folder: folder_argument(folder)?,
    })
}

/// On Windows `C:app` is relative to the current folder of drive C, not to the folder the tool runs
/// in, so it is refused.
fn folder_argument(given: &str) -> Result<PathBuf, Failure> {
    let folder = Path::new(given);
    let names_a_drive = matches!(folder.components().next(), Some(Component::Prefix(_)));
    if names_a_drive && !folder.has_root() {
        return Err(Failure::bad_arguments(
            "a folder on another drive is given in full, with a \\ after the drive's colon",
        ));
    }
    Ok(folder.to_path_buf())
}

#[cfg(test)]
mod tests;
