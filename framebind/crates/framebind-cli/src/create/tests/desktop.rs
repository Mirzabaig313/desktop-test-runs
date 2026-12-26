//! The desktop half of the template: its files for each list of platforms, the program's crate,
//! the settings, the Windows build script and linker settings, and the placeholder icons.

use std::path::Path;

use super::platforms::written_files;
use super::{app_root, machine, make_app, options};
use crate::arguments::CreateOptions;
use crate::create::render::{Rendered, Values, render};
use crate::exit::Outcome;
use crate::pins::{ANDROID_TARGETS, APPLE_TARGETS, FRAMEWORK_VERSION, MAX_APP_ID_BYTES};
use crate::project::desktop::read_desktop;
use crate::project::platforms::Platforms;
use crate::system::fake::in_unix_form;
use crate::system::{Os, System};

const WORDS: [&str; 5] = ["android", "ios", "mac", "linux", "windows"];

/// The files an app with Linux or Windows gets.
const DESKTOP_FILES: [&str; 4] = [
    "framebind-desktop.properties",
    "crates/hello-app-desktop/Cargo.toml",
    "crates/hello-app-desktop/framebind-app.toml",
    "crates/hello-app-desktop/src/main.rs",
];

/// The files an app with Windows gets beside them.
const WINDOWS_FILES: [&str; 3] = [
    ".cargo/config.toml",
    "crates/hello-app-desktop/build.rs",
    "crates/hello-app-desktop/icon.ico",
];

/// The file an app with Linux gets beside them.
const LINUX_FILE: &str = "crates/hello-app-desktop/icon.svg";

/// Every list of one to five platforms.
fn every_list() -> Vec<String> {
    (1_usize..32)
        .map(|set| {
            let words: Vec<&str> = (0..5)
                .filter(|at| set & (1 << at) != 0)
                .map(|at| WORDS[at])
                .collect();
            words.join(",")
        })
        .collect()
}

fn app_for(list: &str) -> Vec<Rendered> {
    let platforms = Platforms::parse(list).expect("a platforms list");
    render(
        &Values::new("hello-app", "com.example.hello_app", "Hello App").with_platforms(platforms),
    )
    .expect("rendered")
}

fn holds(files: &[Rendered], path: &str) -> bool {
    files
        .iter()
        .any(|file| in_unix_form(&file.path.to_string_lossy()) == path)
}

fn bytes_of<'a>(files: &'a [Rendered], path: &str) -> &'a [u8] {
    &files
        .iter()
        .find(|file| in_unix_form(&file.path.to_string_lossy()) == path)
        .unwrap_or_else(|| panic!("{path} is not written"))
        .bytes
}

fn text<'a>(files: &'a [Rendered], path: &str) -> &'a str {
    std::str::from_utf8(bytes_of(files, path)).unwrap_or_else(|_| panic!("{path} is not text"))
}

/// The lines of `text` that are neither blank nor a comment starting with `comment`.
fn live<'a>(text: &'a str, comment: &str) -> Vec<&'a str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with(comment))
        .collect()
}

#[test]
fn the_desktop_files_follow_the_platforms() {
    for list in every_list() {
        let platforms = Platforms::parse(&list).expect("parses");
        let files = app_for(&list);
        for path in DESKTOP_FILES {
            assert_eq!(holds(&files, path), platforms.desktop(), "{list}: {path}");
        }
        for path in WINDOWS_FILES {
            assert_eq!(holds(&files, path), platforms.windows, "{list}: {path}");
        }
        assert_eq!(holds(&files, LINUX_FILE), platforms.linux, "{list}");
        let workspace: Vec<&str> = live(text(&files, "Cargo.toml"), "#");
        assert_eq!(
            workspace.contains(&"\"crates/hello-app-desktop\","),
            platforms.desktop(),
            "{list}: the member"
        );
        assert_eq!(
            workspace.contains(&format!("framebind-desktop = \"={FRAMEWORK_VERSION}\"").as_str()),
            platforms.desktop(),
            "{list}: the pin"
        );
    }
}

#[test]
fn no_desktop_file_without_linux_or_windows() {
    let known: Vec<&str> = DESKTOP_FILES
        .into_iter()
        .chain(WINDOWS_FILES)
        .chain([LINUX_FILE])
        .collect();
    for list in every_list() {
        let desktop = Platforms::parse(&list).expect("parses").desktop();
        for file in app_for(&list) {
            let path = in_unix_form(&file.path.to_string_lossy());
            if path.contains("desktop") || path.starts_with(".cargo") {
                assert!(desktop, "{list}: {path}");
                assert!(known.contains(&path.as_str()), "{path} is not in the lists");
            }
        }
    }
    for list in ["android", "ios,mac", "android,ios,mac"] {
        let files = app_for(list);
        for path in ["README.md", "Cargo.toml", "rust-toolchain.toml"] {
            let body = live(text(&files, path), "#").join("\n");
            for word in ["desktop", "Wayland", "Windows"] {
                assert!(!body.contains(word), "{list}: {path} names {word}");
            }
        }
    }
}

#[test]
fn desktop_only_apps_hold_nothing_else() {
    for list in ["linux", "windows", "linux,windows"] {
        let files = app_for(list);
        for file in &files {
            let path = in_unix_form(&file.path.to_string_lossy()).to_lowercase();
            for word in ["android", "gradle", "apple"] {
                assert!(!path.contains(word), "{list}: {path}");
            }
        }
        for path in ["README.md", "Cargo.toml", "rust-toolchain.toml"] {
            let body = live(text(&files, path), "# ").join("\n").to_lowercase();
            for word in ["android", "gradle", "apple"] {
                assert!(!body.contains(word), "{list}: {path} names {word}");
            }
        }
    }
}

#[test]
fn no_desktop_list_leaves_a_placeholder() {
    for list in every_list() {
        for file in app_for(&list) {
            let path = in_unix_form(&file.path.to_string_lossy());
            assert!(!path.contains("{{"), "{list}: {path}");
            if path.starts_with("apple/FramebindHost/") {
                continue;
            }
            if let Ok(body) = std::str::from_utf8(&file.bytes) {
                assert!(!body.contains("{{"), "{list}: {path}");
            }
        }
    }
}

const MAIN: &str = "crates/hello-app-desktop/src/main.rs";

#[test]
fn the_main_line_installs_zero_on_free() {
    let files = app_for("linux");
    // The three lines of the program, whole: `app!`'s default form installs `ZeroOnFree`, its
    // `zero_on_free = off` form does not.
    assert_eq!(
        live(text(&files, MAIN), "//"),
        [
            "#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = \"windows\")]",
            "#![forbid(unsafe_code)]",
            "framebind_desktop::app!(|| framebind_desktop::AppConfig::new(hello_app::app));",
        ]
    );
}

#[test]
fn the_manifest_holds_no_security_off_line() {
    let files = app_for("linux,windows");
    let manifest = text(&files, "crates/hello-app-desktop/framebind-app.toml");
    assert_eq!(live(manifest, "#"), Vec::<&str>::new(), "comments only");
}

#[test]
fn the_binary_is_named_after_the_app() {
    let files = app_for("linux,windows");
    let manifest = live(text(&files, "crates/hello-app-desktop/Cargo.toml"), "#");
    let at = manifest
        .iter()
        .position(|line| *line == "[[bin]]")
        .expect("a [[bin]] table");
    assert_eq!(
        manifest[at + 1..at + 4],
        [
            "name = \"hello-app\"",
            "path = \"src/main.rs\"",
            "doc = false"
        ]
    );
    for line in [
        "name = \"hello-app-desktop\"",
        "framebind-desktop.workspace = true",
        "hello-app = { path = \"../hello-app\" }",
    ] {
        assert!(manifest.contains(&line), "{line}");
    }
}

#[test]
fn the_toolchain_lists_no_desktop_target() {
    for list in every_list() {
        let files = app_for(&list);
        let toolchain = text(&files, "rust-toolchain.toml");
        for line in live(toolchain, "#") {
            if let Some(target) = line
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix("\","))
            {
                assert!(
                    ANDROID_TARGETS.contains(&target) || APPLE_TARGETS.contains(&target),
                    "{list}: {target}"
                );
            }
        }
    }
}

#[test]
fn the_settings_take_the_id_and_label() {
    for (list, desktop) in [
        ("linux", "linux"),
        ("windows,android", "windows"),
        ("android,ios,mac,linux,windows", "linux,windows"),
    ] {
        let mut fake = machine(Os::Linux, 0);
        let given = CreateOptions {
            id: Some("org.acme.my_notes".to_owned()),
            name: Some("My Notes = 1".to_owned()),
            platforms: Some(list.to_owned()),
            ..options("hello", true)
        };
        make_app(&given, false, &fake).expect("created");
        fake.current_folder("/work/hello/crates/hello-desktop");
        let settings = read_desktop(&fake, &app_root(Os::Linux))
            .expect("the tool reads its own file")
            .expect("a desktop file");
        assert_eq!(settings.platforms.desktop_list(), desktop, "{list}");
        assert_eq!(settings.crate_name, "hello-desktop", "{list}");
        assert_eq!(settings.title, "My Notes = 1", "{list}");
        assert_eq!(settings.id, "org.acme.my_notes", "{list}");
    }
}

#[test]
fn an_id_past_the_app_id_bound_is_refused() {
    let longest = format!("a.{}", "b".repeat(MAX_APP_ID_BYTES - 2));
    let over = format!("{longest}b");
    for (id, created) in [(longest, true), (over, false)] {
        let fake = machine(Os::MacOs, 0);
        let given = CreateOptions {
            id: Some(id),
            ..options("hello", true)
        };
        let result = make_app(&given, false, &fake);
        if created {
            assert!(result.is_ok());
            continue;
        }
        let failure = result.expect_err("refused");
        assert_eq!(failure.outcome(), Outcome::BadArguments);
        assert_eq!(
            failure.message(),
            Some("the application id is longer than 247 bytes, the most a Linux app id holds")
        );
        assert_eq!(fake.file_paths().len(), 1, "nothing written");
    }
}

#[test]
fn every_host_writes_the_same_desktop_bytes() {
    let given = CreateOptions {
        platforms: Some("linux,windows".to_owned()),
        ..options("hello", true)
    };
    let written = |os: Os| {
        let fake = machine(os, 0);
        make_app(&given, false, &fake).expect("created");
        written_files(&fake, os)
    };
    let wanted = written(Os::MacOs);
    assert!(wanted.iter().any(|(name, _)| name == ".cargo/config.toml"));
    for os in [Os::Linux, Os::Windows] {
        assert!(written(os) == wanted, "{os:?}: a path or a byte differs");
    }
}

#[test]
fn the_static_runtime_is_the_one_cargo_setting() {
    let files = app_for("windows");
    assert_eq!(
        live(text(&files, ".cargo/config.toml"), "#"),
        [
            "[target.'cfg(all(windows, target_env = \"msvc\"))']",
            "rustflags = [\"-C\", \"target-feature=+crt-static\"]",
        ]
    );
}

fn build_script() -> String {
    text(&app_for("windows"), "crates/hello-app-desktop/build.rs").to_owned()
}

/// Every variable the build script reads: cargo's own three, and the one the tool sets. What the
/// script does with them runs in `tests/template.rs`.
#[test]
fn the_build_script_reads_one_variable() {
    let script = build_script();
    let read: Vec<&str> = script
        .split("var_os(")
        .skip(1)
        .map(|rest| rest.split([')', ',']).next().expect("an argument"))
        .collect();
    assert_eq!(read, ["name", "RESOURCES", "\"CARGO_MANIFEST_DIR\""]);
    let compared: Vec<&str> = script
        .split("is_set_to(\"")
        .skip(1)
        .map(|rest| rest.split('"').next().expect("a name"))
        .collect();
    assert_eq!(compared, ["CARGO_CFG_TARGET_OS", "CARGO_CFG_TARGET_ENV"]);
    assert!(script.contains("const RESOURCES: &str = \"FRAMEBIND_WINDOWS_RESOURCES\";"));
    for other in ["env::var(", "env::vars", "env!(", "args"] {
        assert!(!script.contains(other), "{other}");
    }
}

#[test]
fn the_build_script_names_its_rerun_lines() {
    let script = build_script();
    for line in [
        "println!(\"cargo:rerun-if-changed=build.rs\");",
        "println!(\"cargo:rerun-if-env-changed={RESOURCES}\");",
        "println!(\"cargo:rerun-if-changed={file}\");",
        "println!(\"cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800\");",
        "println!(\"cargo:rustc-link-arg-bins={file}\");",
        "println!(\"cargo:warning={GNU_WARNING}\");",
    ] {
        assert_eq!(
            script.lines().filter(|found| found.trim() == line).count(),
            1,
            "{line}"
        );
    }
    assert_eq!(
        script.matches("print").count(),
        6,
        "no line but cargo's own"
    );
}

#[test]
fn the_linux_icon_is_one_colour() {
    let files = app_for("linux");
    let icon = text(&files, LINUX_FILE);
    assert!(icon.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
    assert_eq!(icon.matches("fill=").count(), 1);
    // The placeholder colour of the other icons.
    assert!(icon.contains("fill=\"#3d5a80\""));
    for active in ["<script", "href", "<image", "url("] {
        assert!(!icon.contains(active), "{active}");
    }
}

#[test]
fn the_written_ico_is_the_placeholder() {
    let files = app_for("windows");
    let icon = bytes_of(&files, "crates/hello-app-desktop/icon.ico");
    assert_eq!(icon, crate::create::icon::placeholder_ico());
}

#[test]
fn the_readme_names_the_desktop_half() {
    let files = app_for("linux,windows");
    let readme = text(&files, "README.md");
    for part in [
        "`framebind run windows`",
        "`framebind build windows release`",
        "`target/desktop/windows/hello-app-<version>-windows-<processor>.zip`",
        "`framebind run linux`",
        "`framebind build linux release --exec /usr/bin/hello-app`",
        "`target/desktop/linux/hello-app-<version>-linux-<processor>.tar.gz`",
        "`crates/hello-app-desktop`",
        "`framebind-desktop.properties`",
        "Wayland",
        "X11",
        "C++ build tools",
        "`RUSTFLAGS`",
        "MSVC target",
        "The app id is `com.example.hello_app`",
    ] {
        assert!(readme.contains(part), "{part}");
    }
    let files = app_for("windows");
    let windows = text(&files, "README.md");
    assert!(!windows.contains("Wayland") && !windows.contains(" linux`"));
    assert!(!readme.contains("`cargo run"));
    let files = app_for("linux");
    let linux = text(&files, "README.md");
    assert!(!linux.contains("C++") && !linux.contains(" windows`"));
}

#[test]
fn a_desktop_only_app_is_no_android_app() {
    let mut fake = machine(Os::Linux, 0);
    let given = CreateOptions {
        platforms: Some("linux".to_owned()),
        ..options("hello", true)
    };
    make_app(&given, false, &fake).expect("created");
    fake.current_folder("/work/hello");
    assert!(!fake.is_file(Path::new("/work/hello/framebind-app.properties")));
    assert_eq!(
        crate::project::locate(&fake).expect("read").as_deref(),
        Some(Path::new("/work/hello"))
    );
}
