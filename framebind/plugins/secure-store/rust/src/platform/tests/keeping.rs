//! What a put, a get, a delete and a `clear` do to what is kept, the cap, and that an error deletes
//! nothing.

use framebind_core::plugin::PlatformHalf;

use super::fake::{Entry, lock};
use super::{
    ANY, FakeKeeper, HARDWARE, NAME, clear, delete, done, found, get, none, put, refused, rig,
    security,
};
use crate::platform::{ErrorCode, FoundSecret, KeptIn};
use crate::secret::Secret;
use crate::{CHANNEL, MAX_MESSAGE_BYTES, MAX_SECRET_BYTES, MAX_SECRETS};

#[test]
fn the_engine_serves_the_plugins_channel() {
    let rig = rig(FakeKeeper::good());
    assert_eq!(rig.engine.channel().name(), CHANNEL.name());
    assert!(rig.engine.channel().is_sensitive());
    assert_eq!(rig.engine.channel().message_limit(), MAX_MESSAGE_BYTES);
    assert_eq!(rig.engine.concurrency(), 1, "the calls keep their order");
}

#[test]
fn a_put_then_get_returns_the_secret() {
    let largest = vec![0xa5; MAX_SECRET_BYTES];
    let rig = rig(FakeKeeper::good());
    for secret in [&b"\0"[..], b"secret", &largest] {
        assert_eq!(rig.ask(put(ANY, NAME, secret)), done());
        assert_eq!(rig.ask(get(ANY, NAME)), found(secret));
    }
    assert_eq!(rig.ask(get(ANY, "other")), none());
    assert_eq!(rig.ask(security(ANY)), Ok(vec![1, 1, 3]));
}

#[test]
fn a_new_name_past_the_cap_is_full() {
    let mut keeper = FakeKeeper::good();
    for number in 1..MAX_SECRETS {
        keeper = keeper.holding(&format!("n{number}"), Entry::basic(b"x"));
    }
    let rig = rig(keeper);
    assert_eq!(rig.ask(put(ANY, "last", b"x")), done(), "the 256th");
    assert_eq!(
        rig.ask(put(ANY, "one-more", b"x")),
        refused(ErrorCode::Full)
    );
    assert_eq!(rig.entry("one-more"), None);
    assert_eq!(lock(&rig.store).kept.len(), MAX_SECRETS);
}

#[test]
fn an_old_name_at_the_cap_is_replaced() {
    let mut keeper = FakeKeeper::good();
    for number in 0..MAX_SECRETS {
        keeper = keeper.holding(&format!("n{number}"), Entry::basic(b"x"));
    }
    let rig = rig(keeper);
    assert_eq!(rig.ask(put(ANY, "n7", b"new")), done());
    assert_eq!(rig.entry("n7"), Some(Entry::basic(b"new")));
    assert!(
        !rig.calls().contains(&"count"),
        "an old name costs no count"
    );
}

#[test]
fn an_unknown_version_is_kept() {
    let rig = rig(FakeKeeper::good().holding(NAME, Entry::Newer));
    let unknown = refused(ErrorCode::UnknownVersion);
    assert_eq!(rig.ask(put(ANY, NAME, b"new")), unknown);
    assert_eq!(rig.ask(put(HARDWARE, NAME, b"new")), unknown);
    assert_eq!(rig.ask(get(ANY, NAME)), unknown);
    assert_eq!(rig.entry(NAME), Some(Entry::Newer));
    assert!(!rig.calls().contains(&"put"));
    assert_eq!(rig.ask(delete(NAME)), Ok(vec![1, 1]));
    assert_eq!(rig.ask(put(ANY, NAME, b"new")), done());
}

#[test]
fn a_secret_of_a_wrong_size_is_corrupt() {
    for bytes in [vec![], vec![b'x'; MAX_SECRET_BYTES + 1]] {
        let entry = Entry::basic(&bytes);
        let rig = rig(FakeKeeper::good().holding(NAME, entry.clone()));
        assert_eq!(rig.ask(get(ANY, NAME)), refused(ErrorCode::Corrupt));
        assert_eq!(rig.entry(NAME), Some(entry));
    }
}

#[test]
fn a_none_is_asked_for_twice() {
    for (entry, answer) in [
        (Entry::basic(b"old"), ErrorCode::Unavailable),
        (Entry::Damaged, ErrorCode::Unavailable),
        (Entry::Newer, ErrorCode::UnknownVersion),
    ] {
        let mut keeper = FakeKeeper::good().holding(NAME, entry);
        keeper.overlooks = true;
        let rig = rig(keeper);
        assert_eq!(rig.ask(get(ANY, NAME)), refused(answer));
        assert_eq!(rig.calls(), ["get", "look"]);
    }
    let locked = rig(FakeKeeper::good().when("look", || Err(ErrorCode::Locked)));
    assert_eq!(locked.ask(get(ANY, NAME)), refused(ErrorCode::Locked));
}

#[test]
fn an_error_deletes_nothing() {
    let codes = [
        ErrorCode::KeyLost,
        ErrorCode::Corrupt,
        ErrorCode::Unavailable,
        ErrorCode::Io,
        ErrorCode::NotSigned,
        ErrorCode::Locked,
        ErrorCode::UnknownVersion,
        ErrorCode::TimedOut,
    ];
    let steps = [
        "has_hardware",
        "look",
        "count",
        "put",
        "get",
        "delete",
        "clear",
    ];
    for code in codes {
        for step in steps {
            let keeper = FakeKeeper::good()
                .holding(NAME, Entry::in_hardware(b"old"))
                .when(step, move || Err(code));
            let rig = rig(keeper);
            // Each step belongs to one of these, which ends there with the keeper's own code.
            let call = match step {
                "get" => get(ANY, NAME),
                "delete" => delete(NAME),
                "clear" => clear(),
                "count" => put(ANY, "new", b"new"),
                _ => put(HARDWARE, NAME, b"new"),
            };
            assert_eq!(rig.ask(call), refused(code), "{step}");
            assert_eq!(rig.calls().last(), Some(&step), "nothing more is asked");
            assert_eq!(rig.entry(NAME), Some(Entry::in_hardware(b"old")), "{step}");
        }
    }
}

#[test]
fn a_locked_store_answers_locked() {
    for step in ["look", "get"] {
        let rig = rig(FakeKeeper::good().when(step, || Err(ErrorCode::Locked)));
        let call = if step == "get" {
            get(ANY, NAME)
        } else {
            put(ANY, NAME, b"x")
        };
        assert_eq!(rig.ask(call), refused(ErrorCode::Locked));
        assert_eq!(rig.calls(), [step], "nothing asks the user");
    }
}

#[test]
fn a_put_never_prompts() {
    let rig = rig(FakeKeeper::good());
    for call in [
        put(HARDWARE, NAME, b"x"),
        get(HARDWARE, NAME),
        security(HARDWARE),
        delete(NAME),
        clear(),
    ] {
        assert!(rig.ask(call).is_ok());
    }
    assert!(!rig.calls().contains(&"unlock"));
}

#[test]
fn debug_shows_no_secret() {
    let found = FoundSecret::new(Secret::new(b"hidden".to_vec().into()), KeptIn::Hardware);
    assert_eq!(
        format!("{found:?}"),
        "FoundSecret { secret: Secret { len: 6 }, kept_in: Hardware }"
    );
    let rig = rig(FakeKeeper::good());
    assert_eq!(
        format!("{:?}", rig.engine),
        "SecureStoreEngine { is_working: false, is_unlocking: false, is_closed: false, .. }"
    );
}
