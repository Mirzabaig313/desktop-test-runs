//! `shaders/d3d/manifest.txt`: one line for each checked-in file of the folder, `<sha256>  <name>`
//! in name order (the lines `sha256sum` prints), and the checks of the folder against it and against
//! naga's HLSL. Pure: the folder comes in as a map from name to bytes, so a test changes one in memory.
//!
//! What the manifest holds, and who writes it:
//!
//! - each `<shader>.hlsl`, naga's output of the shader's WGSL. `UPDATE_D3D_SHADERS=1` writes the files
//!   and their lines, and drops the bytecode lines of a shader whose HLSL changed, so its old bytecode
//!   is no longer listed;
//! - each `<shader>.vs.cso` and `<shader>.ps.cso`, FXC's bytecode of that HLSL, which only the
//!   `shaders` route of `scripts/build-desktop.sh` makes, on Windows, and lists with
//!   `UPDATE_D3D_BYTECODE=1` right after FXC ran.
//!
//! The check fails for a missing or differing HLSL, a file the manifest does not list, a listed file
//! that is missing or whose bytes have another hash, and bytecode of no shader. A shader with no
//! bytecode lines is allowed: the build then holds no bytecode for it, and the backend refuses to
//! start.

use std::collections::BTreeMap;

use crate::sha256::sha256_hex;

/// The manifest's file name, in the folder it lists.
pub(super) const MANIFEST: &str = "manifest.txt";

/// The two separators a manifest line may have between hash and name: `sha256sum`'s text and binary
/// marks.
const SEPARATORS: [&str; 2] = ["  ", " *"];

/// The files of the folder by name, and their bytes.
pub(super) type Folder = BTreeMap<String, Vec<u8>>;

/// The manifest's lines as a map from file name to hash.
type Entries = BTreeMap<String, String>;

/// The shader a file of the folder belongs to: `quad_position` for `quad_position.hlsl`,
/// `quad_position.vs.cso` and `quad_position.ps.cso`; `None` for any other name.
fn shader_of(file: &str) -> Option<&str> {
    [".hlsl", ".vs.cso", ".ps.cso"]
        .iter()
        .find_map(|suffix| file.strip_suffix(suffix))
        .filter(|shader| !shader.is_empty())
}

/// The manifest's entries. A line that is not 64 lowercase hex digits, a separator and a plain name
/// of a shader file, or a name listed twice, is refused.
fn parse(text: &str) -> Result<Entries, String> {
    let mut entries = Entries::new();
    for line in text.lines().map(|line| line.trim_end_matches('\r')) {
        if line.is_empty() {
            continue;
        }
        let parsed = SEPARATORS
            .iter()
            .find_map(|separator| line.split_once(separator));
        let Some((hash, file)) = parsed else {
            return Err(format!("manifest line `{line}` has no hash and name"));
        };
        let hex = hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !hex || shader_of(file).is_none() || file.contains(['/', '\\']) {
            return Err(format!(
                "manifest line `{line}` is not `<sha256>  <shader file>`"
            ));
        }
        if entries.insert(file.to_owned(), hash.to_owned()).is_some() {
            return Err(format!("{file} is in the manifest twice"));
        }
    }
    Ok(entries)
}

/// The manifest's text for `entries`, in name order.
fn render(entries: &Entries) -> String {
    entries
        .iter()
        .map(|(file, hash)| format!("{hash}  {file}\n"))
        .collect()
}

/// Every problem of `folder` against its manifest and against `written`, naga's HLSL of each shader
/// as `(file name, text)`; empty when there is none.
pub(super) fn problems(folder: &Folder, written: &[(String, String)]) -> Vec<String> {
    let mut problems = Vec::new();
    let manifest = folder
        .get(MANIFEST)
        .map(|bytes| String::from_utf8_lossy(bytes));
    let entries = match manifest.as_deref().map(parse) {
        Some(Ok(entries)) => entries,
        Some(Err(problem)) => return vec![problem],
        None => return vec![format!("shaders/d3d has no {MANIFEST}")],
    };
    for (file, text) in written {
        match folder.get(file) {
            None => problems.push(format!(
                "{file} is missing: write it with UPDATE_D3D_SHADERS=1 (scripts/build-desktop.sh shaders)"
            )),
            Some(bytes) if bytes != text.as_bytes() => problems.push(format!(
                "{file} differs from naga's output of its WGSL: a shader was edited without \
                 regenerating; run scripts/build-desktop.sh shaders on Windows"
            )),
            Some(_) => {}
        }
    }
    let shaders: Vec<&str> = written
        .iter()
        .filter_map(|(file, _)| shader_of(file))
        .collect();
    for (file, hash) in &entries {
        match folder.get(file) {
            None => problems.push(format!("{file} is in the manifest but not in shaders/d3d")),
            Some(bytes) if sha256_hex(bytes) != *hash => problems.push(format!(
                "{file}'s hash differs from the manifest's: the bytecode was not compiled from this \
                 HLSL; run scripts/build-desktop.sh shaders on Windows"
            )),
            Some(_) => {}
        }
        if !shader_of(file).is_some_and(|shader| shaders.contains(&shader)) {
            problems.push(format!("{file} belongs to no shader of HLSL_SHADERS"));
        }
    }
    for file in folder.keys().filter(|file| *file != MANIFEST) {
        if !entries.contains_key(file) {
            problems.push(format!("{file} is not in the manifest"));
        }
    }
    problems
}

/// The manifest after `UPDATE_D3D_SHADERS=1` wrote the HLSL into `folder`: a line for each `.hlsl`
/// of the folder, and the bytecode lines of `old` whose shader's HLSL hash is the one `old` held.
pub(super) fn for_sources(old: &str, folder: &Folder) -> String {
    let old = parse(old).unwrap_or_default();
    let mut entries = Entries::new();
    for (file, bytes) in folder.iter().filter(|(file, _)| file.ends_with(".hlsl")) {
        entries.insert(file.clone(), sha256_hex(bytes));
    }
    for (file, hash) in old.iter().filter(|(file, _)| file.ends_with(".cso")) {
        let source = shader_of(file).map(|shader| format!("{shader}.hlsl"));
        let unchanged = source.is_some_and(|source| {
            old.contains_key(&source) && old.get(&source) == entries.get(&source)
        });
        if unchanged {
            entries.insert(file.clone(), hash.clone());
        }
    }
    render(&entries)
}

/// The manifest after FXC compiled the HLSL of `folder`: the `.hlsl` lines of `old`, and a line for
/// each `.cso` of the folder whose shader's HLSL is listed with its present hash.
pub(super) fn for_bytecode(old: &str, folder: &Folder) -> String {
    let old = parse(old).unwrap_or_default();
    let mut entries: Entries = old
        .into_iter()
        .filter(|(file, _)| file.ends_with(".hlsl"))
        .collect();
    for (file, bytes) in folder.iter().filter(|(file, _)| file.ends_with(".cso")) {
        let source = shader_of(file).map(|shader| format!("{shader}.hlsl"));
        let listed = source.is_some_and(|source| {
            let present = folder.get(&source).map(|bytes| sha256_hex(bytes));
            present.is_some() && entries.get(&source) == present.as_ref()
        });
        if listed {
            entries.insert(file.clone(), sha256_hex(bytes));
        }
    }
    render(&entries)
}
