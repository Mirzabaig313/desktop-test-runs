//! Which files make an app: the Android manifest, the Apple settings, or both
//! (`desktop` has the desktop settings).

use std::path::{Path, PathBuf};

use super::{MANIFEST, setup_message};
use crate::project::{find, locate};
use crate::system::Os;
use crate::system::fake::FakeSystem;

fn fake(files: &[&str]) -> FakeSystem {
    let mut fake = FakeSystem::new(Os::MacOs);
    fake.current_folder("/work/hello/crates/app");
    for name in files {
        let text = if name.ends_with("-app.properties") {
            MANIFEST
        } else {
            "apple.platforms = ios\n"
        };
        fake.file(&Path::new("/work/hello").join(name), text.as_bytes());
    }
    fake
}

#[test]
fn either_file_marks_the_app_folder() {
    for files in [
        vec!["framebind-app.properties"],
        vec!["framebind-apple.properties"],
        vec!["framebind-app.properties", "framebind-apple.properties"],
    ] {
        assert_eq!(
            locate(&fake(&files)).expect("read"),
            Some(PathBuf::from("/work/hello")),
            "{files:?}"
        );
    }
    assert_eq!(locate(&fake(&[])).expect("read"), None);
}

#[test]
fn the_nearest_file_of_either_kind_wins() {
    let mut machine = fake(&["framebind-app.properties"]);
    machine.file(
        Path::new("/work/hello/crates/framebind-apple.properties"),
        b"apple.platforms = mac\n",
    );
    assert_eq!(
        locate(&machine).expect("read"),
        Some(PathBuf::from("/work/hello/crates"))
    );
}

#[test]
fn android_commands_find_an_app_by_manifest() {
    for files in [
        vec!["framebind-app.properties"],
        vec!["framebind-app.properties", "framebind-apple.properties"],
    ] {
        let app = find(&fake(&files)).expect("found");
        assert_eq!(app.folder, Path::new("/work/hello"), "{files:?}");
    }
}

#[test]
fn android_commands_refuse_an_apple_only_app() {
    assert_eq!(
        setup_message(find(&fake(&["framebind-apple.properties"]))),
        "framebind-app.properties is not in this app's folder, and this command works on the \
         Android half (the app has framebind-apple.properties only); for its Apple half name a \
         platform: framebind run or framebind build with mac, ios-sim or ios"
    );
}

#[test]
fn no_file_says_to_create_an_app() {
    assert_eq!(
        setup_message(find(&fake(&[]))),
        "no framebind-app.properties in this folder or above; run framebind create <folder> \
         to start an app"
    );
}
