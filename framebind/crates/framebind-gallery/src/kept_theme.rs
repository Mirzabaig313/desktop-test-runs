//! The gallery's one kept setting: the theme choice, in the app's settings file
//! (`framebind-settings`), so the next start shows it from the first frame.
//!
//! The choice is all the file holds; it is no secret, and the file is plain. Where the host gives the
//! app no folders nothing is kept, and the App settings card says so ([`KeptTheme::line`]). A start
//! on a lab screen (`open=`) reads and writes no file. **A lab value that names no screen, such as
//! `scripts/compare.sh`'s `report=0`, starts the plain gallery, which cannot see the value and shows the
//! kept theme:** choose System before such a run.

use framebind_core::{Scope, Signal, signal, spawn, untrack};
use framebind_settings::{Settings, SettingsError};

use crate::ThemeMode;

/// The settings file's name, and the setting's key in it.
const FILE: &str = "gallery";
const THEME: &str = "theme";

/// Where the choice goes.
#[derive(Debug)]
enum Place {
    File(Settings),
    /// No file, and why.
    NoFile(SettingsError),
    LabStart,
}

/// Where the newest choice's save stands.
#[derive(Clone, Copy, Debug)]
enum Save {
    /// No choice was made in this run.
    None,
    Running,
    Done,
    Failed,
    /// No pool thread waits for it.
    NotKnown,
}

/// The kept theme choice. `Copy`; UI thread only.
#[derive(Clone, Copy, Debug)]
pub(crate) struct KeptTheme {
    place: Signal<Place>,
    save: Signal<Save>,
    /// How many saves were asked for: the number of the newest.
    saves: Signal<u32>,
    /// The gallery's own scope, in which a save's end is told: the page of the choice can be gone.
    scope: Option<Scope>,
}

impl KeptTheme {
    /// The app's settings file, read now. A damaged file is started again; one of a newer version
    /// of the gallery stays as it is, and nothing is kept.
    pub(crate) fn open() -> KeptTheme {
        let opened = match Settings::open(FILE) {
            Err(SettingsError::Corrupt) => Settings::open_empty(FILE),
            opened => opened,
        };
        KeptTheme::at(opened.map_or_else(Place::NoFile, Place::File))
    }

    /// Nothing kept and nothing read, for a lab start.
    pub(crate) fn for_lab_start() -> KeptTheme {
        KeptTheme::at(Place::LabStart)
    }

    fn at(place: Place) -> KeptTheme {
        KeptTheme {
            place: signal(place),
            save: signal(Save::None),
            saves: signal(0),
            scope: Scope::current(),
        }
    }

    /// The choice an earlier run kept; `None` when there is none, or one this version does not know.
    pub(crate) fn choice(self) -> Option<ThemeMode> {
        untrack(|| {
            self.place.with(|place| match place {
                Place::File(settings) => settings.text(THEME).as_deref().and_then(mode_of),
                Place::NoFile(_) | Place::LabStart => None,
            })
        })
    }

    /// Keeps `mode`: changes the setting now, and waits on a pool thread until it is on the disk.
    pub(crate) fn keep(self, mode: ThemeMode) {
        let file = untrack(|| {
            self.place.with(|place| match place {
                Place::File(settings) => Some(settings.clone()),
                Place::NoFile(_) | Place::LabStart => None,
            })
        });
        let Some(settings) = file else {
            return;
        };
        match settings.set_text(THEME, word_of(mode)) {
            Ok(()) => self.wait_for_save(settings),
            Err(error) => self.place.set(Place::NoFile(error)),
        }
    }

    /// Shows how the save of what `settings` hold now ends, unless a newer one was asked for.
    fn wait_for_save(self, settings: Settings) {
        let number = self.saves.get_untracked().wrapping_add(1);
        self.saves.set(number);
        self.save.set(Save::Running);
        let work = move || settings.flush().is_ok();
        let done = move |is_saved: bool| {
            if self.saves.get_untracked() == number {
                self.save
                    .set(if is_saved { Save::Done } else { Save::Failed });
            }
        };
        let is_started = match self.scope {
            Some(scope) => scope.run(|| spawn(work, done)),
            None => spawn(work, done),
        };
        if !is_started {
            self.save.set(Save::NotKnown);
        }
    }

    /// Whether the choice is kept, in words.
    pub(crate) fn line(self) -> &'static str {
        self.place.with(|place| match place {
            Place::File(_) => match self.save.get() {
                Save::None => "A choice is kept for the next start, in a plain file of this app",
                Save::Running => "Saving the choice",
                Save::Done => "Kept for the next start, in a plain file of this app",
                Save::Failed => "Not kept: the choice could not be saved",
                Save::NotKnown => "Whether the choice was saved is not known",
            },
            Place::NoFile(SettingsError::NoFolders) => {
                "Nothing is kept: the system gave this app no folder"
            }
            Place::NoFile(SettingsError::UnknownVersion) => {
                "Nothing is kept: a newer version of the gallery wrote the file"
            }
            Place::NoFile(_) => "Nothing is kept: the settings file could not be used",
            Place::LabStart => "Nothing is kept in a lab start",
        })
    }
}

/// The word the file holds for `mode`.
fn word_of(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::System => "system",
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
    }
}

/// The mode of a word in the file.
fn mode_of(word: &str) -> Option<ThemeMode> {
    [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark]
        .into_iter()
        .find(|mode| word_of(*mode) == word)
}
