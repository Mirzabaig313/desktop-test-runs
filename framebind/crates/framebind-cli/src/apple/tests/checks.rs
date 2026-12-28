use std::path::{Path, PathBuf};

use super::steps::{Step, find, ios_steps, with_answer};
use super::{Mac, options};
use crate::apple::checks::{LAB_FUNCTIONS, LAUNCH_SYMBOLS, declared_functions, needed_functions};
use crate::apple::fstat::{CallerReader, FstatVerdict, SectionReader};
use crate::apple::privacy::{REASON_CODES, REQUIRED_APIS, Where};
use crate::arguments::Platform;
use crate::cargo_report::staticlib_in;
use crate::exit::Outcome;
use crate::system::System;

fn fixture(name: &str) -> String {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fixtures/build-apple");
    std::fs::read_to_string(folder.join(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn verdict_of(name: &str) -> FstatVerdict {
    let mut reader = CallerReader::default();
    for line in fixture(name).lines() {
        reader.read(line);
    }
    reader.verdict()
}

#[test]
fn the_header_names_the_functions_the_script_reads() {
    let header = [
        "#include <stdint.h>",
        "uint32_t framebind_host_abi_version(void);",
        "void *framebind_host_create(const char *name);",
        "// framebind_host_commented(void);",
        "static int helper(void) { return framebind_host_inner(); }",
        "  void framebind_host_indented(void);",
        "typedef void (*framebind_host_callback)(void);",
        "uint8_t framebind_host_Upper(void);",
        "void framebind_host_with_digit2(void);",
        "framebind_host_t framebind_host_make(int count,",
        "const struct Upper *framebind_host_after_a_type(void);",
        "void **framebind_host_stars(void);",
    ]
    .join("\n");
    let header = header.as_str();
    assert_eq!(
        declared_functions(header),
        [
            "framebind_host_abi_version",
            "framebind_host_create",
            "framebind_host_make",
            "framebind_host_stars"
        ]
    );
}

#[test]
fn the_template_header_is_read() {
    let header = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/create/templates/apple/FramebindHost/Sources/FramebindHostFFI/include/framebind_host.h");
    let names = declared_functions(&std::fs::read_to_string(header).expect("the header"));
    assert!(names.len() > 40, "{}", names.len());
    assert!(names.contains(&"framebind_host_abi_version".to_owned()));
    // The return type of this function starts with `framebind_host_` too.
    assert!(names.contains(&"framebind_host_create".to_owned()));
}

#[test]
fn the_labs_functions_are_those_behind_the_feature() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"));
    let exports = std::fs::read_to_string(crates.join("../framebind-apple/src/ffi/mod.rs"))
        .expect("the exports");
    let mut behind = Vec::new();
    let mut gated = false;
    for line in exports.lines() {
        if line.starts_with("#[cfg(") {
            gated = line.contains("feature = \"lab\"");
        } else if !line.starts_with("#[") {
            let name = line
                .split_once("extern \"C\" fn ")
                .and_then(|(_, rest)| rest.split_once('('));
            if let (true, Some((name, _))) = (gated, name) {
                behind.push(name);
            }
            gated = false;
        }
    }
    assert_eq!(behind, LAB_FUNCTIONS);

    let header = crates.join(
        "src/create/templates/apple/FramebindHost/Sources/FramebindHostFFI/include/framebind_host.h",
    );
    let header = std::fs::read_to_string(header).expect("the header");
    let (declared, needed) = (declared_functions(&header), needed_functions(&header));
    assert_eq!(declared.len(), needed.len() + LAB_FUNCTIONS.len());
}

#[test]
fn cargo_report_lines_give_the_static_library() {
    let line = |types: &str, name: &str, file: &str, reason: &str| {
        format!(
            "{{\"reason\":\"{reason}\",\"target\":{{\"kind\":[\"lib\"],\"crate_types\":[{types}],\
             \"name\":\"{name}\",\"src_path\":\"/s/lib.rs\"}},\"filenames\":[{file}]}}"
        )
    };
    let archive = "\"/t/libx.a\"";
    let artifact = "compiler-artifact";
    let found = |text: String| staticlib_in(&text, "hello-apple");
    assert_eq!(
        found(line("\"staticlib\"", "hello_apple", archive, artifact)),
        Some(PathBuf::from("/t/libx.a"))
    );
    assert_eq!(
        found(line(
            "\"staticlib\",\"rlib\"",
            "hello_apple",
            "\"/t/libx.rlib\", \"/a,b/libx.a\"",
            artifact
        )),
        Some(PathBuf::from("/a,b/libx.a"))
    );
    assert_eq!(
        found(line("\"rlib\"", "hello_apple", archive, artifact)),
        None
    );
    assert_eq!(
        found(line("\"cdylib\"", "hello_apple", archive, artifact)),
        None
    );
    assert_eq!(
        found(line(
            "\"staticlib\"",
            "hello_apple",
            archive,
            "build-finished"
        )),
        None
    );
    assert_eq!(
        found(line("\"staticlib\"", "other_crate", archive, artifact)),
        None
    );
    assert_eq!(
        found(line(
            "\"staticlib\"",
            "hello_apple_extra",
            archive,
            artifact
        )),
        None
    );
    assert_eq!(
        found(line(
            "\"staticlib\"",
            "hello_apple",
            "\"C:\\\\t\\\\libx.a\"",
            artifact
        )),
        None
    );
    assert_eq!(
        found(line(
            "\"staticlib\"",
            "hello_apple",
            "\"relative/libx.a\"",
            artifact
        )),
        None
    );
    assert_eq!(
        found(line(
            "\"staticlib\"",
            "hello_apple",
            "\"/t\\\\x/libx.a\"",
            artifact
        )),
        None
    );
    assert_eq!(found("not json".to_owned()), None);
}

#[test]
fn the_launch_symbols_are_the_scripts() {
    let script = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/build-apple.sh"),
    )
    .expect("the script");
    let block = script
        .split("launch_symbols=(")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .expect("the list");
    let names: Vec<&str> = block.split_whitespace().collect();
    assert_eq!(names, LAUNCH_SYMBOLS);
}

#[test]
fn the_required_reason_tables_are_the_scripts() {
    let script = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/build-apple.sh"),
    )
    .expect("the script");
    let block = |start: &str| -> Vec<String> {
        script
            .split(start)
            .nth(1)
            .and_then(|rest| rest.split("\n)\n").next())
            .expect("the list")
            .lines()
            .map(|line| line.trim().trim_matches(['\'', '"']).replace("\\$", "$"))
            .filter(|line| !line.is_empty())
            .collect()
    };
    let apis: Vec<String> = REQUIRED_APIS
        .iter()
        .map(|api| {
            let place = if api.shows_in == Where::Symbol {
                "symbol"
            } else {
                "string"
            };
            format!("{place} {} {}", api.name, api.categories.join(" "))
        })
        .collect();
    assert_eq!(block("required_reason_apis=("), apis);
    let codes: Vec<String> = REASON_CODES
        .iter()
        .map(|(category, reasons)| format!("{category} {}", reasons.join(" ")))
        .collect();
    assert_eq!(block("required_reason_codes=("), codes);
}

#[test]
fn the_iphone_keys_are_the_scripts() {
    let script = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/build-apple.sh"),
    )
    .expect("the script");
    let block = |start: &str| -> Vec<String> {
        script
            .split(start)
            .nth(1)
            .and_then(|rest| rest.split("\n)\n").next())
            .expect("the list")
            .lines()
            .map(|line| line.trim().trim_matches('\'').to_owned())
            .filter(|line| !line.is_empty())
            .collect()
    };
    let keys: Vec<String> = crate::apple::bundle::IOS_PLIST_KEYS
        .iter()
        .map(|(key, json)| format!("{key}|{json}"))
        .collect();
    assert_eq!(block("ios_plist_keys=("), keys);
    let overrides: Vec<String> = crate::apple::bundle::SIMULATOR_PLIST_KEYS
        .iter()
        .map(|(key, json)| format!("{key}|{json}"))
        .collect();
    assert_eq!(block("sim_plist_overrides=("), overrides);
}

#[test]
fn recorded_disassembly_decides_who_calls_fstat() {
    assert_eq!(verdict_of("otool-calls-pass.txt"), FstatVerdict::Known);
    assert_eq!(verdict_of("otool-calls-debug.txt"), FstatVerdict::Known);
    assert_eq!(
        verdict_of("otool-calls-debug-wrapper.txt"),
        FstatVerdict::Unknown
    );
    assert_eq!(CallerReader::default().verdict(), FstatVerdict::Unknown);
    assert_eq!(
        verdict_of("otool-calls-file-metadata.txt"),
        FstatVerdict::Unknown
    );
    assert_eq!(verdict_of("otool-calls-fs-read.txt"), FstatVerdict::Unknown);
    assert_eq!(verdict_of("otool-calls-renamed.txt"), FstatVerdict::Unknown);
    assert_eq!(
        verdict_of("otool-calls-stripped.txt"),
        FstatVerdict::Unknown
    );
}

#[test]
fn a_third_code_section_is_found() {
    let mut reader = SectionReader::default();
    for line in fixture("otool-pass.txt").lines() {
        reader.read(line);
    }
    assert_eq!(reader.unknown, None);
    let mut odd = SectionReader::default();
    for line in [
        "  sectname __odd",
        "   segname __TEXT",
        "     flags 0x80000400",
    ] {
        odd.read(line);
    }
    assert_eq!(odd.unknown.as_deref(), Some("__TEXT,__odd"));
    let mut data = SectionReader::default();
    for line in [
        "  sectname __data",
        "   segname __DATA",
        "     flags 0x00000000",
    ] {
        data.read(line);
    }
    assert_eq!(data.unknown, None);
}

/// The route's steps with other tables of the executable. `text` is the disassembly for the
/// `_fstat` check.
fn steps_with_tables(undefined: &str, strings: &str, text: Option<&str>) -> Vec<Step> {
    let steps = ios_steps(false);
    let exe = "/work/hello/target/apple/ios/Payload/hello.app/hello";
    let mut changed = with_answer(
        &steps,
        find(&steps, "nm", &["-u", exe]).clone().out(undefined),
    );
    changed = with_answer(
        &changed,
        find(&changed, "strings", &["-a"]).clone().out(strings),
    );
    if let Some(text) = text {
        let sections = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../scripts/fixtures/build-apple/otool-pass.txt"),
        )
        .expect("fixture");
        let after = changed
            .iter()
            .position(|each| each.program.ends_with("strings"))
            .expect("strings");
        let mut extra = vec![super::steps::step("/usr/bin/otool", &["-l", exe]).out(&sections)];
        extra.push(
            super::steps::step(
                "/usr/bin/otool",
                &["-v", "-V", "-s", "__TEXT", "__text", exe],
            )
            .out(text),
        );
        extra.push(super::steps::step(
            "/usr/bin/otool",
            &["-v", "-V", "-s", "__TEXT", "__text_cold", exe],
        ));
        for (offset, step) in extra.into_iter().enumerate() {
            changed.insert(after + 1 + offset, step);
        }
    }
    changed
}

fn outcome_in(mac: &mut Mac, steps: &[Step]) -> Result<(), crate::exit::Failure> {
    mac.install(steps);
    mac.build(&options(Platform::Ios), false).0
}

fn outcome_of(steps: &[Step]) -> (Result<(), crate::exit::Failure>, super::Recorder) {
    let mut mac = Mac::new();
    mac.install(steps);
    mac.build(&options(Platform::Ios), false)
}

const DECLARE: &str = "Declare the category in apple/App/PrivacyInfo.xcprivacy with a reason of \
                       Apple's list that fits what the app does";
const TIMESTAMP: &str = ": for NSPrivacyAccessedAPICategoryFileTimestamp, C617.1 is the one for \
                         files inside the app's own container. Check that it fits";

#[test]
fn an_undeclared_required_reason_api_fails_naming_each() {
    let steps = steps_with_tables(
        "_stat\n_mach_absolute_time\n",
        "NSUserDefaults\nsystemUptime\n",
        None,
    );
    let (outcome, console) = outcome_of(&steps);
    let failure = outcome.expect_err("_stat and NSUserDefaults need declarations");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    assert_eq!(
        failure.to_string(),
        format!(
            "PrivacyInfo.xcprivacy: _stat needs NSPrivacyAccessedAPICategoryFileTimestamp, \
             NSUserDefaults needs NSPrivacyAccessedAPICategoryUserDefaults. \
             {DECLARE}{TIMESTAMP}"
        )
    );
    assert!(!console.out().contains("ok privacy"));
}

#[test]
fn an_api_with_two_categories_names_both() {
    let steps = steps_with_tables("_getattrlist\n", "systemUptime\n", None);
    let failure = outcome_of(&steps).0.expect_err("undeclared");
    assert_eq!(
        failure.to_string(),
        format!(
            "PrivacyInfo.xcprivacy: _getattrlist needs NSPrivacyAccessedAPICategoryFileTimestamp or \
             NSPrivacyAccessedAPICategoryDiskSpace. {DECLARE}{TIMESTAMP}"
        )
    );
}

#[test]
fn a_declared_category_covers_what_it_names() {
    let steps = steps_with_tables("_mach_absolute_time\n_statfs\n", "timestamp\n", None);
    let disk = find(
        &steps,
        "plutil",
        &[
            "-extract",
            "NSPrivacyAccessedAPITypes.0.NSPrivacyAccessedAPIType",
        ],
    )
    .clone();
    let declared = with_answer(&steps, disk.out("NSPrivacyAccessedAPICategoryDiskSpace\n"));
    let reasons = find(
        &declared,
        "plutil",
        &[
            "-extract",
            "NSPrivacyAccessedAPITypes.0.NSPrivacyAccessedAPITypeReasons.0",
        ],
    )
    .clone();
    let declared = with_answer(&declared, reasons.out("85F4.1\n"));
    let failure = outcome_of(&declared)
        .0
        .expect_err("boot time is not declared now");
    assert_eq!(
        failure.to_string(),
        format!(
            "PrivacyInfo.xcprivacy: _mach_absolute_time needs \
             NSPrivacyAccessedAPICategorySystemBootTime. {DECLARE}"
        )
    );
}

/// `steps` with the manifest's one entry replaced. No `reason` leaves the entry without one.
fn declaring(steps: &[Step], category: &str, reason: Option<&str>) -> Vec<Step> {
    let entry = "NSPrivacyAccessedAPITypes.0.NSPrivacyAccessedAPIType";
    let extract = |key: &str| find(steps, "plutil", &["-extract", key]).clone();
    let named = extract(entry).out(&format!("NSPrivacyAccessedAPICategory{category}\n"));
    let given = extract(&format!("{entry}Reasons.0"));
    let given = match reason {
        Some(reason) => given.out(&format!("{reason}\n")),
        None => given.fails(),
    };
    with_answer(&with_answer(steps, named), given)
}

#[test]
fn a_declared_file_timestamp_covers_each_of_its_apis() {
    let named = "_stat\n_fstat\n_fstatat\n_lstat\n_getattrlist\n_NSURLCreationDateKey\n";
    let steps = steps_with_tables(named, "fileModificationDate\n", None);
    for reason in ["C617.1", "DDA9.1", "3B52.1", "0A2A.1"] {
        let declared = declaring(&steps, "FileTimestamp", Some(reason));
        let (outcome, console) = outcome_of(&declared);
        assert_eq!(outcome, Ok(()), "{reason}");
        assert!(console.out().contains("\nok privacy\n"));
        assert!(!console.out().contains("kept undeclared"));
    }
}

#[test]
fn a_file_timestamp_with_no_reason_of_apples_is_refused() {
    let steps = steps_with_tables("_stat\n", "timestamp\n", None);
    let failure = |reason| {
        let declared = declaring(&steps, "FileTimestamp", reason);
        outcome_of(&declared).0.expect_err("refused").to_string()
    };
    assert_eq!(
        failure(Some("35F9.1")),
        "PrivacyInfo.xcprivacy holds a reason that Apple's list does not give for FileTimestamp"
    );
    assert!(failure(None).starts_with("PrivacyInfo.xcprivacy: _stat needs "));
}

#[test]
fn an_unknown_category_or_reason_fails() {
    let steps = ios_steps(false);
    let category = find(
        &steps,
        "plutil",
        &[
            "-extract",
            "NSPrivacyAccessedAPITypes.0.NSPrivacyAccessedAPIType",
        ],
    )
    .clone();
    let unknown = with_answer(&steps, category.out("NSPrivacyAccessedAPICategoryMadeUp\n"));
    let failure = outcome_of(&unknown).0.expect_err("not a category");
    assert_eq!(
        failure.to_string(),
        "PrivacyInfo.xcprivacy holds an entry that is not a category of Apple's list"
    );
    let reason = find(
        &steps,
        "plutil",
        &[
            "-extract",
            "NSPrivacyAccessedAPITypes.0.NSPrivacyAccessedAPITypeReasons.0",
        ],
    )
    .clone();
    let wrong = with_answer(&steps, reason.out("DDA9.1\n"));
    let failure = outcome_of(&wrong)
        .0
        .expect_err("not a reason of that category");
    assert_eq!(
        failure.to_string(),
        "PrivacyInfo.xcprivacy holds a reason that Apple's list does not give for SystemBootTime"
    );
}

#[test]
fn an_empty_table_fails() {
    for (undefined, strings, log) in [
        ("", "systemUptime\n", "nm-undefined.log"),
        ("_objc\n", "", "strings.log"),
    ] {
        let steps = steps_with_tables(undefined, strings, None);
        let mut mac = Mac::new();
        let failure = outcome_in(&mut mac, &steps).expect_err("empty table");
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        assert!(
            failure
                .to_string()
                .contains("printed nothing for the executable"),
            "{failure}"
        );
        assert!(failure.to_string().contains(log), "{failure}");
        let kept = format!("/work/hello/target/apple/ios/{log}");
        assert!(mac.fake.is_file(Path::new(&kept)), "{kept}");
    }
}

#[test]
fn known_fstat_callers_stay_and_are_named() {
    let calls = fixture("otool-calls-pass.txt");
    let steps = steps_with_tables("_fstat\n", "systemUptime\n", Some(&calls));
    let (outcome, console) = outcome_of(&steps);
    assert_eq!(outcome, Ok(()), "{}", console.out());
    assert!(console.out().contains(
        "kept undeclared: _fstat (no reason of Apple's list fits the two version lookups, and its callers stay linked)\n"
    ));
    let filenames = steps
        .iter()
        .filter(|each| each.args.iter().any(|arg| arg == "__text_cold"))
        .count();
    assert_eq!(filenames, 1);
}

#[test]
fn fstat_from_another_caller_is_refused() {
    let calls = fixture("otool-calls-file-metadata.txt");
    let steps = steps_with_tables("_fstat\n", "systemUptime\n", Some(&calls));
    let failure = outcome_of(&steps).0.expect_err("an unknown caller");
    assert_eq!(
        failure.to_string(),
        format!(
            "PrivacyInfo.xcprivacy: _fstat needs NSPrivacyAccessedAPICategoryFileTimestamp. \
             {DECLARE}{TIMESTAMP}"
        )
    );
}

#[test]
fn a_newer_uikit_name_is_refused() {
    for name in crate::apple::checks::LAUNCH_SYMBOLS {
        let steps = ios_steps(false);
        let archive = super::steps::archive("aarch64-apple-ios", "debug");
        let needs = find(&steps, "nm", &["-u", &archive])
            .clone()
            .out(&format!("_objc_msgSend\n{name}\n"));
        let failure = outcome_of(&with_answer(&steps, needs))
            .0
            .expect_err("iOS 17 name");
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        assert_eq!(
            failure.to_string(),
            format!("nm: the archive needs {name}, which exists from iOS 17")
        );
    }
}

#[test]
fn an_empty_archive_table_fails() {
    let steps = ios_steps(false);
    let archive = super::steps::archive("aarch64-apple-ios", "debug");
    for (arguments, text, log) in [
        (["-u", archive.as_str()], "", "nm-launch.log"),
        (
            ["-u", archive.as_str()],
            "no symbols here\n",
            "nm-launch.log",
        ),
        (["-gU", archive.as_str()], "no symbols here\n", "nm.log"),
    ] {
        let empty = find(&steps, "nm", &arguments).clone().out(text);
        let mut mac = Mac::new();
        let failure = outcome_in(&mut mac, &with_answer(&steps, empty)).expect_err("empty table");
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        assert!(failure.to_string().starts_with("nm read no"), "{failure}");
        assert!(failure.to_string().contains(log), "{failure}");
        let kept = format!("/work/hello/target/apple/ios/{log}");
        assert!(mac.fake.is_file(Path::new(&kept)), "{kept}");
    }
}
