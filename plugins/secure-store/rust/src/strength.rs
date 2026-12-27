//! What a store asks of the protection.

/// What a [`SecureStore`](crate::SecureStore) asks of the protection. It travels with each put,
/// get, `security` and `unlock`. The two parts are independent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Strength {
    needs_app_only: bool,
    needs_hardware: bool,
}

impl Strength {
    /// Of [`SecureStore::app_only`](crate::SecureStore::app_only).
    pub const fn app_only() -> Strength {
        Strength {
            needs_app_only: true,
            needs_hardware: false,
        }
    }

    /// Of [`SecureStore::any_strength`](crate::SecureStore::any_strength).
    pub const fn any_strength() -> Strength {
        Strength {
            needs_app_only: false,
            needs_hardware: false,
        }
    }

    /// The same, and the key is held by hardware.
    #[must_use]
    pub const fn in_hardware(self) -> Strength {
        Strength {
            needs_app_only: self.needs_app_only,
            needs_hardware: true,
        }
    }

    /// Whether no other program of the user may read the secret.
    pub const fn needs_app_only(self) -> bool {
        self.needs_app_only
    }

    /// Whether hardware has to hold the key.
    pub const fn needs_hardware(self) -> bool {
        self.needs_hardware
    }
}
