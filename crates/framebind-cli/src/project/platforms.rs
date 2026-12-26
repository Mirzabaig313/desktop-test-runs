//! The platforms an app builds for: `android`, `ios`, `mac`, `linux` and `windows`, as
//! `--platforms` of `create` takes them. A list is one to five of the five words, joined by commas,
//! each at most once and in any order; no space and no other word. What an app builds for follows
//! from its files: android when `framebind-app.properties` is there, the Apple part from
//! `apple.platforms` of `framebind-apple.properties`, whose list holds `ios` and `mac` only, and
//! the desktop part from `desktop.platforms` of `framebind-desktop.properties`, whose list holds
//! `linux` and `windows` only. The Mac's half is Apple's, so "desktop" here is Linux and Windows.

/// The five words, in the order a written list holds them.
const WORDS: [&str; 5] = ["android", "ios", "mac", "linux", "windows"];

/// Which platforms an app builds for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Platforms {
    pub(crate) android: bool,
    pub(crate) ios: bool,
    pub(crate) mac: bool,
    pub(crate) linux: bool,
    pub(crate) windows: bool,
}

impl Platforms {
    /// What `create` writes with no `--platforms`.
    pub(crate) const ALL: Self = Self {
        android: true,
        ios: true,
        mac: true,
        linux: true,
        windows: true,
    };

    /// No platform: what a part of the list starts from. No app has none.
    pub(crate) const NONE: Self = Self {
        android: false,
        ios: false,
        mac: false,
        linux: false,
        windows: false,
    };

    /// `list` as the platforms it names; none for an empty list, an empty item, a space, a
    /// word that is none of the five, or a word given twice.
    pub(crate) fn parse(list: &str) -> Option<Self> {
        let mut found = [false; WORDS.len()];
        for word in list.split(',') {
            let at = WORDS.iter().position(|known| *known == word)?;
            if std::mem::replace(&mut found[at], true) {
                return None;
            }
        }
        let [android, ios, mac, linux, windows] = found;
        Some(Self {
            android,
            ios,
            mac,
            linux,
            windows,
        })
    }

    /// `list` as the platforms of an Apple half: `ios`, `mac` or both, with the same rules as
    /// [`Self::parse`] and no other word.
    pub(crate) fn parse_apple(list: &str) -> Option<Self> {
        Self::parse(list).filter(|platforms| !platforms.android && !platforms.desktop())
    }

    /// `list` as the platforms of a desktop half: `linux`, `windows` or both, with the same rules
    /// as [`Self::parse`] and no other word.
    pub(crate) fn parse_desktop(list: &str) -> Option<Self> {
        Self::parse(list).filter(|platforms| !platforms.android && !platforms.apple())
    }

    /// The Apple part of the list: `ios`, `mac` or `ios,mac`, as `apple.platforms` holds it.
    pub(crate) fn apple_list(self) -> String {
        Self {
            ios: self.ios,
            mac: self.mac,
            ..Self::NONE
        }
        .list()
    }

    /// The desktop part of the list: `linux`, `windows` or `linux,windows`, as
    /// `desktop.platforms` holds it.
    pub(crate) fn desktop_list(self) -> String {
        Self {
            linux: self.linux,
            windows: self.windows,
            ..Self::NONE
        }
        .list()
    }

    /// The set words joined by commas, in the order of [`WORDS`].
    pub(crate) fn list(self) -> String {
        let set = [self.android, self.ios, self.mac, self.linux, self.windows];
        let words: Vec<&str> = WORDS
            .iter()
            .zip(set)
            .filter_map(|(word, is_set)| is_set.then_some(*word))
            .collect();
        words.join(",")
    }

    /// Whether the app has an Apple half, for the iPhone, the Mac or both.
    pub(crate) const fn apple(self) -> bool {
        self.ios || self.mac
    }

    /// Whether the app has a desktop half, for Linux, Windows or both.
    pub(crate) const fn desktop(self) -> bool {
        self.linux || self.windows
    }
}
