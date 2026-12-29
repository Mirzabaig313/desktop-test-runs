use std::ffi::OsString;
use std::path::PathBuf;

use super::{
    Abi, Action, AddOptions, BuildOptions, Command, CreateOptions, DoctorOptions, Platform,
    Profile, Request, RunOptions, parse,
};
use crate::exit::{Failure, Outcome};

fn parse_words(words: &[&str]) -> Result<Request, Failure> {
    parse(words.iter().map(OsString::from))
}

fn command(words: &[&str]) -> Command {
    match parse_words(words) {
        Ok(Request {
            action: Action::Command(command),
            ..
        }) => command,
        other => panic!("{words:?} parsed as {other:?}"),
    }
}

fn refusal(words: &[&str]) -> String {
    match parse_words(words) {
        Err(failure) => {
            assert_eq!(failure.outcome(), Outcome::BadArguments, "{words:?}");
            failure.to_string()
        }
        Ok(request) => panic!("{words:?} parsed as {request:?}"),
    }
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

#[test]
fn doctor_alone_has_both_flags_off() {
    assert_eq!(
        command(&["doctor"]),
        Command::Doctor(DoctorOptions {
            fix: false,
            offline: false
        })
    );
}

#[test]
fn doctor_takes_fix_and_offline() {
    assert_eq!(
        command(&["doctor", "--offline", "--fix"]),
        Command::Doctor(DoctorOptions {
            fix: true,
            offline: true
        })
    );
}

#[test]
fn create_alone_takes_only_the_folder() {
    assert_eq!(
        command(&["create", "apps/hello"]),
        Command::Create(CreateOptions {
            folder: PathBuf::from("apps/hello"),
            id: None,
            name: None,
            platforms: None,
            offline: false
        })
    );
}

#[test]
fn create_takes_a_folder_id_name_and_offline() {
    assert_eq!(
        command(&[
            "create",
            "--id",
            "org.example.hello",
            "hello",
            "--name",
            "Hello app",
            "--offline"
        ]),
        Command::Create(CreateOptions {
            folder: PathBuf::from("hello"),
            id: Some("org.example.hello".to_owned()),
            name: Some("Hello app".to_owned()),
            platforms: None,
            offline: true
        })
    );
}

#[test]
fn create_takes_platforms_as_one_unchecked_value() {
    assert_eq!(
        command(&["create", "hello", "--platforms", "ios,mac"]),
        Command::Create(CreateOptions {
            folder: PathBuf::from("hello"),
            id: None,
            name: None,
            platforms: Some("ios,mac".to_owned()),
            offline: false
        })
    );
    assert_eq!(
        command(&["create", "hello", "--platforms=bogus"]),
        Command::Create(CreateOptions {
            folder: PathBuf::from("hello"),
            id: None,
            name: None,
            platforms: Some("bogus".to_owned()),
            offline: false
        })
    );
}

#[test]
fn platforms_is_a_create_option_only() {
    assert_eq!(
        refusal(&["create", "hello", "--platforms"]),
        "--platforms needs a value"
    );
    assert_eq!(
        refusal(&[
            "create",
            "hello",
            "--platforms",
            "ios",
            "--platforms",
            "mac"
        ]),
        "--platforms is given more than once"
    );
    assert_eq!(
        refusal(&["doctor", "--platforms", "ios"]),
        "an argument is not one framebind doctor takes"
    );
    assert_eq!(
        refusal(&["build", "--platforms", "ios"]),
        "an argument is not one framebind build takes"
    );
}

#[test]
fn create_without_a_folder_is_refused() {
    assert_eq!(
        refusal(&["create", "--offline"]),
        "framebind create needs a folder"
    );
    assert_eq!(
        refusal(&["create", "one", "two"]),
        "an argument is not one framebind create takes"
    );
}

#[test]
fn build_alone_is_debug_on_arm64() {
    assert_eq!(
        command(&["build"]),
        Command::Build(BuildOptions {
            profile: Profile::Debug,
            abi: Abi::Arm64V8a,
            allow_screenshots: false,
            gradle_arguments: Vec::new(),
            ..BuildOptions::default()
        })
    );
}

#[test]
fn build_takes_release_abi_and_screenshots() {
    assert_eq!(
        command(&["build", "--abi", "x86_64", "release", "--allow-screenshots"]),
        Command::Build(BuildOptions {
            profile: Profile::Release,
            abi: Abi::X86_64,
            allow_screenshots: true,
            gradle_arguments: Vec::new(),
            ..BuildOptions::default()
        })
    );
}

#[test]
fn every_abi_in_the_list_parses() {
    for (word, abi) in [
        ("arm64-v8a", Abi::Arm64V8a),
        ("x86_64", Abi::X86_64),
        ("all", Abi::All),
        ("device", Abi::Device),
    ] {
        let Command::Build(options) = command(&["build", "--abi", word]) else {
            panic!("build parsed as another command");
        };
        assert_eq!(options.abi, abi, "{word}");
    }
}

#[test]
fn run_alone_is_debug_without_a_device() {
    assert_eq!(command(&["run"]), Command::Run(RunOptions::default()));
}

#[test]
fn run_takes_release_and_a_device() {
    assert_eq!(
        command(&["run", "release", "--device", "R5CT1234"]),
        Command::Run(RunOptions {
            profile: Profile::Release,
            device: Some("R5CT1234".to_owned()),
            ..RunOptions::default()
        })
    );
}

#[test]
fn add_passes_cargo_options_through_unchanged() {
    assert_eq!(
        command(&[
            "add",
            "serde",
            "--features",
            "derive",
            "--no-default-features"
        ]),
        Command::Add(AddOptions::Crate {
            name: "serde".to_owned(),
            cargo_arguments: strings(&["--features", "derive", "--no-default-features"])
        })
    );
}

#[test]
fn add_refuses_options_that_retarget_cargo_add() {
    let cases: [(&[&str], &str); 14] = [
        (&["--manifest-path", "../x/Cargo.toml"], "--manifest-path"),
        (&["--manifest-path=../x/Cargo.toml"], "--manifest-path"),
        (&["-m", "../x/Cargo.toml"], "--manifest-path"),
        (&["-m../x/Cargo.toml"], "--manifest-path"),
        (&["-nm", "../x/Cargo.toml"], "--manifest-path"),
        (&["--package", "hello-android"], "--package"),
        (&["--package=hello-android"], "--package"),
        (&["--features", "derive", "--package"], "--package"),
        (&["-p", "hello-android"], "--package"),
        (&["-phello-android"], "--package"),
        (&["-qp", "hello-android"], "--package"),
        (&["--config", "net.offline=true"], "--config"),
        (&["--config=../cargo.toml"], "--config"),
        (&["--dry-run", "--config", "x"], "--config"),
    ];
    for (options, option) in cases {
        let mut words = vec!["add", "serde"];
        words.extend_from_slice(options);
        assert_eq!(
            refusal(&words),
            format!(
                "framebind add chooses the crate cargo add changes, so it does not pass {option} \
                 on to cargo add"
            ),
            "{options:?}"
        );
    }
}

#[test]
fn a_feature_value_holding_p_passes() {
    for options in [
        &["-F", "mp"][..],
        &["-Fmp"],
        &["--features=p"],
        &["-nF", "p"],
        &["-Zpackage"],
    ] {
        let mut words = vec!["add", "serde"];
        words.extend_from_slice(options);
        assert_eq!(
            command(&words),
            Command::Add(AddOptions::Crate {
                name: "serde".to_owned(),
                cargo_arguments: strings(options)
            }),
            "{options:?}"
        );
    }
}

#[test]
fn add_plugin_takes_one_folder() {
    assert_eq!(
        command(&["add", "--plugin", "../star-rating"]),
        Command::Add(AddOptions::Plugin {
            folder: PathBuf::from("../star-rating")
        })
    );
}

#[test]
fn add_plugin_with_another_argument_is_refused() {
    let message = "framebind add --plugin takes one folder and nothing else";
    assert_eq!(refusal(&["add", "--plugin", "a", "b"]), message);
    assert_eq!(
        refusal(&["add", "--plugin", "a", "--features", "x"]),
        message
    );
    assert_eq!(refusal(&["add", "--plugin"]), "--plugin needs a value");
    assert_eq!(refusal(&["add", "--plugin="]), "--plugin needs a value");
    assert_eq!(
        refusal(&["add", "--plugin=a", "b"]),
        "framebind add --plugin takes one folder and nothing else"
    );
}

#[test]
fn add_refuses_a_crate_and_a_plugin() {
    let message = "framebind add takes a crate or --plugin <folder>, not both";
    assert_eq!(refusal(&["add", "serde", "--plugin", "a"]), message);
    assert_eq!(refusal(&["add", "serde", "--plugin=a"]), message);
}

#[test]
fn add_plugin_takes_its_folder_after_equals() {
    assert_eq!(
        command(&["add", "--plugin=../star-rating"]),
        Command::Add(AddOptions::Plugin {
            folder: PathBuf::from("../star-rating")
        })
    );
}

#[test]
fn add_without_a_crate_is_refused() {
    let message = "framebind add needs a crate or --plugin <folder> first";
    assert_eq!(refusal(&["add"]), message);
    assert_eq!(refusal(&["add", "--features", "derive", "serde"]), message);
}

#[test]
fn an_unknown_command_is_a_bad_argument() {
    assert_eq!(
        refusal(&["install"]),
        "the command is not one of doctor, create, build, run or add"
    );
}

#[test]
fn no_command_is_a_bad_argument() {
    assert_eq!(refusal(&[]), "no command given");
    assert_eq!(refusal(&["-v"]), "no command given");
}

#[test]
fn an_unknown_option_is_refused() {
    let message = "an argument is not one framebind doctor takes";
    assert_eq!(refusal(&["doctor", "--fast"]), message);
    assert_eq!(refusal(&["doctor", "-f"]), message);
    assert_eq!(refusal(&["doctor", "extra"]), message);
}

#[test]
fn refusals_never_quote_the_argument() {
    for words in [
        &["doctor", "--secret-token"][..],
        &["secret-token"],
        &["build", "secret-token"],
        &["build", "--abi", "secret-token"],
    ] {
        assert!(!refusal(words).contains("secret"), "{words:?}");
    }
}

#[test]
fn a_missing_value_is_refused() {
    assert_eq!(refusal(&["create", "hello", "--id"]), "--id needs a value");
    assert_eq!(
        refusal(&["run", "--device", "--fix"]),
        "--device needs a value"
    );
    assert_eq!(refusal(&["build", "--abi", "-v"]), "--abi needs a value");
}

#[test]
fn a_value_may_follow_an_equals_sign() {
    assert_eq!(
        command(&["create", "hello", "--name=-dash"]),
        Command::Create(CreateOptions {
            folder: PathBuf::from("hello"),
            id: None,
            name: Some("-dash".to_owned()),
            platforms: None,
            offline: false
        })
    );
}

#[test]
fn a_flag_with_a_value_is_refused() {
    assert_eq!(
        refusal(&["doctor", "--offline=yes"]),
        "--offline takes no value"
    );
}

#[test]
fn a_repeated_option_is_refused() {
    assert_eq!(
        refusal(&["doctor", "--fix", "--fix"]),
        "--fix is given more than once"
    );
    assert_eq!(
        refusal(&["build", "--abi", "all", "--abi=x86_64"]),
        "--abi is given more than once"
    );
    assert_eq!(
        refusal(&["create", "hello", "--id", "a.b", "--id", "a.c"]),
        "--id is given more than once"
    );
}

#[test]
fn a_repeated_build_type_is_refused() {
    assert_eq!(
        refusal(&["build", "debug", "release"]),
        "the build type is given more than once"
    );
    assert_eq!(
        refusal(&["run", "release", "release"]),
        "the build type is given more than once"
    );
}

#[test]
fn abi_outside_the_list_is_refused() {
    let message = "--abi takes arm64-v8a, x86_64, all or device";
    assert_eq!(refusal(&["build", "--abi", "armeabi-v7a"]), message);
    assert_eq!(refusal(&["build", "--abi", "ALL"]), message);
}

#[test]
fn an_empty_folder_is_refused() {
    assert_eq!(refusal(&["create", ""]), "an argument is empty");
}

#[test]
fn an_empty_crate_is_refused() {
    assert_eq!(refusal(&["add", ""]), "an argument is empty");
}

#[test]
fn an_empty_device_is_refused() {
    assert_eq!(refusal(&["run", "--device="]), "--device needs a value");
    assert_eq!(refusal(&["run", "--device", ""]), "--device needs a value");
}

#[test]
fn an_empty_id_is_refused() {
    assert_eq!(refusal(&["create", "hello", "--id="]), "--id needs a value");
    assert_eq!(
        refusal(&["create", "hello", "--id", ""]),
        "--id needs a value"
    );
}

#[test]
fn an_empty_name_is_refused() {
    assert_eq!(
        refusal(&["create", "hello", "--name="]),
        "--name needs a value"
    );
}

#[test]
fn an_empty_abi_is_refused() {
    assert_eq!(refusal(&["build", "--abi="]), "--abi needs a value");
}

#[test]
fn an_empty_plugin_folder_is_refused() {
    assert_eq!(refusal(&["add", "--plugin", ""]), "--plugin needs a value");
}

#[test]
fn an_empty_build_type_is_refused() {
    assert_eq!(refusal(&["build", ""]), "an argument is empty");
}

#[test]
fn repeated_globals_are_accepted() {
    let request = parse_words(&["-v", "doctor", "-v"]).expect("parses");
    assert!(request.verbose);
    assert_eq!(
        parse_words(&["--help", "build", "--help"])
            .expect("parses")
            .action,
        Action::Help
    );
    assert_eq!(
        parse_words(&["--version", "--version"])
            .expect("parses")
            .action,
        Action::Version
    );
}

#[test]
fn arguments_after_the_separator_stay_unchanged() {
    let Command::Build(options) = command(&[
        "build",
        "release",
        "--",
        "--offline",
        "-v",
        "--help",
        "--",
        "--init-script",
        "a b.gradle",
    ]) else {
        panic!("build parsed as another command");
    };
    assert_eq!(
        options.gradle_arguments,
        strings(&[
            "--offline",
            "-v",
            "--help",
            "--",
            "--init-script",
            "a b.gradle"
        ])
    );
    assert_eq!(options.profile, Profile::Release);
}

#[test]
fn verbose_after_the_separator_is_not_the_tools() {
    let request = parse_words(&["build", "--", "-v"]).expect("parses");
    assert!(!request.verbose);
}

#[test]
fn the_separator_is_refused_outside_build() {
    assert_eq!(
        refusal(&["doctor", "--"]),
        "framebind doctor takes no arguments after --"
    );
    assert_eq!(
        refusal(&["add", "serde", "--", "-v"]),
        "framebind add takes no arguments after --"
    );
}

#[test]
fn verbose_is_accepted_before_the_command() {
    let request = parse_words(&["-v", "doctor", "--fix"]).expect("parses");
    assert!(request.verbose);
    assert_eq!(
        request.action,
        Action::Command(Command::Doctor(DoctorOptions {
            fix: true,
            offline: false
        }))
    );
}

#[test]
fn verbose_is_accepted_after_the_command() {
    let request = parse_words(&["add", "serde", "-v", "--features", "derive"]).expect("parses");
    assert!(request.verbose);
    assert_eq!(
        request.action,
        Action::Command(Command::Add(AddOptions::Crate {
            name: "serde".to_owned(),
            cargo_arguments: strings(&["--features", "derive"])
        }))
    );
}

#[test]
fn version_is_accepted_after_the_command() {
    assert_eq!(
        parse_words(&["--version"]).expect("parses").action,
        Action::Version
    );
    assert_eq!(
        parse_words(&["build", "--version"]).expect("parses").action,
        Action::Version
    );
}

#[test]
fn help_wins_anywhere_before_the_separator() {
    for words in [
        &["--help"][..],
        &["run", "--help"],
        &["--version", "--help"],
        &["install", "--help"],
    ] {
        assert_eq!(
            parse_words(words).expect("parses").action,
            Action::Help,
            "{words:?}"
        );
    }
}

#[test]
fn a_non_utf8_argument_is_refused() {
    let failure = parse([OsString::from("create"), not_utf8()]).expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::BadArguments);
    assert_eq!(failure.to_string(), "arguments must be UTF-8");
}

#[cfg(unix)]
fn not_utf8() -> OsString {
    use std::os::unix::ffi::OsStringExt;
    OsString::from_vec(vec![b'a', 0xff])
}

#[cfg(windows)]
fn not_utf8() -> OsString {
    use std::os::windows::ffi::OsStringExt;
    OsString::from_wide(&[u16::from(b'a'), 0xd800])
}

#[cfg(windows)]
#[test]
fn a_drive_without_a_root_is_refused() {
    let sentence = "a folder on another drive is given in full, with a \\ after the drive's colon";
    for words in [
        &["create", "C:my-app"][..],
        &["add", "--plugin", "C:plugins\\demo"],
        &["add", "--plugin=C:"],
    ] {
        assert_eq!(refusal(words), sentence, "{words:?}");
    }
    for folder in [
        "C:\\my-app",
        "\\\\server\\share\\my-app",
        "\\my-app",
        "my-app",
    ] {
        assert!(parse_words(&["create", folder]).is_ok(), "{folder}");
    }
}

#[cfg(unix)]
#[test]
fn a_colon_in_a_unix_folder_name_is_taken() {
    assert!(parse_words(&["create", "C:my-app"]).is_ok());
    assert!(parse_words(&["add", "--plugin", "C:demo"]).is_ok());
}

fn build_options(words: &[&str]) -> BuildOptions {
    match command(words) {
        Command::Build(options) => options,
        other => panic!("{words:?} parsed as {other:?}"),
    }
}

#[test]
fn build_with_no_platform_is_android() {
    let options = build_options(&["build", "release"]);
    assert_eq!(options.platform, Platform::Android);
    assert_eq!(options.sign, None);
    assert_eq!(options.provisioning_profile, None);
}

#[test]
fn the_three_apple_platforms_parse_with_a_profile() {
    for (word, platform) in [
        ("ios", Platform::Ios),
        ("ios-sim", Platform::IosSim),
        ("mac", Platform::Mac),
    ] {
        let options = build_options(&["build", word]);
        assert_eq!(options.platform, platform, "{word}");
        assert_eq!(options.profile, Profile::Debug, "{word}");
        let options = build_options(&["build", "release", word]);
        assert_eq!(options.platform, platform, "{word}");
        assert_eq!(options.profile, Profile::Release, "{word}");
    }
}

#[test]
fn a_mac_takes_an_identity_both_ways() {
    let options = build_options(&["build", "mac", "--sign", "Some Identity"]);
    assert_eq!(options.sign.as_deref(), Some("Some Identity"));
    let options = build_options(&["build", "mac", "--sign=-"]);
    assert_eq!(options.sign.as_deref(), Some("-"));
}

#[test]
fn an_iphone_takes_an_identity_with_its_profile() {
    let options = build_options(&[
        "build",
        "ios",
        "--sign",
        "Id",
        "--profile",
        "p.mobileprovision",
    ]);
    assert_eq!(options.sign.as_deref(), Some("Id"));
    assert_eq!(
        options.provisioning_profile,
        Some(PathBuf::from("p.mobileprovision"))
    );
}

#[test]
fn an_apple_platform_refuses_the_android_options() {
    for words in [
        &["build", "ios", "--abi", "all"][..],
        &["build", "mac", "--allow-screenshots"][..],
        &["build", "ios-sim", "--", "-x"][..],
    ] {
        assert_eq!(
            refusal(words),
            "--abi, --allow-screenshots and the arguments after -- are for the Android build"
        );
    }
}

#[test]
fn signing_options_go_where_the_build_takes_them() {
    let android = "--sign and --profile are not for the Android build";
    assert_eq!(refusal(&["build", "--sign", "Id"]), android);
    assert_eq!(refusal(&["build", "--profile", "p"]), android);
    let together = "an iPhone build takes --sign and --profile together";
    assert_eq!(refusal(&["build", "ios", "--sign", "Id"]), together);
    assert_eq!(refusal(&["build", "ios", "--profile", "p"]), together);
    let ad_hoc = "the simulator build is signed ad hoc and takes no --sign or --profile";
    assert_eq!(refusal(&["build", "ios-sim", "--sign", "Id"]), ad_hoc);
    assert_eq!(
        refusal(&["build", "ios-sim", "--sign", "Id", "--profile", "p"]),
        ad_hoc
    );
    assert_eq!(
        refusal(&["build", "mac", "--sign", "Id", "--profile", "p"]),
        "a Mac build takes --sign and no --profile"
    );
    assert_eq!(
        refusal(&["build", "mac", "--profile", "p"]),
        "a Mac build takes --sign and no --profile"
    );
}

#[test]
fn two_platforms_or_two_identities_are_refused() {
    assert_eq!(
        refusal(&["build", "ios", "mac"]),
        "the platform is given more than once"
    );
    assert_eq!(
        refusal(&["build", "mac", "--sign", "a", "--sign", "b"]),
        "--sign is given more than once"
    );
}

#[test]
fn a_refusal_never_quotes_the_identity() {
    for words in [
        &["build", "ios-sim", "--sign", "SECRET-NAME"][..],
        &["build", "--sign", "SECRET-NAME"][..],
        &["build", "ios", "--sign", "SECRET-NAME"][..],
        &[
            "build",
            "mac",
            "--sign",
            "SECRET-NAME",
            "--profile",
            "SECRET-PATH",
        ][..],
    ] {
        let sentence = refusal(words);
        assert!(!sentence.contains("SECRET"), "{sentence}");
    }
}

#[test]
fn debug_output_names_no_identity() {
    let options = build_options(&["build", "mac", "--sign=SECRET-NAME"]);
    let shown = format!(
        "{options:?} {:?}",
        command(&["build", "mac", "--sign=SECRET-NAME"])
    );
    assert!(!shown.contains("SECRET"), "{shown}");
    assert!(shown.contains("<identity>"));
}

#[test]
fn a_detached_dash_is_an_identity_and_an_option_is_not() {
    let options = build_options(&["build", "mac", "--sign", "-"]);
    assert_eq!(options.sign.as_deref(), Some("-"));
    assert_eq!(
        refusal(&["build", "mac", "--sign=--deep"]),
        "--sign takes an identity, not an option"
    );
    assert_eq!(
        refusal(&["build", "ios", "--sign=-", "--profile=p"]),
        "--profile needs --sign with a named identity, not -"
    );
}

fn run_options(words: &[&str]) -> RunOptions {
    match command(words) {
        Command::Run(options) => options,
        other => panic!("{words:?} parsed as {other:?}"),
    }
}

#[test]
fn run_with_no_platform_is_android() {
    let options = run_options(&["run", "release"]);
    assert_eq!(options.platform, Platform::Android);
    assert_eq!(options.profile, Profile::Release);
    assert_eq!(options.sign, None);
    assert_eq!(options.provisioning_profile, None);
}

#[test]
fn run_takes_each_platform_and_a_profile() {
    for (word, platform) in [
        ("ios", Platform::Ios),
        ("ios-sim", Platform::IosSim),
        ("mac", Platform::Mac),
    ] {
        let options = run_options(&["run", word]);
        assert_eq!(options.platform, platform, "{word}");
        assert_eq!(options.profile, Profile::Debug, "{word}");
        assert_eq!(
            run_options(&["run", "release", word]),
            run_options(&["run", word, "release"])
        );
        assert_eq!(
            run_options(&["run", word, "release"]).profile,
            Profile::Release
        );
    }
}

#[test]
fn run_ios_parses_without_an_identity() {
    let options = run_options(&["run", "ios", "--device", "My iPhone"]);
    assert_eq!(options.platform, Platform::Ios);
    assert_eq!(options.device.as_deref(), Some("My iPhone"));
    assert_eq!(options.sign, None);
}

#[test]
fn run_passes_the_signing_options_where_they_apply() {
    let ios = run_options(&[
        "run",
        "ios",
        "--sign",
        "Id",
        "--profile",
        "p.mobileprovision",
    ]);
    assert_eq!(ios.sign.as_deref(), Some("Id"));
    assert_eq!(
        ios.provisioning_profile,
        Some(PathBuf::from("p.mobileprovision"))
    );
    let mac = run_options(&["run", "mac", "--sign=-"]);
    assert_eq!(mac.sign.as_deref(), Some("-"));
}

#[test]
fn run_refuses_what_the_platform_does_not_take() {
    assert_eq!(
        refusal(&["run", "--sign", "Id"]),
        "--sign and --profile are not for the Android build"
    );
    assert_eq!(
        refusal(&["run", "ios", "--sign", "Id"]),
        "an iPhone build takes --sign and --profile together"
    );
    assert_eq!(
        refusal(&["run", "ios-sim", "--profile", "p"]),
        "the simulator build is signed ad hoc and takes no --sign or --profile"
    );
    assert_eq!(
        refusal(&["run", "mac", "--sign", "Id", "--profile", "p"]),
        "a Mac build takes --sign and no --profile"
    );
    assert_eq!(
        refusal(&["run", "mac", "--device", "x"]),
        "a Mac run has no device; --device is for an iPhone or a simulator"
    );
    assert_eq!(
        refusal(&["run", "ios", "mac"]),
        "the platform is given more than once"
    );
}

#[test]
fn a_run_refusal_never_quotes_what_was_typed() {
    for words in [
        &["run", "mac", "--device", "SECRET-DEVICE"][..],
        &["run", "ios", "--sign", "SECRET-NAME"][..],
        &["run", "--sign", "SECRET-NAME"][..],
    ] {
        let sentence = refusal(words);
        assert!(!sentence.contains("SECRET"), "{sentence}");
    }
}

#[test]
fn run_debug_output_names_no_identity() {
    let shown = format!("{:?}", command(&["run", "mac", "--sign=SECRET-NAME"]));
    assert!(!shown.contains("SECRET"), "{shown}");
    assert!(shown.contains("<identity>"));
}

#[test]
fn linux_takes_a_build_type_exec_and_screenshots() {
    let options = build_options(&["build", "linux"]);
    assert_eq!(options.platform, Platform::Linux);
    assert_eq!(options.profile, Profile::Debug);
    assert_eq!(options.exec, None);
    let options = build_options(&["build", "linux", "release", "--exec", "/opt/my app/hello"]);
    assert_eq!(options.profile, Profile::Release);
    assert_eq!(options.exec.as_deref(), Some("/opt/my app/hello"));
    assert!(build_options(&["build", "linux", "--allow-screenshots"]).allow_screenshots);
    assert!(run_options(&["run", "linux", "--check"]).check);
    assert!(!run_options(&["run", "linux", "release"]).check);
}

#[test]
fn a_release_refuses_allow_screenshots() {
    assert_eq!(
        refusal(&["build", "linux", "release", "--allow-screenshots"]),
        "a release build refuses --allow-screenshots (local test builds only)"
    );
}

#[test]
fn linux_refuses_the_other_platforms_options() {
    for words in [
        &["build", "linux", "--abi", "all"][..],
        &["build", "linux", "--profile", "p"][..],
        &["build", "linux", "--", "-x"][..],
    ] {
        assert_eq!(
            refusal(words),
            "--abi, --profile and the arguments after -- are not for the Linux build"
        );
    }
    assert_eq!(
        refusal(&["run", "linux", "--device", "x"]),
        "a Linux run has no device; --device is for a phone or a simulator"
    );
    for words in [
        &["build", "--exec", "/x"][..],
        &["build", "mac", "--exec", "/x"][..],
    ] {
        assert_eq!(refusal(words), "--exec is for the Linux build");
    }
    for words in [&["run", "--check"][..], &["run", "mac", "--check"][..]] {
        assert_eq!(
            refusal(words),
            "--check is for the Linux and the Windows run"
        );
    }
}

#[test]
fn an_exec_path_must_fit_a_desktop_entry() {
    for path in [
        "hello",
        "./hello",
        "/opt/a=b",
        "/opt/100%",
        "/opt/hello/",
        "/",
        "/opt/a\nb",
        "/opt/a\tb",
        "/opt/caf\u{e9}",
    ] {
        assert_eq!(
            refusal(&["build", "linux", "--exec", path]),
            "--exec takes the installed program's absolute path in plain ASCII, with no = and no %",
            "{path:?}"
        );
    }
}

#[test]
fn windows_takes_a_build_type_screenshots_and_check() {
    let options = build_options(&["build", "windows"]);
    assert_eq!(options.platform, Platform::Windows);
    assert_eq!(options.profile, Profile::Debug);
    let options = build_options(&["build", "windows", "release"]);
    assert_eq!(options.profile, Profile::Release);
    assert!(build_options(&["build", "windows", "--allow-screenshots"]).allow_screenshots);
    let options = run_options(&["run", "windows", "release", "--check"]);
    assert_eq!(options.platform, Platform::Windows);
    assert!(options.check);
}

#[test]
fn windows_refuses_the_other_platforms_options() {
    for words in [
        &["build", "windows", "--abi", "all"][..],
        &["build", "windows", "--profile", "p"][..],
        &["build", "windows", "--", "-x"][..],
    ] {
        assert_eq!(
            refusal(words),
            "--abi, --profile and the arguments after -- are not for the Windows build"
        );
    }
    assert_eq!(
        refusal(&["build", "windows", "--exec", "/usr/bin/hello"]),
        "--exec is for the Linux build"
    );
    assert_eq!(
        refusal(&["build", "windows", "release", "--allow-screenshots"]),
        "a release build refuses --allow-screenshots (local test builds only)"
    );
    assert_eq!(
        refusal(&["run", "windows", "--device", "x"]),
        "a Windows run has no device; --device is for a phone or a simulator"
    );
}

#[test]
fn a_desktop_release_takes_a_name_to_sign_with() {
    for platform in ["linux", "windows"] {
        for name in [
            "Contoso Software",
            "releases@example.com",
            "0123456789abcdef0123456789ABCDEF01234567",
            "Caf\u{e9} & Co - GmbH/Apps",
        ] {
            let options = build_options(&["build", platform, "release", "--sign", name]);
            assert_eq!(options.sign.as_deref(), Some(name));
        }
        let options = build_options(&["build", platform, "release"]);
        assert_eq!(options.sign, None);
    }
}

#[test]
fn only_a_desktop_release_build_is_signed() {
    for platform in ["linux", "windows"] {
        for words in [
            &["build", platform, "--sign", "SECRET"][..],
            &["build", platform, "debug", "--sign", "SECRET"][..],
        ] {
            assert_eq!(
                refusal(words),
                "--sign goes with a release build on Linux and Windows"
            );
        }
        for words in [
            &["run", platform, "--sign", "SECRET"][..],
            &["run", platform, "release", "--sign", "SECRET"][..],
        ] {
            assert_eq!(
                refusal(words),
                "--sign is for framebind build; a Linux or a Windows run is not signed"
            );
        }
        let both = refusal(&[
            "build",
            platform,
            "release",
            "--sign",
            "SECRET",
            "--profile",
            "SECRET",
        ]);
        assert!(both.starts_with("--abi, --profile and"), "{both}");
    }
}

/// `signtool` and `gpg` would take such a value as an option of their own.
#[test]
fn a_name_that_could_be_an_option_is_refused() {
    let not_a_name = "--sign takes the name of a certificate or a key, not starting with - or /";
    for platform in ["linux", "windows"] {
        for value in [
            "-", "-a", "/a", "/SECRET", " ", "\t", "a\nb", "a\u{0}b", "a\u{7f}",
        ] {
            let option = format!("--sign={value}");
            assert_eq!(
                refusal(&["build", platform, "release", &option]),
                not_a_name,
                "{value:?}"
            );
        }
        assert_eq!(
            refusal(&["build", platform, "release", "--sign=--SECRET"]),
            "--sign takes an identity, not an option"
        );
        for words in [
            &["build", platform, "release", "--sign="][..],
            &["build", platform, "release", "--sign", ""][..],
            &["build", platform, "release", "--sign"][..],
            &["build", platform, "release", "--sign", "-a"][..],
        ] {
            assert_eq!(refusal(words), "--sign needs a value");
        }
        assert_eq!(
            refusal(&["build", platform, "release", "--sign", "-"]),
            not_a_name
        );
    }
}
