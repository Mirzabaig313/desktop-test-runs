//! `framebind create <folder>`: writes a new app from the template, then makes its `Cargo.lock`,
//! which the Gradle plugin needs.
//!
//! The app gets only the files of the platforms it is for. Its platforms are not stored: they
//! follow from its settings files.
//!
//! `create` never writes over a file. The folder must be new or empty, and [`System::write_new`]
//! refuses anything at a file's path, a link too. Folders are made with `create_dir_all`, which
//! does follow a link.
//!
//! No message quotes the folder, the id or the label.

mod files;
pub(crate) mod icon;
mod names;
mod next_steps;
mod render;

#[cfg(test)]
mod tests;

/// For the tests of `add`, which start from a new app.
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
use next_steps::{LOCK_FAILED, LOCK_LEFT, NO_CARGO, next_steps};
pub(crate) use render::Values;
use render::{Rendered, render};

use crate::project::platforms::Platforms;

/// Printed for an id under `com.example`.
const STORE_WARNING: &str = "The application id is under com.example, which app \
    stores refuse: give the app an id of your own before you publish it (README.md says where).";

const WRITTEN: &str = "Wrote the new app's files.\n";

const LOCK_MADE: &str = "Wrote Cargo.lock.\n";

pub(crate) fn run(
    options: &CreateOptions,
    verbose: bool,
    system: &dyn System,
) -> Result<(), Failure> {
    create(options, verbose, system, &mut output::write_out)
}

/// The steps of `create`. `print` gets each line it prints.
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
    print(&next_steps(system.os(), platforms))
}

/// Every platform when the option is not given.
fn check_platforms(given: Option<&str>) -> Result<Platforms, Failure> {
    let Some(list) = given else {
        return Ok(Platforms::ALL);
    };
    Platforms::parse(list).ok_or_else(|| {
        Failure::bad_arguments(
            "--platforms takes android, ios, mac, linux and windows joined by commas, each at \
             most once",
        )
    })
}

fn app_folder(system: &dyn System, folder: &Path) -> Result<PathBuf, Failure> {
    let current = system
        .current_dir()
        .map_err(|_| Failure::setup("the current folder cannot be read"))?;
    Ok(current.join(folder))
}

/// Refuses anything but a missing or an empty folder.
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

/// Stops at the first file that cannot be written. The files before it stay.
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

/// Makes the lock with cargo's output on the terminal.
fn make_lock(system: &dyn System, verbose: bool, root: &Path) -> Result<(), Failure> {
    let Some(cargo) = cargo(system) else {
        return Err(Failure::setup(NO_CARGO));
    };
    let invocation = rust_probe(system, &cargo, root).arg("generate-lockfile");
    announce(&invocation, verbose);
    let made = system
        .stream(&invocation)
        .is_ok_and(|status| status.succeeded());
    if made {
        return Ok(());
    }
    Err(Failure::step_failed(LOCK_FAILED))
}
