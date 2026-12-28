//! The shell stubs of the integration tests, and how a test starts a program beside them.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{PoisonError, RwLock};

/// Linux runs no file that some process has open for writing, and a program that another test starts
/// while a stub is written has it open until its own start is over. So the two take turns.
static STUBS: RwLock<()> = RwLock::new(());

/// Writes `text` to `path` with its parents.
pub fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("the folder is created");
    fs::write(path, text).expect("the file is written");
}

/// Writes a shell stub that runs `body`, while no program starts.
pub fn stub(path: &Path, body: &str) {
    let _writing = STUBS.write().unwrap_or_else(PoisonError::into_inner);
    write(path, &format!("#!/bin/sh\n{body}\n"));
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("the stub runs");
}

/// Starts `command` while no stub is written. Every start of a test binary with stubs goes this way.
pub fn start(command: &mut Command) -> Child {
    let _starting = STUBS.read().unwrap_or_else(PoisonError::into_inner);
    command.spawn().expect("the program starts")
}

/// Runs `command` to its end, with nothing on its standard input.
pub fn output_of(command: &mut Command) -> Output {
    let streams = command.stdin(Stdio::null()).stdout(Stdio::piped());
    let child = start(streams.stderr(Stdio::piped()));
    child.wait_with_output().expect("the run ends")
}
