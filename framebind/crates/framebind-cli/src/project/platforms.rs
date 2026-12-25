//! The platforms an app builds for: `android`, `ios` and `mac`, as `--platforms` of `create`
//! takes them. A list is one to three of the three words, joined by commas, each at most once and
//! in any order; no space and no other word. What an app builds for follows from its files:
//! android when `framebind-app.properties` is there, and the Apple part from `apple.platforms`
//! of `framebind-apple.properties`, whose list holds `ios` and `mac` only.

/// The three words, in the order a written list holds them.
const WORDS: [&str; 3] = ["android", "ios", "mac"];

/// Which platforms an app builds for. At least one is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Platforms {
    pub(crate) android: bool,
    pub(crate) ios: bool,
    pub(crate) mac: bool,
}

impl Platforms {
    /// What `create` writes with no `--platforms`.
    pub(crate) const ALL: Self = Self {
        android: true,
        ios: true,
        mac: true,
    };

    /// `list` as the platforms it names; none for an empty list, an empty item, a space, a
    /// word that is none of the three, or a word given twice.
    pub(crate) fn parse(list: &str) -> Option<Self> {
        let mut found = [false; 3];
        for word in list.split(',') {
            let at = WORDS.iter().position(|known| *known == word)?;
            if std::mem::replace(&mut found[at], true) {
                return None;
            }
        }
        let [android, ios, mac] = found;
        Some(Self { android, ios, mac })
    }

    /// `list` as the platforms of an Apple app: `ios`, `mac` or both, with the same rules as
    /// [`Self::parse`] and no `android`.
    pub(crate) fn parse_apple(list: &str) -> Option<Self> {
        Self::parse(list).filter(|platforms| !platforms.android)
    }

    /// The Apple part of the list: `ios`, `mac` or `ios,mac`, as `apple.platforms` holds it.
    pub(crate) fn apple_list(self) -> String {
        Self {
            android: false,
            ..self
        }
        .list()
    }

    /// The list a manifest holds: the set words, in the order of [`WORDS`].
    pub(crate) fn list(self) -> String {
        let set = [self.android, self.ios, self.mac];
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
}
