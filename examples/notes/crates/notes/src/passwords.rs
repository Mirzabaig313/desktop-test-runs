//! What the app does with the secure storage, and what it says when the storage refuses.

use framebind_core::plugin::Zeroizing;
use framebind_core::{Signal, signal};
use framebind_plugin_secure_store::{Secret, SecureStore, SecureStoreError};

use crate::note::{NoteId, Protection};

pub(crate) const MAX_PASSWORD_BYTES: usize = 1024;

pub(crate) const COPIED: &str =
    "Copied. The app clears it after about a minute. A keyboard's own history can keep it.";
pub(crate) const LOST: &str =
    "The secure storage no longer has this password. Nothing was changed.";
pub(crate) const NOT_A_PASSWORD: &str =
    "What the secure storage gave back is not a password of this app, so it is not shown.";
pub(crate) const NOT_VISIBLE: &str =
    "The password was not saved. It holds a tab or another character that cannot be seen.";
pub(crate) const NOT_MARKED: &str =
    "The password was not saved, since the note could not be written to this device.";

/// The secure storage at the two strengths the app uses, made once. A copy is the same store.
#[derive(Clone, Copy)]
pub(crate) struct Stores {
    app_only: Signal<SecureStore>,
    any_program: Signal<SecureStore>,
    /// Whether a password is being saved, read or deleted. The app does one of these at a time.
    pub(crate) is_busy: Signal<bool>,
}

impl Stores {
    pub(crate) fn new() -> Stores {
        Stores {
            app_only: signal(SecureStore::app_only()),
            any_program: signal(SecureStore::any_strength()),
            is_busy: signal(false),
        }
    }

    /// A clone for a worker thread, where the store's calls belong, since they wait.
    pub(crate) fn at(self, protection: Protection) -> SecureStore {
        match protection {
            Protection::AppOnly => self.app_only.get_untracked(),
            Protection::AnyProgram => self.any_program.get_untracked(),
        }
    }
}

/// The name of a note's password in the store. Names are not encrypted, so it tells nothing about
/// the note.
pub(crate) fn secret_name(id: NoteId) -> String {
    format!("note-{id:016x}")
}

/// The bytes of a typed password, which wipe themselves. `None` if it could not be read back.
pub(crate) fn typed_bytes(typed: &str) -> Option<Zeroizing<Vec<u8>>> {
    is_password(typed).then(|| Zeroizing::new(typed.as_bytes().to_vec()))
}

/// The password in `secret`, if it is one. On Linux and Windows another program can have put
/// anything there.
pub(crate) fn password_in(secret: &Secret) -> Option<&str> {
    let text = std::str::from_utf8(secret.expose()).ok()?;
    is_password(text).then_some(text)
}

/// The one rule for what is saved and for what is shown.
fn is_password(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_PASSWORD_BYTES && !text.contains(char::is_control)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// The first step of a save, which stores nothing.
    FindStore,
    Save,
    Read,
    Remove,
    Unlock,
}

/// Why `action` did not happen, in words for the user.
pub(crate) fn refusal(action: Action, error: SecureStoreError) -> String {
    let reason = reason(error);
    match action {
        Action::Save if may_have_stored(error) => format!(
            "The password may not have been saved. {reason} Read it to check, or save it again."
        ),
        Action::FindStore | Action::Save => format!("The password was not saved. {reason}"),
        Action::Read => format!("The password could not be read. {reason}"),
        Action::Remove => format!("The password was not removed. {reason}"),
        Action::Unlock => format!("The secure storage was not unlocked. {reason}"),
    }
}

/// Whether a save that failed can have stored the password all the same. An error that a later
/// version of the store adds counts as one.
pub(crate) fn may_have_stored(error: SecureStoreError) -> bool {
    !matches!(
        error,
        SecureStoreError::BadName
            | SecureStoreError::Empty
            | SecureStoreError::TooLarge
            | SecureStoreError::Full
            | SecureStoreError::KeyLost
            | SecureStoreError::Corrupt
            | SecureStoreError::NotSigned
            | SecureStoreError::TooWeak
            | SecureStoreError::NoHardware
            | SecureStoreError::Locked
            | SecureStoreError::Refused
            | SecureStoreError::UnknownVersion
            | SecureStoreError::Busy
    )
}

pub(crate) fn reason(error: SecureStoreError) -> &'static str {
    match error {
        SecureStoreError::TooWeak => {
            "On this system other programs that you run could read and change it."
        }
        SecureStoreError::NotSigned => {
            "This copy of the app is not signed with a provisioning profile, and macOS gives such \
             an app no secure storage."
        }
        SecureStoreError::Unavailable => "This system has no secure storage that answers now.",
        SecureStoreError::Locked => "The secure storage is locked.",
        SecureStoreError::Refused => "The secure storage was not opened, or does not take it.",
        SecureStoreError::KeyLost => "The key that protects it is gone. Nothing was deleted.",
        SecureStoreError::Corrupt => "What is stored is damaged. Nothing was deleted.",
        SecureStoreError::UnknownVersion => "A newer version of the app stored it. Update the app.",
        SecureStoreError::Full => "The secure storage is full.",
        SecureStoreError::Busy => "The secure storage is busy. Try again in a moment.",
        SecureStoreError::TimedOut => "The secure storage did not answer in time.",
        SecureStoreError::Io => "The secure storage could not read or write its files.",
        _ => "The secure storage refused.",
    }
}
