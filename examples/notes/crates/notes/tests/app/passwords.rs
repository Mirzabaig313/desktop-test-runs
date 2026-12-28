use std::fs;

use framebind_core::PlatformRequest;
use framebind_plugin_secure_store::platform::ErrorCode;

use super::*;

const ANY_PROGRAM: &str =
    "In the system's secure storage. Other programs that you run can read and change it there.";
const TOO_WEAK: &str = "The password was not saved. On this system other programs that you run \
                        could read and change it.";

#[test]
fn a_password_is_only_in_the_secure_store() {
    let folder = Folder::new("only-in-store");
    let store = phone_store();
    let mut screen = note_with_password(&folder, &store);
    assert_eq!(store.secrets(), [PASSWORD.as_bytes()]);
    assert!(!screen.tells(PASSWORD));
    assert!(folder.texts().contains("password app-only"));
    assert!(!folder.texts().contains(PASSWORD));

    screen.press("Read");
    screen.wait_for("Stored password");
    assert!(!screen.tells(PASSWORD), "masked until the eye is pressed");
    screen.press("Show password");
    assert!(screen.tells(PASSWORD));

    go_back(&mut screen);
    assert!(!screen.tells(PASSWORD));
    screen.type_into("Search", PASSWORD);
    assert!(screen.shows("Nothing found"));
}

#[test]
fn a_shown_password_goes_with_the_app_to_the_background() {
    let folder = Folder::new("background");
    let store = phone_store();
    let mut screen = note_with_password(&folder, &store);
    screen.press("Read");
    screen.wait_for("Stored password");
    screen.app.app_mut().set_foreground(false);
    screen.app.app_mut().set_foreground(true);
    screen.app.settle();
    assert!(!screen.shows("Stored password"));

    // One that arrives while the app is in the background is not shown either.
    let held = store.hold();
    screen.press("Read");
    screen.app.app_mut().set_foreground(false);
    drop(held);
    screen.wait_until("the read has ended", |app| {
        app.deliver_plugins();
        is_enabled(app, "Read")
    });
    screen.app.app_mut().set_foreground(true);
    screen.app.settle();
    assert!(!screen.shows("Stored password"));
}

#[test]
fn a_copy_is_marked_sensitive() {
    let folder = Folder::new("copy");
    let mut screen = note_with_password(&folder, &phone_store());
    screen.press("Copy");
    screen.wait_for(
        "Copied. The app clears it after about a minute. A keyboard's own history can keep it.",
    );
    let is_the_copy = |request: &PlatformRequest| matches!(request, PlatformRequest::Copy { text, sensitive: true, .. } if text == PASSWORD);
    let requests = screen.app.app_mut().take_requests();
    assert!(requests.iter().any(is_the_copy));
    assert!(!screen.tells(PASSWORD));
}

#[test]
fn a_weak_store_is_used_only_when_the_user_says_so() {
    let folder = Folder::new("weak");
    let store = FakeStore::new(Readers::AnyProgramOfTheUser);
    let mut screen = Screen::open(Some(&folder), &store);
    write_note(&mut screen, "Router", "In the hall");
    screen.type_into("Password", PASSWORD);
    screen.press("Save password");
    screen.wait_for(TOO_WEAK);
    assert!(store.secrets().is_empty());

    screen.press("Save anyway");
    screen.wait_for(ANY_PROGRAM);
    assert_eq!(store.secrets(), [PASSWORD.as_bytes()]);

    // The consent was for that password alone.
    screen.press("Remove");
    screen.wait_for("Save password");
    screen.type_into("Password", PASSWORD);
    screen.press("Save password");
    screen.wait_for(TOO_WEAK);
    assert!(store.secrets().is_empty());
}

#[test]
fn a_refused_password_is_not_noted_down() {
    let folder = Folder::new("refused");
    let store = phone_store();
    let mut screen = Screen::open(Some(&folder), &store);
    write_note(&mut screen, "Router", "In the hall");
    screen.type_into("Password", PASSWORD);
    for (refusal, reason) in [
        (
            ErrorCode::NotSigned,
            "This copy of the app is not signed with a provisioning profile, and macOS gives such \
             an app no secure storage.",
        ),
        (ErrorCode::Full, "The secure storage is full."),
        (ErrorCode::Locked, "The secure storage is locked."),
    ] {
        store.refuse(Some(refusal));
        screen.press("Save password");
        screen.wait_for(&format!("The password was not saved. {reason}"));
        assert!(!screen.shows(ONLY_THE_APP));
        screen.wait_for_file(&folder, "password none");
    }
    // The last refusal offers to unlock, after which the same password can be saved.
    screen.press("Unlock");
    screen.wait_for("Try again.");
    screen.press("Save password");
    screen.wait_for(ONLY_THE_APP);
}

/// A process that ends between the two steps leaves a note that says it has a password, and never a
/// password that no note knows of.
#[test]
fn the_note_says_that_it_has_a_password_before_the_store_gets_it() {
    let folder = Folder::new("order");
    let store = phone_store();
    store.watch(&folder);
    let _screen = note_with_password(&folder, &store);
    let files = store.files_at_put();
    assert!(files.contains("password app-only"), "{files}");
}

#[test]
fn a_password_that_may_be_stored_is_not_forgotten() {
    let folder = Folder::new("doubt");
    let store = phone_store();
    store.fail_after_the_next_puts(Some(ErrorCode::Io));
    let mut screen = Screen::open(Some(&folder), &store);
    write_note(&mut screen, "Router", "In the hall");
    screen.type_into("Password", PASSWORD);
    screen.press("Save password");
    screen.wait_for(
        "The password may not have been saved. The secure storage could not read or write its \
         files. Read it to check, or save it again.",
    );
    assert!(folder.texts().contains("password app-only"));

    // A later save that certainly stored nothing does not take the mark away.
    store.refuse(Some(ErrorCode::Full));
    screen.press("Save password");
    screen.wait_for("The password was not saved. The secure storage is full.");
    screen.wait_for_file(&folder, "password app-only");

    store.refuse(None);
    store.fail_after_the_next_puts(None);
    screen.press("Read");
    screen.wait_for("Stored password");
    screen.press("Save password");
    screen.wait_until("what was typed goes", |app| {
        app.nodes(&button("Save password")).is_empty()
    });
}

/// What is saved can be read back: a pasted tab would be refused by the check of what the store
/// gives back.
#[test]
fn a_password_that_could_not_be_read_back_is_not_saved() {
    let folder = Folder::new("tab");
    let store = phone_store();
    let mut screen = Screen::open(Some(&folder), &store);
    write_note(&mut screen, "Router", "In the hall");
    screen.type_into("Password", "a");
    assert!(screen.app.app_mut().paste("\tb"));
    screen.press("Save password");
    screen.wait_for(
        "The password was not saved. It holds a tab or another character that cannot be seen.",
    );
    assert!(store.secrets().is_empty());
    assert!(screen.tells("•••"), "what was typed stays");
}

#[test]
fn a_password_cannot_be_changed_while_it_is_saved() {
    let folder = Folder::new("saving");
    let store = phone_store();
    let mut screen = Screen::open(Some(&folder), &store);
    write_note(&mut screen, "Router", "In the hall");
    screen.type_into("Password", PASSWORD);
    let held = store.hold();
    screen.press("Save password");
    assert!(!screen.app.app_mut().paste("more"));
    drop(held);
    screen.wait_for(ONLY_THE_APP);
    assert_eq!(store.secrets(), [PASSWORD.as_bytes()]);
}

#[test]
fn leaving_with_an_unsaved_password_asks_first() {
    let folder = Folder::new("leave");
    let mut screen = Screen::open(Some(&folder), &phone_store());
    screen.press("New note");
    screen.type_into("Password", PASSWORD);
    let question = "Leave without saving the password?";
    go_back(&mut screen);
    assert!(screen.shows(question));
    screen.press("Stay");
    assert!(screen.shows("Save password") && !screen.shows(question));

    screen.press("Back");
    assert!(screen.shows(question));
    screen.press("Leave");
    screen.wait_for("No notes yet");
}

#[test]
fn an_open_unlock_can_be_cancelled() {
    let folder = Folder::new("unlock");
    let store = phone_store();
    store.ask_the_user();
    store.refuse(Some(ErrorCode::Locked));
    let mut screen = Screen::open(Some(&folder), &store);
    write_note(&mut screen, "Router", "In the hall");
    screen.type_into("Password", PASSWORD);
    let locked = "The password was not saved. The secure storage is locked.";
    screen.press("Save password");
    screen.wait_for(locked);
    screen.press("Unlock");
    screen.press("Cancel");
    assert!(!screen.shows("Waiting for you to unlock it."));

    store.wait_for_no_window();
    screen.press("Save password");
    screen.wait_for(locked);
}

#[test]
fn an_open_unlock_does_not_keep_a_note_from_being_deleted() {
    let folder = Folder::new("unlock-delete");
    let store = phone_store();
    store.ask_the_user();
    store.refuse(Some(ErrorCode::Locked));
    let mut screen = Screen::open(Some(&folder), &store);
    write_note(&mut screen, "Router", "In the hall");
    screen.type_into("Password", PASSWORD);
    screen.press("Save password");
    screen.wait_for("The password was not saved. The secure storage is locked.");
    screen.press("Unlock");
    screen.press("Delete note");
    screen.press("Delete");
    screen.wait_for("No notes yet");
    // The unlock ends with the editor.
    store.wait_for_no_window();
}

#[test]
fn a_closing_window_does_not_wait_for_an_open_unlock() {
    let folder = Folder::new("unlock-close");
    let store = phone_store();
    store.ask_the_user();
    store.refuse(Some(ErrorCode::Locked));
    let mut screen = Screen::open(Some(&folder), &store);
    write_note(&mut screen, "Router", "In the hall");
    screen.type_into("Password", PASSWORD);
    screen.press("Save password");
    screen.wait_for("The password was not saved. The secure storage is locked.");
    screen.press("Unlock");
    screen.app.close_window();
    // Nothing runs the app after the close, so only the close can end the unlock.
    store.wait_for_no_window();
}

/// Such as a Linux session with no keyring. A mark would stay, since nothing could remove it.
#[test]
fn a_store_that_does_not_answer_leaves_no_mark() {
    let folder = Folder::new("no-store");
    let store = phone_store();
    let mut screen = Screen::open(Some(&folder), &store);
    write_note(&mut screen, "Router", "In the hall");
    screen.wait_for_file(&folder, "In the hall");
    store.refuse(Some(ErrorCode::Unavailable));
    screen.type_into("Password", "hunter2");
    screen.press("Save password");
    screen.wait_for(
        "The password was not saved. This system has no secure storage that answers now.",
    );
    assert!(folder.texts().contains("password none"));

    // What was typed is still there.
    store.refuse(None);
    screen.press("Save password");
    screen.wait_for(ONLY_THE_APP);
    assert_eq!(store.secrets(), [b"hunter2"]);
}

#[test]
fn a_lost_password_is_reported_and_nothing_changes() {
    let folder = Folder::new("lost");
    let store = phone_store();
    let mut screen = note_with_password(&folder, &store);
    store.lose_everything();
    screen.press("Read");
    screen.wait_for("The secure storage no longer has this password. Nothing was changed.");
    assert!(screen.shows(ONLY_THE_APP));
    assert!(folder.texts().contains("password app-only"));
}

#[test]
fn a_planted_value_is_not_shown() {
    let folder = Folder::new("planted");
    let store = phone_store();
    let mut screen = note_with_password(&folder, &store);
    store.replace_all(b"\xff\xfe");
    screen.press("Read");
    screen.wait_for(
        "What the secure storage gave back is not a password of this app, so it is not shown.",
    );
    assert!(!screen.shows("Stored password"));
}

#[test]
fn a_note_stays_while_its_password_cannot_be_deleted() {
    let folder = Folder::new("delete-refused");
    let store = phone_store();
    let mut screen = note_with_password(&folder, &store);
    store.refuse(Some(ErrorCode::Unavailable));
    screen.press("Delete note");
    screen.press("Delete");
    screen.wait_for("The note was not deleted");
    assert!(screen.tells("This system has no secure storage that answers now."));
    screen.press("Keep the note");
    assert_eq!(folder.files_with("In the hall").len(), 1);

    store.refuse(None);
    screen.press("Delete note");
    screen.press("Delete");
    screen.wait_for("No notes yet");
    assert!(store.secrets().is_empty());
    assert_eq!(folder.texts(), "");
}

#[test]
fn a_note_can_go_without_its_password_when_the_store_never_answers() {
    let folder = Folder::new("note-only");
    let store = phone_store();
    let mut screen = note_with_password(&folder, &store);
    store.refuse(Some(ErrorCode::Unavailable));
    screen.press("Delete note");
    screen.press("Delete");
    screen.wait_for("The note was not deleted");
    assert!(screen.tells("the password may stay in the secure storage"));
    screen.press("Delete the note only");
    screen.wait_for("No notes yet");
    assert_eq!(folder.texts(), "");
}

/// The notes that are there and cannot be read keep their passwords.
#[test]
fn with_unreadable_notes_no_password_is_touched() {
    let folder = Folder::new("unreadable");
    fs::write(folder.notes(), "not a folder").expect("a file is written");
    let store = phone_store();
    store.put_from_outside("note-1", b"of an older note");
    let mut screen = Screen::open(Some(&folder), &store);
    write_note(&mut screen, "New", "Text");
    assert!(screen.shows(NOT_HERE) && !screen.shows("Save password"));
    screen.press("Delete note");
    screen.press("Delete");
    screen.wait_for("No notes yet");
    assert_eq!(store.secrets(), [b"of an older note"]);
}
