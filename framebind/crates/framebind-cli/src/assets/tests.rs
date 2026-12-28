use std::path::Path;

use super::{Assets, MAX_ASSET_PATH_BYTES};
use crate::exit::{Failure, Outcome};
use crate::system::fake::{FakeSystem, in_unix_form};
use crate::system::{Os, SharedMode, System};

const APP: &str = "/work/hello";
const OUT: &str = "/out";

fn machine(files: &[&str]) -> FakeSystem {
    let mut fake = FakeSystem::new(Os::Linux);
    fake.folder(Path::new(APP)).folder(Path::new(OUT));
    for file in files {
        fake.file(&asset(file), file.as_bytes());
    }
    fake
}

fn asset(path: &str) -> std::path::PathBuf {
    Path::new(APP).join("assets").join(path)
}

fn copy(fake: &FakeSystem) -> Result<(), Failure> {
    let assets = Assets::find(fake, Path::new(APP))?.expect("the folder is there");
    assets.copy_into(fake, Path::new(OUT), "the bundle")
}

fn shipped(fake: &FakeSystem) -> Vec<String> {
    let files = fake.file_paths();
    let below = files.iter().filter_map(|file| file.strip_prefix(OUT).ok());
    below
        .map(|file| in_unix_form(&file.to_string_lossy()))
        .collect()
}

fn refusal(fake: &FakeSystem) -> String {
    let failure = Assets::find(fake, Path::new(APP))
        .map(|assets| assets.is_some())
        .expect_err("refused");
    assert_eq!(failure.outcome(), Outcome::Setup);
    failure.to_string()
}

#[test]
fn an_app_without_the_folder_has_no_assets() {
    let found = Assets::find(&machine(&[]), Path::new(APP)).expect("read");
    assert!(found.is_none());
}

#[test]
fn the_tree_is_copied_and_readable_for_all() {
    let mut fake = machine(&["images/b.png", "images/a.png", "logo.png", ".hidden"]);
    fake.folder(&asset("empty"));
    fake.executable(&asset("run"));
    copy(&fake).expect("copied");
    assert_eq!(
        shipped(&fake),
        [
            "assets/.hidden",
            "assets/images/a.png",
            "assets/images/b.png",
            "assets/logo.png",
            "assets/run",
        ]
    );
    let out = Path::new(OUT).join("assets");
    let bytes = fake.read(&out.join("images/a.png")).expect("copied");
    assert_eq!(bytes, b"images/a.png");
    for (path, mode) in [
        ("", SharedMode::Runs),
        ("images", SharedMode::Runs),
        ("empty", SharedMode::Runs),
        ("logo.png", SharedMode::Reads),
        ("run", SharedMode::Reads),
    ] {
        let place = if path.is_empty() {
            out.clone()
        } else {
            out.join(path)
        };
        assert_eq!(fake.mode(&place), Some(mode), "{path}");
    }
}

#[test]
fn what_file_managers_leave_does_not_ship() {
    let fake = machine(&[
        ".DS_Store",
        "images/.DS_Store",
        "images/Thumbs.db",
        "images/desktop.ini",
        "images/a.png",
    ]);
    copy(&fake).expect("copied");
    assert_eq!(shipped(&fake), ["assets/images/a.png"]);
}

#[test]
fn a_link_is_refused() {
    let elsewhere = Path::new("/home/dev/secret");
    for (link, name) in [
        ("images/a.png", "assets/images/a.png"),
        ("images", "assets/images"),
    ] {
        let mut fake = machine(&["images/a.png"]);
        fake.link(&asset(link), elsewhere);
        assert_eq!(
            refusal(&fake),
            format!("{name} is a symbolic link; put the file or the folder itself there")
        );
    }
    let mut fake = machine(&["a.png"]);
    fake.link(&Path::new(APP).join("assets"), elsewhere);
    assert!(refusal(&fake).starts_with("assets is a symbolic link"));
}

#[test]
fn what_is_no_file_and_no_folder_is_refused() {
    let mut fake = machine(&["a.png"]);
    fake.special(&asset("images/pipe"));
    assert_eq!(
        refusal(&fake),
        "assets/images/pipe is neither a file nor a folder; take it out"
    );
    let mut fake = machine(&[]);
    fake.file(&Path::new(APP).join("assets"), b"");
    assert!(refusal(&fake).starts_with("assets in the app's folder is not a folder"));
}

/// `\` and `:` separate names in a path of a Windows machine.
#[cfg(unix)]
#[test]
fn a_name_no_app_can_load_is_refused() {
    for (file, name) in [
        ("images/a:b.png", "assets/images/a:b.png"),
        ("a\\b.png", "assets/a\\b.png"),
        ("a\nb.png", "assets/a\\nb.png"),
        ("a\u{1b}[2J.png", "assets/a\\u{1b}[2J.png"),
        ("a\u{7f}.png", "assets/a\\u{7f}.png"),
    ] {
        let failure = refusal(&machine(&[file]));
        let wanted = format!("{name} is not a path an app can load");
        assert!(failure.starts_with(&wanted), "{failure}");
    }
    let mut fake = machine(&[]);
    let odd = crate::system::fake::non_utf8_argument();
    fake.file(&asset("images").join(odd), b"");
    assert!(refusal(&fake).starts_with("assets/images/a\u{fffd} is not a path"));
}

#[test]
fn the_longest_path_is_the_frameworks() {
    let fits = format!("images/{}", "a".repeat(MAX_ASSET_PATH_BYTES - 7));
    assert_eq!(copy(&machine(&[&fits])), Ok(()));
    let failure = refusal(&machine(&[&format!("{fits}a")]));
    assert!(failure.ends_with("at most 1024 bytes"), "{failure}");
}

#[test]
fn two_paths_in_another_case_are_refused() {
    for (files, first, second) in [
        (["x/a.png", "x/A.png"], "x/A.png", "x/a.png"),
        (["x/a.png", "X/b.png"], "X", "x"),
    ] {
        assert_eq!(
            refusal(&machine(&files)),
            format!(
                "assets/{first} and assets/{second} differ only in case, and some systems take \
                 them for one; rename one"
            )
        );
    }
    assert_eq!(copy(&machine(&["x/a.png", "y/A.png"])), Ok(()));
}

#[test]
fn a_folder_that_cannot_be_listed_is_named() {
    let mut fake = machine(&["images/a.png"]);
    fake.unlistable(&asset("images"));
    assert_eq!(refusal(&fake), "assets/images cannot be read");
}

#[test]
fn two_names_the_disk_takes_for_one_are_refused() {
    let place = Path::new(OUT).join("assets");
    let (one, two) = ("caf\u{e9}", "cafe\u{301}");
    let mut files = machine(&[one, two]);
    files.dangling(&place.join(one));
    let mut folders = machine(&["logo.png"]);
    folders
        .folder(&asset(one))
        .folder(&asset(two))
        .merges(&place.join(one));
    for fake in [files, folders] {
        let failure = copy(&fake).expect_err("lost");
        assert_eq!(failure.outcome(), Outcome::StepFailed);
        let wanted = format!("assets/{one} is lost in the bundle, whose disk takes two names");
        assert!(failure.to_string().starts_with(&wanted), "{failure}");
    }
}
