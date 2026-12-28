use std::fs;

use super::*;

const NOT_ON_DISK: &str = "A change could not be written to this device.";

#[test]
fn a_note_is_written_found_changed_and_deleted() {
    let folder = Folder::new("whole-way");
    let mut screen = Screen::open(Some(&folder), &phone_store());
    write_note(&mut screen, "Shopping", "Milk");
    go_back(&mut screen);
    write_note(&mut screen, "Garden", "Water the beans");
    go_back(&mut screen);
    screen.wait_for_file(&folder, "Water the beans");

    screen.type_into("Search", "BEANS");
    assert!(screen.shows("Garden") && !screen.shows("Shopping"));
    screen.type_into("Search", "x");
    assert!(screen.shows("Nothing found"));
    screen.press("Clear search");

    screen.open_note("Shopping");
    screen.type_into("Text", " and bread");
    screen.wait_for_file(&folder, "Milk and bread");

    screen.press("Delete note");
    screen.press("Delete");
    screen.wait_until("the note is gone", |app| {
        app.nodes(&Finder::label("Shopping")).is_empty()
    });
    assert!(screen.shows("Garden"));
    assert!(folder.files_with("Milk").is_empty());
    assert_eq!(folder.files_with("Water the beans").len(), 1);
    screen.app.assert_at_rest();
}

#[test]
fn a_restart_finds_the_notes_again() {
    let folder = Folder::new("restart");
    let store = phone_store();
    drop(note_with_password(&folder, &store));

    let mut screen = Screen::open(Some(&folder), &store);
    screen.open_note("Router, has a password");
    let text = screen.app.value_of(&Finder::label("Text"));
    assert_eq!(text.as_deref(), Some("In the hall"));
    screen.press("Read");
    screen.wait_for("Stored password");
}

/// Typed less than the editor's pause ago, so nothing is written yet when the window closes.
#[test]
fn closing_the_window_saves_what_was_typed_last() {
    let folder = Folder::new("closed");
    let mut screen = Screen::open(Some(&folder), &phone_store());
    write_note(&mut screen, "Last words", "Buy a lamp");
    assert!(folder.files_with("Buy a lamp").is_empty());
    screen.app.close_window();
    assert_eq!(folder.files_with("Buy a lamp").len(), 1);
}

#[test]
fn a_blank_note_is_not_kept() {
    let folder = Folder::new("blank");
    let mut screen = Screen::open(Some(&folder), &phone_store());
    screen.press("New note");
    go_back(&mut screen);
    screen.wait_for("No notes yet");
    assert_eq!(folder.texts(), "");
}

#[test]
fn a_second_copy_of_the_app_changes_nothing() {
    let folder = Folder::new("second-copy");
    let store = phone_store();
    let mut first = note_with_password(&folder, &store);
    let mut second = Screen::open_beside(&first, &folder, &store);
    assert!(second.shows("Notes is already open"));
    assert!(!second.shows("New note") && !second.shows("Settings"));

    second.press("Try again");
    assert!(second.shows("Notes is already open"));
    first.type_into("Text", " cupboard");
    first.wait_for_file(&folder, "In the hall cupboard");
    drop(first);
    second.press("Try again");
    second.wait_for("Router, has a password");
}

#[test]
fn a_damaged_file_is_reported_and_left_alone() {
    let folder = Folder::new("damaged");
    let damaged = "framebind-note 1\ndamaged";
    let file = folder.notes().join("00000000000000ab.note");
    fs::create_dir_all(folder.notes()).expect("a folder is made");
    fs::write(&file, damaged).expect("a file is written");
    let mut screen = Screen::open(Some(&folder), &phone_store());
    assert!(screen.shows("1 note could not be read. Its file was left as it is."));

    write_note(&mut screen, "New", "Text");
    screen.wait_for_file(&folder, "Text");
    assert_eq!(fs::read_to_string(file).ok().as_deref(), Some(damaged));
}

#[test]
fn a_change_that_cannot_be_written_is_reported_and_tried_again() {
    let folder = Folder::new("unwritable");
    let mut screen = Screen::open(Some(&folder), &phone_store());
    fs::remove_dir(folder.notes()).expect("the notes' folder goes");
    write_note(&mut screen, "Shopping", "Milk");
    screen.app.advance_ms(1_000);
    screen.wait_for(NOT_ON_DISK);

    fs::create_dir(folder.notes()).expect("the notes' folder comes back");
    screen.press("Try again");
    screen.wait_until("the warning goes", |app| !is_enabled(app, "Try again"));
    assert!(folder.texts().contains("Milk"));
}

#[test]
fn a_failed_delete_is_tried_again_as_a_delete() {
    let folder = Folder::new("delete-again");
    let mut screen = Screen::open(Some(&folder), &phone_store());
    write_note(&mut screen, "Shopping", "Milk");
    screen.wait_for_file(&folder, "Milk");
    // A folder in the file's place cannot be deleted as a file.
    let file = folder.files_with("Milk").remove(0);
    fs::remove_file(&file).expect("the file goes");
    fs::create_dir(&file).expect("a folder is made");
    screen.press("Delete note");
    screen.press("Delete");
    screen.wait_for(NOT_ON_DISK);
    assert!(screen.shows("Shopping"));

    fs::remove_dir(&file).expect("the folder goes");
    screen.press("Try again");
    screen.wait_for("No notes yet");
    assert!(!file.exists());
}

#[test]
fn without_a_folder_the_app_says_that_nothing_is_kept() {
    let mut screen = Screen::open(None, &phone_store());
    let warning =
        "This system gives the app no folder. What you write is gone when the app closes.";
    assert!(screen.shows(warning));
    write_note(&mut screen, "Shopping", "Milk");
    assert!(screen.shows(NOT_HERE) && !screen.shows("Save password"));
    go_back(&mut screen);
    assert!(screen.shows("Shopping"));
    screen.press("Settings");
    assert!(screen.shows("Nothing is saved: your notes are gone when the app closes."));
}

#[test]
fn the_choices_are_kept_for_the_next_start() {
    let folder = Folder::new("choices");
    let mut screen = Screen::open(Some(&folder), &phone_store());
    screen.press("Settings");
    for choice in ["Dark", "Glass"] {
        let segment = Finder::label(choice).and_role(Role::RadioButton);
        screen.app.accessibility_click(&segment);
        screen.app.settle();
    }
    drop(screen);
    let file = folder.path().join("app.settings");
    let is_kept = || fs::read(&file).is_ok_and(|bytes| bytes.windows(5).any(|w| w == b"glass"));
    for _ in 0..100 {
        if is_kept() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(is_kept(), "the settings are saved");
}
