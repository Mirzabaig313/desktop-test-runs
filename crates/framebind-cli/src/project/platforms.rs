//! The platforms an app is for. "Desktop" means Linux and Windows: the Mac belongs to the Apple
//! half.

/// In the order [`Platforms::list`] writes them.
const WORDS: [&str; 5] = ["android", "ios", "mac", "linux", "windows"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Platforms {
    pub(crate) android: bool,
    pub(crate) ios: bool,
    pub(crate) mac: bool,
    pub(crate) linux: bool,
    pub(crate) windows: bool,
}

impl Platforms {
    /// What `create` writes without `--platforms`.
    pub(crate) const ALL: Self = Self {
        android: true,
        ios: true,
        mac: true,
        linux: true,
        windows: true,
    };

    /// No platform, to build a list from.
    pub(crate) const NONE: Self = Self {
        android: false,
        ios: false,
        mac: false,
        linux: false,
        windows: false,
    };

    /// Reads words joined by commas, in any order and each at most once. No spaces.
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

    /// As [`Self::parse`], for `ios` and `mac` only.
    pub(crate) fn parse_apple(list: &str) -> Option<Self> {
        Self::parse(list).filter(|platforms| !platforms.android && !platforms.desktop())
    }

    /// As [`Self::parse`], for `linux` and `windows` only.
    pub(crate) fn parse_desktop(list: &str) -> Option<Self> {
        Self::parse(list).filter(|platforms| !platforms.android && !platforms.apple())
    }

    /// The Apple platforms, as `apple.platforms` holds them.
    pub(crate) fn apple_list(self) -> String {
        Self {
            ios: self.ios,
            mac: self.mac,
            ..Self::NONE
        }
        .list()
    }

    /// The desktop platforms, as `desktop.platforms` holds them.
    pub(crate) fn desktop_list(self) -> String {
        Self {
            linux: self.linux,
            windows: self.windows,
            ..Self::NONE
        }
        .list()
    }

    /// The platforms joined by commas.
    pub(crate) fn list(self) -> String {
        let set = [self.android, self.ios, self.mac, self.linux, self.windows];
        let words: Vec<&str> = WORDS
            .iter()
            .zip(set)
            .filter_map(|(word, is_set)| is_set.then_some(*word))
            .collect();
        words.join(",")
    }

    /// Whether the app has an Apple half.
    pub(crate) const fn apple(self) -> bool {
        self.ios || self.mac
    }

    /// Whether the app has a desktop half.
    pub(crate) const fn desktop(self) -> bool {
        self.linux || self.windows
    }
}
