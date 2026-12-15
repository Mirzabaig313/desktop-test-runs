//! A failing frame's image written where a person can open it: binary PPM (`P6`, no
//! dependency), in Cargo's target folder, never in the repository. The images hold only the
//! gallery's fixture text and shapes, no user data.

use std::fs::{self, DirBuilder, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use framebind_render::testing::reference::Image;

/// The folder's name: `tmp/framebind-scene-set` in the target folder.
const FOLDER: &str = "framebind-scene-set";

/// The nearest folder above the test executable that holds the `CACHEDIR.TAG` Cargo writes in
/// its target folder.
fn target_folder() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let found = exe
        .ancestors()
        .find(|dir| dir.join("CACHEDIR.TAG").is_file());
    found.map(Path::to_path_buf)
}

/// The folder the images go in: `tmp/framebind-scene-set` in the target folder. The unit
/// tests of a library get no `CARGO_TARGET_TMPDIR` (only integration tests do), so the target
/// folder is found from the test executable. When it is not found, the folder is
/// `framebind-scene-set-<process id>` in the system's temporary folder, which is shared on
/// Linux: it is made with `create_dir` (mode 0700 on Unix), so a symbolic link in its place is
/// refused, but a folder another user made there first, under the guessed name, is used.
pub(super) fn image_dir() -> PathBuf {
    match target_folder() {
        Some(target) => target.join("tmp").join(FOLDER),
        None => std::env::temp_dir().join(format!("{FOLDER}-{}", std::process::id())),
    }
}

/// `name` as a file name: lowercase letters and digits, everything else one `-`.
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

/// The PPM bytes of `image`: the header, then R, G, B of each pixel (alpha is left out).
pub(super) fn ppm_bytes(image: &Image) -> Vec<u8> {
    let mut bytes = format!("P6\n{} {}\n255\n", image.width, image.height).into_bytes();
    bytes.reserve(image.pixels.len() / 4 * 3);
    let (pixels, _) = image.pixels.as_chunks::<4>();
    for [r, g, b, _] in pixels {
        bytes.extend_from_slice(&[*r, *g, *b]);
    }
    bytes
}

/// Makes `dir`: the folders above it as needed, the last one with `create_dir` (mode 0700 on
/// Unix). A folder that is there already is used only when it is a folder and not a link.
fn make_folder(dir: &Path) -> io::Result<()> {
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent)?;
    }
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

/// Writes `image` as `<dir>/<name>.ppm`, which is refused when a link is there already; the
/// file's path.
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

/// Writes `image` as `<image_dir>/<name>.ppm`; the file's path.
pub(super) fn write_ppm(name: &str, image: &Image) -> io::Result<PathBuf> {
    write_ppm_in(&image_dir(), name, image)
}
