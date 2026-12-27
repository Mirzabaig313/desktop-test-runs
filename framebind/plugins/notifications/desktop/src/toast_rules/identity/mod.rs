//! Who the app is to Windows: its app id, and its two keys in the user's own part of the registry.
//!
//! | Key below `HKEY_CURRENT_USER\Software\Classes` | Its values |
//! | --- | --- |
//! | `AppUserModelId\<app id>` | `DisplayName`, the app's name on a toast, and `CustomActivator`, the class id |
//! | `CLSID\{class id}` | the app id as the default value, the mark that the class is the app's |
//! | `CLSID\{class id}\LocalServer32` | as the default value the program's path in quotes, which Windows starts for a tap |
//!
//! **What is read back is checked,** since any program of the user can have written it. A class id
//! goes into the name of a key that is written and removed, so a value that is not in the exact
//! form of one is replaced. A class without the app's mark is another program's, and is neither
//! written nor removed.

use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The longest app id Windows takes, in characters ("Application User Model IDs", Microsoft's
/// page).
pub(crate) const MAX_APP_ID_CHARS: usize = 128;

/// The longest name of an app that is written, in characters.
const MAX_NAME_CHARS: usize = 256;

const DISPLAY_NAME: &str = "DisplayName";
const CUSTOM_ACTIVATOR: &str = "CustomActivator";

/// The user's registry, or what stands for it in a test. A key is named from `HKEY_CURRENT_USER`
/// on, a value by its name, and a key's default value by `None`.
pub(crate) trait UserRegistry {
    /// The text of a value; `None` when there is none, when it is no text and when it cannot be
    /// read.
    fn read(&self, key: &str, value: Option<&str>) -> Option<String>;

    /// Writes a text, and makes the key where there is none.
    fn write(&self, key: &str, value: Option<&str>, text: &str) -> Result<(), NoRegistry>;

    /// Removes a key with all that is below it. One that is not there is no error.
    fn remove_key(&self, key: &str) -> Result<(), NoRegistry>;
}

/// The registry did not do as asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoRegistry;

/// An app id that Windows takes and that names one key: 1 to [`MAX_APP_ID_CHARS`] of `A` to `Z`,
/// `a` to `z`, `0` to `9`, `.`, `_` and `-`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AppId(String);

impl AppId {
    pub(crate) fn checked(id: &str) -> Option<AppId> {
        let is_known = |byte: u8| byte.is_ascii_alphanumeric() || b"._-".contains(&byte);
        let fits = (1..=MAX_APP_ID_CHARS).contains(&id.len());
        (fits && id.bytes().all(is_known)).then(|| AppId(id.to_owned()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn key(&self) -> String {
        format!(r"Software\Classes\AppUserModelId\{}", self.0)
    }
}

/// The app's own class, a random number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClassId(u128);

impl ClassId {
    /// `None` for 0, which names no class.
    pub(crate) fn new(number: u128) -> Option<ClassId> {
        (number != 0).then_some(ClassId(number))
    }

    /// For Windows, which takes a number.
    #[cfg(target_os = "windows")]
    pub(crate) fn number(self) -> u128 {
        self.0
    }

    /// Reads `{8-4-4-4-12}` hexadecimal digits, and nothing else.
    fn read(text: &str) -> Option<ClassId> {
        let inner = text.strip_prefix('{')?.strip_suffix('}')?;
        let parts: Vec<&str> = inner.split('-').collect();
        if !parts.iter().map(|part| part.len()).eq([8, 4, 4, 4, 12]) {
            return None;
        }
        let digits = parts.concat();
        // The parser takes a sign too.
        if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        ClassId::new(u128::from_str_radix(&digits, 16).ok()?)
    }

    pub(crate) fn key(self) -> String {
        format!(r"Software\Classes\CLSID\{self}")
    }

    fn server_key(self) -> String {
        format!(r"{}\LocalServer32", self.key())
    }
}

/// The form that the registry has.
impl fmt::Display for ClassId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let digits = format!("{:032X}", self.0);
        let (first, rest) = digits.split_at(8);
        let (second, rest) = rest.split_at(4);
        let (third, rest) = rest.split_at(4);
        let (fourth, last) = rest.split_at(4);
        write!(f, "{{{first}-{second}-{third}-{fourth}-{last}}}")
    }
}

/// The program that runs. It has no `Debug`: the path can hold the user's name.
pub(crate) struct Program {
    /// The title of the app's window, where it has one.
    pub(crate) title: Option<String>,
    /// The path of its file.
    pub(crate) path: String,
}

impl Program {
    /// The command that starts it: the path in quotes, without which one with a space could start
    /// another program. `None` for a path that quotes do not hold.
    fn command(&self) -> Option<String> {
        let is_plain = |character: char| character != '"' && !character.is_control();
        let is_whole = !self.path.is_empty() && self.path.chars().all(is_plain);
        is_whole.then(|| format!("\"{}\"", self.path))
    }

    /// The file's name without its ending.
    fn file_name(&self) -> Option<&str> {
        let file = self.path.rsplit(['\\', '/']).next()?;
        let name = file.rsplit_once('.').map_or(file, |(name, _)| name);
        is_name(name).then_some(name)
    }
}

/// Whether a toast can show `text` as the app's name.
fn is_name(text: &str) -> bool {
    let has_room = text.chars().count() <= MAX_NAME_CHARS;
    has_room && !text.trim().is_empty() && !text.chars().any(char::is_control)
}

/// Held while the two keys are read and written, so that two threads of the app make one class.
/// Nothing but the registry's calls runs under it, and no removal of a toast waits for it.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static KEYS: Mutex<()> = Mutex::new(());
    KEYS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes the app known to Windows: writes what of the two keys is not there or says something else,
/// as after the program moved. `new_class` makes a random class id, for an app that has none.
///
/// Two processes of an app that has no class, both here at the same moment, can each make one. The
/// app's key then names the later one, and the key of the other stays.
///
/// # Errors
///
/// The registry refused, there is no new class id, or the program's path fits no command.
pub(crate) fn register(
    registry: &impl UserRegistry,
    app: &AppId,
    program: &Program,
    new_class: impl FnOnce() -> Option<ClassId>,
) -> Result<(), NoRegistry> {
    let command = program.command().ok_or(NoRegistry)?;
    let _one = one_at_a_time();
    let app_key = app.key();
    let class = match own_class(registry, app) {
        Some(class) => class,
        None => {
            // The app's key first: a key of a class that nothing names could not be found again.
            let class = new_class().ok_or(NoRegistry)?;
            registry.write(&app_key, Some(CUSTOM_ACTIVATOR), &class.to_string())?;
            class
        }
    };
    let known_name = registry.read(&app_key, Some(DISPLAY_NAME));
    let known_name = known_name.filter(|name| is_name(name));
    let title = program.title.as_deref().filter(|title| is_name(title));
    // Without a window the name that an earlier toast had stays.
    let name = title
        .or(known_name.as_deref())
        .or(program.file_name())
        .unwrap_or(app.as_str());
    write_change(registry, &app_key, Some(DISPLAY_NAME), name)?;
    // The mark before the command, so that a class with a command of ours is known as ours.
    write_change(registry, &class.key(), None, app.as_str())?;
    write_change(registry, &class.server_key(), None, &command)
}

/// Takes the two keys away. The class's goes first: the app's key names it, for another try.
///
/// # Errors
///
/// The registry refused. A key can be there still.
pub(crate) fn forget(registry: &impl UserRegistry, app: &AppId) -> Result<(), NoRegistry> {
    let _one = one_at_a_time();
    if let Some(class) = own_class(registry, app) {
        registry.remove_key(&class.key())?;
    }
    registry.remove_key(&app.key())
}

/// The class that the app's key names, when it has the app's mark. The registry finds a key in any
/// case, so an app id that is written in another one is the same app's.
pub(crate) fn own_class(registry: &impl UserRegistry, app: &AppId) -> Option<ClassId> {
    let class = ClassId::read(&registry.read(&app.key(), Some(CUSTOM_ACTIVATOR))?)?;
    let mark = registry.read(&class.key(), None)?;
    mark.eq_ignore_ascii_case(app.as_str()).then_some(class)
}

fn write_change(
    registry: &impl UserRegistry,
    key: &str,
    value: Option<&str>,
    text: &str,
) -> Result<(), NoRegistry> {
    if registry.read(key, value).as_deref() == Some(text) {
        return Ok(());
    }
    registry.write(key, value, text)
}

#[cfg(test)]
pub(crate) mod tests;
