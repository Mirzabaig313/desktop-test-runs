//! Checks of what an Apple build made.
//!
//! The Rust archive must define the functions of the shell's header and link no UIKit symbol newer
//! than iOS 16. The executable must have the right platform and minimum version. A release may hold
//! no path of the building machine. `scripts/build-apple.sh` makes the same checks.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::steps::Build;
use crate::binary::BinaryFile;
use crate::exit::Failure;
use crate::machine_paths::{self, Folder};

/// UIKit symbols of iOS 17 that the host looks up at run time. Linking one of them stops the app at
/// launch on iOS 16.
pub(super) const LAUNCH_SYMBOLS: [&str; 3] = [
    "_UIAccessibilityTraitToggleButton",
    "_UIAccessibilitySpeechAttributeAnnouncementPriority",
    "_UIAccessibilityPriorityHigh",
];

/// Declared in the header, but defined only with `framebind-apple`'s feature `lab`, which no app
/// turns on.
pub(super) const LAB_FUNCTIONS: [&str; 2] =
    ["framebind_host_create_lab", "framebind_host_lab_tick"];

/// The function name `framebind_host_...` at `at`, when a `(` follows it.
fn call_at(line: &str, at: usize) -> Option<&str> {
    const PREFIX: &str = "framebind_host_";
    let rest = &line[at..];
    let length = rest.find(|c: char| !(c.is_ascii_lowercase() || c == '_'))?;
    (rest.starts_with(PREFIX) && length > PREFIX.len() && rest[length..].starts_with('('))
        .then(|| &rest[..length])
}

/// Whether `before` can be the return type of a C declaration: lowercase words, a space and any
/// number of `*`.
fn starts_a_declaration(before: &str) -> bool {
    let words = before.trim_end_matches('*');
    words.ends_with(' ')
        && words.starts_with(|first: char| first.is_ascii_lowercase())
        && words
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | ' '))
}

/// The `framebind_host_` functions `header` declares, one per line.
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

/// The functions an app's library must define.
pub(super) fn needed_functions(header: &str) -> Vec<String> {
    let mut names = declared_functions(header);
    names.retain(|name| !LAB_FUNCTIONS.contains(&name.as_str()));
    names
}

/// Checks that the archive defines every function in `needed`.
pub(super) fn check_defined(
    build: &Build<'_>,
    archive: &Path,
    needed: &[String],
) -> Result<(), Failure> {
    let wanted: BTreeSet<String> = needed.iter().map(|name| format!("_{name}")).collect();
    let mut defined = BTreeSet::new();
    let mut has_text = false;
    let invocation = build.tool_invocation("nm").arg("-gU").arg(archive);
    let captured = build.lines_any_status("nm", invocation, &mut |line| {
        let mut fields = line.split_whitespace();
        let (_, Some(kind), name) = (fields.next(), fields.next(), fields.next()) else {
            return;
        };
        has_text |= kind == "T";
        if let Some(name) = name.filter(|name| wanted.contains(*name)) {
            defined.insert(name.to_owned());
        }
    })?;
    if !has_text {
        build.keep_log("nm", &captured);
        return Err(Failure::step_failed(format!(
            "nm read no defined function from the archive; its error output is in {}/nm.log",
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

/// Checks that the archive needs none of [`LAUNCH_SYMBOLS`].
pub(super) fn check_launch_symbols(build: &Build<'_>, archive: &Path) -> Result<(), Failure> {
    let mut any = false;
    let mut found = None;
    let invocation = build.tool_invocation("nm").arg("-u").arg(archive);
    let captured = build.lines_any_status("nm-launch", invocation, &mut |line| {
        let Some(last) = line.split_whitespace().next_back() else {
            return;
        };
        any |= last.starts_with('_');
        if let Some(name) = LAUNCH_SYMBOLS.iter().find(|name| **name == last) {
            found = Some(*name);
        }
    })?;
    if !any {
        build.keep_log("nm-launch", &captured);
        return Err(Failure::step_failed(format!(
            "nm read no symbol from the archive; its error output is in {}/nm-launch.log",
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

/// Checks platform and minimum version in the load commands.
pub(super) fn check_build_version(
    build: &Build<'_>,
    executable: &Path,
    platform: u32,
    minimum: &str,
) -> Result<(), Failure> {
    let invocation = build.tool_invocation("otool").arg("-l").arg(executable);
    let mut version = BuildVersion::default();
    build.lines("otool", invocation, &mut |line| version.read(line))?;
    if version.platform.as_deref() != Some(platform.to_string().as_str()) {
        return Err(Failure::step_failed(format!(
            "otool: platform is {}, expected {platform}",
            shown(version.platform.as_deref())
        )));
    }
    if version.minimum.as_deref() != Some(minimum) {
        return Err(Failure::step_failed(format!(
            "otool: the minimum version is {}, expected {minimum}",
            shown(version.minimum.as_deref())
        )));
    }
    Ok(())
}

/// Refuses a bundle in which a file holds one of `folders`. The message names the file, not the
/// path.
///
/// A desktop release only gets a warning for this. A bundle is signed next, so here it is an error.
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

/// All files of `bundle`. None at all is an error, since nothing would be checked.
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

/// The last `LC_BUILD_VERSION` command in the output of `otool -l`.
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

/// Prints only digits and dots of a value that `otool` printed.
fn shown(value: Option<&str>) -> String {
    match value {
        Some(text) if !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || c == '.') => {
            format!("'{text}'")
        }
        Some(_) => "unreadable".to_owned(),
        None => "missing".to_owned(),
    }
}
