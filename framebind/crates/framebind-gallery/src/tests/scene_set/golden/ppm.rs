//! Writes a failing frame's image as a binary PPM (`P6`) in Cargo's target folder.

use std::fs::{self, DirBuilder, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use framebind_render::testing::reference::Image;

const FOLDER: &str = "framebind-scene-set";

/// The nearest folder above the test executable with Cargo's `CACHEDIR.TAG`.
fn target_folder() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let found = exe
        .ancestors()
        .find(|dir| dir.join("CACHEDIR.TAG").is_file());
    found.map(Path::to_path_buf)
}

/// `tmp/framebind-scene-set` in the target folder. Unit tests get no `CARGO_TARGET_TMPDIR`, so the
/// target folder is found from the test executable.
///
/// Without one it is a folder in the system's temporary folder, which other users share on Linux. A
/// link in its place is refused, but a folder that another user made first is used.
pub(super) fn image_dir() -> PathBuf {
    match target_folder() {
        Some(target) => target.join("tmp").join(FOLDER),
        None => std::env::temp_dir().join(format!("{FOLDER}-{}", std::process::id())),
    }
}

/// `name` in lowercase, with a `-` for everything but letters and digits.
pub(super) fn file_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        match c.to_ascii_lowercase() {
            c @ ('a'..='z' | '0'..='9') => out.push(c),
            _ if out.ends_with('-') => {}
            _ => out.push('-'),
        }
    }
    format!("{}.ppm", out.trim_end_matches('-'))
}

/// The header, then R, G and B of each pixel, without the alpha.
pub(super) fn ppm_bytes(image: &Image) -> Vec<u8> {
    let mut bytes = format!("P6\n{} {}\n255\n", image.width, image.height).into_bytes();
    bytes.reserve(image.pixels.len() / 4 * 3);
    let (pixels, _) = image.pixels.as_chunks::<4>();
    for [r, g, b, _] in pixels {
        bytes.extend_from_slice(&[*r, *g, *b]);
    }
    bytes
}

/// Makes `dir` with mode 0700 on Unix. An existing one is used only if it is a folder and not a
/// link.
fn make_folder(dir: &Path) -> io::Result<()> {
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent)?;
    }
    #[cfg_attr(not(unix), expect(unused_mut, reason = "only Unix sets a mode"))]
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    match builder.create(dir) {
        Err(e)
            if e.kind() == io::ErrorKind::AlreadyExists && fs::symlink_metadata(dir)?.is_dir() =>
        {
            Ok(())
        }
        made => made,
    }
}

/// Writes `<dir>/<name>.ppm` and returns its path. Refuses a link in its place.
pub(super) fn write_ppm_in(dir: &Path, name: &str, image: &Image) -> io::Result<PathBuf> {
    make_folder(dir)?;
    let path = dir.join(file_name(name));
    if fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the image's file is a symbolic link",
        ));
    }
    File::create(&path)?.write_all(&ppm_bytes(image))?;
    Ok(path)
}

pub(super) fn write_ppm(name: &str, image: &Image) -> io::Result<PathBuf> {
    write_ppm_in(&image_dir(), name, image)
}
