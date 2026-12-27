//! The crate, id and label rules, with a negative test for each refusal. Every refusal is a bad
//! argument (exit 64) and quotes nothing the developer gave.

use std::path::Path;

use super::{failure, machine, make_app, options};
use crate::arguments::CreateOptions;
use crate::create::names::{
    apple_id, check_bundle_id, check_id, check_label, crate_name, default_id, is_example_id,
};
use crate::exit::{Failure, Outcome};
use crate::project::properties::parse;
use crate::project::tests::properties::fixture;
use crate::system::Os;

/// The refusal in `result`, checked to be a bad argument.
fn refusal<T: std::fmt::Debug>(result: Result<T, Failure>, given: &str) -> Failure {
    let failure = result.expect_err(given);
    assert_eq!(failure.outcome(), Outcome::BadArguments, "{given}");
    failure
}

fn crate_of(folder: &str) -> Result<String, Failure> {
    crate_name(Path::new(folder))
}

#[test]
fn a_valid_folder_name_is_the_crate() {
    for (folder, expected) in [
        ("hello", "hello"),
        ("/work/apps/hello-app_2", "hello-app_2"),
        ("apps/notes/", "notes"),
        ("x", "x"),
    ] {
        assert_eq!(crate_of(folder).as_deref(), Ok(expected), "{folder}");
    }
}

#[test]
fn a_name_outside_the_pattern_is_refused() {
    for folder in [
        "Hello",
        "1app",
        "my.app",
        "-app",
        "_app",
        "my app",
        "caf\u{e9}",
        ".",
        "..",
    ] {
        refusal(crate_of(folder), folder);
    }
}

#[test]
fn a_name_starting_framebind_is_refused() {
    for folder in ["framebind", "framebind-notes", "framebindish"] {
        let failure = refusal(crate_of(folder), folder);
        assert!(
            failure
                .message()
                .is_some_and(|message| message.contains("framebind, the framework's prefix")),
            "{folder}"
        );
    }
    assert_eq!(crate_of("my-framebind").as_deref(), Ok("my-framebind"));
}

#[test]
fn the_windows_device_names_are_refused() {
    let mut names = vec!["con", "prn", "aux", "nul"];
    let numbered: Vec<String> = (0..=9)
        .flat_map(|digit| [format!("com{digit}"), format!("lpt{digit}")])
        .collect();
    names.extend(numbered.iter().map(String::as_str));
    for name in names {
        let failure = refusal(crate_of(name), name);
        assert!(
            failure
                .message()
                .is_some_and(|message| message.contains("Windows keeps for a device")),
            "{name}"
        );
    }
    for name in ["console", "com10", "lpt", "nul-app"] {
        assert!(crate_of(name).is_ok(), "{name}");
    }
}

/// Cargo refuses a binary target of these names (`is_conflicting_artifact_name` in its
/// `src/util/restricted_names.rs`), and the desktop program is named after the app.
#[test]
fn cargos_build_folders_are_refused_everywhere() {
    for name in ["build", "deps", "examples", "incremental"] {
        for list in [
            "android",
            "ios,mac",
            "linux",
            "android,ios,mac,linux,windows",
        ] {
            let fake = machine(Os::Linux, 0);
            let given = CreateOptions {
                platforms: Some(list.to_owned()),
                ..options(name, true)
            };
            let stopped = failure(make_app(&given, false, &fake));
            assert_eq!(stopped.outcome(), Outcome::BadArguments, "{name} {list}");
            assert_eq!(
                stopped.message(),
                Some(
                    "the app's crate name is one cargo keeps for its build output (build, deps, \
                     examples, incremental), and it builds no program of that name; pick another \
                     folder name, such as my-app"
                ),
                "{name} {list}"
            );
            assert_eq!(fake.file_paths().len(), 1, "{name} {list}: cargo only");
        }
    }
    for name in ["builder", "deps-app", "example", "target", "release"] {
        assert!(crate_of(name).is_ok(), "{name}");
    }
}

#[test]
fn con_is_refused_on_every_os() {
    for os in Os::ALL {
        let fake = machine(os, 0);
        let stopped = failure(make_app(&options("con", false), false, &fake));
        assert_eq!(stopped.outcome(), Outcome::BadArguments, "{os:?}");
        assert_eq!(fake.file_paths().len(), 1, "{os:?}: cargo only");
    }
}

#[test]
fn a_rust_keyword_crate_is_refused() {
    for name in [
        "fn",
        "self",
        "gen",
        "async",
        "mut",
        "try",
        "std",
        "core",
        "alloc",
        "test",
        "proc-macro",
        "proc_macro",
    ] {
        let failure = refusal(crate_of(name), name);
        assert_eq!(
            failure.message(),
            Some(
                "the app's crate name is a Rust keyword or a built-in crate's name; pick another \
                 folder name"
            ),
            "{name}"
        );
    }
    for name in ["fnord", "std-app", "tests", "gen-app", "my_core"] {
        assert!(crate_of(name).is_ok(), "{name}");
    }
}

#[test]
fn a_forty_one_character_name_is_refused() {
    let forty = format!("a{}", "b".repeat(39));
    assert_eq!(crate_of(&forty).as_deref(), Ok(forty.as_str()));
    refusal(crate_of(&format!("{forty}c")), "41 characters");
}

#[test]
fn the_default_id_replaces_dashes() {
    assert_eq!(default_id("my-notes_app"), "com.example.my_notes_app");
    assert_eq!(check_id(&default_id("my-notes_app")), Ok(()));
}

#[test]
fn an_id_outside_the_pattern_is_refused() {
    for id in [
        "hello",
        "com..hello",
        "com.1hello",
        "com.hel-lo",
        ".com.x",
        "com.x.",
        "com.\u{e9}",
    ] {
        refusal(check_id(id), id);
    }
    for id in ["a.b", "Org.Example_2.App", "com.example.hello"] {
        assert_eq!(check_id(id), Ok(()), "{id}");
    }
}

#[test]
fn a_device_name_segment_is_refused() {
    for id in [
        "org.con.app",
        "com.example.Aux",
        "LPT1.x",
        "con.example.app",
        "com.NUL.x",
        "org.example.com9",
    ] {
        let failure = refusal(check_id(id), id);
        assert!(
            failure
                .message()
                .is_some_and(|message| message.contains("Windows keeps for a device")),
            "{id}"
        );
    }
    for id in ["org.console.app", "com.example.com10", "org.lpt.app"] {
        assert_eq!(check_id(id), Ok(()), "{id}");
    }
}

#[test]
fn an_id_under_dev_framebind_is_refused() {
    for id in [
        "dev.framebind",
        "dev.framebind.notes",
        "Dev.Framebind.notes",
    ] {
        let failure = refusal(check_id(id), id);
        assert!(
            failure
                .message()
                .is_some_and(|message| message.contains("dev.framebind")),
            "{id}"
        );
    }
    assert_eq!(check_id("dev.framebinder.notes"), Ok(()));
    assert_eq!(check_id("org.dev.framebind"), Ok(()));
}

#[test]
fn a_keyword_segment_is_refused() {
    for id in [
        "com.example.class",
        "com.fun.app",
        "org.example.int",
        "org.typealias.app",
        "org.example.null",
    ] {
        let failure = refusal(check_id(id), id);
        assert!(
            failure
                .message()
                .is_some_and(|message| message.contains("Kotlin or Java keyword")),
            "{id}"
        );
    }
    assert_eq!(
        check_id("com.example.Class"),
        Ok(()),
        "keywords are lowercase"
    );
    assert_eq!(
        check_id("com.example.data"),
        Ok(()),
        "a soft keyword is a name"
    );
}

#[test]
fn a_keyword_crate_needs_its_own_id() {
    let fake = machine(Os::MacOs, 0);
    let stopped = failure(make_app(&options("class", false), false, &fake));
    assert_eq!(stopped.outcome(), Outcome::BadArguments);
    assert!(
        stopped
            .message()
            .is_some_and(|message| message.contains("pass --id")),
        "{stopped}"
    );
}

#[test]
fn the_plugins_bad_id_fixture_is_refused() {
    let properties = parse(&fixture("bad-id")).expect("the fixture reads");
    let id = properties.get("app.android.id").expect("it sets an id");
    refusal(check_id(id), "bad-id.properties");
    let properties = parse(&fixture("valid")).expect("the fixture reads");
    let id = properties.get("app.android.id").expect("it sets an id");
    assert_eq!(
        check_id(id),
        Err(Failure::bad_arguments(
            "the application id is under dev.framebind, the framework's own ids; pass --id with \
             an id of your own"
        )),
        "the plugin's valid fixture uses the framework's id, which create keeps for it"
    );
}

#[test]
fn a_label_with_an_ampersand_is_refused() {
    refusal(check_label("Notes & Lists"), "&");
}

#[test]
fn a_label_starting_at_is_refused() {
    refusal(check_label("@string/app"), "@");
    refusal(check_label("?attr/name"), "?");
    assert_eq!(check_label("Mail @ home?"), Ok(()), "only a leading @ or ?");
}

#[test]
fn a_label_with_edge_spaces_is_refused() {
    for label in [" ", "   ", " App", "App ", " App "] {
        refusal(check_label(label), label);
    }
    assert_eq!(
        check_label("My App"),
        Ok(()),
        "a space inside is a label's own"
    );
}

#[test]
fn every_other_label_refusal_is_tested() {
    let long = "a".repeat(51);
    for label in [
        "",
        &long,
        "a<b",
        "a>b",
        "say \"hi\"",
        "it's",
        "back\\slash",
        "tab\there",
        "caf\u{e9}",
        "line\nbreak",
    ] {
        refusal(check_label(label), label);
    }
    for label in ["Notes", "My App 2", &"a".repeat(50), "100% {fun} [x] #1"] {
        assert_eq!(check_label(label), Ok(()), "{label}");
    }
}

#[test]
fn com_example_ids_are_noticed() {
    assert!(is_example_id("com.example.hello"));
    assert!(!is_example_id("com.examples.hello"));
    assert!(!is_example_id("org.example.hello"));
}

#[test]
fn no_refusal_quotes_the_given_value() {
    let refusals = [
        crate_of("Zebra"),
        crate_of("framebindzebra"),
        check_id("zebra").map(|()| String::new()),
        check_id("com.zebra.class").map(|()| String::new()),
        check_id("dev.framebind.zebra").map(|()| String::new()),
        check_label("<zebra>").map(|()| String::new()),
        crate_of("zebra").and(crate_of("self")),
        check_id("com.zebra.con").map(|()| String::new()),
        check_label(" zebra").map(|()| String::new()),
    ];
    for result in refusals {
        let failure = result.expect_err("refused");
        let message = failure.message().expect("a sentence");
        assert!(!message.to_lowercase().contains("zebra"), "{message}");
        assert!(message.is_ascii(), "{message}");
    }
}

#[test]
fn the_apple_id_swaps_underscores_for_hyphens() {
    assert_eq!(apple_id("com.example.hello_app"), "com.example.hello-app");
    assert_eq!(apple_id("org.a_b.c_d_e"), "org.a-b.c-d-e");
    assert_eq!(apple_id("com.acme.plain"), "com.acme.plain");
}

#[test]
fn every_checked_id_makes_a_bundle_id() {
    for id in [
        "com.example.hello_app",
        "com.acme.my_app",
        "a.b",
        "org.acme.A_1.b_2_3",
    ] {
        check_id(id).expect("a checked id");
        check_bundle_id(&apple_id(id)).unwrap_or_else(|_| panic!("{id}"));
    }
}

#[test]
fn a_bundle_id_with_an_underscore_is_refused() {
    for id in ["com.example.hello_app", "single", "com..x", "com.1x.y"] {
        let refused = refusal(check_bundle_id(id), id);
        assert_eq!(
            refused.message(),
            Some(
                "the Apple bundle identifier made from the application id is not one: two or \
                 more names joined by dots, each a letter followed by letters, digits or hyphens"
            ),
            "{id}"
        );
    }
}
