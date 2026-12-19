use std::path::PathBuf;

use super::system32::system_library;

/// A copy of a Windows library, under a name the system folder lacks, placed beside the test
/// program: Windows' default search starts in the program's own folder, so only a search of the
/// system folder alone leaves it out.
#[test]
fn a_library_beside_the_program_never_loads() {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| panic!("no SystemRoot"));
    let system = PathBuf::from(windows).join("System32");
    let program = std::env::current_exe().unwrap_or_else(|error| panic!("no program: {error}"));
    let folder = program
        .parent()
        .unwrap_or_else(|| panic!("the program has no folder"));
    let name = format!("framebind-planted-{}.dll", std::process::id());
    let planted = folder.join(&name);
    std::fs::copy(system.join("version.dll"), &planted)
        .unwrap_or_else(|error| panic!("no copy beside the program: {error}"));

    // SAFETY: the file is a copy of Windows' own `version.dll`, wherever it is found.
    let loaded = unsafe { system_library(&name) };
    // A copy that loaded stays locked, and is left behind for the run's clean-up.
    let removed = std::fs::remove_file(&planted);
    assert!(loaded.is_none(), "the copy beside the program loaded");
    assert!(removed.is_ok(), "{removed:?}");

    // SAFETY: Windows' own library, from the system folder.
    let system_copy = unsafe { system_library("version.dll") };
    assert!(
        system_copy.is_some(),
        "the system folder's own library did not load"
    );
}
