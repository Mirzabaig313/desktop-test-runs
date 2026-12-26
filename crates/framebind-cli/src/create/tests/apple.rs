//! The Apple half of the template: its files, the platform subsets, the keys and the names that
//! reach the plists, and the copy of the shell.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::create::files::FILES;
use crate::create::render::{ICONS, Rendered, Values, render};
use crate::pins::{APPLE_TARGETS, FRAMEWORK_VERSION};
use crate::project::platforms::Platforms;
use crate::project::properties::parse;
use crate::system::fake::in_unix_form;

const SUBSETS: [&str; 7] = [
    "android",
    "ios",
    "mac",
    "android,ios",
    "android,mac",
    "ios,mac",
    "android,ios,mac",
];

fn app_for(list: &str) -> Vec<Rendered> {
    let platforms = Platforms::parse(list).expect("a platforms list");
    render(
        &Values::new("hello-app", "com.example.hello_app", "Hello App").with_platforms(platforms),
    )
    .expect("rendered")
}

fn text<'a>(files: &'a [Rendered], path: &str) -> &'a str {
    let file = files
        .iter()
        .find(|file| file.path == Path::new(path))
        .unwrap_or_else(|| panic!("{path} is not written"));
    std::str::from_utf8(&file.bytes).unwrap_or_else(|_| panic!("{path} is not text"))
}

/// `text` without its comment lines, which may name the other platform's parts.
fn live(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

fn paths(files: &[Rendered]) -> BTreeSet<String> {
    files
        .iter()
        .map(|file| in_unix_form(&file.path.to_string_lossy()))
        .collect()
}

/// The folder `templates/` inside this crate's sources.
fn templates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/create/templates")
}

/// Every file below `root`, relative to it with `/`, without a Finder file.
fn files_below(root: &Path) -> BTreeSet<String> {
    fn walk(folder: &Path, prefix: &str, found: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(folder).expect("a readable template folder") {
            let entry = entry.expect("an entry");
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if path.is_dir() {
                walk(&path, &format!("{prefix}{name}/"), found);
            } else if name != ".DS_Store" {
                found.insert(format!("{prefix}{name}"));
            }
        }
    }
    let mut found = BTreeSet::new();
    walk(root, "", &mut found);
    found
}

#[test]
fn the_apple_files_of_an_app_are_listed() {
    let files = paths(&app_for("ios,mac"));
    let mut expected: BTreeSet<String> = [
        "crates/hello-app-apple/Cargo.toml",
        "crates/hello-app-apple/src/lib.rs",
        "apple/App/iOS/AppDelegate.swift",
        "apple/App/iOS/SceneDelegate.swift",
        "apple/App/iOS/Info.plist",
        "apple/App/macOS/AppDelegate.swift",
        "apple/App/macOS/Info.plist",
        "apple/App/PrivacyInfo.xcprivacy",
        "apple/App/Assets.xcassets/Contents.json",
        "apple/App/Assets.xcassets/AppIcon.appiconset/Contents.json",
    ]
    .map(str::to_owned)
    .into();
    for (name, _) in ICONS {
        expected.insert(format!(
            "apple/App/Assets.xcassets/AppIcon.appiconset/{name}"
        ));
    }
    let shell = files_below(&templates().join("apple/FramebindHost"));
    expected.extend(
        shell
            .iter()
            .map(|file| format!("apple/FramebindHost/{file}")),
    );
    let found: BTreeSet<String> = files
        .into_iter()
        .filter(|path| path.starts_with("apple/") || path.contains("-apple/"))
        .collect();
    assert_eq!(found, expected);
}

#[test]
fn every_template_file_is_in_the_table() {
    let listed: BTreeSet<String> = FILES.iter().map(|file| file.source.to_owned()).collect();
    assert_eq!(listed.len(), FILES.len(), "a source listed twice");
    assert_eq!(listed, files_below(&templates()));
}

#[test]
fn the_shell_copy_is_written_with_its_stamp() {
    let files = app_for("android,ios,mac");
    let copy = templates().join("apple/FramebindHost");
    for name in files_below(&copy) {
        let written = files
            .iter()
            .find(|file| file.path == Path::new("apple/FramebindHost").join(&name))
            .unwrap_or_else(|| panic!("{name} is not written"));
        assert_eq!(
            written.bytes,
            std::fs::read(copy.join(&name)).expect("read"),
            "{name}"
        );
    }
    assert_eq!(
        text(&files, "apple/FramebindHost/VERSION"),
        format!("{FRAMEWORK_VERSION}\n")
    );
}

/// The lab is Framebind's own (D-API-24): no manifest of a new app turns its feature on, and no
/// setting its Swift condition.
#[test]
fn a_new_app_has_no_lab() {
    for file in app_for("android,ios,mac") {
        let path = in_unix_form(&file.path.to_string_lossy());
        if path.starts_with("apple/FramebindHost/") {
            // The shell's own files name the condition around their lab code.
            continue;
        }
        let Ok(text) = std::str::from_utf8(&file.bytes) else {
            continue;
        };
        for word in ["\"lab\"", "FRAMEBIND_LAB", "with_lab", "LabScreen"] {
            assert!(!text.contains(word), "{path}: {word}");
        }
    }
}

#[test]
fn no_subset_leaves_a_placeholder_behind() {
    for list in SUBSETS {
        for file in app_for(list) {
            let path = file.path.to_string_lossy().into_owned();
            assert!(!path.contains("{{"), "{list}: {path}");
            let in_template = path.starts_with("apple/FramebindHost/") || path.ends_with(".png");
            if !in_template && !path.ends_with("gradlew.bat") && !path.ends_with(".jar") {
                let body = String::from_utf8(file.bytes).unwrap_or_else(|_| panic!("{path}"));
                assert!(!body.contains("{{"), "{list}: {path} holds a placeholder");
                assert!(
                    !body.contains("}}") || path.ends_with(".kt") || path.ends_with(".kts"),
                    "{list}: {path}"
                );
            }
        }
    }
}

#[test]
fn android_only_apps_hold_nothing_apple() {
    let files = app_for("android");
    for file in &files {
        let path = file.path.to_string_lossy().to_lowercase();
        assert!(!path.contains("apple") && !path.contains("xcass"), "{path}");
    }
    for path in [
        "Cargo.toml",
        "rust-toolchain.toml",
        "framebind-app.properties",
        "README.md",
    ] {
        assert!(
            !live(text(&files, path)).to_lowercase().contains("apple"),
            "{path}"
        );
    }
}

#[test]
fn apple_only_apps_hold_nothing_android() {
    for list in ["ios", "mac", "ios,mac"] {
        let files = app_for(list);
        for file in &files {
            let path = file.path.to_string_lossy().to_lowercase();
            assert!(
                !path.contains("android") && !path.contains("gradle"),
                "{list}: {path}"
            );
        }
        assert!(
            !paths(&files).contains("framebind-app.properties"),
            "{list}: the Android manifest is written"
        );
        let settings = parse(text(&files, "framebind-apple.properties")).expect("reads");
        assert_eq!(settings.get("apple.platforms"), Some(list));
        let workspace = live(text(&files, "Cargo.toml"));
        assert!(
            !workspace.contains("android"),
            "{list}: the workspace names android"
        );
        assert!(
            !live(text(&files, "rust-toolchain.toml")).contains("android"),
            "{list}"
        );
    }
}

#[test]
fn the_workspace_names_the_crates_of_its_platforms() {
    for list in SUBSETS {
        let files = app_for(list);
        let workspace = text(&files, "Cargo.toml");
        let platforms = Platforms::parse(list).expect("parses");
        let lines: Vec<&str> = workspace.lines().map(str::trim).collect();
        assert!(lines.contains(&"\"crates/hello-app\","), "{list}");
        assert_eq!(
            lines.contains(&"\"crates/hello-app-android\","),
            platforms.android,
            "{list}"
        );
        assert_eq!(
            lines.contains(&"\"crates/hello-app-apple\","),
            platforms.apple(),
            "{list}"
        );
        let pinned = format!("= \"={FRAMEWORK_VERSION}\"");
        assert_eq!(
            lines.contains(&format!("framebind-android {pinned}").as_str()),
            platforms.android,
            "{list}"
        );
        assert_eq!(
            lines.contains(&format!("framebind-apple {pinned}").as_str()),
            platforms.apple(),
            "{list}"
        );
    }
}

#[test]
fn the_toolchain_lists_the_targets_of_its_platforms() {
    for list in SUBSETS {
        let files = app_for(list);
        let toolchain = text(&files, "rust-toolchain.toml");
        let platforms = Platforms::parse(list).expect("parses");
        let wanted = |target: &str| match target {
            "aarch64-apple-darwin" => platforms.mac,
            target if APPLE_TARGETS.contains(&target) => platforms.ios,
            _ => platforms.android,
        };
        for target in [
            "aarch64-linux-android",
            "x86_64-linux-android",
            "aarch64-apple-ios",
            "aarch64-apple-ios-sim",
            "aarch64-apple-darwin",
        ] {
            assert_eq!(
                toolchain.contains(&format!("\"{target}\"")),
                wanted(target),
                "{list}: {target}"
            );
        }
    }
}

#[test]
fn the_apple_keys_are_written() {
    let files = app_for("android,ios,mac");
    let settings = parse(text(&files, "framebind-apple.properties")).expect("reads");
    assert_eq!(settings.get("apple.platforms"), Some("ios,mac"));
    assert_eq!(settings.get("apple.id"), Some("com.example.hello-app"));
    assert_eq!(settings.get("apple.name"), Some("Hello App"));
    assert_eq!(settings.get("apple.team"), Some(""));
    assert_eq!(settings.get("apple.crate"), Some("hello-app-apple"));
    let keys = text(&files, "framebind-apple.properties")
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .count();
    assert_eq!(keys, 5);
    let manifest = parse(text(&files, "framebind-app.properties")).expect("reads");
    assert_eq!(
        manifest.get("app.android.id"),
        Some("com.example.hello_app")
    );
}

#[test]
fn the_apple_list_drops_android() {
    for (list, written) in [
        ("ios", "ios"),
        ("mac", "mac"),
        ("ios,mac", "ios,mac"),
        ("android,ios", "ios"),
        ("mac,android", "mac"),
        ("android,ios,mac", "ios,mac"),
    ] {
        let files = app_for(list);
        let settings = parse(text(&files, "framebind-apple.properties")).expect("reads");
        assert_eq!(settings.get("apple.platforms"), Some(written), "{list}");
    }
}

#[test]
fn the_android_manifest_is_alike_everywhere() {
    let alone = app_for("android");
    let wanted = text(&alone, "framebind-app.properties");
    for list in ["android,ios", "android,mac", "android,ios,mac"] {
        assert_eq!(
            text(&app_for(list), "framebind-app.properties"),
            wanted,
            "{list}"
        );
    }
    let manifest = parse(wanted).expect("reads");
    for (key, _, _) in manifest.entries() {
        assert!(
            key.starts_with("app.android.")
                || key.starts_with("app.rust.")
                || key == "app.allow-screenshots",
            "{key}"
        );
    }
}

#[test]
fn the_apple_crate_is_a_static_library() {
    let files = app_for("ios");
    let manifest = text(&files, "crates/hello-app-apple/Cargo.toml");
    for line in [
        "name = \"hello-app-apple\"",
        "name = \"hello_app_apple\"",
        "crate-type = [\"staticlib\"]",
        "framebind-apple.workspace = true",
        "hello-app = { path = \"../hello-app\" }",
    ] {
        assert!(manifest.lines().any(|found| found == line), "{line}");
    }
    let library = text(&files, "crates/hello-app-apple/src/lib.rs");
    assert!(library.contains("framebind_apple::app!("));
    assert!(library.contains("hello_app::app"));
}

#[test]
fn the_plists_carry_the_apps_names() {
    let files = app_for("ios,mac");
    for path in ["apple/App/iOS/Info.plist", "apple/App/macOS/Info.plist"] {
        let plist = text(&files, path);
        for entry in [
            "<key>CFBundleIdentifier</key>\n\t<string>com.example.hello-app</string>",
            "<key>CFBundleExecutable</key>\n\t<string>hello_app</string>",
            "<key>CFBundleDisplayName</key>\n\t<string>Hello App</string>",
            "<key>CFBundleName</key>\n\t<string>Hello App</string>",
        ] {
            assert!(plist.contains(entry), "{path}: {entry}");
        }
    }
    let ios = text(&files, "apple/App/iOS/Info.plist");
    assert!(ios.contains("<string>App.SceneDelegate</string>"));
    assert!(
        !ios.contains("Gallery") && !text(&files, "apple/App/macOS/Info.plist").contains("Gallery")
    );
}

/// Without the key an iPhone runs the frame timer at 60 Hz at most, on a 120 Hz screen too.
#[test]
fn iphone_apps_may_draw_at_120_hz() {
    let files = app_for("ios,mac");
    let key = "<key>CADisableMinimumFrameDurationOnPhone</key>\n\t<true/>";
    let gallery = include_str!("../../../../../apple/Gallery/Info.plist");
    assert!(text(&files, "apple/App/iOS/Info.plist").contains(key));
    assert!(gallery.contains(key), "the gallery");
    assert!(!text(&files, "apple/App/macOS/Info.plist").contains(key));
}

#[test]
fn the_privacy_manifest_marks_the_frameworks_part() {
    let files = app_for("ios");
    let manifest = text(&files, "apple/App/PrivacyInfo.xcprivacy");
    let begin = manifest
        .find("<!-- Framebind: begin.")
        .expect("a begin marker");
    let end = manifest
        .find("<!-- Framebind: end.")
        .expect("an end marker");
    assert!(begin < end);
    assert!(manifest[begin..end].contains("NSPrivacyAccessedAPICategorySystemBootTime"));
    assert!(manifest.contains("<key>NSPrivacyTracking</key>\n\t<false/>"));
}

/// The files `Contents.json` names, with the pixel size each must have.
fn icon_slots(contents: &str) -> Vec<(String, u32)> {
    let value = |line: &str, key: &str| {
        line.trim()
            .strip_prefix(&format!("\"{key}\" : \""))
            .map(|rest| rest.trim_end_matches(['"', ',']).to_owned())
    };
    let (mut slots, mut name, mut size, mut scale) = (Vec::new(), None, None, None);
    for line in contents.lines() {
        name = value(line, "filename").or(name);
        size = value(line, "size").or(size);
        scale = value(line, "scale").or(scale);
        if line.trim().starts_with('}')
            && let (Some(file), Some(size)) = (name.take(), size.take())
        {
            let points: u32 = size
                .split('x')
                .next()
                .expect("a size")
                .parse()
                .expect("digits");
            let times: u32 = scale.take().map_or(1, |scale| {
                scale.trim_end_matches('x').parse().expect("digits")
            });
            slots.push((file, points * times));
        }
    }
    slots
}

#[test]
fn icon_files_have_their_named_size() {
    let files = app_for("ios,mac");
    let folder = "apple/App/Assets.xcassets/AppIcon.appiconset";
    let slots = icon_slots(text(&files, &format!("{folder}/Contents.json")));
    assert_eq!(slots.len(), 11, "the iPhone icon and ten Mac slots");
    for (name, pixels) in slots {
        let icon = files
            .iter()
            .find(|file| file.path == Path::new(folder).join(&name))
            .unwrap_or_else(|| panic!("{name} is named and not written"));
        let width = u32::from_be_bytes(icon.bytes[16..20].try_into().expect("4 bytes"));
        assert_eq!(width, pixels, "{name}");
    }
}

#[test]
fn the_readme_follows_the_platforms() {
    let android = app_for("android");
    let readme = text(&android, "README.md");
    assert!(readme.contains("`framebind run`") && readme.contains("`namespace`"));
    assert!(readme.contains("`framebind add <crate>`"));
    assert!(!readme.contains("Apple"));
    let apple = app_for("ios,mac");
    let readme = text(&apple, "README.md");
    assert!(readme.contains("Its platforms are ios,mac"));
    // Android's row of the commands table is the bare `framebind run`.
    assert!(!readme.contains("`framebind run`") && !readme.contains("namespace"));
    assert!(
        !readme.contains("framebind add"),
        "add refuses an app with no Android half"
    );
    assert!(readme.contains("`crates/hello-app-apple`") && readme.contains("apple.team"));
    assert!(readme.contains("framebind build ios-sim"));
    assert!(readme.contains("framebind run mac") && readme.contains("framebind run ios-sim"));
    assert!(!readme.contains("does not run the Apple half"));
}

fn app_with_id(list: &str, id: &str) -> Vec<Rendered> {
    let platforms = Platforms::parse(list).expect("a platforms list");
    render(&Values::new("hello-app", id, "Hello App").with_platforms(platforms)).expect("rendered")
}

/// The `CFBundleIdentifier` value of a plist.
fn bundle_identifier(plist: &str) -> &str {
    let (_, after) = plist
        .split_once("<key>CFBundleIdentifier</key>\n\t<string>")
        .expect("a bundle identifier");
    after.split_once("</string>").expect("closed").0
}

#[test]
fn the_apple_id_has_hyphens_for_underscores() {
    for (given, apple) in [
        ("com.example.hello_app", "com.example.hello-app"),
        ("com.acme.my_app", "com.acme.my-app"),
        ("org.acme.a_b_c.d_e", "org.acme.a-b-c.d-e"),
        ("com.acme.plain", "com.acme.plain"),
    ] {
        let files = app_with_id("android,ios,mac", given);
        let manifest = parse(text(&files, "framebind-app.properties")).expect("reads");
        let settings = parse(text(&files, "framebind-apple.properties")).expect("reads");
        assert_eq!(manifest.get("app.android.id"), Some(given), "{given}");
        assert_eq!(settings.get("apple.id"), Some(apple), "{given}");
    }
}

#[test]
fn one_value_names_the_apple_id_everywhere() {
    let files = app_with_id("android,ios,mac", "com.acme.my_app");
    let settings = parse(text(&files, "framebind-apple.properties")).expect("reads");
    let wanted = settings.get("apple.id").expect("the key");
    assert_eq!(wanted, "com.acme.my-app");
    for path in ["apple/App/iOS/Info.plist", "apple/App/macOS/Info.plist"] {
        assert_eq!(bundle_identifier(text(&files, path)), wanted, "{path}");
    }
    let readme = text(&files, "README.md");
    assert!(readme.contains(&format!("The bundle identifier is `{wanted}`")));
    assert!(readme.contains("The application id is `com.acme.my_app`"));
}

#[test]
fn apple_only_apps_hold_no_android_id() {
    for list in ["ios", "mac", "ios,mac"] {
        for file in app_with_id(list, "com.acme.zed_id") {
            let path = file.path.to_string_lossy().into_owned();
            if let Ok(body) = std::str::from_utf8(&file.bytes) {
                assert!(!body.contains("zed_id"), "{list}: {path}");
            }
        }
    }
    let android = app_with_id("android", "com.acme.zed_id");
    assert!(text(&android, "framebind-app.properties").contains("zed_id"));
}

#[test]
fn every_written_icon_is_named_by_the_set() {
    let files = app_for("ios,mac");
    let contents = text(
        &files,
        "apple/App/Assets.xcassets/AppIcon.appiconset/Contents.json",
    );
    let named: BTreeSet<String> = contents
        .lines()
        .filter_map(|line| line.trim().strip_prefix("\"filename\" : \""))
        .map(|rest| rest.trim_end_matches(['"', ',']).to_owned())
        .collect();
    let written: BTreeSet<String> = ICONS.iter().map(|(name, _)| (*name).to_owned()).collect();
    assert_eq!(named, written);
}
