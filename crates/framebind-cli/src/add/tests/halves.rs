//! `add` of a plugin's Apple or desktop half: the crate it goes to, the line printed, an app with
//! no Android half, and the refusals.

use std::path::Path;

use super::{Project, assert_refused, ok, template};
use crate::add::PLUGIN_HINT;
use crate::arguments::AddOptions;
use crate::exit::{Failure, Outcome};
use crate::pins::FRAMEWORK_VERSION;
use crate::project::apple::read_apple;
use crate::system::Captured;

const APPLE_FILE: &str = "framebind-apple.properties";
const STAMP: &str = "apple/FramebindHost/VERSION";

/// The app with an Apple half and a desktop crate beside its Android half.
fn project() -> Project {
    let mut project = Project::new();
    let settings = "apple.platforms = ios,mac\napple.id = com.example.hello\napple.name = Hello\n\
                    apple.crate = hello-apple\n";
    put(&mut project, APPLE_FILE, settings);
    put(&mut project, STAMP, &format!("{FRAMEWORK_VERSION}\n"));
    put(&mut project, "crates/hello-apple/Cargo.toml", "[package]\n");
    put(
        &mut project,
        "crates/hello-desktop/Cargo.toml",
        "[package]\n",
    );
    project
}

fn put(project: &mut Project, relative: &str, text: &str) {
    let path = project.app.join(relative);
    project.fake.file(&path, text.as_bytes());
}

fn remove(project: &mut Project, relative: &str) {
    let path = project.app.join(relative);
    project.fake.remove(&path);
}

fn add(project: &mut Project, name: &str) -> Result<String, Failure> {
    let cargo = project.cargo.clone();
    project.fake.answer(&cargo, &["add", name], ok());
    project.run(&AddOptions::Crate {
        name: name.to_owned(),
        cargo_arguments: Vec::new(),
    })
}

/// The one run of a half's `add`: `cargo add` in `folder`.
fn only_run(folder: &str, name: &str) -> Vec<(String, Vec<String>)> {
    vec![(
        format!("/work/hello/crates/{folder}"),
        vec!["add".to_owned(), name.to_owned()],
    )]
}

#[test]
fn a_half_goes_to_its_platforms_crate_and_its_line_is_printed() {
    for (name, folder, line) in [
        (
            "framebind-plugin-connectivity-apple",
            "hello-apple",
            ".platform_half(framebind_plugin_connectivity_apple::ConnectivityHalf::new())",
        ),
        (
            "framebind-plugin-file-picker-apple@0.1.0",
            "hello-apple",
            ".platform_half(framebind_plugin_file_picker_apple::FilePickerHalf::new())",
        ),
        (
            "framebind-plugin-https-apple",
            "hello-apple",
            ".platform_half(framebind_plugin_https_apple::HttpsHalf::from_info_plist(\
             framebind_plugin_https_apple::DEFAULT_CONCURRENCY))",
        ),
        (
            "framebind-plugin-connectivity-desktop",
            "hello-desktop",
            ".platform_half(framebind_plugin_connectivity_desktop::ConnectivityHalf::new())",
        ),
        (
            "framebind-plugin-file-picker-desktop",
            "hello-desktop",
            ".platform_half(framebind_plugin_file_picker_desktop::FilePickerHalf::new())",
        ),
        (
            "framebind-plugin-https-desktop",
            "hello-desktop",
            ".platform_half(framebind_plugin_https_desktop::HttpsHalf::new(&[\"api.example.com\"], \
             framebind_plugin_https_desktop::DEFAULT_CONCURRENCY)\
             .expect(\"each host is a name, or a name and a port\"))",
        ),
        (
            "framebind-plugin-notifications-desktop",
            "hello-desktop",
            ".platform_half(framebind_plugin_notifications_desktop::NotificationsHalf::new())",
        ),
        (
            "framebind-plugin-secure-store-apple",
            "hello-apple",
            ".platform_half(framebind_plugin_secure_store_apple::SecureStoreHalf::new())",
        ),
        (
            "framebind-plugin-secure-store-desktop",
            "hello-desktop",
            ".platform_half(framebind_plugin_secure_store_desktop::SecureStoreHalf::new(\
             \"com.example.notes\").expect(\"the id is the window's\"))",
        ),
    ] {
        let mut project = project();
        let printed = add(&mut project, name).expect("added");
        assert!(printed.contains(&format!("    {line}\n")), "{printed}");
        assert_eq!(project.runs(), only_run(folder, name), "{name}");
    }
}

#[test]
fn another_authors_half_gets_the_general_line() {
    let mut project = project();
    let printed = add(&mut project, "star-rating-apple").expect("added");
    assert!(printed.contains("add .platform_half(..)"), "{printed}");
    assert!(printed.contains("framebind_apple::app! line"), "{printed}");
    assert_eq!(project.runs(), only_run("hello-apple", "star-rating-apple"));
}

#[test]
fn an_app_with_no_android_half_takes_a_half() {
    let mut project = project();
    remove(&mut project, "framebind-app.properties");
    for (name, folder) in [
        ("framebind-plugin-connectivity-apple", "hello-apple"),
        ("framebind-plugin-connectivity-desktop", "hello-desktop"),
    ] {
        add(&mut project, name).expect("added");
        let runs = project.runs();
        assert_eq!(runs[runs.len() - 1..], only_run(folder, name)[..]);
    }
}

#[test]
fn an_app_with_no_apple_half_finds_its_desktop_crate() {
    let mut project = project();
    remove(&mut project, APPLE_FILE);
    let name = "framebind-plugin-connectivity-desktop";
    add(&mut project, name).expect("added");
    assert_eq!(project.runs(), only_run("hello-desktop", name));
}

/// What `add` prints for the Rust half of the connectivity plugin in an app with an Android half.
fn connectivity_on_android() -> String {
    format!(
        "Added the plugin's Rust half to the app's views crate. An Android app needs its Kotlin \
         half too, which framebind add does not write:\n\
         In the dependencies of the app module's build.gradle.kts:\n    \
         implementation(\"dev.framebind:plugin-connectivity:{FRAMEWORK_VERSION}\")\n\
         In framebind-app.properties:\n    \
         plugin.framebind-plugin-connectivity.module = dev.framebind:plugin-connectivity\n    \
         plugin.framebind-plugin-connectivity.class = \
         dev.framebind.plugin.connectivity.ConnectivityPlugin\n    \
         permission.android.permission.ACCESS_NETWORK_STATE = true\n\
         In the plugins list of MainActivity.kt:\n    \
         dev.framebind.plugin.connectivity.ConnectivityPlugin()\n\
         The permission key is your consent: the build fails without it.\n"
    )
}

#[test]
fn the_rust_half_names_the_halves_the_app_needs() {
    let name = "framebind-plugin-connectivity";
    let kotlin = connectivity_on_android();
    let apple = "The app's Apple crate needs the plugin's half too: framebind add \
                 framebind-plugin-connectivity-apple\n";
    let desktop = "The app's desktop crate needs the plugin's half too: framebind add \
                   framebind-plugin-connectivity-desktop\n";
    let mut both = project();
    assert_eq!(
        add(&mut both, name).expect("added"),
        format!("{kotlin}{apple}{desktop}")
    );
    let mut without_desktop = project();
    remove(&mut without_desktop, "crates/hello-desktop/Cargo.toml");
    assert_eq!(
        add(&mut without_desktop, name).expect("added"),
        format!("{kotlin}{apple}")
    );
    let mut android_only = Project::new();
    assert_eq!(add(&mut android_only, name).expect("added"), kotlin);
    let mut other = project();
    assert_eq!(add(&mut other, "serde").expect("added"), PLUGIN_HINT);
}

#[test]
fn the_kotlin_half_of_each_new_plugin_is_named() {
    let printed = add(&mut Project::new(), "framebind-plugin-notifications").expect("added");
    for line in [
        &*format!("implementation(\"dev.framebind:plugin-notifications:{FRAMEWORK_VERSION}\")"),
        "plugin.framebind-plugin-notifications.module = dev.framebind:plugin-notifications",
        "plugin.framebind-plugin-notifications.class = \
         dev.framebind.plugin.notifications.NotificationsPlugin",
        "permission.android.permission.POST_NOTIFICATIONS = true",
        "dev.framebind.plugin.notifications.NotificationsPlugin()",
    ] {
        assert!(printed.contains(&format!("    {line}\n")), "{printed}");
    }
    assert!(printed.contains("call request_access from a tap of the user's"));
    let printed = add(&mut Project::new(), "framebind-plugin-secure-store").expect("added");
    for line in [
        "plugin.framebind-plugin-secure-store.class = \
         dev.framebind.plugin.securestore.SecureStorePlugin",
        "dev.framebind.plugin.securestore.SecureStorePlugin()",
    ] {
        assert!(printed.contains(&format!("    {line}\n")), "{printed}");
    }
    assert!(!printed.contains("permission"), "{printed}");
}

/// No crate of that name is published: `add` names none, and treats it as any unknown name.
#[test]
fn the_notifications_have_no_apple_half() {
    let name = "framebind-plugin-notifications";
    let missing = "The plugin has no half for the iPhone and the Mac: each call answers \
                   Unavailable there.\n";
    let printed = add(&mut project(), name).expect("added");
    assert!(printed.ends_with(&format!(
        "framebind add framebind-plugin-notifications-desktop\n{missing}"
    )));
    assert!(!printed.contains("notifications-apple"), "{printed}");
    let mut android_only = Project::new();
    let printed = add(&mut android_only, name).expect("added");
    assert!(!printed.contains("iPhone"), "{printed}");
    let general = add(&mut project(), "star-rating-apple").expect("added");
    let printed = add(&mut project(), "framebind-plugin-notifications-apple").expect("added");
    assert_eq!(printed, general);
}

#[test]
fn the_new_halves_say_what_a_line_cannot() {
    for (half, says) in [
        ("notifications-desktop", ".desktop file is installed"),
        ("secure-store-apple", "every call answers NotSigned"),
        (
            "secure-store-desktop",
            "write the value of desktop.id in framebind-desktop.properties",
        ),
        (
            "secure-store-desktop",
            "SecureStore::app_only() stores nothing there",
        ),
        ("secure-store-desktop", "with no keyring there is no store"),
    ] {
        let printed = add(&mut project(), &format!("framebind-plugin-{half}")).expect("added");
        assert!(printed.contains(says), "{printed}");
    }
}

/// `add` of `name` is refused as a setup fault with `message`, and no tool ran.
fn refused(project: &mut Project, name: &str, message: &str) {
    let result = add(project, name);
    assert_refused(result, Outcome::Setup, message);
    assert_eq!(project.runs(), []);
}

#[test]
fn an_app_without_the_platform_refuses_its_half() {
    refused(
        &mut Project::new(),
        "framebind-plugin-connectivity-apple",
        "framebind-apple.properties is not in this app's folder, so the app has no Apple crate; a \
         crate whose name ends in -apple is a plugin's Apple half. Add one that is not with cargo \
         add in the folder of the crate that needs it",
    );
    refused(
        &mut Project::new(),
        "framebind-plugin-connectivity-desktop",
        "the app has no desktop crate: framebind add looks for it in crates/<name>-desktop, \
         beside the views crate crates/<name>; it is a binary crate with one \
         framebind_desktop::app! line, which the README of framebind-desktop shows. A crate whose \
         name ends in -desktop is a plugin's desktop half; add one that is not with cargo add in \
         the folder of the crate that needs it",
    );
}

#[test]
fn a_missing_apple_crate_or_a_shell_of_another_version_is_refused() {
    let name = "framebind-plugin-connectivity-apple";
    let mut gone = project();
    remove(&mut gone, "crates/hello-apple/Cargo.toml");
    refused(
        &mut gone,
        name,
        "the app's Apple crate has no Cargo.toml: framebind add looks for it in \
         crates/<apple.crate of framebind-apple.properties> of the app's Cargo workspace",
    );
    let mut old = project();
    put(&mut old, STAMP, "0.0.9\n");
    let failure = add(&mut old, name).expect_err("another version");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert!(failure.to_string().contains("is Framebind 0.0.9"));
    assert_eq!(old.runs(), []);
}

#[test]
fn outside_an_app_a_half_is_setup() {
    let mut project = project();
    project.fake.current_folder("/work");
    refused(
        &mut project,
        "framebind-plugin-connectivity-apple",
        "no framebind-app.properties, framebind-apple.properties or framebind-desktop.properties in \
         this folder or above; run framebind create <folder> to start an app",
    );
}

#[test]
fn the_templates_apple_settings_name_the_apple_crate() {
    let mut project = Project::new();
    let text = template(include_str!(
        "../../create/templates/framebind-apple.properties"
    ));
    put(&mut project, APPLE_FILE, &text);
    let settings = read_apple(&project.fake, Path::new("/work/hello"))
        .expect("read")
        .expect("there");
    assert_eq!(settings.crate_name, "hello-apple");
}

/// The layout of an app whose settings files are in a folder beside its crates:
/// `app.rust.workspace = ..`.
fn in_a_folder_of_its_own() -> Project {
    let mut project = project();
    let manifest = project.text("framebind-app.properties");
    let moved = manifest.replace("app.rust.workspace = .\n", "app.rust.workspace = ..\n");
    assert_ne!(manifest, moved);
    put(&mut project, "framebind-app.properties", &moved);
    for folder in ["hello", "hello-android", "hello-apple", "hello-desktop"] {
        let old = format!("crates/{folder}/Cargo.toml");
        project.fake.remove(&Path::new("/work/hello").join(&old));
        project
            .fake
            .file(&Path::new("/work").join(&old), b"[package]\n");
    }
    project
        .fake
        .file(Path::new("/work/Cargo.toml"), b"[workspace]\n")
        .file(Path::new("/work/Cargo.lock"), b"");
    project
}

#[test]
fn a_half_goes_to_the_workspace_the_app_names() {
    for (name, folder) in [
        ("framebind-plugin-connectivity-apple", "hello-apple"),
        ("framebind-plugin-connectivity-desktop", "hello-desktop"),
    ] {
        let mut project = in_a_folder_of_its_own();
        add(&mut project, name).expect("added");
        let run = (
            format!("/work/crates/{folder}"),
            vec!["add".to_owned(), name.to_owned()],
        );
        assert_eq!(project.runs(), [run]);
    }
    let mut project = in_a_folder_of_its_own();
    let printed = add(&mut project, "framebind-plugin-connectivity").expect("added");
    assert!(printed.contains("framebind add framebind-plugin-connectivity-desktop\n"));
}

#[test]
fn an_underscore_in_a_name_is_a_hyphen() {
    let mut project = project();
    let name = "framebind_plugin_connectivity_apple";
    let printed = add(&mut project, name).expect("added");
    assert!(printed.contains("_connectivity_apple::ConnectivityHalf::new())"));
    assert_eq!(project.runs(), only_run("hello-apple", name));
    let printed = add(&mut self::project(), "framebind_plugin_connectivity").expect("added");
    assert!(printed.contains("framebind add framebind-plugin-connectivity-apple\n"));
}

#[test]
fn the_halves_are_named_at_the_version_asked_for() {
    for (version, shown) in [
        (
            "@=0.1.0",
            "framebind add framebind-plugin-connectivity-apple@=0.1.0\n",
        ),
        (
            "@>=0.1.0",
            "framebind add \"framebind-plugin-connectivity-apple@>=0.1.0\"\n",
        ),
    ] {
        let name = format!("framebind-plugin-connectivity{version}");
        let printed = add(&mut project(), &name).expect("added");
        assert!(printed.contains(shown), "{printed}");
    }
}

#[test]
fn the_https_lines_say_where_the_hosts_go() {
    let printed = add(&mut project(), "framebind-plugin-https-apple").expect("added");
    assert!(printed.contains("the key dev.framebind.plugin.https.ALLOWED_HOSTS of the Info.plist"));
    let printed = add(&mut project(), "framebind-plugin-https-desktop").expect("added");
    assert!(printed.contains("\"api.example.com\" stands for your app's own host"));
}

#[test]
fn a_failed_cargo_add_names_the_crate_of_the_half() {
    for (name, what) in [
        ("framebind-plugin-connectivity-apple", "Apple crate"),
        ("framebind-plugin-connectivity-desktop", "desktop crate"),
    ] {
        let mut project = project();
        let cargo = project.cargo.clone();
        let failed = Captured::exited(101, "", "");
        project.fake.answer(&cargo, &["add", name], failed);
        let result = project.run(&AddOptions::Crate {
            name: name.to_owned(),
            cargo_arguments: Vec::new(),
        });
        let message = format!("cargo add failed in the app's {what}; its error is above");
        assert_refused(result, Outcome::StepFailed, &message);
    }
}

/// The app of [`project`] with no Android half.
fn without_android() -> Project {
    let mut project = project();
    remove(&mut project, "framebind-app.properties");
    project
}

#[test]
fn an_app_with_no_android_half_takes_a_rust_package() {
    let mut project = without_android();
    let name = "framebind-plugin-connectivity";
    assert_eq!(
        add(&mut project, name).expect("added"),
        "Added the package to the app's views crate.\n\
         The app's Apple crate needs the plugin's half too: framebind add \
         framebind-plugin-connectivity-apple\n\
         The app's desktop crate needs the plugin's half too: framebind add \
         framebind-plugin-connectivity-desktop\n"
    );
    assert_eq!(project.runs(), only_run("hello", name));
}

#[test]
fn an_app_with_no_android_half_refuses_what_it_cannot_place() {
    let mut gone = without_android();
    remove(&mut gone, "crates/hello/Cargo.toml");
    refused(
        &mut gone,
        "serde",
        "the app's views crate has no Cargo.toml: framebind add looks for it in crates/<name>, \
         where apple.crate is <name>-apple",
    );
    let mut unnamed = without_android();
    let settings = unnamed
        .text(APPLE_FILE)
        .replace("hello-apple", "hello-library");
    put(&mut unnamed, APPLE_FILE, &settings);
    refused(
        &mut unnamed,
        "serde",
        "apple.crate in framebind-apple.properties does not end in -apple, so framebind add cannot \
         tell the app's views crate; it adds to crates/<name> when apple.crate is <name>-apple",
    );
    let mut old = without_android();
    put(&mut old, STAMP, "0.0.9\n");
    let failure = add(&mut old, "serde").expect_err("another version");
    assert!(failure.to_string().contains("is Framebind 0.0.9"));
    assert_eq!(old.runs(), []);
}

const DESKTOP_FILE: &str = "framebind-desktop.properties";

/// An app with a desktop half only, as `create --platforms linux` writes it.
fn desktop_only() -> Project {
    let mut project = without_android();
    for file in [APPLE_FILE, STAMP, "crates/hello-apple/Cargo.toml"] {
        remove(&mut project, file);
    }
    let settings = template(include_str!(
        "../../create/templates/framebind-desktop.properties"
    ));
    put(&mut project, DESKTOP_FILE, &settings);
    project
}

#[test]
fn a_desktop_only_app_takes_a_rust_package() {
    let mut project = desktop_only();
    assert_eq!(
        add(&mut project, "serde").expect("added"),
        "Added the package to the app's views crate.\n"
    );
    assert_eq!(project.runs(), only_run("hello", "serde"));
    let name = "framebind-plugin-connectivity";
    assert_eq!(
        add(&mut desktop_only(), name).expect("added"),
        "Added the package to the app's views crate.\n\
         The app's desktop crate needs the plugin's half too: framebind add \
         framebind-plugin-connectivity-desktop\n"
    );
}

#[test]
fn a_desktop_only_app_places_each_half_truly() {
    let name = "framebind-plugin-https-desktop";
    let mut project = desktop_only();
    add(&mut project, name).expect("added");
    assert_eq!(project.runs(), only_run("hello-desktop", name));
    refused(
        &mut desktop_only(),
        "framebind-plugin-https-apple",
        "framebind-apple.properties is not in this app's folder, so the app has no Apple crate; a \
         crate whose name ends in -apple is a plugin's Apple half. Add one that is not with cargo \
         add in the folder of the crate that needs it",
    );
}

#[test]
fn an_apple_only_app_has_no_desktop_crate() {
    let mut project = without_android();
    remove(&mut project, "crates/hello-desktop/Cargo.toml");
    let failure = add(&mut project, "framebind-plugin-https-desktop").expect_err("no crate");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert!(failure.to_string().contains("the app has no desktop crate"));
    assert_eq!(project.runs(), []);
    assert_eq!(
        add(&mut project, "serde").expect("added"),
        "Added the package to the app's views crate.\n"
    );
}

/// `desktop.crate` names the crate, whatever the app's other files say.
#[test]
fn the_desktop_settings_name_the_desktop_crate() {
    let name = "framebind-plugin-https-desktop";
    let mut project = project();
    let settings = template(include_str!(
        "../../create/templates/framebind-desktop.properties"
    ));
    put(
        &mut project,
        DESKTOP_FILE,
        &settings.replace("hello-desktop", "hello-program"),
    );
    put(
        &mut project,
        "crates/hello-program/Cargo.toml",
        "[package]\n",
    );
    add(&mut project, name).expect("added");
    assert_eq!(project.runs(), only_run("hello-program", name));
    let mut gone = desktop_only();
    remove(&mut gone, "crates/hello-desktop/Cargo.toml");
    refused(
        &mut gone,
        name,
        "the app's desktop crate has no Cargo.toml: framebind add looks for it in \
         crates/<desktop.crate of framebind-desktop.properties> of the app's Cargo workspace",
    );
}

#[test]
fn a_desktop_only_app_names_its_own_key() {
    let mut unnamed = desktop_only();
    let settings = unnamed
        .text(DESKTOP_FILE)
        .replace("hello-desktop", "hello-program");
    put(&mut unnamed, DESKTOP_FILE, &settings);
    refused(
        &mut unnamed,
        "serde",
        "desktop.crate in framebind-desktop.properties does not end in -desktop, so framebind add \
         cannot tell the app's views crate; it adds to crates/<name> when desktop.crate is \
         <name>-desktop",
    );
    let mut gone = desktop_only();
    remove(&mut gone, "crates/hello/Cargo.toml");
    refused(
        &mut gone,
        "serde",
        "the app's views crate has no Cargo.toml: framebind add looks for it in crates/<name>, \
         where desktop.crate is <name>-desktop",
    );
}
