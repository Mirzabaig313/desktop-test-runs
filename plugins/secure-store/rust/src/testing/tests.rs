use std::thread;

use framebind_core::plugin::CancelToken;
use framebind_test::TestApp;
use framebind_test::free_spy::watch;

use super::MemoryStore;
use crate::{KeyHolder, Readers, Secret, SecureStore, SecureStoreError};

fn app_with(memory: &MemoryStore, make: fn() -> SecureStore) -> (TestApp, SecureStore) {
    let mut app = TestApp::bare();
    app.install_native(|native| memory.answer_on(native));
    let store = app.update(make);
    (app, store)
}

/// A call has to come from another thread than the app's.
fn call<T: Send>(
    store: &SecureStore,
    call: impl FnOnce(&SecureStore, &CancelToken) -> T + Send,
) -> T {
    let cancel = CancelToken::new();
    thread::scope(|scope| scope.spawn(|| call(store, &cancel)).join()).expect("the call returns")
}

fn read(store: &SecureStore, name: &str) -> Result<Option<Vec<u8>>, SecureStoreError> {
    call(store, |store, cancel| {
        let found = store.get(name, cancel)?;
        Ok(found.map(|secret| secret.expose().to_vec()))
    })
}

#[test]
fn it_keeps_replaces_and_deletes() {
    let memory = MemoryStore::new(Readers::ThisApp);
    let (_app, store) = app_with(&memory, SecureStore::app_only);
    assert_eq!(read(&store, "a"), Ok(None));
    assert_eq!(call(&store, |s, c| s.put("a", b"one", c)), Ok(()));
    assert_eq!(call(&store, |s, c| s.put("a", b"two", c)), Ok(()));
    assert_eq!(read(&store, "a"), Ok(Some(b"two".to_vec())));
    assert_eq!(memory.names(), ["a"]);
    assert_eq!(call(&store, |s, c| s.delete("a", c)), Ok(true));
    assert_eq!(call(&store, |s, c| s.delete("a", c)), Ok(false));
    memory.insert("b", b"planted");
    assert_eq!(read(&store, "b"), Ok(Some(b"planted".to_vec())));
    assert_eq!(call(&store, |s, c| s.clear(c)), Ok(()));
    assert!(memory.secret("b").is_none());
    let security = call(&store, |s, c| s.security(c)).expect("it answers");
    assert_eq!(
        (security.readers, security.key),
        (Readers::ThisApp, KeyHolder::Software)
    );
}

#[test]
fn it_refuses_what_a_platforms_store_refuses() {
    let memory = MemoryStore::new(Readers::AnyProgramOfTheUser);
    let (_app, strict) = app_with(&memory, SecureStore::app_only);
    let put = |store: &SecureStore, name: &'static str, secret: &'static [u8]| {
        call(store, move |s, c| s.put(name, secret, c)).err()
    };
    assert_eq!(put(&strict, "a", b"x"), Some(SecureStoreError::TooWeak));
    let (_app, store) = app_with(&memory, SecureStore::any_strength);
    assert_eq!(put(&store, "A", b"x"), Some(SecureStoreError::BadName));
    assert_eq!(put(&store, "a", b""), Some(SecureStoreError::Empty));
    let (_app, chip) = app_with(&memory, || SecureStore::any_strength().in_hardware());
    assert_eq!(put(&chip, "a", b"x"), Some(SecureStoreError::NoHardware));
    assert!(memory.names().is_empty());
}

#[test]
fn it_answers_with_each_error_it_is_told() {
    use SecureStoreError as E;
    let memory = MemoryStore::new(Readers::ThisApp);
    let (_app, store) = app_with(&memory, SecureStore::app_only);
    for error in [
        E::BadName,
        E::Empty,
        E::TooLarge,
        E::Full,
        E::KeyLost,
        E::Corrupt,
        E::Unavailable,
        E::Io,
        E::NotSigned,
        E::TooWeak,
        E::NoHardware,
        E::Locked,
        E::Refused,
        E::UnknownVersion,
        E::Busy,
        E::TimedOut,
        E::Cancelled,
        E::Closed,
    ] {
        memory.refuse(Some(error));
        assert_eq!(call(&store, |s, c| s.put("a", b"x", c)), Err(error));
    }
    assert!(memory.names().is_empty(), "a refused put stores nothing");
}

#[test]
fn an_unlock_ends_locked_and_nothing_else() {
    let memory = MemoryStore::new(Readers::ThisApp);
    let (_app, store) = app_with(&memory, SecureStore::app_only);
    memory.refuse(Some(SecureStoreError::Refused));
    let unlock = || call(&store, |s, c| s.unlock(c));
    assert_eq!(unlock(), Err(SecureStoreError::Refused));
    memory.refuse(Some(SecureStoreError::Locked));
    assert_eq!(read(&store, "a"), Err(SecureStoreError::Locked));
    assert_eq!(unlock(), Ok(()));
    assert_eq!(read(&store, "a"), Ok(None));
}

#[test]
fn a_put_can_store_and_fail() {
    let memory = MemoryStore::new(Readers::ThisApp);
    let (_app, store) = app_with(&memory, SecureStore::app_only);
    memory.fail_after_storing(Some(SecureStoreError::TimedOut));
    let put = call(&store, |s, c| s.put("a", b"one", c));
    assert_eq!(put, Err(SecureStoreError::TimedOut));
    assert_eq!(read(&store, "a"), Ok(Some(b"one".to_vec())));
}

#[test]
#[should_panic(expected = "no put stores its secret and fails with this error")]
fn no_put_stores_and_is_locked() {
    MemoryStore::new(Readers::ThisApp).fail_after_storing(Some(SecureStoreError::Locked));
}

/// The bytes in memory are the store's own, so a secret read back wipes itself too.
#[test]
fn a_secret_is_wiped_as_it_is_replaced_and_as_the_store_drops() {
    const MARKER: &str = "marker of a secret in memory";
    let memory = MemoryStore::new(Readers::ThisApp);
    memory.insert("a", MARKER.as_bytes());
    memory.insert("b", MARKER.as_bytes());
    let ((), freed) = watch(MARKER, || {
        memory.insert("a", b"other");
        assert!(memory.remove("b"));
        memory.insert("a", MARKER.as_bytes());
        drop(memory.secret("a"));
        drop(memory);
    });
    assert_eq!(freed, 0);
}

#[test]
fn debug_shows_no_name_and_no_secret() {
    let memory = MemoryStore::new(Readers::ThisApp);
    memory.insert("a.name", b"a secret");
    let shown = format!("{memory:?}");
    assert!(shown.contains("secrets: 1"), "{shown}");
    assert!(
        !shown.contains("a.name") && !shown.contains("secret\""),
        "{shown}"
    );
    let _: Option<Secret> = memory.secret("a.name");
}
