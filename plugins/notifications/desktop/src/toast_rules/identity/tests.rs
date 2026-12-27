use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;

const APP_KEY: &str = r"Software\Classes\AppUserModelId\com.example.notes";
const CLASS: u128 = 0x0123_4567_89AB_CDEF_0123_4567_89AB_CDEF;
const CLASS_TEXT: &str = "{01234567-89AB-CDEF-0123-456789ABCDEF}";
const CLASS_KEY: &str = r"Software\Classes\CLSID\{01234567-89AB-CDEF-0123-456789ABCDEF}";
const SERVER_KEY: &str =
    r"Software\Classes\CLSID\{01234567-89AB-CDEF-0123-456789ABCDEF}\LocalServer32";

/// The user's registry in a test: what it holds, and which changes it refuses, counted from 0. It
/// finds a key and a value in any case, and keeps the case they were made in, as Windows does.
#[derive(Default)]
pub(crate) struct FakeRegistry {
    values: Mutex<BTreeMap<Name, Entry>>,
    pub(crate) writes: AtomicU32,
    /// Every change from this one on.
    pub(crate) refuses_after: Mutex<Option<u32>>,
    /// This change alone.
    refuses_once: Mutex<Option<u32>>,
}

impl FakeRegistry {
    /// Every value as `key`, `name` and `text`.
    pub(crate) fn all(&self) -> Vec<Entry> {
        let values = self.values.lock().expect("no test panics here");
        values.values().cloned().collect()
    }

    fn with(entries: &[(&str, Option<&str>, &str)]) -> FakeRegistry {
        let registry = FakeRegistry::default();
        for (key, name, text) in entries {
            registry.write(key, *name, text).expect("a write");
        }
        registry.writes.store(0, Ordering::Relaxed);
        registry
    }

    fn change(&self) -> Result<(), NoRegistry> {
        let writes = self.writes.fetch_add(1, Ordering::Relaxed);
        if *self.refuses_once.lock().expect("no test panics here") == Some(writes) {
            return Err(NoRegistry);
        }
        match *self.refuses_after.lock().expect("no test panics here") {
            Some(limit) if writes >= limit => Err(NoRegistry),
            _ => Ok(()),
        }
    }
}

impl UserRegistry for FakeRegistry {
    fn read(&self, key: &str, value: Option<&str>) -> Option<String> {
        let values = self.values.lock().expect("no test panics here");
        let (_, _, text) = values.get(&name(key, value))?;
        Some(text.clone())
    }

    fn write(&self, key: &str, value: Option<&str>, text: &str) -> Result<(), NoRegistry> {
        self.change()?;
        let mut values = self.values.lock().expect("no test panics here");
        let entry = values
            .entry(name(key, value))
            .or_insert_with(|| entry(key, value, ""));
        text.clone_into(&mut entry.2);
        Ok(())
    }

    fn remove_key(&self, key: &str) -> Result<(), NoRegistry> {
        self.change()?;
        let (key, _) = name(key, None);
        let below = format!(r"{key}\");
        let mut values = self.values.lock().expect("no test panics here");
        values.retain(|(own, _), _| *own != key && !own.starts_with(&below));
        Ok(())
    }
}

/// What a value is found by.
type Name = (String, Option<String>);

fn name(key: &str, value: Option<&str>) -> Name {
    (key.to_lowercase(), value.map(str::to_lowercase))
}

fn app() -> AppId {
    AppId::checked("com.example.notes").expect("an app id")
}

fn program(title: Option<&str>, path: &str) -> Program {
    Program {
        title: title.map(str::to_owned),
        path: path.to_owned(),
    }
}

fn notes() -> Program {
    program(Some("Notes"), r"C:\Programs\notes.exe")
}

fn new_class() -> Option<ClassId> {
    ClassId::new(CLASS)
}

fn no_class() -> Option<ClassId> {
    panic!("the app has a class")
}

type Entry = (String, Option<String>, String);

fn entry(key: &str, name: Option<&str>, text: &str) -> Entry {
    (key.to_owned(), name.map(str::to_owned), text.to_owned())
}

/// What the two keys hold for an app with this name and command.
fn both_keys(name: &str, command: &str) -> Vec<Entry> {
    vec![
        entry(APP_KEY, Some("CustomActivator"), CLASS_TEXT),
        entry(APP_KEY, Some("DisplayName"), name),
        entry(CLASS_KEY, None, "com.example.notes"),
        entry(SERVER_KEY, None, command),
    ]
}

#[test]
fn a_first_registration_writes_both_keys() {
    let registry = FakeRegistry::default();
    let program = program(Some("Notes"), r"C:\Program Files\My notes\notes.exe");
    register(&registry, &app(), &program, new_class).expect("registered");
    let command = "\"C:\\Program Files\\My notes\\notes.exe\"";
    assert_eq!(registry.all(), both_keys("Notes", command));
}

#[test]
fn a_second_registration_writes_nothing() {
    let registry = FakeRegistry::default();
    register(&registry, &app(), &notes(), new_class).expect("registered");
    registry.writes.store(0, Ordering::Relaxed);
    register(&registry, &app(), &notes(), no_class).expect("registered");
    assert_eq!(registry.writes.load(Ordering::Relaxed), 0);
}

#[test]
fn a_moved_program_changes_its_command_alone() {
    let registry = FakeRegistry::default();
    register(&registry, &app(), &notes(), new_class).expect("registered");
    registry.writes.store(0, Ordering::Relaxed);
    let moved = program(Some("Notes"), r"D:\notes.exe");
    register(&registry, &app(), &moved, no_class).expect("registered");
    assert_eq!(registry.writes.load(Ordering::Relaxed), 1);
    assert_eq!(registry.all(), both_keys("Notes", "\"D:\\notes.exe\""));
}

#[test]
fn a_path_that_quotes_do_not_hold_is_refused() {
    for path in ["", "C:\\a\" -b \".exe", "C:\\a\n.exe", "C:\\a\0.exe"] {
        let registry = FakeRegistry::default();
        let result = register(&registry, &app(), &program(None, path), new_class);
        assert_eq!(result, Err(NoRegistry), "{path:?}");
        assert_eq!(registry.all(), [], "{path:?}");
    }
}

#[test]
fn the_name_is_the_windows_title() {
    let long = "n".repeat(257);
    for (title, known, name) in [
        (Some("Notes"), Some("Old"), "Notes"),
        // With no window yet, or one with no name.
        (None, Some("Old"), "Old"),
        (Some("  "), Some("Old"), "Old"),
        (Some("a\nb"), Some("Old"), "Old"),
        (Some(long.as_str()), None, "my.notes"),
        (None, None, "my.notes"),
        (None, Some(""), "my.notes"),
    ] {
        let known = known.map(|known| (APP_KEY, Some("DisplayName"), known));
        let registry = FakeRegistry::with(known.as_slice());
        let program = program(title, r"C:\Programs\my.notes.exe");
        register(&registry, &app(), &program, new_class).expect("registered");
        let read = registry.read(APP_KEY, Some("DisplayName"));
        assert_eq!(read.as_deref(), Some(name), "{title:?} {known:?}");
    }
}

#[test]
fn a_class_id_that_is_no_guid_is_replaced() {
    for bad in [
        "",
        "{}",
        "01234567-89AB-CDEF-0123-456789ABCDEF",
        "{01234567-89AB-CDEF-0123-456789ABCDE}",
        "{01234567-89AB-CDEF-0123-456789ABCDEF0}",
        "{01234567-89AB-CDEF-0123-456789ABCDEG}",
        "{+1234567-89AB-CDEF-0123-456789ABCDEF}",
        "{0123456789AB-CDEF-0123-456789ABCDEF-}",
        "{00000000-0000-0000-0000-000000000000}",
        "{01234567-89AB-CDEF-0123-456789ABCDEF}\\LocalServer32",
        "{01234567-89AB-CDEF-0123-456789ABCDEF} ",
        r"..\..\Microsoft",
    ] {
        // The app's mark is where a loose reader would look for it.
        let bad_key = format!(r"Software\Classes\CLSID\{bad}");
        let registry = FakeRegistry::with(&[
            (APP_KEY, Some("CustomActivator"), bad),
            (&bad_key, None, "com.example.notes"),
            (CLASS_KEY, None, "com.example.notes"),
        ]);
        register(&registry, &app(), &notes(), || ClassId::new(1)).expect("registered");
        let read = registry.read(APP_KEY, Some("CustomActivator"));
        let new_class = "{00000000-0000-0000-0000-000000000001}";
        assert_eq!(read.as_deref(), Some(new_class), "{bad:?}");
    }
}

#[test]
fn a_class_id_in_small_letters_is_kept() {
    let small = CLASS_TEXT.to_lowercase();
    let registry = FakeRegistry::with(&[
        (APP_KEY, Some("CustomActivator"), &small),
        (CLASS_KEY, None, "com.example.notes"),
    ]);
    register(&registry, &app(), &notes(), no_class).expect("registered");
    let read = registry.read(APP_KEY, Some("CustomActivator"));
    assert_eq!(read, Some(small));
}

const THEIR_KEY: &str = r"Software\Classes\CLSID\{11111111-2222-3333-4444-555555555555}";
const THEIR_CLASS: &str = "{11111111-2222-3333-4444-555555555555}";

/// The app's key names a class of another program's.
fn with_their_class() -> FakeRegistry {
    FakeRegistry::with(&[
        (APP_KEY, Some("CustomActivator"), THEIR_CLASS),
        (THEIR_KEY, None, "Their program"),
    ])
}

#[test]
fn a_class_of_another_program_is_left_alone() {
    let registry = with_their_class();
    register(&registry, &app(), &notes(), new_class).expect("registered");
    let mut wanted = both_keys("Notes", "\"C:\\Programs\\notes.exe\"");
    wanted.push(entry(THEIR_KEY, None, "Their program"));
    assert_eq!(registry.all(), wanted);

    let registry = with_their_class();
    forget(&registry, &app()).expect("forgotten");
    assert_eq!(registry.all(), [entry(THEIR_KEY, None, "Their program")]);
}

#[test]
fn forgetting_leaves_no_key() {
    let registry = FakeRegistry::with(&[(r"Software\Classes\AppUserModelId\other", None, "x")]);
    let before = registry.all();
    register(&registry, &app(), &notes(), new_class).expect("registered");
    forget(&registry, &app()).expect("forgotten");
    assert_eq!(registry.all(), before);
    forget(&registry, &app()).expect("nothing is there");
}

/// Whichever write or removal the registry refuses, the next try is whole.
#[test]
fn a_refusal_leaves_what_a_later_try_finds() {
    for limit in 0..4 {
        let registry = FakeRegistry::default();
        *registry.refuses_after.lock().expect("free") = Some(limit);
        let result = register(&registry, &app(), &notes(), new_class);
        assert_eq!(result, Err(NoRegistry), "write {limit}");
        *registry.refuses_after.lock().expect("free") = None;
        register(&registry, &app(), &notes(), new_class).expect("registered");
        forget(&registry, &app()).expect("forgotten");
        assert_eq!(registry.all(), [], "write {limit}");
    }
    for limit in 0..2 {
        let registry = FakeRegistry::default();
        register(&registry, &app(), &notes(), new_class).expect("registered");
        registry.writes.store(0, Ordering::Relaxed);
        *registry.refuses_once.lock().expect("free") = Some(limit);
        assert_eq!(
            forget(&registry, &app()),
            Err(NoRegistry),
            "removal {limit}"
        );
        *registry.refuses_once.lock().expect("free") = None;
        forget(&registry, &app()).expect("forgotten");
        assert_eq!(registry.all(), [], "removal {limit}");
    }
}

#[test]
fn no_new_class_id_registers_nothing() {
    let registry = FakeRegistry::default();
    let result = register(&registry, &app(), &notes(), || None);
    assert_eq!(result, Err(NoRegistry));
    assert_eq!(registry.all(), []);
}

#[test]
fn an_app_id_names_one_key() {
    assert_eq!(app().key(), APP_KEY);
    let longest = "a".repeat(MAX_APP_ID_CHARS);
    assert_eq!(MAX_APP_ID_CHARS, 128);
    for id in ["a", "A-b_c.9", &longest] {
        assert!(AppId::checked(id).is_some(), "{id}");
    }
    let too_long = "a".repeat(MAX_APP_ID_CHARS + 1);
    for id in ["", "a b", r"a\b", "a/b", "a\0", "é", "a\n", &too_long] {
        assert!(AppId::checked(id).is_none(), "{id:?}");
    }
}

#[test]
fn a_class_id_has_the_registrys_form() {
    let class = ClassId::new(CLASS).expect("a class id");
    assert_eq!(class.to_string(), CLASS_TEXT);
    let small = ClassId::new(1).expect("a class id");
    assert_eq!(small.to_string(), "{00000000-0000-0000-0000-000000000001}");
    assert_eq!(ClassId::read(CLASS_TEXT), Some(class));
    assert_eq!(ClassId::new(0), None);
}

/// The registry finds the app's key in any case, so the class must be found by it too.
#[test]
fn an_app_id_in_another_case_is_the_same_app() {
    let registry = FakeRegistry::default();
    let other = AppId::checked("Com.Example.NOTES").expect("an app id");
    register(&registry, &app(), &notes(), new_class).expect("registered");
    register(&registry, &other, &notes(), no_class).expect("registered");
    let mark = registry.read(CLASS_KEY, None);
    assert_eq!(mark.as_deref(), Some("Com.Example.NOTES"));
    assert_eq!(registry.all().len(), 4, "one class");
    forget(&registry, &app()).expect("forgotten");
    assert_eq!(registry.all(), []);
}
