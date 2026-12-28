//! The appearance and the look, kept in a plain settings file.

use std::path::Path;

use framebind_core::{Env, Signal, signal};
use framebind_look_glass::GLASS;
use framebind_settings::{Settings, SettingsError};
use framebind_widgets::{Look, SOFT, set_look};

const FILE: &str = "app";
const APPEARANCE: &str = "appearance";
const LOOK: &str = "look";

/// A choice: its word in the file, its label, and what it sets.
pub(crate) type Choice<T> = (&'static str, &'static str, T);

/// The first is the default. The value is that of `Env::dark_override`.
pub(crate) const APPEARANCES: [Choice<Option<bool>>; 3] = [
    ("system", "System", None),
    ("light", "Light", Some(false)),
    ("dark", "Dark", Some(true)),
];

/// The first is the default.
pub(crate) const LOOKS: [Choice<Look>; 2] = [("soft", "Soft", SOFT), ("glass", "Glass", GLASS)];

/// The user's choices, as places in the lists above.
#[derive(Clone, Copy)]
pub(crate) struct Preferences {
    pub(crate) appearance: Signal<usize>,
    pub(crate) look: Signal<usize>,
    file: Signal<Option<Settings>>,
    env: Env,
}

impl Preferences {
    /// Reads the choices and applies them, so the first screen already has them.
    pub(crate) fn open(folder: Option<&Path>, env: Env) -> Preferences {
        let file = folder.and_then(|folder| {
            match Settings::open_in(folder, FILE) {
                // Two choices are quickly made again, so a damaged file is replaced.
                Err(SettingsError::Corrupt) => Settings::open_empty_in(folder, FILE),
                opened => opened,
            }
            .ok()
        });
        let kept = |key| file.as_ref().and_then(|file| file.text(key));
        let preferences = Preferences {
            appearance: signal(place_of(&APPEARANCES, kept(APPEARANCE))),
            look: signal(place_of(&LOOKS, kept(LOOK))),
            file: signal(file),
            env,
        };
        preferences.apply();
        preferences
    }

    pub(crate) fn choose_appearance(self, place: usize) {
        self.appearance.set(place);
        self.keep(APPEARANCE, APPEARANCES[place].0);
        self.apply();
    }

    pub(crate) fn choose_look(self, place: usize) {
        self.look.set(place);
        self.keep(LOOK, LOOKS[place].0);
        self.apply();
    }

    fn apply(self) {
        let (_, _, dark) = APPEARANCES[self.appearance.get_untracked()];
        let (_, _, look) = LOOKS[self.look.get_untracked()];
        self.env.dark_override.set(dark);
        set_look(look);
    }

    fn keep(self, key: &str, word: &str) {
        self.file.update(|file| {
            // Without a file the choice holds until the app closes, which the settings screen says.
            if file
                .as_ref()
                .is_some_and(|file| file.set_text(key, word).is_err())
            {
                *file = None;
            }
        });
    }

    pub(crate) fn are_kept(self) -> bool {
        self.file.with(Option::is_some)
    }
}

fn place_of<T>(choices: &[Choice<T>], word: Option<String>) -> usize {
    word.and_then(|word| choices.iter().position(|(known, ..)| *known == word))
        .unwrap_or(0)
}
