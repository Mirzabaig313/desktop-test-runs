//! The golden file's text: a line per image and a line per cost, each tied to a target triple.
//!
//! ```text
//! image <triple> | <scene> | <frame> | <config> | <theme> | size=WxH hash=<16 hex> hidden_writes=<n> [glass_hash=<16 hex>]
//! cost <triple> | <scene> | <frame> | <config> | <name>=<value> <name>=<value> ...
//! modelled <triple> | <scene> | <frame> | <config> | <stage> | ns=<value> [glass=unweighted]
//! ```
//!
//! The fields in brackets are only there for a frame with a glass surface. A `cost` line has the six
//! totals and then a pair for each class that the frame has. Blank lines and lines starting with
//! `#` are comments.

use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    /// The hash, size and hidden count of an image.
    Image,
    /// The exact cost of a frame, which is the same in both themes.
    Cost,
    /// The cost of a frame in ns under one renderer setting. On a line of its own, so that a new
    /// weight changes no `cost` line.
    Modelled,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Image => "image",
            Kind::Cost => "cost",
            Kind::Modelled => "modelled",
        }
    }

    /// The number of `
    /// `-separated parts in the key.
    fn key_parts(self) -> usize {
        match self {
            Kind::Image | Kind::Modelled => 4,
            Kind::Cost => 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Line {
    pub(super) kind: Kind,
    pub(super) triple: String,
    /// The parts of the key, joined by `
    /// `.
    pub(super) key: String,
    /// `name=value` pairs, in the order they are written.
    pub(super) fields: Vec<(String, String)>,
}

const SEPARATOR: &str = " | ";

impl Line {
    pub(super) fn new(
        kind: Kind,
        triple: &str,
        key_parts: &[&str],
        fields: Vec<(String, String)>,
    ) -> Line {
        assert_eq!(
            key_parts.len(),
            kind.key_parts(),
            "a key of the kind's parts"
        );
        assert!(
            key_parts.iter().all(|p| !p.is_empty() && !p.contains('|')),
            "key parts are not empty and hold no `|`: {key_parts:?}"
        );
        Line {
            kind,
            triple: triple.to_owned(),
            key: key_parts.join(SEPARATOR),
            fields,
        }
    }

    pub(super) fn to_text(&self) -> String {
        let fields: Vec<String> = self
            .fields
            .iter()
            .map(|(n, v)| format!("{n}={v}"))
            .collect();
        format!(
            "{} {}{SEPARATOR}{}{SEPARATOR}{}",
            self.kind.word(),
            self.triple,
            self.key,
            fields.join(" ")
        )
    }

    pub(super) fn field(&self, name: &str) -> Option<&str> {
        let found = self.fields.iter().find(|(n, _)| n == name);
        found.map(|(_, v)| v.as_str())
    }

    fn parse(text: &str) -> Result<Line, String> {
        let parts: Vec<&str> = text.split(SEPARATOR).collect();
        let (head, rest) = parts.split_first().ok_or("an empty line")?;
        let (word, triple) = head
            .split_once(' ')
            .ok_or("a line starts with its kind and a target triple")?;
        let kind = match word {
            "image" => Kind::Image,
            "cost" => Kind::Cost,
            "modelled" => Kind::Modelled,
            _ => {
                return Err("a line is an `image`, a `cost` or a `modelled` line".to_owned());
            }
        };
        if triple.is_empty() || triple.contains(' ') {
            return Err("the target triple is one word".to_owned());
        }
        let (fields, key) = rest.split_last().ok_or("a line has a key and fields")?;
        if key.len() != kind.key_parts() || key.iter().any(|p| p.is_empty()) {
            return Err(format!(
                "a {} line has {} key parts",
                word,
                kind.key_parts()
            ));
        }
        Ok(Line {
            kind,
            triple: triple.to_owned(),
            key: key.join(SEPARATOR),
            fields: parse_fields(fields)?,
        })
    }
}

fn parse_fields(text: &str) -> Result<Vec<(String, String)>, String> {
    let pair = |word: &str| match word.split_once('=') {
        Some((name, value)) if !name.is_empty() && !value.is_empty() => {
            Ok((name.to_owned(), value.to_owned()))
        }
        _ => Err(format!("`{word}` is not name=value")),
    };
    let fields: Vec<_> = text.split(' ').map(pair).collect::<Result<_, _>>()?;
    Ok(fields)
}

/// The comment at the top of the file.
const HEADER: &str = "\
# Golden numbers of the CPU reference renderer on the renderer's scene set (docs/guides/testing.md).
# An `image` line is the FNV-1a 64 hash of the RGBA bytes of one frame at one configuration in
# one theme, with its size and its hidden count (the writes a later opaque quad covers whole).
# A `cost` line is `Scene::cost` of one frame at one configuration. A `modelled` line is the
# cost of the frame in ns with the Poco's weights under one renderer stage: `0b` (stage 0b with
# stages 1 and 2 opted out), `clamp` (stages 0b and 1 with stage 2 opted out), `depth` (stages 0b
# to 2 with depth, the default on a device that has it) or `runs` (the same in runs, the default
# on a device without depth) (`weights.rs`). The lines of a target triple are made on that
# target: the shadow maths calls the platform's `exp` and `sqrt`. A frame with glass has both its
# images: `hash` with each surface drawn as its solid fallback (every renderer that does not run
# the glass pass), `glass_hash` with the pass run. Its `modelled` cost holds the pass on top of
# the fallbacks; `glass=unweighted` would say that it has no weight.
# Rewrite with: UPDATE_SCENE_SET=1 cargo test -p framebind-gallery scene_set
";

/// The message when the file has no lines for this target.
fn update_message(triple: &str) -> String {
    format!(
        "no golden lines for target {triple}: run `UPDATE_SCENE_SET=1 cargo test -p \
         framebind-gallery scene_set` on this target and read the diff of \
         screenshots/reference/scene-set.txt"
    )
}

#[derive(Debug, Default)]
pub(super) struct Golden {
    lines: Vec<Line>,
}

impl Golden {
    /// Refuses a line it cannot read and a key that a target has twice.
    pub(super) fn parse(text: &str) -> Result<Golden, String> {
        let mut lines: Vec<Line> = Vec::new();
        for (number, text) in text.lines().enumerate() {
            if text.is_empty() || text.starts_with('#') {
                continue;
            }
            let line = Line::parse(text).map_err(|e| format!("line {}: {e}", number + 1))?;
            let twin =
                |l: &Line| (l.kind, &l.triple, &l.key) == (line.kind, &line.triple, &line.key);
            if lines.iter().any(twin) {
                return Err(format!("line {}: the key is there twice", number + 1));
            }
            lines.push(line);
        }
        Ok(Golden { lines })
    }

    /// The lines of `kind` for `triple`, or an error that says how to make them.
    pub(super) fn for_triple(
        &self,
        kind: Kind,
        triple: &str,
    ) -> Result<BTreeMap<&str, &Line>, String> {
        let found: BTreeMap<&str, &Line> = self
            .lines
            .iter()
            .filter(|l| l.kind == kind && l.triple == triple)
            .map(|l| (l.key.as_str(), l))
            .collect();
        if found.is_empty() {
            return Err(update_message(triple));
        }
        Ok(found)
    }

    /// The file's text with the lines for `triple` replaced by `new`. The targets are sorted by
    /// name.
    pub(super) fn merged(&self, triple: &str, new: Vec<Line>) -> String {
        let mut by_triple: BTreeMap<&str, Vec<&Line>> = BTreeMap::new();
        for line in self.lines.iter().filter(|l| l.triple != triple) {
            by_triple.entry(&line.triple).or_default().push(line);
        }
        let ours: Vec<&Line> = new.iter().collect();
        by_triple.insert(triple, ours);
        let mut text = HEADER.to_owned();
        for lines in by_triple.values() {
            for kind in [Kind::Image, Kind::Cost, Kind::Modelled] {
                for line in lines.iter().filter(|l| l.kind == kind) {
                    text.push_str(&line.to_text());
                    text.push('\n');
                }
            }
        }
        text
    }
}

/// The target triple of this build. A target without a name here matches no line in the file, so
/// the tests fail and never pass silently.
pub(super) fn host_triple() -> String {
    let vendor = if cfg!(target_vendor = "apple") {
        "apple"
    } else if cfg!(windows) {
        "pc"
    } else {
        "unknown"
    };
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        std::env::consts::OS
    };
    let env = [
        ("gnu", cfg!(target_env = "gnu")),
        ("musl", cfg!(target_env = "musl")),
        ("msvc", cfg!(target_env = "msvc")),
    ]
    .into_iter()
    .find_map(|(name, on)| on.then(|| format!("-{name}")))
    .unwrap_or_default();
    format!("{}-{vendor}-{os}{env}", std::env::consts::ARCH)
}
