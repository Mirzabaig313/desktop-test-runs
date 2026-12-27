//! The iPhone's way to a settings file, on the Mac.

use std::io::Read;
use std::os::unix::fs::symlink;
use std::process::Command;

use super::*;
use crate::test_support::TemporaryFolder;

fn read(path: &Path) -> Result<Vec<u8>, SettingsError> {
    let mut bytes = Vec::new();
    let file = open_to_read(path)?.expect("it is there");
    file.take(100)
        .read_to_end(&mut bytes)
        .map_err(as_read_error)?;
    Ok(bytes)
}

#[test]
fn a_folder_is_opened_and_not_asked() {
    let folder = TemporaryFolder::new();
    let (file, link) = (folder.join("file"), folder.join("link"));
    std::fs::write(&file, b"x").expect("written");
    symlink(folder.join("."), &link).expect("a link");
    assert_eq!(check_folder_at(&folder.join(".")), Ok(()));
    assert_eq!(check_folder_at(&folder.join("none")), Ok(()));
    assert_eq!(check_folder_at(&file), Err(SettingsError::FolderRefused));
    assert_eq!(check_folder_at(&link), Err(SettingsError::FolderRefused));
    assert!(prepare_folder(&folder.join(".")).is_ok());
    let missing = prepare_folder(&folder.join("none")).expect_err("none is made");
    assert_eq!(missing.kind(), ErrorKind::NotFound);
    assert!(prepare_folder(&link).is_err());
}

#[test]
fn only_a_file_is_read() {
    let folder = TemporaryFolder::new();
    let (file, link) = (folder.join("file"), folder.join("link"));
    std::fs::write(&file, b"on").expect("written");
    symlink(&file, &link).expect("a link");
    assert_eq!(read(&file).as_deref(), Ok(&b"on"[..]));
    assert!(matches!(open_to_read(&folder.join("none")), Ok(None)));
    assert_eq!(read(&link), Err(SettingsError::Corrupt));
    assert_eq!(read(&folder.join(".")), Err(SettingsError::Corrupt));

    // It must not wait for a writer.
    let pipe = folder.join("pipe");
    let made = Command::new("mkfifo").arg(&pipe).status().expect("run");
    assert!(made.success());
    assert_eq!(read(&pipe).as_deref(), Ok(&b""[..]));
}
