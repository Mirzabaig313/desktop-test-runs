//! What the sources of the calls to Windows hold, word for word: no other system than Windows runs
//! them, and what they must not do does not show in an answer.

const DPAPI: &str = include_str!("../win32/dpapi.rs");
const FILES: &str = include_str!("../win32/files.rs");
const PUT: &str = include_str!("../blob_files/mod.rs");

/// The calls in `source`, without the comments.
fn code(source: &str) -> String {
    let lines = source.lines().map(str::trim);
    let code: Vec<&str> = lines.filter(|line| !line.starts_with("//")).collect();
    code.join("\n")
}

/// The arguments of the one call of `function`.
fn arguments(function: &str) -> String {
    let code = code(DPAPI);
    let calls: Vec<&str> = code.split(&format!("{function}(\n")).skip(1).collect();
    assert_eq!(calls.len(), 1, "one call of {function}");
    let (arguments, _) = calls[0].split_once("\n)").expect("the call ends");
    arguments.to_owned()
}

#[test]
fn no_call_shows_a_window_or_describes() {
    assert_eq!(
        arguments("CryptProtectData"),
        "&raw const plain,\nPCWSTR::null(),\nSome(&raw const entropy),\nNone,\nNone,\n\
         CRYPTPROTECT_UI_FORBIDDEN,\n&raw mut output,"
    );
    assert_eq!(
        arguments("CryptUnprotectData"),
        "&raw const sealed,\nNone,\nSome(&raw const entropy),\nNone,\nNone,\n\
         CRYPTPROTECT_UI_FORBIDDEN,\n&raw mut output,"
    );
}

#[test]
fn nothing_is_encrypted_for_the_machine() {
    assert!(!code(DPAPI).contains("LOCAL_MACHINE"));
}

#[test]
fn the_folder_is_never_from_a_variable() {
    assert!(
        code(DPAPI).contains("SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None)")
    );
    let half = include_str!("../half.rs");
    let sources = [
        DPAPI,
        half,
        PUT,
        FILES,
        include_str!("../blob_keeper/mod.rs"),
    ];
    for source in sources {
        assert!(!source.contains("env::"), "no variable is read");
    }
    assert!(half.contains("Box::new(crate::win32::dpapi::local_app_data)"));
}

/// Nothing on a running system shows whether a file is synced: only a power cut does.
#[test]
fn a_put_is_synced_before_its_rename() {
    let code = code(PUT);
    let between = |start: &str, end: &str| {
        let (_, rest) = code.split_once(start).expect(start);
        rest.split_once(end).expect(end).0.trim().to_owned()
    };
    assert_eq!(
        between("self.reach(Step::Written)?;", "self.reach(Step::Synced)?;"),
        "own.file().sync_all()?;"
    );
    assert!(between("self.reach(Step::Synced)?;", "Ok(())\n}").contains("own.rename(&path)"));
}

#[test]
fn a_puts_file_is_shared_with_nobody() {
    let code = code(FILES);
    let options = |function: &str| {
        let (_, rest) = code.split_once(function).expect(function);
        rest.split_once(".open(path)")
            .expect("it opens")
            .0
            .to_owned()
    };
    let made = options("fn create(");
    for option in [
        ".create_new(true)",
        ".access_mode(GENERIC_WRITE.0 | DELETE.0)",
        ".share_mode(0)",
        ".custom_flags(FILE_FLAG_WRITE_THROUGH.0)",
    ] {
        assert!(made.contains(option), "{option}");
    }
    assert!(options("fn open_to_delete(").contains(".share_mode(0)"));
    for by_name in ["fs::rename", "fs::remove_file", "MoveFile", "DeleteFile("] {
        assert!(!code.contains(by_name), "{by_name}");
    }
}
