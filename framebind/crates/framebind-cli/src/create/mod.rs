//! `framebind create <folder> [--id <id>] [--name <label>] [--platforms <list>] [--offline]`:
//! writes a new app from the template into a folder that does not exist or is empty, then makes
//! its `Cargo.lock` with `cargo generate-lockfile` (the Gradle plugin runs cargo with
//! `--locked --offline`), unless `--offline` leaves the lock for the first `framebind build`.
//!
//! `--platforms` takes `android`, `ios` and `mac` joined by commas (all three by default), and
//! the app gets the files of those platforms only: the Android half (`android/`, the
//! `-android` crate and `framebind-app.properties`, the Android manifest the Gradle build reads)
//! and the Apple half (the `-apple` crate, `apple/FramebindHost`, the shell's copy, `apple/App`
//! with an `iOS` folder for `ios` and a `macOS` folder for `mac`, and `framebind-apple.properties`,
//! the Apple settings only this tool reads). The platforms are not stored: they follow from the
//! files. The one id given (or made) is the application id, and its bundle identifier is the same
//! with `-` for each `_`; the id passes the same checks whichever platforms the app has. The
//! files are text and bytes, so every host system writes the Apple half too; building it needs a
//! Mac.
//!
//! Exit 64 for a refused crate name, id, label or platforms list (before anything is written); 2 for a folder
//! that is not new or empty, cannot be read or cannot be made (nothing is written then), and for
//! a missing cargo; 1 for a file that cannot be written and for a failed
//! `cargo generate-lockfile`. Once the files are written they stay. Every line it prints is a
//! fixed sentence: no folder, id or label the developer gave.
//!
//! `create` never writes over anything: the folder is checked to be new or empty first, and each
//! file is written with `System::write_new`, which refuses any entry already at its path, a link
//! included, so no file is written through a link. The limit: the app's folder and the folders
//! inside it are made with `create_dir_all`, which follows a link already in the path. A link
//! the developer gave as the folder (one to an empty folder) takes the app into its target, and
//! a link that another program puts inside the new folder between the check and the writes can
//! take a subfolder elsewhere, though never over an existing file.

mod files;
mod icon;
mod names;
mod render;

#[cfg(test)]
mod tests;

/// The template's filling, which the tests of `add` use to start from the files `create` writes.
#[cfg(test)]
pub(crate) use render::fill;

use std::io;
use std::path::{Path, PathBuf};

use crate::arguments::CreateOptions;
use crate::exit::Failure;
use crate::output;
use crate::system::{System, announce};
use crate::tools::{cargo, rust_probe};
use names::{
    apple_id, check_bundle_id, check_id, check_label, crate_name, default_id, is_example_id,
};
pub(crate) use render::Values;
use render::{Rendered, render};

use crate::project::platforms::Platforms;

/// Printed when the id is under `com.example`.
const STORE_WARNING: &str = "The application id is under com.example, which app \
    stores refuse: give the app an id of your own before you publish it (README.md says where).";

/// Printed once the app's files are written.
const WRITTEN: &str = "Wrote the new app's files.\n";

/// Printed with `--offline`, in place of making the lock.
const LOCK_LEFT: &str = "Cargo.lock is left for the first framebind build (--offline).\n";

/// Printed once `cargo generate-lockfile` has made the lock.
const LOCK_MADE: &str = "Wrote Cargo.lock.\n";

/// The first of the last lines: what to check before the first run.
const NEXT_STEPS: &str = "Next, go to the new app's folder and run:\n  framebind doctor\n";

/// The line that runs the app: Android's `run` with no platform for an app that builds for
/// Android, else the Mac for an app with a Mac part, else the iOS Simulator.
fn run_step(platforms: Platforms) -> &'static str {
    if platforms.android {
        "  framebind run\n"
    } else if platforms.mac {
        "  framebind run mac\n"
    } else {
        "  framebind run ios-sim\n"
    }
}

/// Runs `create`, printing its lines on standard output as each step ends.
pub(crate) fn run(
    options: &CreateOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<(), Failure> {
    create(options, verbose, system, &mut output::write_out)
}

/// The steps of `create`, each line it prints passed to `print`: the names checked, the files
/// rendered and written, then the lock.
fn create(
    options: &CreateOptions,
    verbose: bool,
    system: &dyn System,
    print: &mut dyn FnMut(&str) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let crate_name = crate_name(&options.folder)?;
    let id = options
        .id
        .clone()
        .unwrap_or_else(|| default_id(&crate_name));
    check_id(&id)?;
    check_bundle_id(&apple_id(&id))?;
    let label = options.name.clone().unwrap_or_else(|| crate_name.clone());
    check_label(&label)?;
    let platforms = check_platforms(options.platforms.as_deref())?;
    let files = render(&Values::new(&crate_name, &id, &label).with_platforms(platforms))?;
    let root = app_folder(system, &options.folder)?;
    check_folder(system, &root)?;
    system.create_dir_all(&root).map_err(|_| {
        Failure::setup(
            "the folder for the new app cannot be made (a broken link or a file may stand in its \
             path); nothing is written",
        )
    })?;
    write_files(system, &root, &files)?;
    print(WRITTEN)?;
    if is_example_id(&id) {
        print(&format!("{STORE_WARNING}\n"))?;
    }
    if options.offline {
        print(LOCK_LEFT)?;
    } else {
        make_lock(system, verbose, &root)?;
        print(LOCK_MADE)?;
    }
    print(&format!("{NEXT_STEPS}{}", run_step(platforms)))
}

/// `--platforms` as the platforms it names; every platform when it is not given. A list that is
/// none (an empty one, an unknown word, a repeat, a space) is a bad argument.
fn check_platforms(given: Option<&str>) -> Result<Platforms, Failure> {
    let Some(list) = given else {
        return Ok(Platforms::ALL);
    };
    Platforms::parse(list).ok_or_else(|| {
        Failure::bad_arguments(
            "--platforms takes android, ios and mac joined by commas, each at most once",
        )
    })
}

/// The app's folder as an absolute path: `folder` as given when absolute, else inside the
/// folder the tool was started in.
fn app_folder(system: &dyn System, folder: &Path) -> Result<PathBuf, Failure> {
    let current = system
        .current_dir()
        .map_err(|_| Failure::setup("the current folder cannot be read"))?;
    Ok(current.join(folder))
}

/// Refuses a folder that exists and is not an empty folder (a file there too), and one that
/// cannot be listed: `create` never writes over anything.
fn check_folder(system: &dyn System, root: &Path) -> Result<(), Failure> {
    if !system.exists(root) {
        return Ok(());
    }
    if system.is_file(root) {
        return Err(Failure::setup(
            "a file stands where the new app's folder goes; pick a new or empty folder",
        ));
    }
    match system.list_dir(root) {
        Ok(names) if names.is_empty() => Ok(()),
        Ok(_) => Err(Failure::setup(
            "the folder for the new app exists and is not empty; pick a new or empty folder",
        )),
        Err(_) => Err(Failure::setup(
            "the folder for the new app exists and cannot be read; pick a new or empty folder",
        )),
    }
}

/// Writes each file under `root` as a new file, with its folders, and gives the executable ones
/// their bits. An entry already at a file's path stops the writing: it is left as it is.
fn write_files(system: &dyn System, root: &Path, files: &[Rendered]) -> Result<(), Failure> {
    let cannot_write = |error: io::Error| {
        Failure::step_failed(if error.kind() == io::ErrorKind::AlreadyExists {
            "a file of the new app is already there, and create writes over nothing; the folder \
             may hold part of the app"
        } else {
            "a file of the new app cannot be written; the folder may hold part of the app"
        })
    };
    for file in files {
        let path = root.join(&file.path);
        if let Some(folder) = path.parent() {
            system.create_dir_all(folder).map_err(cannot_write)?;
        }
        system.write_new(&path, &file.bytes).map_err(cannot_write)?;
        if file.executable {
            system.set_executable(&path).map_err(cannot_write)?;
        }
    }
    Ok(())
}

/// `cargo generate-lockfile` in the new workspace, its output on the terminal. cargo is found as
/// the Gradle plugin finds it, and runs with the plugin's environment (`rust_probe`), so the
/// rustup shim installs no toolchain on its own.
fn make_lock(system: &dyn System, verbose: bool, root: &Path) -> Result<(), Failure> {
    let Some(cargo) = cargo(system) else {
        return Err(Failure::setup(
            "cargo is not in PATH or ~/.cargo/bin, so Cargo.lock is not made. The app's files \
             are written, and framebind build makes Cargo.lock once Rust is installed",
        ));
    };
    let invocation = rust_probe(system, &cargo, root).arg("generate-lockfile");
    announce(&invocation, verbose);
    let made = system
        .stream(&invocation)
        .is_ok_and(|status| status.succeeded());
    if made {
        return Ok(());
    }
    Err(Failure::step_failed(
        "cargo generate-lockfile failed in the new app; its error is above. The app's files are \
         written, and framebind build makes Cargo.lock",
    ))
}
