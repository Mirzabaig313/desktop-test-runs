//! The frameworks the app's crates name: the table's spellings, the names refused, and the link
//! line of each route.

use std::path::Path;

use super::steps::{Step, find, ios_steps, mac_steps, simulator_steps, with_answer};
use super::{Mac, options};
use crate::apple::frameworks::names_of;
use crate::arguments::Platform;
use crate::cargo_report::manifest_in;
use crate::exit::{Failure, Outcome};

/// A manifest as cargo writes it into a package, with `list` as the table's `frameworks`.
fn manifest(list: &str) -> String {
    format!(
        "[package]\nname = \"half\"\n\n[package.metadata.framebind.apple]\nframeworks = {list}\n\n\
         [dependencies.framebind-core]\nversion = \"=0.1.0\"\n"
    )
}

fn names(text: &str) -> Option<Vec<String>> {
    names_of(text)
}

fn some(names: &[&str]) -> Option<Vec<String>> {
    Some(names.iter().map(|name| (*name).to_owned()).collect())
}

#[test]
fn the_table_is_read_in_every_spelling_with_a_header_or_dotted_keys() {
    for text in [
        manifest("[\"Network\", \"WebKit\"]"),
        manifest("[\n    \"Network\", # the path monitor\n    'WebKit',\n]"),
        "[package.metadata.framebind]\napple.frameworks = [\"Network\", \"WebKit\"]\n".to_owned(),
        "[package.metadata]\nframebind.\"apple\".frameworks=[\"Network\",\"WebKit\"]".to_owned(),
        "[ package . metadata . framebind . apple ] # the list\r\nframeworks = [\"Network\", \"WebKit\"]\r\n"
            .to_owned(),
    ] {
        assert_eq!(names(&text), some(&["Network", "WebKit"]), "{text}");
    }
}

#[test]
fn a_manifest_without_the_table_names_none() {
    for text in [
        "",
        "[package]\nname = \"half\"\n",
        "[package.metadata.framebind]\nplugin = \"dev.framebind.connectivity\"\n",
        "[package.metadata.other.apple]\nframeworks = [\"Network\"]\n",
        "[package.metadata.framebind.apple]\n# frameworks = [\"Network\"]\n",
        "[package.metadata.framebind.apple]\nframeworks = []\n",
    ] {
        assert_eq!(names(text), some(&[]), "{text}");
    }
}

#[test]
fn a_name_of_any_other_form_is_refused() {
    let longest = "N".repeat(64);
    assert_eq!(
        names(&manifest(&format!("[\"{longest}\"]"))),
        some(&[&longest])
    );
    for list in [
        "[\"Net work\"]",
        "[\"Network -lcrypto\"]",
        "[\"-lcrypto\"]",
        "[\"../Network\"]",
        "[\"Network.framework\"]",
        "[\"Netw\\u006frk\"]",
        "[\"Rés\"]",
        "[\"\"]",
        "[\"Network\", \"Net work\"]",
        &format!("[\"{longest}N\"]"),
        "\"Network\"",
        "[1]",
        "[[\"Network\"]]",
        "[\"Network\" \"WebKit\"]",
        "[\"Network\"",
        "{ names = [\"Network\"] }",
    ] {
        assert_eq!(names(&manifest(list)), None, "{list}");
    }
}

#[test]
fn an_inline_table_is_refused_not_passed_over() {
    for text in [
        "[package.metadata.framebind]\napple = { frameworks = [\"Network\"] }\n",
        "[package.metadata]\nframebind = { apple = { frameworks = [\"Network\"] } }\n",
        "[package]\nmetadata.framebind.apple = { frameworks = [\"Network\"] }\n",
        "[package.metadata.framebind]\napple = {\n  frameworks = [\"Network\"],\n}\n",
        "[package.metadata]\nframebind = {\n  apple = {\n    frameworks = [\n      \"Network\",\n    ],\n  },\n}\n",
        "[[package.metadata.framebind.apple]]\nframeworks = [\"Network\"]\n",
        "[[package.metadata.framebind]]\napple.frameworks = [\"Network\"]\n",
        "[package.metadata.framebind.apple.frameworks]\nfirst = \"Network\"\n",
    ] {
        assert_eq!(names(text), None, "{text}");
    }
}

#[test]
fn only_an_artifact_line_names_a_manifest() {
    let line = "{\"reason\":\"compiler-artifact\",\"package_id\":\"x\",\
                \"manifest_path\":\"/deps/half/Cargo.toml\",\"target\":{}}";
    assert_eq!(
        manifest_in(line).as_deref(),
        Some(Path::new("/deps/half/Cargo.toml"))
    );
    for other in [
        line.replace("compiler-artifact", "build-script-executed"),
        line.replace("/deps/half", "deps/half"),
        line.replace("/deps/half", "/deps\\u002fhalf"),
        "{\"reason\":\"build-finished\",\"success\":true}".to_owned(),
    ] {
        assert_eq!(manifest_in(&other), None, "{other}");
    }
}

/// `steps` with cargo reporting a crate for each of `crates` (its folder under `/deps`) before the
/// app's static library, and with `extra` in `swiftc`'s frameworks.
fn with_crates(steps: &[Step], crates: &[&str], extra: &[&str]) -> Vec<Step> {
    let cargo = find(steps, "cargo", &["build"]).clone();
    let report: String = crates
        .iter()
        .map(|name| {
            format!(
                "{{\"reason\":\"compiler-artifact\",\"manifest_path\":\"/deps/{name}/Cargo.toml\",\
                 \"target\":{{\"crate_types\":[\"lib\"],\"name\":\"{name}\"}},\"filenames\":[]}}\n"
            )
        })
        .chain([cargo.out.clone()])
        .collect();
    let mut steps = with_answer(steps, cargo.out(&report));
    let swiftc = steps
        .iter_mut()
        .find(|each| each.args.first().is_some_and(|first| first == "swiftc"))
        .expect("the route links");
    let end = swiftc
        .args
        .iter()
        .position(|argument| argument == "-lobjc")
        .expect("listed");
    let added = extra
        .iter()
        .flat_map(|name| ["-framework".to_owned(), (*name).to_owned()]);
    swiftc.args.splice(end..end, added);
    steps
}

/// A build of `platform` whose cargo reports `crates`, each with its manifest.
fn build_with(
    platform: Platform,
    crates: &[(&str, String)],
    extra: &[&str],
) -> (Mac, Vec<Step>, Result<(), Failure>) {
    let steps = match platform {
        Platform::Ios => ios_steps(false),
        Platform::IosSim => simulator_steps(false),
        _ => mac_steps(false),
    };
    let named: Vec<&str> = crates.iter().map(|(name, _)| *name).collect();
    let steps = with_crates(&steps, &named, extra);
    let mut mac = Mac::new();
    mac.install(&steps);
    for (name, text) in crates {
        let path = format!("/deps/{name}/Cargo.toml");
        mac.fake.file(Path::new(&path), text.as_bytes());
    }
    let (outcome, _) = mac.build(&options(platform), false);
    (mac, steps, outcome)
}

#[test]
fn each_route_links_the_frameworks_its_crates_name() {
    let plain = "[package]\nname = \"plain\"\n".to_owned();
    for platform in [Platform::Ios, Platform::IosSim, Platform::Mac] {
        // One crate; then two with a name in common and one every app links already.
        for (crates, extra) in [
            (
                vec![
                    ("half", manifest("[\"Network\"]")),
                    ("plain", plain.clone()),
                ],
                &["Network"][..],
            ),
            (
                vec![
                    ("half", manifest("[\"WebKit\", \"Network\"]")),
                    ("other", manifest("[\"Network\", \"Metal\"]")),
                ],
                &["Network", "WebKit"][..],
            ),
            (vec![("plain", plain.clone())], &[][..]),
        ] {
            let (mac, steps, outcome) = build_with(platform, &crates, extra);
            assert_eq!(outcome, Ok(()), "{platform:?} {extra:?}");
            let expected: Vec<String> = steps.iter().map(Step::line).collect();
            assert_eq!(mac.ran(), expected, "{platform:?} {extra:?}");
        }
    }
}

#[test]
fn a_refused_name_stops_the_build_before_the_link() {
    let crates = [("half", manifest("[\"Network -lcrypto\"]"))];
    let (mac, _, outcome) = build_with(Platform::Mac, &crates, &[]);
    let failure = outcome.expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::StepFailed);
    let message = failure.to_string();
    assert!(message.starts_with("/deps/half/Cargo.toml names the Apple frameworks"));
    assert!(!message.contains("lcrypto"), "the value is not repeated");
    assert!(mac.ran().iter().all(|line| !line.contains("swiftc")));
}

#[test]
fn a_manifest_that_cannot_be_read_stops_the_build() {
    let steps = with_crates(&mac_steps(false), &["gone"], &[]);
    let mut mac = Mac::new();
    mac.install(&steps);
    let failure = mac
        .build(&options(Platform::Mac), false)
        .0
        .expect_err("no such file");
    assert_eq!(
        failure.to_string(),
        "/deps/gone/Cargo.toml cannot be read; the build reads the frameworks a crate names there"
    );
}

#[test]
fn a_table_in_a_text_or_a_list_is_not_read() {
    let example = "[package.metadata.framebind.apple]\nframeworks = [\"Not a name\"]\n";
    for quotes in ["\"\"\"", "\'\'\'"] {
        let text = format!(
            "[package]\ndescription = {quotes}\nAn example:\n{example}{quotes}\n\n\
             [package.metadata.framebind.apple]\nframeworks = [\"Network\"]\n"
        );
        assert_eq!(names(&text), some(&["Network"]), "{text}");
    }
    // The table's own list comes after an open list of lists, a text that ends in a quote of its
    // own, escaped quotes and a comment with an open bracket.
    for before in [
        "[package.metadata.other]\nlists = [\n[\"package\"],\n[ # [\n\"x\"],\n]\n",
        "[package]\ndescription = \"\"\"a \\\"\"\" b\"\"\"\"\"\n",
        "[package]\ndescription = \"a \\\"[ b\" # [ {\n",
        "[target.\'cfg(target_os = \"ios\")\'.dependencies]\nhalf = { version = \"1\" }\n",
    ] {
        let text = format!("{before}{}", manifest("[\"Network\"]"));
        assert_eq!(names(&text), some(&["Network"]), "{text}");
    }
}

#[test]
fn another_tools_inline_table_is_passed_over() {
    let text = "[package.metadata]\nbundle = { frameworks = [\"Not a name\"] }\n\
                framebind = {\n  plugin = \"dev.framebind.half\",\n}\n";
    assert_eq!(names(text), some(&[]));
}

/// A manifest that names `count` frameworks, `<letter>0` and so on.
fn many(letter: char, count: usize) -> String {
    let list: Vec<String> = (0..count).map(|at| format!("\"{letter}{at}\"")).collect();
    manifest(&format!("[{}]", list.join(", ")))
}

#[test]
fn an_app_names_at_most_64_frameworks() {
    let named: Vec<String> = {
        let mut named: Vec<String> = (0..64).map(|at| format!("F{at}")).collect();
        named.sort();
        named
    };
    let extra: Vec<&str> = named.iter().map(String::as_str).collect();
    // The same 64 from two crates are 64.
    let crates = [("a", many('F', 64)), ("b", many('F', 64))];
    let (_, _, outcome) = build_with(Platform::Mac, &crates, &extra);
    assert_eq!(outcome, Ok(()));
    for crates in [
        vec![("a", many('F', 64)), ("b", many('G', 1))],
        vec![("b", many('F', 65))],
    ] {
        let (mac, _, outcome) = build_with(Platform::Mac, &crates, &[]);
        assert_eq!(
            outcome.expect_err("one too many").to_string(),
            "/deps/b/Cargo.toml takes the app past 64 Apple frameworks named by its crates; \
             framebind links no more"
        );
        assert!(mac.ran().iter().all(|line| !line.contains("swiftc")));
    }
}

#[test]
fn a_manifest_over_the_read_limit_stops_the_build() {
    let long = format!(
        "# {}\n{}",
        "x".repeat(1024 * 1024),
        manifest("[\"Network\"]")
    );
    let (_, _, outcome) = build_with(Platform::Mac, &[("long", long)], &[]);
    assert_eq!(
        outcome.expect_err("too long").to_string(),
        "/deps/long/Cargo.toml cannot be read; the build reads the frameworks a crate names there"
    );
}
