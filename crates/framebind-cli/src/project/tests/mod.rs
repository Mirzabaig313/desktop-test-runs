//! Finding the app, its four keys and the Android SDK, through the fake system.

mod apple;
mod bundle;
mod desktop;
mod included;
mod layout;
mod platforms;
pub(crate) mod properties;
mod version;

use std::path::{Path, PathBuf};

use super::{App, SdkSource, android_sdk, find, locate};
use crate::exit::Outcome;
use crate::system::Os;
use crate::system::fake::FakeSystem;

/// A manifest with the four keys the tool reads, as the template writes it.
const MANIFEST: &str = "app.android.id = com.example.hello\n\
                        app.android.project = android\n\
                        app.android.module = :app\n\
                        app.rust.workspace = .\n\
                        app.rust.crate = hello-android\n";

/// A fake in `/work/hello/crates/app` on macOS, with `text` as `/work/hello`'s manifest.
fn fake_app(text: &str) -> FakeSystem {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.current_folder("/work/hello/crates/app").file(
        Path::new("/work/hello/framebind-app.properties"),
        text.as_bytes(),
    );
    fake
}

fn setup_message(result: Result<App, crate::exit::Failure>) -> String {
    let failure = result.expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::Setup);
    failure.message().expect("a sentence").to_owned()
}

#[test]
fn the_app_is_found_two_folders_up() {
    let app = find(&fake_app(MANIFEST)).expect("found");
    let folder = Path::new("/work/hello");
    assert_eq!(app.folder, folder);
    assert_eq!(app.manifest, folder.join("framebind-app.properties"));
    assert_eq!(app.android_project, folder.join("android"));
    assert_eq!(app.android_module, ":app");
    assert_eq!(app.rust_workspace, folder.join("."));
    assert_eq!(app.android_id, "com.example.hello");
}

#[test]
fn the_nearest_manifest_wins() {
    let mut fake = fake_app(MANIFEST);
    fake.file(
        Path::new("/work/hello/crates/framebind-app.properties"),
        MANIFEST
            .replace("com.example.hello", "com.example.inner")
            .as_bytes(),
    );
    let app = find(&fake).expect("found");
    assert_eq!(app.folder, Path::new("/work/hello/crates"));
    assert_eq!(app.android_id, "com.example.inner");
}

#[test]
fn no_manifest_up_to_the_root_is_setup() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.current_folder("/work/hello/crates/app")
        .folder(Path::new("/work/hello/framebind-app.properties"));
    assert_eq!(
        setup_message(find(&fake)),
        "no framebind-app.properties in this folder or above; run framebind create <folder> \
         to start an app"
    );
}

#[test]
fn locate_tells_no_app_from_a_broken_one() {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.current_folder("/work/hello/crates");
    assert_eq!(locate(&fake).expect("read"), None);
    let mut broken = fake_app("app.android.id = \\u12\n");
    assert_eq!(
        locate(&broken).expect("read"),
        Some(PathBuf::from("/work/hello"))
    );
    assert!(find(&broken).is_err());
    broken.current_folder("/work");
    assert_eq!(locate(&broken).expect("read"), None);
}

#[test]
fn the_module_defaults_to_app() {
    let text = MANIFEST.replace("app.android.module = :app\n", "");
    assert_eq!(
        find(&fake_app(&text)).expect("found").android_module,
        ":app"
    );
    let text = MANIFEST.replace(":app", ":apps:phone");
    assert_eq!(
        find(&fake_app(&text)).expect("found").android_module,
        ":apps:phone"
    );
}

#[test]
fn each_missing_key_is_setup_naming_it() {
    for key in [
        "app.android.id",
        "app.android.project",
        "app.rust.workspace",
    ] {
        let text: String = MANIFEST
            .lines()
            .filter(|line| !line.starts_with(key))
            .map(|line| format!("{line}\n"))
            .collect();
        assert_eq!(
            setup_message(find(&fake_app(&text))),
            format!("framebind-app.properties has no {key}; add it"),
        );
        let empty = MANIFEST.replace(&format!("{key} = "), &format!("{key} =\n#"));
        assert_eq!(
            setup_message(find(&fake_app(&empty))),
            format!("framebind-app.properties has no {key}; add it"),
            "an empty value"
        );
    }
}

#[test]
fn a_bad_application_id_is_setup() {
    for id in [
        "1bad.id",
        "single",
        "com.example.",
        "com.ex ample",
        "com.example;rm",
    ] {
        let text = MANIFEST.replace("com.example.hello", id);
        assert_eq!(
            setup_message(find(&fake_app(&text))),
            "app.android.id in framebind-app.properties is not an application id (two or more \
             names joined by dots, each a letter followed by letters, digits or underscores)",
            "{id}"
        );
    }
}

#[test]
fn a_bad_module_path_is_setup() {
    for module in ["app", ":", ":../x", ":a/b", "::a"] {
        let text = MANIFEST.replace(":app", module);
        assert_eq!(
            setup_message(find(&fake_app(&text))),
            "app.android.module in framebind-app.properties is not a Gradle project path such \
             as :app",
            "{module}"
        );
    }
}

#[test]
fn a_byte_order_mark_is_skipped() {
    let text = format!("\u{feff}{MANIFEST}");
    assert_eq!(
        find(&fake_app(&text)).expect("found").android_id,
        "com.example.hello"
    );
}

#[test]
fn a_manifest_that_is_not_utf8_is_setup() {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.current_folder("/work/hello").file(
        Path::new("/work/hello/framebind-app.properties"),
        b"a = \xff\n",
    );
    assert_eq!(
        setup_message(find(&fake)),
        "framebind-app.properties is not UTF-8 text; save it as UTF-8"
    );
}

#[test]
fn a_manifest_over_the_limit_is_setup() {
    let limit = usize::try_from(crate::system::MAX_READ_BYTES).expect("fits");
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.current_folder("/work/hello").file(
        Path::new("/work/hello/framebind-app.properties"),
        &vec![b'#'; limit + 1],
    );
    assert_eq!(
        setup_message(find(&fake)),
        "framebind-app.properties cannot be read"
    );
}

#[test]
fn a_repeated_manifest_key_is_setup() {
    let text = format!("{MANIFEST}app.android.id = com.example.other\n");
    assert_eq!(
        setup_message(find(&fake_app(&text))),
        "line 6 of framebind-app.properties repeats a key given on line 1; give each key once"
    );
}

#[test]
fn a_backslash_in_a_manifest_key_is_setup() {
    let text = MANIFEST.replace("app.rust.crate", r"app.rust\.crate");
    assert_eq!(
        setup_message(find(&fake_app(&text))),
        "line 5 of framebind-app.properties holds a backslash in its key; write the key \
         without escapes"
    );
}

#[test]
fn a_continued_manifest_line_is_setup() {
    let text = MANIFEST.replace("hello-android\n", "hello-\\\n  android\n");
    assert_eq!(
        setup_message(find(&fake_app(&text))),
        "line 5 of framebind-app.properties ends in a backslash; a value continued on the next \
         line is not accepted"
    );
}

fn sdk_fake(os: Os) -> FakeSystem {
    FakeSystem::new(os)
}

#[test]
fn sdk_dir_comes_before_android_home() {
    let root = Path::new("/work/hello/android");
    let mut fake = sdk_fake(Os::Linux);
    fake.variable("ANDROID_HOME", "/opt/sdk").file(
        &root.join("local.properties"),
        b"# written by Android Studio\nsdk.dir=/home/me/Android/Sdk\n",
    );
    let sdk = android_sdk(&fake, Some(root)).expect("read").expect("set");
    assert_eq!(sdk.folder, PathBuf::from("/home/me/Android/Sdk"));
    assert_eq!(sdk.source, SdkSource::LocalProperties);
}

#[test]
fn android_home_is_the_fallback() {
    let root = Path::new("/work/hello/android");
    let mut fake = sdk_fake(Os::MacOs);
    fake.variable("ANDROID_HOME", "/opt/sdk");
    let sdk = android_sdk(&fake, Some(root)).expect("read").expect("set");
    assert_eq!(sdk.folder, PathBuf::from("/opt/sdk"));
    assert_eq!(sdk.source, SdkSource::AndroidHome);
    fake.file(&root.join("local.properties"), b"ndk.dir=/x\n");
    let sdk = android_sdk(&fake, Some(root)).expect("read").expect("set");
    assert_eq!(sdk.source, SdkSource::AndroidHome, "no sdk.dir line");
    let outside = android_sdk(&fake, None).expect("read").expect("set");
    assert_eq!(outside.source, SdkSource::AndroidHome);
}

#[test]
fn no_sdk_setting_is_none() {
    let mut fake = sdk_fake(Os::Linux);
    assert_eq!(android_sdk(&fake, None).expect("read"), None);
    fake.variable("ANDROID_HOME", "");
    assert_eq!(android_sdk(&fake, None).expect("read"), None);
}

#[test]
fn a_windows_sdk_dir_is_read_unescaped() {
    let root = Path::new(r"C:\apps\hello\android");
    let mut fake = sdk_fake(Os::Windows);
    fake.file(
        &root.join("local.properties"),
        b"sdk.dir=C\\:\\\\Users\\\\me\\\\AppData\\\\Local\\\\Android\\\\Sdk\r\n",
    );
    let sdk = android_sdk(&fake, Some(root)).expect("read").expect("set");
    assert_eq!(
        sdk.folder,
        PathBuf::from(r"C:\Users\me\AppData\Local\Android\Sdk")
    );
}

#[test]
fn a_relative_sdk_setting_is_setup() {
    let root = Path::new("/work/hello/android");
    let mut fake = sdk_fake(Os::Linux);
    fake.file(&root.join("local.properties"), b"sdk.dir=sdk\n");
    let failure = android_sdk(&fake, Some(root)).expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.message(),
        Some("sdk.dir in local.properties is not an absolute path")
    );
    let mut fake = sdk_fake(Os::Windows);
    fake.variable("ANDROID_HOME", r"Android\Sdk");
    let failure = android_sdk(&fake, None).expect_err("refused");
    assert_eq!(
        failure.message(),
        Some("ANDROID_HOME is not an absolute path")
    );
}

#[test]
fn a_continued_local_properties_line_is_setup() {
    let root = Path::new("/work/hello/android");
    let mut fake = sdk_fake(Os::Linux);
    fake.file(&root.join("local.properties"), b"a=b\\\nsdk.dir=/x\n");
    let failure = android_sdk(&fake, Some(root)).expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::Setup);
    assert_eq!(
        failure.message(),
        Some(
            "line 1 of local.properties ends in a backslash; a value continued on the next \
             line is not accepted"
        )
    );
}
