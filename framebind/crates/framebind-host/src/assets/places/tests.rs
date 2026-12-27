//! The place of the assets folder, for programs at made-up paths and for this test program.

use std::process::Command;

use super::*;
use crate::files::tests::Scratch;
#[cfg(windows)]
use crate::files::tests::make_junction;

const ID: &str = "dev.framebind.example";

#[test]
fn a_program_in_bin_reads_share() {
    for (program, folder) in [
        ("/usr/bin/app", "/usr/share/dev.framebind.example/assets"),
        ("/app/bin/app", "/app/share/dev.framebind.example/assets"),
        ("/bin/app", "/share/dev.framebind.example/assets"),
    ] {
        let found = assets_folder(Path::new(program), ID, true);
        assert_eq!(found.as_deref(), Some(Path::new(folder)), "{program}");
    }
}

#[test]
fn a_program_elsewhere_reads_beside_itself() {
    for (program, folder) in [
        ("/opt/app/app", "/opt/app/assets"),
        ("/home/me/app/app", "/home/me/app/assets"),
        ("/usr/bin/app/app", "/usr/bin/app/assets"),
        ("/opt/sbin/app", "/opt/sbin/assets"),
        ("/app", "/assets"),
    ] {
        let found = assets_folder(Path::new(program), ID, true);
        assert_eq!(found.as_deref(), Some(Path::new(folder)), "{program}");
    }
    // Where `bin` means nothing (Windows), a program there reads beside itself too.
    let found = assets_folder(Path::new("/x/bin/app"), ID, false);
    assert_eq!(found.as_deref(), Some(Path::new("/x/bin/assets")));
}

#[test]
fn an_app_id_that_is_none_names_no_folder() {
    for id in [
        "",
        "app",
        "../../etc",
        "/etc",
        "a.b/../../../etc",
        "a..b",
        ".",
    ] {
        assert_eq!(
            assets_folder(Path::new("/usr/bin/app"), id, true),
            None,
            "{id}"
        );
    }
    assert_eq!(assets_folder(Path::new("/"), ID, true), None);
}

/// The variable that tells a second run what the first one found.
const FOUND: &str = "FRAMEBIND_TEST_FOUND";

/// Runs the test `name` of this module again with `again`, this test program started in some
/// other way, where it calls [`finds_the_same`].
fn run_again(mut again: Command, name: &str) {
    let found = program_assets(ID).expect("this program has a path");
    let name = format!("assets::places::tests::{name}");
    again.args(["--exact", &name]).env(FOUND, &found);
    let output = again.output().expect("the program starts");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
    assert!(said.contains("1 passed"), "the test ran again: {said}");
}

/// Whether this is a second run, which finds the same folder as the first.
fn finds_the_same() -> bool {
    let first = std::env::var_os(FOUND);
    if let Some(first) = &first {
        assert_eq!(program_assets(ID).as_deref(), Some(Path::new(first)));
    }
    first.is_some()
}

fn this_program() -> PathBuf {
    let program = std::env::current_exe().expect("a path");
    std::fs::canonicalize(program).expect("a real path")
}

/// The variables that name folders elsewhere, and another working folder, move nothing.
#[test]
fn no_variable_moves_the_folder() {
    if finds_the_same() {
        return;
    }
    let elsewhere = Scratch::new("elsewhere");
    let mut again = Command::new(this_program());
    again.current_dir(&elsewhere.0);
    for variable in [
        "APPDIR",
        "XDG_DATA_DIRS",
        "XDG_DATA_HOME",
        "SNAP",
        "PWD",
        "HOME",
    ] {
        again.env(variable, &elsewhere.0);
    }
    run_again(again, "no_variable_moves_the_folder");
}

/// Started through a link that lies elsewhere (on Windows a junction to its folder) and, on Unix
/// systems, with a false `argv[0]`, the program reads beside itself, not beside the link.
#[test]
fn a_link_to_the_program_moves_nothing() {
    if finds_the_same() {
        return;
    }
    let elsewhere = Scratch::new("program-link");
    let link = elsewhere.path("link");
    #[cfg(unix)]
    let again = {
        use std::os::unix::process::CommandExt;
        std::os::unix::fs::symlink(this_program(), &link).expect("a link");
        let mut again = Command::new(&link);
        again.arg0(elsewhere.path("app"));
        again
    };
    #[cfg(windows)]
    let again = {
        // `mklink` takes no `\\?\` path, which `this_program` answers.
        let program = std::env::current_exe().expect("a path");
        make_junction(&link, program.parent().expect("a folder"));
        Command::new(link.join(program.file_name().expect("a name")))
    };
    run_again(again, "a_link_to_the_program_moves_nothing");
}

#[test]
fn the_running_program_reads_beside_itself() {
    let beside = this_program().with_file_name("assets");
    assert_eq!(program_assets(ID), Some(beside));
}
