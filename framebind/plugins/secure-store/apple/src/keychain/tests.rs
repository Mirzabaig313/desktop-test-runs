//! The dictionaries as the system gets them, the wiped copy of a secret, and what the keychain says
//! to a program that no provisioning profile stands behind.
//!
//! Every item named here begins with `dev.framebind.test.`.

use std::sync::atomic::AtomicBool;

use framebind_plugin_secure_store::Secret;
use framebind_plugin_secure_store::platform::Kept;
use framebind_test::free_spy::watch;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_foundation::{NSData, NSDictionary, NSNumber, NSString, ns_string};

use super::{Dictionary, SystemKeychain, bindings, dictionary, wiped_data};
use crate::items::{Changes, Items, Keychain, Query, Service, Status};
use crate::tests::ask;

const BUNDLE_ID: &str = "dev.framebind.test.unsigned";
const NAME: &str = "dev.framebind.test.token";

fn service() -> Service {
    Service::of_app(BUNDLE_ID).expect("the id has characters")
}

fn secret(bytes: &[u8]) -> Secret {
    Secret::new(bytes.to_vec().into())
}

/// What `made` holds, with each key by the value that Apple's constant has.
fn read_back(made: &Dictionary) -> Vec<(String, String)> {
    let (keys, values) = made.to_vecs();
    let mut pairs: Vec<(String, String)> = keys
        .iter()
        .zip(&values)
        .map(|(key, value)| (key.to_string(), in_words(value)))
        .collect();
    pairs.sort();
    pairs
}

fn in_words(value: &AnyObject) -> String {
    if let Some(text) = value.downcast_ref::<NSString>() {
        text.to_string()
    } else if let Some(flag) = value.downcast_ref::<NSNumber>() {
        format!("the flag {}", flag.as_bool())
    } else if let Some(data) = value.downcast_ref::<NSData>() {
        format!("{} bytes", data.len())
    } else {
        "another type".to_owned()
    }
}

/// The values of Apple's constants are seen in any keychain dump and in the published source.
#[test]
fn each_dictionary_reads_back_as_asked() {
    let (service, secret) = (service(), secret(b"four"));
    let base = [
        ("class", "genp"),
        ("nleg", "the flag true"),
        ("svce", "dev.framebind.test.unsigned.framebind.secure_store"),
        ("sync", "the flag false"),
    ];
    let one = ("acct", NAME);
    let written = [("pdmn", "aku"), ("v_Data", "4 bytes")];
    let limit = |value| ("m_Limit", value);
    let table = [
        ("every", Query::every(&service), Vec::new()),
        ("one", Query::one(&service, NAME), vec![one]),
        (
            "data",
            Query::data(&service, NAME),
            vec![one, limit("m_LimitOne"), ("r_Data", "the flag true")],
        ),
        (
            "references",
            Query::references(&service),
            vec![limit("m_LimitAll"), ("r_PersistentRef", "the flag true")],
        ),
        (
            "new item",
            Query::new_item(&service, NAME, &secret),
            vec![one, written[0], written[1]],
        ),
    ];
    for (what, query, more) in table {
        let made = dictionary(query.pairs());
        assert_eq!(
            read_back(&made),
            sorted(&[&base[..], &more].concat()),
            "{what}"
        );
    }
    let changes = dictionary(Changes::to(&secret).pairs());
    assert_eq!(read_back(&changes), sorted(&written));
    let nothing = dictionary(Changes::none().pairs());
    assert_eq!(read_back(&nothing), sorted(&written[..1]));
}

fn sorted(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    let pairs = pairs.iter();
    let mut pairs: Vec<_> = pairs.map(|&(k, v)| (k.to_owned(), v.to_owned())).collect();
    pairs.sort();
    pairs
}

/// The switches are Core Foundation's booleans, which the keychain compares them with.
#[test]
fn a_flag_is_a_boolean() {
    let service = service();
    let made = dictionary(Query::every(&service).pairs());
    let flag = made.objectForKey(ns_string!("nleg")).expect("the switch");
    let same = NSNumber::new_bool(true);
    assert!(std::ptr::eq(&raw const *flag, (&raw const *same).cast()));
}

/// The system reads our copy in place, so there is no other to wipe, for a short secret too.
#[test]
fn the_data_wipes_its_copy() {
    const SHORT: &str = "a secret";
    const LONG: &str =
        "a longer secret that fits in no pointer and in no inline buffer of any class";
    for marker in [SHORT, LONG] {
        let secret = secret(marker.as_bytes());
        let ((), freed) = watch(marker, || {
            autoreleasepool(|_| {
                let data = wiped_data(&secret);
                assert_eq!(data.to_vec().len(), marker.len());
            });
        });
        // The one that is seen is this test's own `to_vec`.
        assert_eq!(freed, 1, "{} bytes", marker.len());
    }
}

/// The keychain's client may let go on a thread of its own.
#[test]
fn the_data_can_go_on_another_thread() {
    let marker = "a secret that another thread lets go of";
    let secret = secret(marker.as_bytes());
    let data = wiped_data(&secret);
    // SAFETY: an `NSData` is immutable and its reference count is atomic; this one has no other
    // reference on this thread.
    let sent = unsafe { SentData::new(data) };
    let ended = std::thread::spawn(move || watch(marker, || drop(sent))).join();
    let ((), freed) = ended.expect("no panic");
    assert_eq!(freed, 0);
}

/// A reference on its way to another thread.
struct SentData(#[expect(dead_code, reason = "it is only dropped")] Retained<NSData>);

impl SentData {
    /// # Safety
    ///
    /// The caller keeps no other reference to `data` on its thread.
    unsafe fn new(data: Retained<NSData>) -> SentData {
        SentData(data)
    }
}

// SAFETY: `new`'s caller keeps no other reference, and an immutable `NSData` may be let go on any
// thread.
unsafe impl Send for SentData {}

/// A test program is signed ad hoc by the linker. The keychain takes nothing from it and names the
/// reason. **On a Mac a search says "not found" instead,** so a "none" of a search alone says
/// nothing: the published source gives every program of a Mac the read-only group of smart cards.
/// Should an add ever work, the deletes behind it take the item away.
#[test]
fn an_unsigned_program_gets_no_keychain() {
    let (service, secret) = (service(), secret(b"a test secret"));
    let (one, keychain) = (Query::one(&service, NAME), SystemKeychain);
    let new_item = Query::new_item(&service, NAME, &secret);
    let answers = [
        ("add", keychain.add(&new_item)),
        ("find", keychain.find(&one)),
        ("read", failed(keychain.read(&Query::data(&service, NAME)))),
        (
            "count",
            failed(keychain.count(&Query::references(&service))),
        ),
        ("update", keychain.update(&one, &Changes::to(&secret))),
        ("delete one", keychain.delete(&one)),
        ("delete every", keychain.delete(&Query::every(&service))),
    ];
    let is_a_mac = cfg!(any(target_os = "macos", target_abi = "macabi"));
    let search = if is_a_mac {
        Status::ITEM_NOT_FOUND
    } else {
        Status::MISSING_ENTITLEMENT
    };
    let expected = [
        ("add", Status::MISSING_ENTITLEMENT),
        ("find", search),
        ("read", search),
        ("count", search),
        ("update", Status::MISSING_ENTITLEMENT),
        ("delete one", Status::MISSING_ENTITLEMENT),
        ("delete every", Status::MISSING_ENTITLEMENT),
    ];
    assert_eq!(answers, expected);
}

fn failed<T>(answer: Result<T, Status>) -> Status {
    answer.err().unwrap_or(Status::SUCCESS)
}

/// So each call of the app's items says it, a get and a count among them.
#[test]
fn an_unsigned_program_hears_the_reason() {
    use framebind_plugin_secure_store::platform::ErrorCode;

    let (service, secret) = (service(), secret(b"a test secret"));
    let has_access = AtomicBool::new(false);
    let items = Items::new(&SystemKeychain, &service, &has_access);
    let answers = [
        items.put(NAME, &secret).err(),
        items.look(NAME).err(),
        items.get(NAME).err(),
        items.count().err(),
        items.check_access().err(),
        items.delete(NAME).err(),
        items.clear().err(),
    ];
    assert_eq!(answers, [Some(ErrorCode::NotSigned); 7]);
}

/// The whole half in an app with a bundle id and no provisioning profile. By hand: this test
/// program is put in an app bundle first, as the crate's README says.
#[test]
#[ignore = "needs this program in an app bundle that is signed ad hoc"]
fn an_unsigned_app_is_told_so() {
    use framebind_plugin_secure_store::platform::{
        CLEAR, DELETE, ErrorCode, GET, SECURITY, UNLOCK,
    };

    let half = crate::SecureStoreHalf::new();
    // Version 1; the switches where the method has them; the name `a`.
    let calls = [
        (SECURITY, vec![1, 0]),
        (GET, vec![1, 0, 1, 0, 0, 0, b'a']),
        (DELETE, vec![1, 1, 0, 0, 0, b'a']),
        (CLEAR, vec![1]),
        (UNLOCK, vec![1, 0]),
    ];
    for (method, request) in calls {
        let answered = ask(&half, method, request);
        assert_eq!(answered, Err(ErrorCode::NotSigned.into()), "{method}");
    }
}

/// A service of these tests alone, emptied before and after each.
struct SignedService(Service, AtomicBool);

impl SignedService {
    fn new(bundle_id: &str) -> SignedService {
        let service = Service::of_app(bundle_id).expect("the id has characters");
        let service = SignedService(service, AtomicBool::new(false));
        service.items().clear().expect("the keychain gives access");
        service
    }

    fn items(&self) -> Items<'_> {
        Items::new(&SystemKeychain, &self.0, &self.1)
    }
}

impl Drop for SignedService {
    fn drop(&mut self) {
        // A test that failed is not failed twice.
        let _ = self.items().clear();
        let _ = SystemKeychain.delete(&Query::note(&self.0));
    }
}

/// `dictionary` of `query` with one more text or flag, for what no query of the crate asks.
fn with_more(query: &Query<'_>, key: &NSString, value: &AnyObject) -> Retained<Dictionary> {
    let made = dictionary(query.pairs());
    let (keys, values) = made.to_vecs();
    let mut keys: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
    let mut values: Vec<&AnyObject> = values.iter().map(|value| &**value).collect();
    keys.push(key);
    values.push(value);
    NSDictionary::from_slices(&keys, &values)
}

/// The accessibility class of the item under `name`, as the keychain names it.
fn class_of(service: &Service, name: &str) -> String {
    let query = Query::one(service, name);
    let asked = with_more(
        &query,
        ns_string!("r_Attributes"),
        &NSNumber::new_bool(true),
    );
    let mut result = std::ptr::null_mut();
    // SAFETY: the dictionary lives through the call, and `result` is a place for one pointer.
    let status = unsafe { bindings::SecItemCopyMatching(&asked, &raw mut result) };
    assert_eq!(Status(status), Status::SUCCESS);
    // SAFETY: a success gives an object with one reference that is the caller's.
    let found = unsafe { Retained::from_raw(result) }.expect("the attributes");
    let found = found.downcast::<NSDictionary>().expect("a dictionary");
    let class = found.objectForKey(ns_string!("pdmn")).expect("a class");
    in_words(&class)
}

/// Every call against the real keychain. By hand: in a program that has access.
#[test]
#[ignore = "needs a program that the keychain gives access to"]
fn a_signed_program_keeps_secrets() {
    let signed = SignedService::new("dev.framebind.test.signed");
    let items = signed.items();
    assert_eq!(items.check_access(), Ok(()));
    assert_eq!(items.count(), Ok(0));
    assert_eq!(items.look(NAME), Ok(Kept::Nothing));
    assert!(items.get(NAME).expect("a get").is_none());
    for bytes in [&b"first"[..], b"another", &[7; 16_384]] {
        items.put(NAME, &secret(bytes)).expect("a put");
        let found = items.get(NAME).expect("a get").expect("it is there");
        assert!(found.expose() == bytes, "{} bytes", bytes.len());
        assert_eq!(items.look(NAME), Ok(Kept::Secret));
        assert_eq!(items.count(), Ok(1));
        assert_eq!(class_of(&signed.0, NAME), "aku");
    }
    items
        .put("dev.framebind.test.b", &secret(b"b"))
        .expect("a put");
    assert_eq!(items.count(), Ok(2));
    assert_eq!(items.delete(NAME), Ok(true));
    assert_eq!(items.delete(NAME), Ok(false));
    assert_eq!(items.count(), Ok(1));
    items.put(NAME, &secret(b"c")).expect("a put");
    assert_eq!(items.clear(), Ok(()));
    assert_eq!(items.count(), Ok(0));
    assert_eq!(items.clear(), Ok(()));
}

/// An item with another class, as an earlier version could have made it.
#[test]
#[ignore = "needs a program that the keychain gives access to"]
fn a_signed_programs_put_writes_the_class() {
    let signed = SignedService::new("dev.framebind.test.signed.class");
    let query = Query::one(&signed.0, NAME);
    let old = with_more(&query, ns_string!("pdmn"), ns_string!("ck"));
    // SAFETY: the dictionary lives through the call, and a null result asks for none.
    let added = unsafe { bindings::SecItemAdd(&old, std::ptr::null_mut()) };
    assert_eq!(Status(added), Status::SUCCESS);
    assert_eq!(class_of(&signed.0, NAME), "ck");
    signed.items().put(NAME, &secret(b"new")).expect("a put");
    assert_eq!(class_of(&signed.0, NAME), "aku");
}

/// The first-run rule's note, which no call of the app's sees.
#[test]
#[ignore = "needs a program that the keychain gives access to"]
fn a_signed_programs_note_is_no_item() {
    let signed = SignedService::new("dev.framebind.test.signed.note");
    let items = signed.items();
    assert_eq!(items.find_note(), Status::ITEM_NOT_FOUND);
    assert_eq!(items.leave_note(), Ok(()));
    assert_eq!(items.leave_note(), Ok(()), "one that is there is as good");
    assert_eq!(items.count(), Ok(0));
    assert_eq!(items.clear(), Ok(()));
    assert_eq!(items.find_note(), Status::SUCCESS);
}

/// Why no delete has a limit: an iPhone's keychain refuses it, "all" too.
#[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
#[test]
#[ignore = "needs a program that the keychain gives access to"]
fn a_signed_programs_delete_takes_no_limit() {
    let signed = SignedService::new("dev.framebind.test.signed.limit");
    signed.items().put(NAME, &secret(b"kept")).expect("a put");
    let limited = Query::every(&signed.0);
    let limited = with_more(&limited, ns_string!("m_Limit"), ns_string!("m_LimitAll"));
    // SAFETY: the dictionary lives through the call.
    let deleted = unsafe { bindings::SecItemDelete(&limited) };
    assert_ne!(Status(deleted), Status::SUCCESS);
    assert_eq!(signed.items().count(), Ok(1));
}

/// The first-run rule over the real keychain and a real folder: an install, a restart, and the
/// install after the folder went.
#[test]
#[ignore = "needs a program that the keychain gives access to"]
fn a_signed_programs_new_install_starts_empty() {
    use crate::bundle::BundleFacts;
    use crate::first_run::folder::MarkerFolder;
    use crate::first_run::{FirstRun, Progress};
    use crate::keeper::{KeychainKeeper, Machine};
    use framebind_plugin_secure_store::platform::{SecretKeeper, Strength};
    use std::sync::{Arc, Mutex, OnceLock};

    const ID: &str = "dev.framebind.test.signed.install";
    let _signed = SignedService::new(ID);
    let folder = format!("framebind-signed-install-{}", std::process::id());
    let folder = std::env::temp_dir().join(folder);
    let process = || {
        let has_access: &'static AtomicBool = Box::leak(Box::default());
        let path = folder.clone();
        let progress: &'static Mutex<Progress> = Box::leak(Box::default());
        KeychainKeeper {
            keychain: Arc::new(SystemKeychain),
            machine: Machine::Device,
            read_bundle: Box::new(|| BundleFacts {
                identifier: Some(ID.to_owned()),
                path: String::new(),
                declares_an_extension: false,
            }),
            service: OnceLock::new(),
            has_access,
            first_run: FirstRun::unless_on_a_mac(
                false,
                Arc::new(MarkerFolder::new(move || Some(path.clone()))),
                progress,
            ),
        }
    };
    let put = process().put(NAME, &secret(b"mine"), Strength::any_strength());
    assert_eq!(put, Ok(()));
    assert_eq!(process().count(), Ok(1), "a restart keeps it");
    std::fs::remove_dir_all(&folder).expect("the folder goes");
    assert_eq!(process().count(), Ok(0), "a new install starts empty");
    std::fs::remove_dir_all(&folder).expect("the folder goes");
}
