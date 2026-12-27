//! The command line, `framebind [-v] <command> [options]`, parsed by hand: the crate has no
//! dependency.
//!
//! `-v`, `--help` and `--version` are the tool's own anywhere before `--`; `--help` wins over
//! `--version`, and both over a command and its options; given twice, each of the three counts
//! once. Everything after the first `--` reaches Gradle unchanged, and only `build` takes it. A
//! command's option given twice is refused, as are an empty argument or value and a value of
//! `--abi` outside its list. A refusal is one fixed sentence that never quotes the argument, so
//! nothing a user typed is printed back.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::slice;

use crate::exit::Failure;

/// The line printed under every refusal of the arguments.
pub(crate) const USAGE: &str = "usage: framebind [-v] <doctor|create|build|run|add> [options]; \
                                framebind --help lists the options of each command";

/// What `framebind --help` prints.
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
    "  build linux [debug|release] [--exec <path>] [--allow-screenshots]\n",
    "      builds the app for Linux, on Linux: a folder with the program and its desktop entry, and for a",
    " release an archive of it; --exec is the path the program will be installed at (without it",
    " a release names the program alone)\n",
    "  build windows [debug|release] [--allow-screenshots]\n",
    "      builds the app for Windows, on Windows: a folder with the program, and for a release a .zip of",
    " it\n",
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

/// The five commands, in the order `--help` lists them.
const COMMANDS: [&str; 5] = ["doctor", "create", "build", "run", "add"];

/// What the tool was asked to do.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Request {
    /// `-v`: print each command line before it runs.
    pub(crate) verbose: bool,
    pub(crate) action: Action,
}

/// The one thing a run does.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Print [`HELP`].
    Help,
    /// Print the version and the pins.
    Version,
    /// Run a command.
    Command(Command),
}

/// A command with its options.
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

/// `create <folder> [--id <id>] [--name <label>] [--platforms <list>] [--offline]`. The id, the
/// label and the platforms are checked by `create`, not here.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CreateOptions {
    pub(crate) folder: PathBuf,
    pub(crate) id: Option<String>,
    pub(crate) name: Option<String>,
    /// The platforms the app builds for, as given: words such as `ios` joined by commas.
    pub(crate) platforms: Option<String>,
    /// Leave `Cargo.lock` for the first build.
    pub(crate) offline: bool,
}

/// `debug` or `release`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Profile {
    #[default]
    Debug,
    Release,
}

/// The processor types `--abi` names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Abi {
    #[default]
    Arm64V8a,
    X86_64,
    /// Both of the above.
    All,
    /// The one attached device's processor type.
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

/// What `build` makes: the Android APK, an Apple app or a program for Linux or Windows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Platform {
    #[default]
    Android,
    /// An `.ipa` for an iPhone.
    Ios,
    /// A `.zip` of the app for the iOS Simulator.
    IosSim,
    /// A Mac `.app`.
    Mac,
    /// A Linux program with its desktop entry, and for a release its archive.
    Linux,
    /// A Windows program, and for a release its archive.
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

/// `build [ios|ios-sim|mac|linux|windows] [debug|release] [--abi <abi>] [--allow-screenshots]
/// [--sign <identity>] [--profile <file>] [--exec <path>] [-- <Gradle arguments>]`. The Android
/// options go with no platform (`--allow-screenshots` with Linux and Windows too), `--sign` and `--profile` with
/// an Apple one and `--exec` with Linux, as `build` checks. `Debug` prints no identity name.
#[derive(Default, PartialEq, Eq)]
pub(crate) struct BuildOptions {
    pub(crate) platform: Platform,
    pub(crate) profile: Profile,
    pub(crate) abi: Abi,
    pub(crate) allow_screenshots: bool,
    /// Everything after `--`, unchanged.
    pub(crate) gradle_arguments: Vec<String>,
    /// `--sign`: the signing identity's name, which only `codesign` reads.
    pub(crate) sign: Option<String>,
    /// `--profile`: the provisioning profile file, as given.
    pub(crate) provisioning_profile: Option<PathBuf>,
    /// `--exec`: the path a Linux package installs the program at, checked by [`is_exec_path`].
    pub(crate) exec: Option<String>,
}

/// `run [ios|ios-sim|mac|linux|windows] [debug|release] [--device <id>] [--sign <identity>]
/// [--profile <file>] [--check]`.
/// With no platform the app runs on an Android device and `--device` is its serial; with an
/// Apple one `--device` names an iPhone or a simulator and the signing options are `build`'s.
/// `--check` goes with Linux and Windows.
/// `Debug` prints no identity name.
#[derive(Default, PartialEq, Eq)]
pub(crate) struct RunOptions {
    pub(crate) platform: Platform,
    pub(crate) profile: Profile,
    /// `--device`: an Android serial, an iPhone's name or identifier, or a simulator's UDID. Only
    /// the tool that asks the device reads it.
    pub(crate) device: Option<String>,
    /// `--sign`: the signing identity's name, which only `codesign` reads.
    pub(crate) sign: Option<String>,
    /// `--profile`: the provisioning profile file, as given.
    pub(crate) provisioning_profile: Option<PathBuf>,
    /// `--check`: a run that ends by itself once the app drew a frame and came to rest.
    pub(crate) check: bool,
}

impl RunOptions {
    /// The options of the build a run starts with: the same platform, build type and signing.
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

/// `add <crate> [cargo add options]` or `add --plugin <folder>`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AddOptions {
    /// A Rust package: the crate and the options that follow it, for `cargo add` unchanged
    /// (less the tool's own `-v`, `--help` and `--version`).
    Crate {
        name: String,
        cargo_arguments: Vec<String>,
    },
    /// A plugin package in a local folder.
    Plugin { folder: PathBuf },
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

/// Parses the arguments after the program name.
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

/// The words before the first `--`, and the words after it when there is one.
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

/// The options one command takes, by name.
struct Spec {
    command: &'static str,
    flags: &'static [&'static str],
    values: &'static [&'static str],
}

/// One argument of a command, its option names taken from its [`Spec`].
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

/// The refusal of an empty argument, such as `framebind create ""`.
fn empty_argument() -> Failure {
    Failure::bad_arguments("an argument is empty")
}

/// The refusal of an option or a word a command does not take, which names only the command.
fn not_taken(command: &str) -> Failure {
    Failure::bad_arguments(format!("an argument is not one framebind {command} takes"))
}

/// Splits a command's options into words, refusing an unknown option, a missing or empty
/// value, an empty word, a value on a flag and an option given twice.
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

/// One option, `--name`, `--name value` or `--name=value`. A value given apart may not start
/// with `-` unless it is a bare `-` (the ad-hoc identity), so `--id --offline` reads as a missing
/// value; `--name=-x` passes such a value, except `--sign=--x`, which would be an option for
/// `codesign`. An empty value is no value, in either form.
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

/// Sets the build type from a positional word, once.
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

/// A positional word of `build` or `run`: the platform or the build type, each once.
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

/// The options `build` takes with each platform: the Android ones with none, `--sign` and
/// `--profile` as the platform's signing takes them (an iPhone both, a Mac the identity alone,
/// the simulator neither), `--exec` with Linux alone, `--allow-screenshots` with a debug build of
/// Linux or Windows too. The sentences quote no value.
fn check_platform_options(parsed: &BuildOptions, abi_given: bool) -> Result<(), Failure> {
    let signing = parsed.sign.is_some() || parsed.provisioning_profile.is_some();
    let refused = match parsed.platform {
        Platform::Linux | Platform::Windows => {
            return check_desktop_options(parsed, abi_given || signing);
        }
        _ if parsed.exec.is_some() => "--exec is for the Linux build",
        Platform::Android if signing => "--sign and --profile are for the Apple builds",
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

/// The options `build linux` and `build windows` take. `others` is whether an Android or Apple option
/// was given.
fn check_desktop_options(parsed: &BuildOptions, others: bool) -> Result<(), Failure> {
    let is_windows = parsed.platform == Platform::Windows;
    let refused = if others || !parsed.gradle_arguments.is_empty() {
        if is_windows {
            "--abi, --sign, --profile and the arguments after -- are not for the Windows build"
        } else {
            "--abi, --sign, --profile and the arguments after -- are not for the Linux build"
        }
    } else if is_windows && parsed.exec.is_some() {
        "--exec is for the Linux build"
    } else if parsed.allow_screenshots && parsed.profile == Profile::Release {
        "a release build refuses --allow-screenshots (local test builds only)"
    } else if !parsed.exec.as_deref().is_none_or(is_exec_path) {
        "--exec takes the installed program's absolute path in plain ASCII, with no = and no %"
    } else {
        return Ok(());
    };
    Err(Failure::bad_arguments(refused))
}

/// Whether `path` can be the program of a desktop entry's `Exec` key: an absolute path of printable
/// ASCII, the characters of a value of type string, with no `=` (the specification forbids it) and no
/// `%` (GLib looks the program up before it turns `%%` into `%`, so it finds none). The rule of
/// `is_exec_path` in `scripts/build-desktop.sh`.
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
    if !matches!(parsed.platform, Platform::Linux | Platform::Windows) && parsed.check {
        return Err(Failure::bad_arguments(
            "--check is for the Linux and the Windows run",
        ));
    }
    check_platform_options(&parsed.build_options(), false)?;
    Ok(parsed)
}

fn is_plugin_option(word: &str) -> bool {
    word == PLUGIN_OPTION || word.starts_with("--plugin=")
}

/// `add <crate> [cargo add options]`: the crate comes first, and the options after it pass to
/// `cargo add` as they are. `add --plugin <folder>` takes nothing else.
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

/// The `cargo add` options that would point it at another manifest, another package of the
/// workspace or other configuration, each by its long name.
const RETARGETING_OPTIONS: [&str; 3] = ["--manifest-path", "--package", "--config"];

/// The long name of the retargeting option `word` gives, in any spelling cargo takes: the long
/// name alone or with `=value`, or `-m` or `-p` as a short option alone, with its value joined,
/// or inside a cluster of flags (`-nm`, `-qp`). In a cluster, `-F` and `-Z` take the rest of
/// the word as their value, so `-Fmp` names features, not a package.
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

/// The folder a user names. On Windows `C:app` means the current folder of drive C, which is not
/// the folder the tool runs in, so a drive with no `\` after it is refused.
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
