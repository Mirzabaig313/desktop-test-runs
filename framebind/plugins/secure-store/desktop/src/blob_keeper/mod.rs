//! The app's secrets on Windows as the engine's keeper: a file for each ([`blob_files`]), encrypted
//! by Windows for the signed-in user ([`blob`]).
//!
//! It deletes nothing because of an error, and a file that does not open stays: the old password or
//! a restored profile can bring its key back.
//!
//! [`blob`]: crate::blob
//! [`blob_files`]: crate::blob_files

use framebind_plugin_secure_store::Secret;
use framebind_plugin_secure_store::platform::{
    ErrorCode, FoundSecret, Hardware, Kept, KeptIn, KeyHolder, Readers, SecretKeeper, Strength,
    UnlockCancel,
};

use crate::app_id::AppId;
use crate::blob::{self, Kind, Owner, Protector};
use crate::blob_files::{BlobFiles, FindBase};

#[cfg(test)]
mod tests;

/// What `unlock` has Windows encrypt and decrypt, to learn whether it does.
const TRIAL: &[u8] = b"framebind.secure_store.trial";

/// The secrets of one app.
pub(crate) struct BlobKeeper {
    app: AppId,
    files: BlobFiles,
    protector: Box<dyn Protector>,
}

impl BlobKeeper {
    /// The secrets of `app` in the folder that `find_base` gives, encrypted by `protector`. It asks
    /// the system nothing until the first call.
    pub(crate) fn new(
        app: AppId,
        find_base: FindBase,
        protector: Box<dyn Protector>,
    ) -> BlobKeeper {
        BlobKeeper {
            files: BlobFiles::new(&app, find_base),
            app,
            protector,
        }
    }

    /// Whether Windows encrypts and decrypts for this user now, and the folder for the files is
    /// there. It reads and writes no file, so it can run beside another call.
    fn check_ready(&self) -> Result<(), ErrorCode> {
        self.files.check_base()?;
        let sealed = self.protector.protect(TRIAL, TRIAL);
        let opened = sealed.and_then(|sealed| self.protector.unprotect(&sealed, TRIAL));
        match opened {
            Ok(opened) if opened.as_slice() == TRIAL => Ok(()),
            _ => Err(ErrorCode::Unavailable),
        }
    }

    fn owner<'a>(&'a self, name: &'a str) -> Owner<'a> {
        Owner {
            app: self.app.as_str(),
            name,
        }
    }
}

/// Where the key of a file of `kind` is.
fn kept_in(kind: Kind) -> KeptIn {
    match kind {
        Kind::Basic => KeptIn::Software,
    }
}

/// A store that asks for hardware reads no secret that is kept without it.
fn check_kind(kind: Kind, strength: Strength) -> Result<(), ErrorCode> {
    if strength.needs_hardware() && kept_in(kind) != KeptIn::Hardware {
        return Err(ErrorCode::TooWeak);
    }
    Ok(())
}

impl SecretKeeper for BlobKeeper {
    /// Windows asks only who the user is, so each of the user's programs gets an answer.
    fn readers(&self) -> Readers {
        Readers::AnyProgramOfTheUser
    }

    /// This version keeps no key in the PC's security chip, whether there is one or not.
    fn has_hardware(&self) -> Result<Hardware, ErrorCode> {
        Ok(Hardware::CertainlyNone)
    }

    /// The same for each strength, since there is no other key. It opens nothing.
    fn security(&self, _: Strength) -> Result<KeyHolder, ErrorCode> {
        self.files.check_base()?;
        Ok(KeyHolder::SignInPassword)
    }

    fn look(&self, name: &str) -> Result<Kept, ErrorCode> {
        match self.files.kind(name) {
            Ok(None) => Ok(Kept::Nothing),
            Ok(Some(_)) | Err(ErrorCode::Corrupt) => Ok(Kept::Secret),
            Err(ErrorCode::UnknownVersion) => Ok(Kept::UnknownVersion),
            Err(code) => Err(code),
        }
    }

    fn count(&self) -> Result<usize, ErrorCode> {
        self.files.count()
    }

    fn put(&self, name: &str, secret: &Secret, strength: Strength) -> Result<(), ErrorCode> {
        if strength.needs_hardware() {
            return Err(ErrorCode::NoHardware);
        }
        let file = blob::seal(self.protector.as_ref(), self.owner(name), secret)?;
        self.files.replace(name, &file)
    }

    fn get(&self, name: &str, strength: Strength) -> Result<Option<FoundSecret>, ErrorCode> {
        let read = self.files.read(name, |kind| check_kind(kind, strength))?;
        let Some(file) = read else {
            return Ok(None);
        };
        let kind = Kind::of(&file)?;
        let secret = blob::open(self.protector.as_ref(), self.owner(name), &file)?;
        Ok(Some(FoundSecret::new(secret, kept_in(kind))))
    }

    fn delete(&self, name: &str) -> Result<bool, ErrorCode> {
        self.files.delete(name)
    }

    fn clear(&self) -> Result<(), ErrorCode> {
        self.files.clear()
    }

    /// There is no window to show: it says whether the store can be used now.
    fn unlock(&self, strength: Strength, _: &UnlockCancel) -> Result<(), ErrorCode> {
        if strength.needs_hardware() {
            return Err(ErrorCode::NoHardware);
        }
        self.check_ready()
    }
}
