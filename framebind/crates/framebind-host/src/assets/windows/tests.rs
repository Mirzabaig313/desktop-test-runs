use framebind_core::image::ImageError;

use super::names::{check_asked, check_resolved};
#[cfg(windows)]
use crate::assets::FolderAssets;
#[cfg(windows)]
use crate::assets::tests::{bundle, read};
#[cfg(windows)]
use crate::files::tests::make_junction;

const ROOT: &str = r"\\?\C:\app\assets";

#[test]
fn a_backslash_in_an_asset_is_refused_on_windows() {
    for path in [
        r"images\photo.png",
        r"..\x",
        r"\x",
        r"a\..\..\x",
        "C:x",
        "a.png:stream",
    ] {
        assert_eq!(check_asked(path), Err(ImageError::Malformed), "{path}");
    }
    for path in [
        "images/photo.png",
        "a.png",
        "\u{e9}t\u{e9}/a b.png",
        ".config/x",
    ] {
        assert_eq!(check_asked(path), Ok(()), "{path}");
    }
}

#[test]
fn a_name_windows_changes_is_not_found() {
    for path in [
        "photo.png.",
        "photo.png ",
        "images./photo.png",
        "images /photo.png",
        "NUL",
        "images/nul.png",
        "com1/photo.png",
        "a?.png",
        "a*",
    ] {
        assert_eq!(check_asked(path), Err(ImageError::NotFound), "{path}");
    }
}

#[test]
fn only_the_name_on_disk_is_found() {
    let asked = "images/photo.png";
    let judge = |below: &str| check_resolved(ROOT, asked, &format!("{ROOT}{below}"));
    assert_eq!(judge(r"\images\photo.png"), Ok(()));
    for other in [
        r"\images\Photo.png",
        r"\Images\photo.png",
        r"\images\photo.PNG",
        r"\images",
    ] {
        assert_eq!(judge(other), Err(ImageError::NotFound), "{other}");
    }
    // A short name resolves to its long one.
    let long = format!(r"{ROOT}\images\photograph.png");
    let short = check_resolved(ROOT, "images/PHOTOG~1.PNG", &long);
    assert_eq!(short, Err(ImageError::NotFound));
}

#[test]
fn a_place_outside_the_folder_is_refused() {
    for outside in [
        r"\\?\C:\app\images\photo.png",
        r"\\?\C:\app\assets",
        r"\\?\C:\app\assets2\images\photo.png",
        r"\\?\UNC\server\share\images\photo.png",
        r"C:\app\assets\images\photo.png",
        "",
    ] {
        let judged = check_resolved(ROOT, "images/photo.png", outside);
        assert_eq!(judged, Err(ImageError::Io), "{outside}");
    }
}

#[cfg(windows)]
#[test]
fn another_case_is_not_found() {
    let (_dir, reader) = bundle();
    assert_eq!(
        read(&reader, "images/photo.png", 100).map(|b| b.len()),
        Ok(100)
    );
    for path in ["images/Photo.png", "Images/photo.png", "images/photo.PNG"] {
        assert_eq!(
            read(&reader, path, 1_000),
            Err(ImageError::NotFound),
            "{path}"
        );
    }
}

#[cfg(windows)]
#[test]
fn a_trailing_dot_is_not_found() {
    let (_dir, reader) = bundle();
    for path in [
        "images/photo.png.",
        "images/photo.png ",
        "images./photo.png",
        "images/NUL",
    ] {
        assert_eq!(
            read(&reader, path, 1_000),
            Err(ImageError::NotFound),
            "{path}"
        );
    }
}

#[cfg(windows)]
#[test]
fn a_junction_out_of_the_folder_is_refused() {
    let (dir, reader) = bundle();
    let assets = dir.path("assets");
    make_junction(&assets.join("up"), &dir.0);
    make_junction(&assets.join("inside"), &assets.join("images"));
    assert_eq!(read(&reader, "up/outside.png", 1_000), Err(ImageError::Io));
    assert_eq!(read(&reader, "up", 1_000), Err(ImageError::Io));
    // A junction that stays inside is refused too, since none is followed.
    let inside = read(&reader, "inside/photo.png", 1_000);
    assert_eq!(inside, Err(ImageError::Io));
}

/// A reader that followed it would answer `NotFound`.
#[cfg(windows)]
#[test]
fn a_junction_is_refused_before_it_is_followed() {
    let (dir, reader) = bundle();
    make_junction(&dir.path("assets").join("gone"), &dir.path("none"));
    assert_eq!(read(&reader, "gone/x.png", 1_000), Err(ImageError::Io));
    assert_eq!(read(&reader, "gone", 1_000), Err(ImageError::Io));
}

#[cfg(windows)]
#[test]
fn a_junction_as_the_folder_is_none() {
    let (dir, _) = bundle();
    let link = dir.path("linked");
    make_junction(&link, &dir.path("assets"));
    assert!(!FolderAssets::in_program_folder(&link).has_folder());
    assert!(FolderAssets::in_program_folder(&dir.path("assets")).has_folder());
    assert!(FolderAssets::in_folder(&link).has_folder());
}
