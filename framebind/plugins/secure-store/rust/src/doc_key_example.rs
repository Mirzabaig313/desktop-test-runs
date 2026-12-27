use framebind_core::plugin::CancelToken;
use framebind_plugin_secure_store::{Secret, SecureStore, SecureStoreError};

enum Key {
    /// It opens the app's data.
    Ready(Secret),
    /// The app has no data, so it makes a new key and puts it.
    FirstStart,
    /// There is data, and its key is gone or is not this one: ask the user for the password.
    Lost,
}

/// Says whether a key decrypts something that is known to belong to the account.
type OpensData<'a> = &'a dyn Fn(&[u8; 32]) -> bool;

/// `opens_data` is `None` while the app has no data.
fn data_key(
    store: &SecureStore,
    opens_data: Option<OpensData<'_>>,
    cancel: &CancelToken,
) -> Result<Key, SecureStoreError> {
    let found = store.get("data-key", cancel)?;
    let Some(opens_data) = opens_data else {
        // A key that is there now is not used: nothing shows whose it is.
        return Ok(Key::FirstStart);
    };
    Ok(match found {
        Some(key) if <&[u8; 32]>::try_from(key.expose()).is_ok_and(opens_data) => Key::Ready(key),
        _ => Key::Lost,
    })
}
