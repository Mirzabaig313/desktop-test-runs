//! What a store says about its protection.

/// Who can read what the store keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Readers {
    /// This app alone, and on Apple systems the apps that its developer put into the same group.
    /// It never means "not root".
    ThisApp,
    /// Any program that the user runs, without a question.
    AnyProgramOfTheUser,
}

/// What holds the key that protects the secrets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum KeyHolder {
    /// Android's separate security chip.
    StrongBox,
    /// The protected part of an Android device's processor.
    TrustedEnvironment,
    /// Apple's Secure Enclave.
    SecureEnclave,
    /// The security chip of a PC. It says where the key is, not that it works.
    Tpm,
    /// Software of the system.
    Software,
    /// The password the user signs in to Windows with.
    SignInPassword,
    /// The system does not say, or the key could not be looked at.
    Unknown,
    /// No key is there: the first put makes it.
    NotMade,
}

/// The answer of [`SecureStore::security`](crate::SecureStore::security).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct StoreSecurity {
    /// Who can read what the store keeps.
    pub readers: Readers,
    /// What holds the key.
    pub key: KeyHolder,
}

impl StoreSecurity {
    /// The answer of a platform half.
    pub const fn new(readers: Readers, key: KeyHolder) -> StoreSecurity {
        StoreSecurity { readers, key }
    }
}

impl Readers {
    const ALL: [Readers; 2] = [Readers::ThisApp, Readers::AnyProgramOfTheUser];

    /// The number on the wire; 0 is never one.
    pub(crate) const fn number(self) -> u8 {
        match self {
            Readers::ThisApp => 1,
            Readers::AnyProgramOfTheUser => 2,
        }
    }

    pub(crate) fn from_number(number: u8) -> Option<Readers> {
        Readers::ALL
            .into_iter()
            .find(|known| known.number() == number)
    }
}

impl KeyHolder {
    const ALL: [KeyHolder; 8] = [
        KeyHolder::StrongBox,
        KeyHolder::TrustedEnvironment,
        KeyHolder::SecureEnclave,
        KeyHolder::Tpm,
        KeyHolder::Software,
        KeyHolder::SignInPassword,
        KeyHolder::Unknown,
        KeyHolder::NotMade,
    ];

    /// The number on the wire; 0 is never one.
    pub(crate) const fn number(self) -> u8 {
        match self {
            KeyHolder::StrongBox => 1,
            KeyHolder::TrustedEnvironment => 2,
            KeyHolder::SecureEnclave => 3,
            KeyHolder::Tpm => 4,
            KeyHolder::Software => 5,
            KeyHolder::SignInPassword => 6,
            KeyHolder::Unknown => 7,
            KeyHolder::NotMade => 8,
        }
    }

    pub(crate) fn from_number(number: u8) -> Option<KeyHolder> {
        KeyHolder::ALL
            .into_iter()
            .find(|known| known.number() == number)
    }
}
