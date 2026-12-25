//! The recorded public surface of a framework crate (shared by the `public_api` tests of
//! `framebind-core`, `framebind-widgets`, `framebind-layout`, `framebind-text`,
//! `framebind-render`, `framebind-test`, `framebind-look-glass`, `framebind-motion` and the
//! plugin crates `framebind-plugin-https`, `framebind-plugin-https-apple`,
//! `framebind-plugin-connectivity` and `framebind-plugin-file-picker`): every `pub` item a
//! crate's sources declare, every
//! name a `pub use` exports, and the `pub` methods and associated constants, the `pub` fields
//! and the variants of its public types,
//! compared with a list checked in under `docs/public-api/`. Removing or renaming one fails
//! the test, and so does adding one, so the list changes only on purpose. `framebind-core`
//! re-exports types of `framebind-layout`, `framebind-text` and `framebind-render`; their
//! fields, variants and methods are in those crates' lists.
//!
//! Names are recorded, not signatures: a changed argument, return or field type, or a changed
//! generic bound, passes this test. Review those in the diff.
//!
//! The list is a scan of the source text, not of the compiled crate (that needs a nightly
//! rustdoc or a new tool), so it reads the code as this repository formats it (`cargo fmt`):
//! items at the start of a line, methods indented by four spaces inside an `impl` at the start
//! of a line. Test code and `pub(crate)` items are left out: `tests.rs` and `tests/` folders,
//! `test_support`, `#[cfg(test)]` items and inline modules, and the file and folder of a module
//! declared out of line under `#[cfg(test)]` (`#[cfg(test)] mod name;` hides `name.rs` and
//! `name/`, wherever its parent declares it). `#[cfg(fuzzing)]` is read the same way: the
//! `fuzz_entry` modules exist only in cargo-fuzz builds. Whether an item is reachable from the crate root
//! is checked by the `use` lists in the tests, which fail to compile when a path goes away.
//!
//! Its limits: it lists every `pub` item of a file that is not test code, also one inside a
//! private module (it does not follow `mod` visibility), so such an item is in the list
//! though no path from the crate root reaches it, as `identity/mod.rs`'s items are in
//! `framebind-render`'s list through the re-export of `testing::reference`. It records
//! `pub fn`, `pub const fn` and `pub unsafe fn`, and `pub unsafe trait` as `trait` with its
//! `unsafe fn`s as methods (`framebind-render`'s `PlatformSurface`), but not `pub async fn` or
//! `#[macro_export]` macros; neither exists in these crates today. Add them here when one is
//! written.
//!
//! To accept a change, regenerate the list and review its diff:
//!
//! ```sh
//! for c in framebind-core framebind-widgets framebind-layout framebind-text framebind-render \
//!     framebind-test framebind-look-glass framebind-motion framebind-plugin-https \
//!     framebind-plugin-https-apple framebind-plugin-connectivity framebind-plugin-file-picker; do
//!     UPDATE_PUBLIC_API=1 cargo test -p $c --test public_api
//! done
//! ```

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Checks the crate at `manifest_dir` against `docs/public-api/<name>.txt`, or rewrites that
/// file when `UPDATE_PUBLIC_API` is set. The `docs/public-api` folder is the one in the nearest
/// ancestor of `manifest_dir` that holds it, so a crate at any depth of the workspace
/// (`crates/<name>`, `plugins/<name>/rust`) finds the workspace's folder. The walk ends at the
/// workspace root, the first folder that holds `Cargo.lock`, so it never reaches a folder outside
/// the workspace.
pub fn check(manifest_dir: &str, name: &str) {
    let root = Path::new(manifest_dir);
    let src = root.join("src");
    let mut lists = None;
    for dir in root.ancestors() {
        if dir.join("docs/public-api").is_dir() {
            lists = Some(dir.join("docs/public-api"));
            break;
        }
        if dir.join("Cargo.lock").is_file() {
            break;
        }
    }
    let lists =
        lists.expect("an ancestor of the crate, up to the workspace root, holds docs/public-api");
    let list = lists.join(format!("{name}.txt"));
    let found = render(name, &scan(&src));
    if std::env::var_os("UPDATE_PUBLIC_API").is_some() {
        fs::write(&list, &found).expect("write the public API list");
        return;
    }
    let recorded = fs::read_to_string(&list)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    if recorded == found {
        return;
    }
    let old: BTreeSet<&str> = entries(&recorded).collect();
    let new: BTreeSet<&str> = entries(&found).collect();
    let gone: Vec<&str> = old.difference(&new).copied().collect();
    let added: Vec<&str> = new.difference(&old).copied().collect();
    panic!(
        "the public API of {name} changed.\n  removed or renamed: {gone:?}\n  added: {added:?}\n\
         If this is on purpose, run `UPDATE_PUBLIC_API=1 cargo test -p {name} --test public_api` \
         and commit the new docs/public-api/{name}.txt with the change."
    );
}

fn entries(list: &str) -> impl Iterator<Item = &str> {
    list.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

fn render(name: &str, items: &BTreeSet<String>) -> String {
    let mut out = format!(
        "# The public items of {name}, one per line: `file: item`, `file: use path` (a `pub use`),\n\
         # `file: Type::method` (or an associated constant or a variant) or `file: Type.field`.\n\
         # Names only, not signatures.\n\
         # Generated by `UPDATE_PUBLIC_API=1 cargo test -p {name} --test public_api`; see\n\
         # crates/framebind-core/tests/surface/mod.rs. Do not edit by hand.\n"
    );
    for item in items {
        out.push_str(item);
        out.push('\n');
    }
    out
}

fn scan(src: &Path) -> BTreeSet<String> {
    let mut files = Vec::new();
    collect(src, &mut files);
    let texts: Vec<(String, String)> = files
        .iter()
        .map(|f| {
            let rel = f.strip_prefix(src).expect("under src");
            let rel = rel.to_string_lossy().replace('\\', "/");
            let text = fs::read_to_string(f).expect("read a source file");
            (rel, text.replace("\r\n", "\n"))
        })
        .collect();
    // Public types first, so only their methods are listed (a private type's `pub fn` is not
    // reachable from outside).
    let mut types = BTreeSet::new();
    for (_, text) in &texts {
        for line in code_lines(text) {
            if let Some((kind, name)) = item(line)
                && matches!(kind, "struct" | "enum" | "trait" | "type")
            {
                types.insert(name.to_owned());
            }
        }
    }
    let mut out = BTreeSet::new();
    for (rel, text) in &texts {
        // The block the line is in: a public type's `impl`, or a public item's own body.
        let mut owner: Option<(Block, String)> = None;
        // A `pub use` statement being read, until its `;`.
        let mut reexport: Option<String> = None;
        for line in code_lines(text) {
            // A `pub use` holds no string, so `//` there always starts a comment. Left in, a
            // comment inside the braces would be read as a path, and one after the `;` would
            // hide the statement's end.
            let code = line.split("//").next().unwrap_or(line).trim_end();
            if let Some(statement) = &mut reexport {
                statement.push(' ');
                statement.push_str(code.trim());
            } else if let Some(rest) = code.strip_prefix("pub use ") {
                reexport = Some(rest.to_owned());
            }
            if let Some(statement) = &reexport {
                if statement.ends_with(';') {
                    let body = statement.trim_end_matches(';');
                    for path in flatten_use(body) {
                        out.insert(format!("{rel}: use {path}"));
                    }
                    reexport = None;
                }
                continue;
            }
            if line == "}" || line.starts_with("};") {
                owner = None;
                continue;
            }
            if let Some((kind, name)) = item(line) {
                out.insert(format!("{rel}: {kind} {name}"));
                let block = match kind {
                    "trait" => Some(Block::Trait),
                    "struct" => Some(Block::Struct),
                    "enum" => Some(Block::Enum),
                    _ => None,
                };
                owner = block
                    .filter(|_| line.ends_with('{'))
                    .map(|b| (b, name.to_owned()));
                continue;
            }
            if line.starts_with("impl") {
                owner = impl_target(line)
                    .filter(|t| types.contains(t))
                    .map(|t| (Block::Impl, t));
                continue;
            }
            let Some((block, owner)) = &owner else {
                continue;
            };
            let Some(body) = line.strip_prefix("    ") else {
                continue;
            };
            if body.starts_with(' ') || body.starts_with('#') || body.starts_with("//") {
                continue;
            }
            let entry = match block {
                Block::Trait => body
                    .strip_prefix("fn ")
                    .or_else(|| body.strip_prefix("unsafe fn "))
                    .map(|r| format!("{owner}::{}", ident(r))),
                Block::Impl => body
                    .strip_prefix("pub fn ")
                    .or_else(|| body.strip_prefix("pub const fn "))
                    .or_else(|| body.strip_prefix("pub unsafe fn "))
                    .or_else(|| body.strip_prefix("pub const unsafe fn "))
                    .or_else(|| body.strip_prefix("pub const "))
                    .map(|r| format!("{owner}::{}", ident(r))),
                Block::Struct => body
                    .strip_prefix("pub ")
                    .filter(|r| r.contains(':'))
                    .map(|r| format!("{owner}.{}", ident(r))),
                Block::Enum => Some(ident(body))
                    .filter(|v| v.starts_with(|c: char| c.is_ascii_uppercase()))
                    .map(|v| format!("{owner}::{v}")),
            };
            if let Some(entry) = entry {
                out.insert(format!("{rel}: {entry}"));
            }
        }
    }
    out
}

/// The paths a `use` tree names, flattened: `a::{b, c::{d as e}}` gives `a::b` and
/// `a::c::d as e`.
fn flatten_use(tree: &str) -> Vec<String> {
    let tree = tree.trim();
    let Some(open) = tree.find('{') else {
        return vec![tree.split_whitespace().collect::<Vec<_>>().join(" ")];
    };
    let prefix = tree[..open].trim();
    let inner = tree[open + 1..].trim_end().trim_end_matches('}');
    // Split the braces' contents at the commas of their own level.
    let (mut parts, mut depth, mut start) = (Vec::new(), 0usize, 0);
    for (i, c) in inner.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&inner[start..]);
    parts
        .into_iter()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .flat_map(|p| {
            flatten_use(p)
                .into_iter()
                .map(move |q| format!("{prefix}{q}"))
        })
        .collect()
}

/// What kind of block a line at four spaces belongs to.
#[derive(Clone, Copy)]
enum Block {
    Impl,
    Trait,
    Struct,
    Enum,
}

/// Source files under `dir`, without test code.
fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .expect("read a source folder")
        .map(|e| e.expect("a folder entry").path())
        .collect();
    entries.sort();
    let test_children = test_modules_declared_for(dir);
    for path in entries {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if stem == "tests" || stem == "test_support" || test_children.contains(stem) {
            continue;
        }
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The names of the modules declared out of line under `#[cfg(test)]` whose files live in
/// `dir`: those of the files that own `dir` (`lib.rs`, `main.rs` or `mod.rs` in it, and the
/// `<dir name>.rs` beside it).
fn test_modules_declared_for(dir: &Path) -> BTreeSet<String> {
    let mut owners: Vec<PathBuf> = ["lib.rs", "main.rs", "mod.rs"]
        .iter()
        .map(|name| dir.join(name))
        .collect();
    owners.push(dir.with_extension("rs"));
    let mut names = BTreeSet::new();
    for owner in owners.iter().filter(|o| o.is_file()) {
        let text = fs::read_to_string(owner).expect("read a source file");
        names.extend(test_modules(&text.replace("\r\n", "\n")));
    }
    names
}

/// The names of the `mod name;` declarations at the start of a line that a `#[cfg(test)]` or
/// `#[cfg(fuzzing)]` attribute marks.
fn test_modules(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut test_attr = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if line.starts_with(' ') {
            test_attr = false;
        } else if is_unshipped_cfg(trimmed) {
            test_attr = true;
        } else if test_attr && (trimmed.starts_with("#[") || trimmed.starts_with("///")) {
            continue;
        } else if test_attr {
            test_attr = false;
            let declaration = trimmed.split_once("mod ").and_then(|(before, rest)| {
                let visibility_only = before.is_empty() || before.starts_with("pub");
                visibility_only.then_some(rest)
            });
            if let Some(name) = declaration.and_then(|rest| rest.strip_suffix(';')) {
                names.push(name.trim().to_owned());
            }
        }
    }
    names
}

/// Whether `trimmed` is the attribute of an item that is not part of a shipped build: tests, or
/// the `fuzz_entry` modules that only cargo-fuzz builds compile (`--cfg fuzzing`, D-TEST-11).
fn is_unshipped_cfg(trimmed: &str) -> bool {
    trimmed.starts_with("#[cfg(test)]") || trimmed.starts_with("#[cfg(fuzzing)]")
}

/// The lines of `text` outside `#[cfg(test)]` and `#[cfg(fuzzing)]` items and modules.
fn code_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut test_attr = false;
    let mut skip_block = false;
    for line in text.lines() {
        if skip_block {
            if line == "}" {
                skip_block = false;
            }
            continue;
        }
        let trimmed = line.trim_start();
        if is_unshipped_cfg(trimmed) {
            test_attr = true;
            continue;
        }
        if test_attr {
            if trimmed.starts_with("#[") || trimmed.starts_with("///") {
                continue;
            }
            test_attr = false;
            // A test-only module or item at the start of a line: skip it to its closing brace.
            if !line.starts_with(' ') && line.ends_with('{') {
                skip_block = true;
            }
            continue;
        }
        out.push(line);
    }
    out
}

/// A `pub` item at the start of a line: its kind and name.
fn item(line: &str) -> Option<(&'static str, &str)> {
    let rest = line.strip_prefix("pub ")?;
    for kind in [
        "struct",
        "enum",
        "trait",
        "unsafe trait",
        "type",
        "const unsafe fn",
        "const fn",
        "unsafe fn",
        "fn",
        "const",
        "static",
        "mod",
    ] {
        if let Some(name) = rest.strip_prefix(kind).and_then(|r| r.strip_prefix(' ')) {
            let kind = match kind {
                k if k.ends_with("fn") => "fn",
                "unsafe trait" => "trait",
                k => k,
            };
            return Some((kind, ident(name)));
        }
    }
    None
}

/// The type an `impl` line implements for: the last path segment of the self type.
fn impl_target(line: &str) -> Option<String> {
    let line = line.strip_suffix('{').unwrap_or(line).trim();
    let head = line.strip_prefix("impl")?;
    // Skip the impl's own generics.
    let head = if head.starts_with('<') {
        &head[generic_end(head)?..]
    } else {
        head
    };
    let ty = match head.rsplit_once(" for ") {
        Some((_, ty)) => ty,
        None => head,
    };
    let ty = ty.trim();
    let ty = ty.split(" where").next().unwrap_or(ty);
    let ty = ty.split('<').next().unwrap_or(ty);
    let ty = ty.rsplit("::").next().unwrap_or(ty);
    Some(ident(ty).to_owned()).filter(|t| !t.is_empty())
}

/// The index just past the `>` that closes the `<` `s` starts with.
fn generic_end(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn ident(s: &str) -> &str {
    let s = s.trim_start();
    let end = s
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(s.len());
    &s[..end]
}

#[cfg(test)]
mod tests;
