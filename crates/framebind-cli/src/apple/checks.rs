//! The checks on a route's own output: the Rust archive defines every function the shell's header
//! declares, but for the lab's, and links no UIKit name newer than iOS 16, and the executable is for the right
//! platform and minimum version. A release's bundle names no folder of whoever built it.
//!
//! The checks but the last read a table a tool prints, line by line, and keep only what they look
//! for. These are `check_nm`, `check_launch_symbols`, `check_build_version` and
//! `check_no_builder_paths` of `scripts/build-apple.sh`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::steps::Build;
use crate::binary::BinaryFile;
use crate::exit::Failure;
use crate::machine_paths::{self, Folder};
use crate::system::ErrorTo;

/// UIKit's names newer than the minimum, iOS 16, that the Apple host looks up by name (they
/// exist from iOS 17). A static reference to one stops the app at launch on iOS 16.
pub(super) const LAUNCH_SYMBOLS: [&str; 3] = [
    "_UIAccessibilityTraitToggleButton",
    "_UIAccessibilitySpeechAttributeAnnouncementPriority",
    "_UIAccessibilityPriorityHigh",
];

/// The functions of Framebind's own lab. The header declares them, and the library has them only
/// when `framebind-apple` was built with its feature `lab`, which an app does not turn on.
pub(super) const LAB_FUNCTIONS: [&str; 2] =
    ["framebind_host_create_lab", "framebind_host_lab_tick"];

/// The name that follows `framebind_host_` at `at` in `line`, with its prefix, when a `(` ends it.
fn call_at(line: &str, at: usize) -> Option<&str> {
    const PREFIX: &str = "framebind_host_";
    let rest = &line[at..];
    let length = rest.find(|c: char| !(c.is_ascii_lowercase() || c == '_'))?;
    (rest.starts_with(PREFIX) && length > PREFIX.len() && rest[length..].starts_with('('))
        .then(|| &rest[..length])
}

/// Whether `before` (the text ahead of a name) is a declaration's start as the script's awk reads
/// it: a lowercase letter, then lowercase letters, digits, underscores and blanks (a type, which
/// may be a `framebind_host_` name itself), a blank, and any number of `*`.
fn starts_a_declaration(before: &str) -> bool {
    let words = before.trim_end_matches('*');
    words.ends_with(' ')
        && words.starts_with(|first: char| first.is_ascii_lowercase())
        && words
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | ' '))
}

/// The `framebind_host_` functions `header` declares: a line that starts as a declaration
/// (`starts_a_declaration`) before a `framebind_host_` name and a `(`, as the script reads it;
/// the name is the first one on the line that a `(` follows.
pub(super) fn declared_functions(header: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in header.lines() {
        let positions: Vec<usize> = line
            .match_indices("framebind_host_")
            .map(|(at, _)| at)
            .collect();
        let declares = positions
            .iter()
            .any(|at| call_at(line, *at).is_some() && starts_a_declaration(&line[..*at]));
        let first = positions.iter().find_map(|at| call_at(line, *at));
        if let (true, Some(name)) = (declares, first) {
            names.push(name.to_owned());
        }
    }
    names
}

/// The functions an app's library must define: those `header` declares but the lab's
/// ([`LAB_FUNCTIONS`]).
pub(super) fn needed_functions(header: &str) -> Vec<String> {
    let mut names = declared_functions(header);
    names.retain(|name| !LAB_FUNCTIONS.contains(&name.as_str()));
    names
}

/// `nm -gU` of the archive defines every name in `needed` (as a text symbol with a leading
/// underscore, the whole third field of its line). `suffix` (`-arm64`) keeps the logs of two
/// archives apart.
pub(super) fn check_defined(
    build: &Build<'_>,
    archive: &Path,
    suffix: &str,
    needed: &[String],
) -> Result<(), Failure> {
    let wanted: BTreeSet<String> = needed.iter().map(|name| format!("_{name}")).collect();
    let mut defined = BTreeSet::new();
    let mut has_text = false;
    let invocation = build.tool_invocation("nm").arg("-gU").arg(archive);
    let captured = build.lines_any_status(
        &format!("nm{suffix}"),
        invocation,
        ErrorTo::Kept,
        &mut |line| {
            let mut fields = line.split_whitespace();
            let (_, Some(kind), name) = (fields.next(), fields.next(), fields.next()) else {
                return;
            };
            has_text |= kind == "T";
            if let Some(name) = name.filter(|name| wanted.contains(*name)) {
                defined.insert(name.to_owned());
            }
        },
    )?;
    if !has_text {
        build.keep_log(&format!("nm{suffix}"), &captured);
        return Err(Failure::step_failed(format!(
            "nm read no defined function from the archive; its error output is in {}/nm{suffix}.log",
            build.rel_out
        )));
    }
    for name in needed {
        if !defined.contains(&format!("_{name}")) {
            return Err(Failure::step_failed(format!(
                "nm: {name} is not defined in the archive"
            )));
        }
    }
    Ok(())
}

/// `nm -u` of the archive names none of [`LAUNCH_SYMBOLS`] (the last field of a line). A table
/// with no symbol is a tool that read nothing.
pub(super) fn check_launch_symbols(
    build: &Build<'_>,
    archive: &Path,
    suffix: &str,
) -> Result<(), Failure> {
    let mut any = false;
    let mut found = None;
    let invocation = build.tool_invocation("nm").arg("-u").arg(archive);
    let captured = build.lines_any_status(
        &format!("nm-launch{suffix}"),
        invocation,
        ErrorTo::Kept,
        &mut |line| {
            let Some(last) = line.split_whitespace().next_back() else {
                return;
            };
            any |= last.starts_with('_');
            if let Some(name) = LAUNCH_SYMBOLS.iter().find(|name| **name == last) {
                found = Some(*name);
            }
        },
    )?;
    if !any {
        build.keep_log(&format!("nm-launch{suffix}"), &captured);
        return Err(Failure::step_failed(format!(
            "nm read no symbol from the archive; its error output is in {}/nm-launch{suffix}.log",
            build.rel_out
        )));
    }
    match found {
        Some(name) => Err(Failure::step_failed(format!(
            "nm: the archive needs {name}, which exists from iOS 17"
        ))),
        None => Ok(()),
    }
}

/// `otool -l` of `executable` (the architecture `slice` of a universal one) reports the platform
/// number and minimum version expected: an iPhone is 2, the simulator 7, a Mac 1.
pub(super) fn check_build_version(
    build: &Build<'_>,
    executable: &Path,
    platform: u32,
    minimum: &str,
    slice: Option<&str>,
) -> Result<(), Failure> {
    let suffix = slice.map(|slice| format!("-{slice}")).unwrap_or_default();
    let mut invocation = build.tool_invocation("otool");
    if let Some(slice) = slice {
        invocation = invocation.args(["-arch", slice]);
    }
    let invocation = invocation.arg("-l").arg(executable);
    let mut version = BuildVersion::default();
    build.lines(
        &format!("otool{suffix}"),
        invocation,
        ErrorTo::Kept,
        &mut |line| {
            version.read(line);
        },
    )?;
    let of_slice = slice
        .map(|slice| format!(" ({slice} slice)"))
        .unwrap_or_default();
    if version.platform.as_deref() != Some(platform.to_string().as_str()) {
        return Err(Failure::step_failed(format!(
            "otool: platform is {}, expected {platform}{of_slice}",
            shown(version.platform.as_deref())
        )));
    }
    if version.minimum.as_deref() != Some(minimum) {
        return Err(Failure::step_failed(format!(
            "otool: the minimum version is {}, expected {minimum}{of_slice}",
            shown(version.minimum.as_deref())
        )));
    }
    Ok(())
}

/// No file of `bundle` holds one of `folders`. Every file is read as bytes, so its strings, symbols and
/// property lists are too. The sentence names the file and never the path. A desktop release gets a
/// warning for the same find; a bundle is signed next, so here it is an error.
pub(super) fn check_no_machine_paths(
    build: &Build<'_>,
    bundle: &Path,
    folders: &[Folder],
) -> Result<(), Failure> {
    let unread = || Failure::step_failed("a file of the bundle cannot be read");
    for file in files_under(build, bundle)? {
        let found = BinaryFile::open(build.system, &file)
            .and_then(|bytes| machine_paths::holds_any(&bytes, folders))
            .map_err(|_| unread())?;
        if found {
            let name = file.strip_prefix(bundle).unwrap_or(&file);
            return Err(Failure::step_failed(format!(
                "{} in the release holds a path of this machine (your home folder, Cargo's, rustup's \
                 or the app's), and so perhaps your user name. trim-paths = \"object\" under \
                 [profile.release] in the app's Cargo.toml takes out the ones Rust writes; C code of \
                 a dependency needs -ffile-prefix-map=<folder>=/src in CFLAGS; one that the app's own \
                 code or a build script puts in, as env!(\"CARGO_MANIFEST_DIR\") does, has to go from \
                 there",
                name.display()
            )));
        }
    }
    Ok(())
}

/// The files of `bundle`, in its folders too; none at all is a failure, since nothing was checked.
fn files_under(build: &Build<'_>, bundle: &Path) -> Result<Vec<PathBuf>, Failure> {
    let mut files = Vec::new();
    let mut folders = vec![bundle.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let names = build
            .system
            .list_dir(&folder)
            .map_err(|_| Failure::step_failed("a folder of the bundle cannot be read"))?;
        for path in names.into_iter().map(|name| folder.join(name)) {
            if build.system.is_file(&path) {
                files.push(path);
            } else {
                folders.push(path);
            }
        }
    }
    if files.is_empty() {
        return Err(Failure::step_failed("the bundle holds no file"));
    }
    Ok(files)
}

/// The platform and minimum version of the last `LC_BUILD_VERSION` command of `otool -l`.
#[derive(Default)]
struct BuildVersion {
    inside: bool,
    platform: Option<String>,
    minimum: Option<String>,
}

impl BuildVersion {
    fn read(&mut self, line: &str) {
        if line.contains("cmd LC_BUILD_VERSION") {
            self.inside = true;
            return;
        }
        let mut words = line.split_whitespace();
        let (Some(key), Some(value)) = (words.next(), words.next()) else {
            return;
        };
        match key {
            "platform" if self.inside => self.platform = Some(value.to_owned()),
            "minos" if self.inside => {
                self.minimum = Some(value.to_owned());
                self.inside = false;
            }
            _ => {}
        }
    }
}

/// A value read from `otool` for a message: only digits and dots are printed back.
fn shown(value: Option<&str>) -> String {
    match value {
        Some(text) if !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || c == '.') => {
            format!("'{text}'")
        }
        Some(_) => "unreadable".to_owned(),
        None => "missing".to_owned(),
    }
}
