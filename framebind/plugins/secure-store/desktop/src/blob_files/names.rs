//! The names of the folder and the files. A name of a secret is never a file's name as it stands:
//! on Windows `nul` is a device and `a.` is the file `a`.

use std::ffi::OsStr;
#[cfg(windows)]
use std::path::Path;

/// What every name begins with.
const START: &str = "s-";

/// What the file of a secret ends with.
const SECRET_END: &str = ".blob";

/// What a file that a put is writing ends with.
const TEMPORARY_END: &str = ".tmp";

/// The app's folder: its id, with a `_` in front when Windows reserves the part before the first
/// dot. No id begins with `_`, so two apps never meet.
pub(super) fn app_folder(app: &str) -> String {
    let first = app.split('.').next().unwrap_or(app);
    if is_reserved(first) {
        format!("_{app}")
    } else {
        app.to_owned()
    }
}

/// Whether Windows takes `name`, in lower case, for a device, whatever ending follows it.
fn is_reserved(name: &str) -> bool {
    if matches!(name, "con" | "prn" | "aux" | "nul") {
        return true;
    }
    let port = name.strip_prefix("com").or(name.strip_prefix("lpt"));
    port.is_some_and(|number| matches!(number.as_bytes(), [b'0'..=b'9']))
}

/// The file of the secret `name`.
pub(super) fn secret_file(name: &str) -> String {
    format!("{START}{name}{SECRET_END}")
}

/// A file that the process `id` writes for the secret `name`.
pub(super) fn temporary_file(name: &str, id: u32, count: u64) -> String {
    format!("{START}{name}.{id}-{count}{TEMPORARY_END}")
}

/// Whether `file` is the file of a secret: of any name, since a newer version of the app may allow
/// others, and in any case, since Windows finds a file by its name in another case too.
pub(super) fn is_secret(file: &OsStr) -> bool {
    let file = file.to_string_lossy().to_ascii_lowercase();
    file.strip_prefix(START)
        .and_then(|rest| rest.strip_suffix(SECRET_END))
        .is_some_and(|name| !name.is_empty())
}

/// The process that wrote `file`, when it is a temporary file:
/// `s-<name>.<digits>-<digits>.tmp`.
pub(super) fn temporary_of(file: &OsStr) -> Option<u32> {
    temporary_parts(file).map(|(_, id)| id)
}

/// The same, when `file` is one for the secret `name`.
pub(super) fn temporary_for(file: &OsStr, name: &str) -> Option<u32> {
    let (of, id) = temporary_parts(file)?;
    (of == name).then_some(id)
}

/// The secret's name and the process.
fn temporary_parts(file: &OsStr) -> Option<(&str, u32)> {
    let middle = file
        .to_str()?
        .strip_prefix(START)?
        .strip_suffix(TEMPORARY_END)?;
    let (name, numbers) = middle.rsplit_once('.')?;
    let (id, count) = numbers.split_once('-')?;
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if name.is_empty() || !is_number(count) || !is_number(id) {
        return None;
    }
    Some((name, id.parse().ok()?))
}

/// `path`, an absolute one with no `.`, no `..` and no `/`, in the form that Windows takes as it
/// stands, so that it can be longer than 260 characters: `std` does the same for its own calls.
#[cfg(windows)]
pub(crate) fn verbatim(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    verbatim_units(&path.as_os_str().encode_wide().collect::<Vec<u16>>())
}

/// [`verbatim`] on the text's units. A form that is none of the two known ones stays as it is.
#[cfg(any(windows, test))]
pub(super) fn verbatim_units(path: &[u16]) -> Vec<u16> {
    let units = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
    let (device, share) = (units(r"\\"), units(r"\\?\UNC\"));
    let is_marked = path.starts_with(&units(r"\\?\")) || path.starts_with(&units(r"\\.\"));
    match path.strip_prefix(device.as_slice()) {
        Some(rest) if !is_marked => [share.as_slice(), rest].concat(),
        None if path.get(1..3).is_some_and(|part| part == units(r":\")) => {
            [&units(r"\\?\"), path].concat()
        }
        _ => path.to_vec(),
    }
}
