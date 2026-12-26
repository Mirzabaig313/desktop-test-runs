# `framebind-text` reference

`framebind-text` turns strings into pixels. It loads fonts, picks a fallback font for each run of text, shapes the text into glyphs, breaks it into lines, rasterises the glyphs into a glyph atlas (a texture that holds every glyph drawn), and pushes glyph quads into a `framebind_render::scene::Scene`. It also holds the editing model of a text field (`EditBuffer`) and draws vector icons.

Most apps never call this crate directly: `framebind-core` owns one `TextPainter` and calls it for every text element. Read this page when you write a host, a test that measures text, or a widget that edits text through `framebind-core`.

The crate has `#![forbid(unsafe_code)]`. Of the framework's crates it depends on `framebind-render` only (for `Scene`, `Rgba`, `Rect` and `TextureUpload`). Text is shaped with harfrust; fonts are read with read-fonts, which gives the glyph outlines, the variations and the walk of a colour glyph's paint graph. The crate fills the outlines itself, with the pixels zeno gives, in a grid of cells that is made only where an edge passes, so an outline costs time in proportion to its length; zeno turns an icon's strokes into outlines. Colour glyphs are painted by the crate's own `COLR` painter, and colour bitmaps are read by its own PNG decoder ([Colour emoji](#colour-emoji)).

Terms used on this page:

| Term | Meaning |
| --- | --- |
| px | Physical pixels. Every size in this crate is in physical pixels unless a line says otherwise. `framebind-core` converts dp to px before it calls in. |
| Grapheme | A user-perceived character (a Unicode extended grapheme cluster), such as `e` plus a combining accent, or a family emoji. Carets and selections move by graphemes. |
| UTF-16 offset | An offset counted in UTF-16 code units, the unit Android keyboards use. Methods that take or return one end in `16`. |
| Secret | Text that must not outlive its use: a password, a vault value, a one-time code. A secret buffer wipes its bytes, and an `EditBuffer`'s `Debug` prints only whether it is secret. A secret (`sensitive`) layout is never cached, wipes its glyphs, ranges and caret stops when it drops, and its `Debug` prints no measure of the text ([`TextLayout`](#textlayout)). No `Debug` in this crate prints a glyph id, an offset or range of a text, a position or size measured from a text, a caret stop or glyph pixels, and a length only where the type knows its text is not a secret. |
| Wipe | Overwrite memory with zeros (the `zeroize` crate) before it is freed or reused. |
| Atlas | A square texture of packed glyph and icon masks, kept on the CPU and uploaded to the GPU in regions. There is a grey atlas (one coverage byte per pixel) and a color atlas (RGBA, made on the first color glyph). |
| Generation | A counter on an atlas that changes whenever existing entries move or are dropped. A scene built across a change holds stale texture coordinates. |

## Contents

1. [Crate root and modules](#crate-root-and-modules)
2. [Fonts: `Font`, `FontData`, `TextError`](#fonts)
3. [Fallback: `FontCollection`](#fallback-fontcollection)
4. [Weights: `weight`](#weights-the-weight-module)
5. [Shaping: `shape`, `ShapedGlyph`](#shaping)
6. [Style and layout: `TextStyle`, `TextLayout`, `TextLine`, `CaretBox`](#style-and-layout)
7. [The painter: `TextPainter`](#the-painter-textpainter)
8. [The atlas: `GlyphAtlas` and its types](#the-atlas)
9. [Icons: `IconData`, `IconProblem`](#icons)
10. [Colour emoji](#colour-emoji)
11. [Editing: `EditBuffer`, `CaretMotion`, `DEFAULT_MAX_LEN_BYTES`](#editing)
12. [Locked pages: `PageLock`, `LockedMemory`](#locked-pages)
13. [Hashing: `hash`](#hashing-the-hash-module)
14. [Caught panics: `unwind`](#caught-panics-the-unwind-module)

## Crate root and modules

Public modules: `atlas`, `edit`, `fallback`, `font`, `hash`, `layout`, `shape`, `unwind`, `weight`, `wrap`. The modules `icon` and `secret_memory` are private; their public types are re-exported at the root. `unwind` is public for the framework crates only and hidden from the API docs (`#[doc(hidden)]`; [Caught panics](#caught-panics-the-unwind-module)).

Re-exports at the crate root, so `framebind_text::X` works for each:

| Re-export | From |
| --- | --- |
| `AtlasUpload`, `GlyphAtlas` | `atlas` |
| `DEFAULT_MAX_LEN_BYTES`, `EditBuffer`, `CaretMotion` | `edit` |
| `FontCollection` | `fallback` |
| `Font`, `FontData`, `TextError` | `font` |
| `IconData`, `IconProblem` | `icon` (private module) |
| `TextPainter` | `layout` |
| `LockedMemory`, `PageLock`, `install_page_lock`, `locked_memory` | `secret_memory` (private module) |
| `ShapedGlyph`, `shape` | `shape` |
| `CaretBox`, `TextLayout`, `TextLine`, `TextStyle` | `wrap` |

Not re-exported: the weight constants (`framebind_text::weight::REGULAR` and the others), and everything in `hash` and `unwind`.

## Fonts

### `FontData`

```rust
#[derive(Clone)]
pub struct FontData { /* private */ }

impl FontData {
    pub fn new(bytes: impl AsRef<[u8]> + Send + Sync + 'static) -> FontData;
    pub fn as_bytes(&self) -> &[u8];
}
impl From<Vec<u8>> for FontData;
impl std::ops::Deref for FontData { type Target = [u8]; }
```

The bytes of one font file, shared by every face read from it. Cloning is cheap (an `Arc`). The bytes are either owned (`FontData::from(vec)`) or held by another object you pass to `FontData::new`, such as the Android host's read-only memory mapping of a system font file. That object is dropped with the last clone.

Rules:

- The owner's `as_ref` must return the same slice (same address, same length) every time, for as long as it lives. A `Font` checks the bytes once, when it is opened, and its parsers read them again on every use.
- `as_bytes` (and `Deref`) panics, in release builds too, when the owner returns a different slice than it did when wrapped. The check is two comparisons per call.
- `Debug` prints the length only.

```rust
// The Android host maps system fonts read-only and wraps the mapping:
let data = FontData::new(mapping); // mapping: impl AsRef<[u8]> + Send + Sync + 'static
let font = Font::from_data(data, 0)?;
```

### `Font`

```rust
pub struct Font { /* private */ }

impl Font {
    pub fn from_bytes(bytes: Vec<u8>, index: u32) -> Result<Font, TextError>;
    pub fn from_data(bytes: FontData, index: u32) -> Result<Font, TextError>;
    pub fn load_file(path: &Path) -> Result<Font, TextError>;
}
```

One face of a font file. `index` picks the face in a collection (`.ttc`); use 0 for a plain `.ttf` or `.otf`. Faces of one collection share its `FontData`.

| Function | What it does |
| --- | --- |
| `from_bytes` | Opens face `index` of owned bytes. Same checks as `from_data`. |
| `from_data` | Opens face `index` of `FontData`. Returns `TextError::BadFont` when the bytes are not a usable font. |
| `load_file` | Reads the whole file into memory and opens face 0. Returns `TextError::Io(kind)` when the file cannot be read. There is no size cap: a host that reads untrusted paths caps the size itself (the Android host caps font files and maps them instead). |

**Hostile fonts.** The bytes are checked before any parser reads them. `from_data` answers `TextError::BadFont` for:

- a file with no SFNT table directory (a bare `CFF` table, a Type 1 font), or with no face `index`;
- a face whose `head`, `hhea` or `maxp` does not read, or whose units per em are outside 16 to 16,384;
- a `cmap` or `DMAP` table with more than 64 encoding records (`MAX_CMAP_RECORDS`, internal);
- a 32-bit list count that runs past its table: in a format 12, 13 or 14 subtable of `cmap` or `DMAP` (for format 14, the selector records and the count of each of their UVS tables), or in a version 1 `COLR` table; and the face count of a collection that runs past the file;
- a variation store of `HVAR`, `VVAR`, `MVAR`, `GDEF` or `COLR` that is outside the ranges the OpenType specification gives;
- a `CFF2` variation store in which one data subtable names more than 64 regions (`MAX_REGION_INDEXES`, internal) or whose regions have more than 64 axes (`MAX_REGION_AXES`, internal), and a `COLR` variation store with such a data subtable;
- a `CFF` or `CFF2` table with a Font DICT or Private DICT that is costly to read (`MAX_DICT_WORK`, `MAX_DICTS_WORK`, internal);
- a directory that names one of the checked tables more than 4 times (`MAX_TABLES_PER_TAG`, internal). Each check reads every table of its tag.

Then the font's model is built (read-fonts) and a short text is shaped with it once (harfrust). A panic in either step refuses the font too.

**After the open**, every call into the font's model runs in a panic boundary: shaping, line metrics, coverage, outlines, `COLR` painting and colour bitmaps. A call that panics retires the font: it parses nothing again, shapes every run to no glyphs and rasterises nothing, and a fallback slot that holds it counts as missing. A retired primary font keeps its place in the chain, so its text draws nothing. The boundary needs `panic = "unwind"`, which every profile of the workspace has.

**What a glyph may cost.** Glyphs are rasterised on the thread that draws, so each has a budget of work ([D-TEXT-12](../decisions.md#d-text-12)): the bytes of a charstring with its subroutines and `blend`s, the parts, points and variation data of a `glyf` outline, the lines and pixels of what is filled, and for a colour glyph its paints and the pixels they pass over. The work is counted before it is done and never timed, so a glyph draws on every device or on none. A glyph past its budget is blank, and a colour glyph past its own is drawn from its outline; the result is kept, so it is not tried again, and the font keeps its other glyphs. All 2.8 million glyphs of the fonts of macOS 27.3 are within the budget at every size, at both ends of their weight and with synthetic bold, and so is every glyph of Noto Color Emoji that the limits on paints let through. A `VARC` table is not read: a glyph it composes is drawn from the outline `glyf`, `CFF2` or `CFF` gives it.

The costliest glyphs of crafted fonts, in a release build on an Apple M4:

| Glyph | At 32 px | At any size |
| --- | --- | --- |
| An outline, of any format | about 0.8 ms | about 1 ms up to 558 px; 2 ms at 1,000 px and 4 ms at 2,000 px |
| `COLR` layers or paint graph | about 2.6 ms; 4.3 ms at 100 px | about 35 ms at 400 px and 0.15 s at 850 px |
| A colour bitmap | about 2 ms; 7 ms at 68 px, scaled up to 1,020 px | about 7 ms |

A line of 95 different characters, each at its budget, takes up to about 70 ms the first time at 32 px, which a host spreads over about 30 frames. Filling an outline takes time in proportion to its length in pixels, not to the size of its box.

**What it leaves open.** A budget bounds one glyph; how many new ones a frame draws has a budget of its own under a host ([New glyphs over several frames](#new-glyphs-over-several-frames)), and none in a painter that is not told. Each glyph costs its time once for each size and weight, and a glyph within the budget once for each of the 4 sub-pixel positions. The colour limits are at least three times what real emoji need for outlines and four times for the passes over their pixels, the costliest of which takes about 0.6 ms at 32 px and 1 ms at 100 px. Shaping has the shaper's own bound on its operations, which a crafted `GSUB` of 2 KB reaches: about 4 ms for a run of a few characters and 46 ms for one of 100. An app that loads fonts from outside (downloads, documents, files the user picks) is exposed to these; an app that uses only system fonts or fonts it ships is not, unless one of those files is hostile.

### `TextError`

```rust
#[derive(Debug)]
#[non_exhaustive]
pub enum TextError {
    Io(std::io::ErrorKind),
    BadFont,
    BadFontList,
}
```

It is `#[non_exhaustive]`: a `match` outside `framebind-text` needs a wildcard arm.

| Variant | When | `Display` text |
| --- | --- | --- |
| `Io(kind)` | A font file could not be read (`Font::load_file`), or the font reading thread could not be started (`FontCollection::read_in_background`). | `font file could not be read: {kind}` |
| `BadFont` | The bytes are not a usable font: they fail one of the checks under [`Font`](#font), have no face at the index asked for, or make a parser or the shaper panic while the font is opened. | `font data is not a usable font` |
| `BadFontList` | The font list a host read from its platform is malformed or names no usable default font; or the primary of a `FontCollection::from_chain` cannot be read or names no face. | `the font list is malformed or has no usable default font` |

`TextError` implements `std::error::Error`.

## Fallback: `FontCollection`

```rust
pub struct FontCollection { /* private */ }

impl FontCollection {
    pub fn from_chain<D: Into<FontData>>(
        primary: ChainFont,
        fallbacks: Vec<ChainFont>,
        prefer_lang: Option<&str>,
        load: impl FnMut(&str) -> Option<D> + Send + 'static,
    ) -> Result<Self, TextError>;
    pub fn single(font: Font) -> Self;
    pub fn read_in_background(&mut self, notify: impl Fn() + Send + 'static) -> Result<(), TextError>;
    pub fn poll(&mut self) -> bool;
    pub fn is_pending(&self) -> bool;
}
```

An ordered font list: the primary font (font id 0), then the fallback fonts. Text is split into runs, and each grapheme goes to the first font that has all of its characters. Fallback fonts are read lazily: a font is read the first time a character is missing from every font before it. Its coverage is kept from then on. If it covers the character it stays loaded; otherwise its bytes are dropped at once.

### `FontCollection::from_chain`

Builds the chain from a list a platform gives: `primary`, then `fallbacks`, each a `ChainFont`. The host makes the list; the Android host makes it from `/system/etc/fonts.xml`, which it parses itself.

```rust
#[non_exhaustive]
pub struct ChainFont { pub file: String, pub face: FaceName, pub langs: Vec<String> }
impl ChainFont { pub const fn new(file: String, face: FaceName, langs: Vec<String>) -> ChainFont; }

#[non_exhaustive]
pub enum FaceName { Index(u32), PostScript(String) }

pub const MAX_COLLECTION_FACES: u32 = 256;
```

1. The primary is read through `load` at once and is font id 0. A fallback for the same file and face (by its name or by the index the name gives) is dropped.
2. Entries with the same file and an equal `FaceName` are merged: the first stays in its place and takes the `langs` of the later ones. The names are compared as given, before any file is read, so one face under a name and under an index stays two entries.
3. With `prefer_lang`, a BCP 47 tag such as `"ja-JP"` or `"zh-Hant-HK"` (or just a language), the entries of that language (for Chinese, with its script) come first, then the same language in another script, then the rest, each group in the order given. For Chinese the script is Traditional (`zh-Hant`) for a Hant script or a TW, HK or MO region, and Simplified (`zh-Hans`) otherwise. Only this one tag steers the order.
4. Each fallback is one slot, read when text first needs it, on the calling thread unless `read_in_background` moves that to the worker.

`langs` are BCP 47 tags. A `ja`, `zh` or `ko` tag marks an entry for Han, kana and Hangul clusters, and a script subtag (`Thai`, `Deva`, `Arab`, `Zsye` for emoji, `Hebr`, `Beng`, `Grek`, `Cyrl` and `Armn`) marks it for that script: a first character of that script reads the marked entries first, so it does not read every file before them. An entry with no tag is reached only by the plain scan of the chain. A bare `th` or `hi` marks nothing.

`FaceName::Index(i)` is face `i` of the file. `FaceName::PostScript(name)` is the face called `name`, looked for each time the file is read (for the primary, during the call): the first face of the file whose `name` table gives `name` as name id 6, else the first face with a variation named instance (`fvar`) whose PostScript name is `name`. The instance's axis values are not applied. At most `MAX_COLLECTION_FACES` faces of a file are looked at. A name no face has makes a fallback unreadable (it is skipped, as a file `load` refuses is) and a primary an error. `Debug` of a `FaceName` prints the variant and an index, never the name; `Debug` of a `ChainFont` prints the length of the file name, the face and the number of tags.

`load` gets a file name exactly as `ChainFont::file` has it and returns its bytes (`Vec<u8>` or `FontData`), or `None` when the file is missing. The caller decides where files live and which names it accepts.

Errors: `BadFontList` when the primary file cannot be read or its name names no face; `BadFont` when that font does not parse. The caller then falls back to `FontCollection::single`.

Example, a Latin font and then a Japanese one:

```rust
let font = |file: &str, langs| ChainFont::new(file.to_owned(), FaceName::Index(0), langs);
let japanese = font("japanese.ttf", vec!["ja".to_owned()]);
let load = |file: &str| match file {
    "latin.ttf" => Some(LATIN.to_vec()),
    "japanese.ttf" => Some(JAPANESE.to_vec()),
    _ => None,
};
let fonts = FontCollection::from_chain(font("latin.ttf", vec![]), vec![japanese], None, load)?;
let painter = TextPainter::with_collection(fonts);
```

### `FontCollection::single`

One font and no fallback. Characters it lacks draw as its `.notdef` glyph (usually a box).

### `FontCollection::read_in_background`

Moves fallback reads to a worker thread named `font-reader`, so the UI thread never waits for a font file (the CJK collection alone is about 32 MB). While a needed file is being read, the cluster is drawn with the primary font (or its `.notdef`). After each answer the worker calls `notify` on its own thread. The host then calls `poll` (through `TextPainter::poll_fonts`) on the UI thread and, when it returns true, lays every text out again.

- Does nothing for a `FontCollection::single`, or when called a second time.
- Returns `TextError::Io` when the thread cannot be started. The loader is gone then: fallback fonts are never read, and text the primary font lacks draws as `.notdef`.
- The worker keeps the file it read last for 2 seconds (`RECENT_HOLD`, internal) so that the faces of one `.ttc` are read once, then lets it go. With nothing held it sleeps until asked.
- The characters sent to the worker are wiped after the scan. Text laid out with `TextStyle::sensitive` sends no characters at all.

### `FontCollection::poll` and `FontCollection::is_pending`

`poll` takes the worker's answers and returns true when any arrived (lookups may now pick other fonts). It is cheap and returns false without a worker. If the worker thread has died, `poll` marks every pending font as missing, stops asking, and returns true.

`is_pending` is true while the worker still owes an answer. A host that draws only on demand keeps a frame scheduled (or waits for `notify`) until it is false.

## Weights: the `weight` module

```rust
pub const REGULAR: u16 = 400;
pub const BOLD: u16 = 700;
pub const MIN: u16 = 1;
pub const MAX: u16 = 1000;
```

Font weight as CSS and OpenType number it. `REGULAR` is `TextStyle`'s default. Weights below `MIN` count as `MIN`, above `MAX` as `MAX`. These constants are reached as `framebind_text::weight::BOLD` and so on; they are not re-exported at the root.

How a weight is applied:

- A face with a `wght` variation axis is set to the weight, for shaping (advances change) and rasterising (outlines change). This holds for `glyf` and `CFF2` outlines. The face must have an `HVAR` table, and an `avar` map for the axis, if there is one, must follow the specification; otherwise the face counts as one without the axis.
- A face without one keeps its advances and outlines, and is emboldened synthetically when the weight is 600 or more and at least 200 above what the face reaches, as Android does. The outline grows by a 24th of the font size in all.
- Colour glyphs never change weight.

## Shaping

### `shape`

```rust
pub fn shape(font: &Font, text: &str, px: f32) -> Vec<ShapedGlyph>
```

Shapes `text` at `px` pixels per em and the regular weight with one font. There is no fallback: every glyph has font id 0, and characters the font lacks come back as glyph 0 (`.notdef`). The direction is guessed from the text, as HarfBuzz does. A font retired by a panic ([`Font`](#font)) or empty text yields no glyphs. Use it for measuring or tests; real text goes through `TextPainter::layout`.

### `ShapedGlyph`

```rust
#[derive(Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ShapedGlyph {
    pub id: u16,
    pub x: f32,
    pub y: f32,
    pub font: u32,
}
impl Debug for ShapedGlyph; // prints `ShapedGlyph { .. }`
```

Its `Debug` prints no field: a glyph id maps back to the character it draws, and a glyph cannot know whether its text was a secret.

| Field | Meaning |
| --- | --- |
| `id` | Glyph id in its font. |
| `x` | Pen x in px, relative to the start of the run (in a `TextLine`: to the line start), including the glyph's own offset. |
| `y` | Pen y in px, y growing downwards, relative to the run start (in a `TextLine`: to the baseline). |
| `font` | Which font of the `FontCollection` the id belongs to; 0 is the primary font. |

## Style and layout

### `TextStyle`

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextStyle {
    pub size: f32,
    pub line_height: f32,
    pub max_lines: Option<u32>,
    pub editable: bool,
    pub sensitive: bool,
    pub weight: u16,
}

impl TextStyle {
    pub fn new(size: f32) -> Self;
    pub fn with_size(self, size: f32) -> Self;
    pub fn with_line_height(self, line_height: f32) -> Self;
    pub fn with_max_lines(self, max_lines: Option<u32>) -> Self;
    pub fn with_editable(self, editable: bool) -> Self;
    pub fn with_sensitive(self, sensitive: bool) -> Self;
    pub fn with_weight(self, weight: u16) -> Self;
}
impl Default for TextStyle;
```

The style for `TextPainter::layout`. It is `#[non_exhaustive]`, so outside this crate you cannot write a struct literal (not even with `..TextStyle::default()`): build it with `TextStyle::new` or `TextStyle::default()` and the `with_` methods, then read or assign fields. Each `with_` method returns a copy with one field set.

| Field | Default | Meaning and rules |
| --- | --- | --- |
| `size` | `16.0` | Font size in the caller's units; physical px when you call `TextPainter::layout` directly. `framebind-core` lays out at dp × scale × font scale. Clamped to at most 8,192 (`MAX_PX`, internal). A size that is not finite and positive lays out nothing: the layout has no lines and `px()` is 0. |
| `line_height` | `1.3` | Line height as a multiple of `size`. Held to 0.5..=10. NaN or a negative value counts as 1. |
| `max_lines` | `None` | Cut the text after this many lines and end the last one with `…`. `Some(0)` counts as 1. Ignored when `editable`. |
| `editable` | `false` | Lay out for editing: a trailing hard break adds an empty last line (so a caret after `"abc\n"` has a line), and `max_lines` and the ellipsis are ignored. |
| `sensitive` | `false` | The text is a secret. The painter keeps nothing of it after the layout (no paragraph cache entry) and sends none of it to the font reading thread. Costs a reshape of every paragraph on every layout. When the layout begins, the paragraphs and chunks a plain layout of the same text cached (at any size or weight, before the text turned secret) are evicted and wiped: one hash lookup per paragraph and chunk. A style that stops being sensitive makes later layouts plain and cacheable again. The returned `TextLayout` wipes itself when it drops ([`TextLayout`](#textlayout)), and the painter's working copies (each paragraph's glyphs, clusters, grapheme boundaries, break opportunities and positions, and each chunk's run) are wiped before `layout` returns. Not reached, and wiped only when the app's global allocator zeroes what it frees: what harfrust keeps that its API does not reach (a digest and a glyph set, and a run that outgrows the room its sensitive buffer was given, twice the text and 8 items; the buffer itself is zeroed over that room, before each run and when the layout returns); each font's run before a paragraph's runs are joined, and the itemiser's run ranges; the byte offsets where the paragraphs and the chunks of a long paragraph end; the old blocks a list leaves when it grows during the layout (for example the line list, a paragraph's boundary lists, a joined run); on a panic mid-layout, the working lists and runs of the paragraph being measured; and layouts made before the text turned secret (`framebind-core` drops them at once when it turns). A wiped list keeps its capacity, so the freed blocks' sizes still show the text's length in glyphs and caret stops, and its line count. Text that is not marked sensitive is cached, and wiped by `TextPainter::clear_text_caches`. |
| `weight` | `400` (`weight::REGULAR`) | Font weight, held to 1..=1000. See [Weights](#weights-the-weight-module). `framebind-core` adds the system bold-text adjustment before it calls in. |

```rust
let style = TextStyle::new(32.0).with_max_lines(Some(2)).with_weight(framebind_text::weight::BOLD);
let layout = painter.layout("Hello, world", &style, Some(300.0));
```

### Line breaking

`TextPainter::layout` works like this:

1. Split the text into paragraphs at mandatory breaks (UAX #14: `\n`, `\r\n`, `\r` and the other hard breaks).
2. Shape each paragraph once, one shaping run per font and script (Latin and Cyrillic in one font are two runs, each shaped as its own script; digits, punctuation and emoji take the script of the text before them). A paragraph over 4,096 bytes (`CHUNK_BYTES`, internal) is shaped in chunks cut at break opportunities, so an edit in one long line reshapes one chunk.
3. Record an x position for every grapheme boundary.
4. Choose lines greedily: each line ends at the last allowed break opportunity (UAX #14) that fits `max_width`. Trailing spaces do not count toward the width. A word wider than the line is broken at the last grapheme that fits, and a line always holds at least one grapheme.
5. With `max_lines`, the last allowed line is cut and ends in `…`; a space before the ellipsis is dropped (`word…`). If even `…` does not fit, the line is the ellipsis alone and is wider than `max_width`.

Rules and limits:

- Left to right only. Right-to-left text is shaped but laid out left to right; there is no bidi (R-CORE-18).
- Kerning and ligatures are not recomputed across a line end, and there is none across a font change.
- An empty text is one empty line. A trailing hard break adds an empty line only when `editable`.
- Line height comes from the primary font's metrics, so a line keeps its height whatever falls back.
- Shaped paragraphs are cached by text, size and weight, and serve any width. The cache keeps about 256 K grapheme boundaries from earlier frames (`MAX_CACHED_BOUNDS`, internal), plus whatever the current frame used. A change of fonts (`poll_fonts` true) clears it.

### `TextLayout`

```rust
#[derive(Clone, PartialEq)]
pub struct TextLayout {
    pub lines: Vec<TextLine>,
    pub width: f32,
    pub height: f32,
    pub truncated: bool,
    pub line_px: f32,
    /* private: px, weight, sensitive */
}
impl Drop for TextLayout; // wipes a sensitive layout
impl Debug for TextLayout; // counts and sizes; only the style of a sensitive layout

impl TextLayout {
    pub fn px(&self) -> f32;
    pub fn weight(&self) -> u16;
    pub fn line_range(&self, line: usize) -> Range<usize>;
    pub fn caret(&self, byte: usize) -> CaretBox;
    pub fn offset_at(&self, x: f32, y: f32) -> usize;
    pub fn selection_rects(&self, range: Range<usize>) -> Vec<[f32; 4]>;
}
```

Measured, wrapped text. All values are in layout px, with the origin at the layout's top-left corner. You cannot build one outside the crate (it has private fields); get it from `TextPainter::layout`.

A layout of `TextStyle::sensitive` text wipes itself when it drops: each line's byte range, width and baseline, its glyphs (ids, positions and font indices) and its caret stops are overwritten, each list up to its capacity, the layout's width and height too, and `truncated` is cleared. Lines are built straight into the flagged layout, so a panic mid-layout drops them with this wipe. A plain layout's drop only reads that flag and allocates nothing. A clone is a copy that wipes itself; a layout shared through `Rc` is wiped once, when the last `Rc` goes. A field you clone, take or truncate out of a layout before it drops is yours to wipe. What the wipe does not reach is in the `sensitive` row of [`TextStyle`](#textstyle).

Because of the `Drop`, a field cannot be moved out of a layout: `let lines = layout.lines;`, or a destructuring by value, fails with E0509. Clone the field (`layout.lines.clone()`), or take it with `std::mem::take(&mut layout.lines)` from a layout you own mutably. Two layouts are equal only when both or neither are sensitive, so compare a sensitive layout with a plain one by its fields (`a.lines == b.lines`).

`Debug` never prints a glyph, a byte range, a position or a caret stop. A plain layout prints counts and sizes: `TextLayout { lines, glyphs, carets, width, height, truncated, line_px, px, weight, sensitive: false }`, where `lines`, `glyphs` and `carets` are counts. A sensitive layout prints only `TextLayout { sensitive: true, line_px, px, weight, .. }`, since its counts and its width measure the secret. `TextLine`, `ShapedGlyph` and `CaretBox` cannot know whether their text was a secret, so their `Debug` prints no field. A failed `assert_eq!` on layouts prints the same.

| Field | Meaning |
| --- | --- |
| `lines` | The lines, top to bottom. |
| `width` | The widest line's width, trailing spaces excluded. |
| `height` | `lines.len()` × `line_px`. |
| `truncated` | True when `max_lines` cut the text. |
| `line_px` | Height of one line box: `px` × the clamped `line_height`. |

| Method | What it does |
| --- | --- |
| `px` | The size the glyphs were shaped at, after clamping. The rasteriser needs it. |
| `weight` | The weight the glyphs were shaped at, after holding it to 1..=1000. |
| `line_range` | Byte range of `line`; an index past the end is clamped to the last line; `0..0` for a layout without lines. |
| `caret` | Where to draw the caret at `byte`. A byte between caret stops rounds down to the stop before it. A byte at a soft wrap belongs to the start of the next line (downstream affinity). A byte past the end acts as the end. A layout without lines gives an all-zero box. |
| `offset_at` | The byte offset nearest the point (`x`, `y`). `y` picks the line, clamped to the first and last. `x` picks the nearest stop on it; an `x` past either end (infinite included) gives the first or last stop, and NaN counts as 0. On a soft-wrapped line the stop shared with the next line is skipped, so a tap past the end of a line stays on that line. Returns 0 for a layout without lines. |
| `selection_rects` | One `[x, y, w, h]` box per line that `range` touches, as tall as the line box. A line whose hard break lies inside the range gets an extra quarter em of width, so a selected empty line still shows. |

### `TextLine`

```rust
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct TextLine {
    pub range: Range<usize>,
    pub width: f32,
    pub baseline: f32,
    pub glyphs: Vec<ShapedGlyph>,
    pub carets: Vec<(usize, f32)>,
}
impl Debug for TextLine; // prints `TextLine { .. }`
```

| Field | Meaning |
| --- | --- |
| `range` | Byte range in the source text, without the hard-break character. When the line ends in an ellipsis, the ellipsis is not part of it. |
| `width` | Width without trailing spaces. |
| `baseline` | Distance from the top of the layout to this line's baseline. |
| `glyphs` | Glyphs with `x` relative to the line start and `y` relative to the baseline. |
| `carets` | Caret stops: a byte offset and its x relative to the line start, one for each grapheme boundary from `range.start` to `range.end` inclusive. A boundary inside a ligature has no stop. On a soft-wrapped line the last stop has the same offset as the next line's first. |

### `CaretBox`

```rust
#[derive(Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct CaretBox {
    pub x: f32,
    pub top: f32,
    pub bottom: f32,
    pub line: usize,
}
impl Debug for CaretBox; // prints `CaretBox { .. }`
```

Returned by `TextLayout::caret`. Its `Debug` prints no field: the caret's x measures the text before it. Re-exported at the root as `framebind_text::CaretBox` (also reachable as `framebind_text::wrap::CaretBox`).

| Field | Meaning |
| --- | --- |
| `x` | Caret x in layout px. |
| `top` | Top of the caret's line box. |
| `bottom` | Bottom of the line box (`top + line_px`). |
| `line` | Index of the line in `TextLayout::lines`. |

## The painter: `TextPainter`

```rust
pub struct TextPainter { /* private */ }
```

Shapes and lays out text, rasterises glyphs into the atlases, and pushes pixel-aligned glyph quads into a `Scene`. Ordinary glyphs go to the grey atlas and are tinted with the text colour. Colour glyphs (emoji) go to a colour atlas, made on the first one; only the text colour's alpha applies to them. Glyph x positions use 4 sub-pixel buckets; colour bitmaps use one.

A host's per-frame duties, in order:

1. `begin_frame(draws)` once per frame, before drawing: it ages both atlases and sets how many new glyphs the frame draws ([below](#new-glyphs-over-several-frames)).
2. `poll_fonts()` before layout; when true, drop every cached layout and lay out again.
3. Build the scene with `layout` and `draw_text_layout` (or `draw_layout`, `draw`, `draw_icon`).
4. Compare `atlas_generation()` before and after building; if it changed, build the scene once more.
5. Hand `take_uploads()` to the renderer. After the GPU textures are recreated, call `reupload_all()` first.
6. Check `emoji_without_color()` and log one warning when it is true.
7. Draw another frame while `owes_glyphs()` is true.

### `TextPainter` constructors

```rust
pub fn new(font: Font) -> Self;
pub fn with_atlas(font: Font, initial: u32, max: u32) -> Self;
pub fn with_collection(fonts: FontCollection) -> Self;
```

| Constructor | Fonts | Grey atlas side |
| --- | --- | --- |
| `new` | One font, no fallback | Starts at 1,024 px, grows to 2,048 px |
| `with_atlas` | One font, no fallback | Starts at `initial`, grows to `max`. A `max` of 0 counts as 1; `initial` is held to 1..=`max`. |
| `with_collection` | The `FontCollection` | Starts at 1,024 px, grows to 2,048 px |

The colour atlas starts at 512 px (1 MiB of RGBA) and grows to 1,024 px (4 MiB) in every case.

```rust
// crates/framebind-android/src/host/mod.rs: the Android host.
let app = spec.build(TextPainter::with_collection(fonts));
```

### `TextPainter` layout and drawing

```rust
pub fn layout(&mut self, text: &str, style: &TextStyle, max_width: Option<f32>) -> TextLayout;
pub fn draw_layout(&mut self, scene: &mut Scene, layout: &TextLayout, origin: (f32, f32), color: Rgba);
pub fn draw(&mut self, scene: &mut Scene, text: &str, origin: (f32, f32), px: f32, color: Rgba);
pub fn draw_icon(&mut self, scene: &mut Scene, icon: &IconData, rect: Rect, color: Rgba) -> Option<IconProblem>;
pub fn draw_layout_scaled(&mut self, scene: &mut Scene, layout: &TextLayout, origin: (f32, f32), scale: f32, color: Rgba);
pub fn draw_icon_scaled(&mut self, scene: &mut Scene, icon: &IconData, rect: Rect, scale: f32, color: Rgba) -> Option<IconProblem>;
pub fn draw_text_layout(&mut self, scene: &mut Scene, layout: &TextLayout, origin: (f32, f32), scale: f32, color: Rgba, turn: &mut TextTurn);
pub fn draw_field_layout(&mut self, scene: &mut Scene, layout: &TextLayout, origin: (f32, f32), scale: f32, color: Rgba, turn: &mut TextTurn);
```

| Method | What it does |
| --- | --- |
| `layout` | Lays `text` out in lines (see [Line breaking](#line-breaking)). All sizes are px. `max_width` of `None`, NaN or infinity means no wrapping; a negative width counts as 0. |
| `draw_layout` | Draws a layout with its top-left corner at `origin` (px). A non-finite origin draws nothing. A line wholly outside the scene's clip is skipped: its glyphs are not looked up or rasterised. The line's box spans its start, its width and its glyphs' positions, grown by 4 font sizes on every side; ink reaching further than that out of its line is drawn only while the box meets the clip. With no clip pushed every line is drawn. `draw_layout_scaled` does the same. |
| `draw` | Shapes and draws one line of `text` at the regular weight, its baseline-left corner at `origin`. No wrapping, no cache. |
| `draw_icon` | Draws an icon tinted with `color` (see [Icons](#icons)). |
| `draw_layout_scaled` | `draw_layout` drawn `scale` times as large about `origin`: each glyph quad is `origin + scale * (the quad the layout puts at (0, 0))` with its size times `scale`, and its atlas rectangle unchanged, so the raster is sampled whole. The glyph keys come from the layout alone (the sub-pixel offset is the layout's, not the origin's), so nothing is laid out or rasterised again as `scale` or `origin` change. A `scale` of exactly 1 is `draw_layout`, byte for byte, so the origin's own sub-pixel offsets pick the glyph keys there and a glyph may move by under a pixel and make a raster of its own at the frame where a scale reaches 1. A non-finite origin, or a `scale` that is not finite or not above 0, draws nothing. |
| `draw_icon_scaled` | `draw_icon` into a `rect` that is already drawn `scale` times as large: the mask is the one for the shorter side of `rect` divided by `scale`, so it is the same for every step of an animated scale; its quad is the mask's size times `scale`, centred in `rect`, not snapped to whole pixels. A `scale` of exactly 1 is `draw_icon`, byte for byte, so the quad is on whole pixels there and may move by under a pixel at the frame where a scale reaches 1; a `scale` that is not finite or not above 0 draws nothing and returns `None`. |

| `draw_text_layout` | `draw_layout_scaled` for a text that is drawn frame after frame, with the `TextTurn` the caller keeps beside it: under a frame's budget it says whether the text may go first ([below](#new-glyphs-over-several-frames)). |
| `draw_field_layout` | `draw_text_layout` for a field that is edited: under a frame's budget a line is drawn with the glyphs it has. |

Glyphs that do not fit in a full atlas are skipped for that frame and tried again later: in frames with a budget for new glyphs when the atlas may have room for them, else after 2 frames for grey glyphs, 60 for colour glyphs, sooner if the atlas repacks or is uploaded again.

Example, adapted from the tests in `crates/framebind-text/src/layout/mod.rs`:

```rust
let mut scene = Scene::default();
let layout = painter.layout("Hi \u{1F600}!", &TextStyle::new(24.0), None);
painter.draw_layout(&mut scene, &layout, (5.0, 5.0), Rgba(10, 20, 30, 255));
let uploads = painter.take_uploads(); // hand these to the renderer
```

### New glyphs over several frames

```rust
#[non_exhaustive]
pub enum FirstDraws { All, Window, Frame }

pub struct TextTurn { /* private */ } // Clone, Copy, Debug, Default

pub fn begin_frame(&mut self, draws: FirstDraws);
pub fn owes_glyphs(&self) -> bool;
```

A glyph is rasterised on the thread that draws, the first time it is seen. `begin_frame` says how many new ones the frame may draw ([D-TEXT-13](../decisions.md#d-text-13)):

| `FirstDraws` | New glyphs | For |
| --- | --- | --- |
| `All` (default) | All of them | Tests, tools, a painter used on its own |
| `Frame` | Until about 1.5 ms of work (Apple M4) is spent | Any frame of an app |
| `Window` | Until about 8 ms is spent | A frame in which all of the window's text is new: the first, a new text size, a return from the background |

- The work is counted, not timed, so the same frames give the same scenes on every device. The last glyph started may pass the budget. Icons count and never wait, so a frame with many new ones may draw no glyph.
- **A line appears whole or not at all.** One that needs a glyph after the budget is spent is left out of the scene, and `owes_glyphs` is true: draw the same text in the next frame. The layout, its size and its caret positions do not wait.
- **Who goes first.** Lines come in the order they are drawn. Two kinds of text drawn with `draw_text_layout` or `draw_field_layout` go on when the budget is spent, until about 0.5 ms more is, which they share: one that was on screen in the frame before, with no line left out, and has at most 64 glyphs, so a label whose letters or weight change stays; and the last drawn of the texts that waited in the frame before, so the `n` texts of a dialog over a page that fills are there in frame `n + 1` at the latest, if none needs more than that alone. Keep one `TextTurn` for each text, `TextTurn::default()` at first, and pass the same one every time; it holds counts, 4 bytes.
- **A field that is edited** (`draw_field_layout`) shows the glyphs it has, and counts as on screen from its first frame.
- A letter that the atlas has at another of the 4 sub-pixel positions is drawn from there, less than a pixel off, until its own is drawn: a line that slides sideways stays, also while a full atlas is packed again. While lines wait it leaves them the budget. In an atlas that is full of glyphs in use it can stay there.
- A glyph that cannot come holds no line and asks for no frame: a blank one, one of a retired font.
- **A glyph the atlas has no room for** holds its line while some may come: the glyphs of a page that went keep theirs for two frames. After that it holds none, and is tried again only when the atlas was packed again: `begin_frame` does that if the frame before lacked room, and the atlas holds glyphs that two frames did not use or can be packed more tightly.
- Glyphs whose pen is more than 4 font sizes outside the clip are not looked at, so a long line costs what shows of it.
- **When `owes_glyphs` is false, every glyph is drawn but those the atlas has no room for.** It becomes false if the same text is drawn each frame: each of those frames draws a glyph, finds that one has no room, or lets the ones of an earlier page go.
- A text whose font size changes from frame to frame needs new glyphs in each; a long one loses its lower lines while it moves. Draw it at one size with another `scale` (`Transform::scale` in `framebind-core`), which needs none.

`framebind-core`'s `App` does this for an app: `App::set_first_draws_bounded`, which the hosts turn on.

### `TextPainter` atlases and uploads

```rust
pub fn atlas(&self) -> &GlyphAtlas;
pub fn atlas_mut(&mut self) -> &mut GlyphAtlas;
pub fn color_atlas(&self) -> Option<&GlyphAtlas>;
pub fn atlas_generation(&self) -> u64;
pub fn take_uploads(&mut self) -> Vec<TextureUpload>;
pub fn reupload_all(&mut self);
```

| Method | What it does |
| --- | --- |
| `atlas` | The grey atlas. |
| `atlas_mut` | The grey atlas, mutable. Its `begin_frame` also ages the colour atlas, but renews no budget for new glyphs: call `TextPainter::begin_frame`. |
| `color_atlas` | The colour atlas, once a colour glyph has been drawn; `None` before. |
| `atlas_generation` | Changes whenever either atlas moves or drops entries. Compare before and after building a scene. |
| `take_uploads` | The queued uploads of both atlases as `framebind_render::backend::TextureUpload`s, each marked with its texture (`Atlas::Grey` or `Atlas::Color`). |
| `reupload_all` | Queues both atlases again in full. Call whenever the GPU textures are recreated. Also gives glyphs that did not fit a fresh try. |

### `TextPainter` caches, secrets and fonts

```rust
pub fn clear_text_caches(&mut self);
pub fn clear_glyphs(&mut self);
pub fn wipe(&mut self);
pub fn cached_paragraphs(&self) -> usize;
pub fn poll_fonts(&mut self) -> bool;
pub fn fonts_pending(&self) -> bool;
pub fn emoji_without_color(&mut self) -> bool;
```

| Method | What it does |
| --- | --- |
| `clear_text_caches` | Wipes and drops every shaped paragraph kept from earlier layouts, and frees the table of text hashes that found them. They hold copies of the text. It also drops the shape plans of every font of the painter's collection, whose scripts tell what kinds of text were shaped; a font held outside the collection keeps its own. The shaper's kept buffer is zeroed over the items it held, then replaced. `framebind-core`'s `App::clear_text_caches`, which a host calls under memory pressure, calls `wipe`; `wipe` calls it on lock, sign-out and the move to the background. Layouts the host keeps are its own to drop. |
| `clear_glyphs` | Forgets every glyph and icon and wipes both atlases, which go back to their initial size, with a clear queued for each GPU texture. The tables keyed by the glyphs and icons drawn (and by the glyphs that did not fit) are freed, not cleared: a cleared table keeps its keys in memory. The set of glyphs drawn is a fingerprint of the text shown. The outline rasteriser's kept points, verbs and working memory, which hold the last glyph's outline, are overwritten and freed, and so is the grid outlines are filled in, which holds only zeros after each fill. The generation changes. |
| `wipe` | `clear_text_caches`, then `clear_glyphs`, then each font's model parsed again, which frees the caches harfrust keeps in it (the last code points and glyphs it shaped) and the weight instances, built again by the next layout (about 2 us a font, then 12 to 390 us for the first layout after it, in release on one Mac): the one call for what a lock, a sign-out or the move to the background drops of the text. The next frame lays out and rasterises what it draws again. `framebind-core`'s `App::clear_text_caches` and `App::wipe_sensitive` call it. |
| `cached_paragraphs` | How many shaped paragraphs and chunks `clear_text_caches` would drop. A count only, for tests. |
| `poll_fonts` | Takes the font reading thread's answers (`FontCollection::poll`). True when any arrived: every layout made before is stale. Call once a frame, before layout. Always false without the thread. |
| `fonts_pending` | Whether the font reading thread still owes an answer (`FontCollection::is_pending`). |
| `emoji_without_color` | True once, the first time it is called after a `COLR` glyph could not be painted and had no outline to fall back on (so an emoji is missing). False otherwise. A glyph that falls back to its outline is not reported. |

## The atlas

### `GlyphAtlas`

```rust
pub struct GlyphAtlas { /* private */ }

impl GlyphAtlas {
    pub fn bytes_per_pixel(&self) -> u32;
    pub fn max_size(&self) -> u32;
    pub fn size(&self) -> u32;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn generation(&self) -> u64;
    pub fn begin_frame(&mut self);
    pub fn take_uploads(&mut self) -> Vec<AtlasUpload>;
}
```

A square atlas: a shelf packer with least-recently-used eviction, a CPU copy of its pixels, and the queue of uploads for the GPU texture. Every entry has an empty pixel on all four sides inside the atlas (a cell is one pixel wider and taller than its bitmap, and the cells start one pixel in from the top and left), so neighbours never touch and the first entry is at (1, 1). A glyph drawn scaled is read with a linear filter, which reads one pixel past its entry's edge: that pixel is always an empty one. `TextPainter` owns two (a grey one, and a colour one made on the first colour glyph) and is the only writer: outside this crate an atlas is reached through `TextPainter::atlas`, `atlas_mut` and `color_atlas`, read, aged with `begin_frame`, and drained with `take_uploads`. To queue it again in full or wipe it, call `TextPainter::reupload_all` or `TextPainter::clear_glyphs`. You need this type directly only in a host or a test.

| Method | What it does |
| --- | --- |
| `bytes_per_pixel` | 1 (grey: one coverage byte per pixel) or 4 (colour: straight, not premultiplied, sRGB RGBA). |
| `max_size` | The largest side it may grow to, px. |
| `size` | The current side, px. |
| `len` / `is_empty` | Number of cached glyphs and icons, blank ones included. |
| `generation` | Changes when existing entries move or are dropped (repack after eviction, `TextPainter::clear_glyphs`). Growing keeps positions and does not change it. |
| `begin_frame` | Advances the LRU clock. `TextPainter::begin_frame` calls it, so call that once per frame before drawing, not this. |
| `take_uploads` | Takes the queued uploads. The caller owns their bytes from then on. |

A new atlas queues a `Resize` first, which is how the backend learns its size. `TextPainter::reupload_all` discards (and wipes) the queued uploads and queues the whole atlas again (`Resize` plus one full `Region`). `TextPainter::clear_glyphs` forgets every entry, wipes the CPU pixels and the queued regions, queues an `AtlasUpload::Clear` (preceded by a `Resize` when needed), goes back to the initial size and changes the generation.

How room is found: pack; else evict entries not used in the last two frames and repack the rest (generation changes, one full region is queued); else double the side up to `max` (the queued regions go, and one `Resize` and one region with the atlas as it was take their place: the new texture starts as zeros); else, at `max`, repack what is there, with a cell kept for each of the bitmaps that found no room (64 at most), when that makes room. Under a painter with a budget for new glyphs an atlas at `max` evicts and repacks only at the start of the next frame, before anything is drawn. When the queued regions add up to more than two copies of the atlas, they collapse into one full region, so the queue stays under three atlas copies.

Wiping: every pixel buffer the atlas lets go of (refused bitmaps, dropped uploads) is wiped (the old pixels after a growth are the queued region, and after a repack the new ones are written over them, for the upload), and so are the pixels and queued regions when the atlas is dropped.

### `AtlasUpload`

```rust
#[non_exhaustive]
pub enum AtlasUpload {
    Resize(u32),
    Region { x: u32, y: u32, w: u32, h: u32, data: Vec<u8> },
    Clear,
}
impl Debug for AtlasUpload; // a region prints `Region { w, h, len, .. }`
```

Its `Debug` prints sizes only: a region's width, height and byte length, never its place or its pixels. `#[non_exhaustive]`: a `match` on it outside `framebind-text` needs a wildcard arm.

| Variant | Meaning |
| --- | --- |
| `Resize(side)` | The atlas is now `side` × `side`. The texture starts as zeros. After a grow a `Region` with the atlas as it was follows; after a collapsed queue or a new texture, a full `Region`; after a clear, a `Clear`. |
| `Region { x, y, w, h, data }` | Replace this rectangle with `data` (`w × h × bytes_per_pixel` bytes). |
| `Clear` | Every pixel is now zero; sent instead of a full region of zeros. |

`TextPainter::take_uploads` converts these into `framebind_render::backend::TextureUpload`.

## Icons

An icon is a vector outline rasterised once per size into the grey atlas as an 8-bit coverage mask, then drawn like a glyph and tinted with a colour. The bundled set is `framebind_widgets::icons` (Lucide).

### `IconData`

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct IconData {
    pub name: &'static str,
    pub view_box: f32,
    pub paths: &'static [&'static str],
    pub stroke: Option<f32>,
}

impl IconData {
    pub const fn new(name: &'static str, view_box: f32, paths: &'static [&'static str], stroke: Option<f32>) -> Self;
}
```

| Field | Meaning |
| --- | --- |
| `name` | For tests and debugging only. Never shown, and not what tells icons apart. |
| `view_box` | Side of the square view box the paths are drawn in, from (0, 0). 24 for Lucide. |
| `paths` | SVG path data (`d` attributes), each starting with a move. |
| `stroke` | `Some(width)`: stroked `width` view-box units wide, with round caps and joins; the width must be positive, finite and at most `view_box`. `None`: filled with the non-zero winding rule, each path over the ones before. |

The struct is `#[non_exhaustive]`: outside the crate build it with `IconData::new`, which is a `const fn`, so icons are compiled-in constants. An icon that is never used is not in the binary.

```rust
// The shape of every generated icon in crates/framebind-widgets/src/icons/mod.rs:
pub const CHECK: IconData = IconData::new("check", 24.0, &["M20 6 9 17l-5-5"], Some(2.0));
```

Path format: every command of SVG 1.1 (`M L H V C S Q T A Z`, absolute and relative), implicitly repeated argument groups, arc flags written `0` or `1`, numbers with or without exponents. The first command must be a move. A command after a close starts a new subpath at the closed one's start.

Identity: two icons are the same when their view box, stroke and path data are equal, whatever their `name`. Two crates may each define a "check" with different outlines; they get separate atlas entries. A copy of the same constant in another crate shares entries.

Limits (an icon past any of them is `Malformed`):

| Limit | Value |
| --- | --- |
| Path commands per icon, across its paths (arcs count as the curves they become) | 4,096 (`MAX_ICON_COMMANDS`, internal) |
| Bytes of path data per icon, checked before parsing | 64 KiB (`MAX_ICON_PATH_BYTES`, internal) |
| Points | Finite, and no further than one mask side outside the mask |
| `view_box`, `stroke` | Positive and finite; stroke at most `view_box` |

Mask size: `TextPainter::draw_icon` uses a square mask as wide as the rect's shorter side, rounded, then up to an even number (an animated size makes at most one mask per 2 px), centred in the rect on whole pixels. A rect that is not finite, or under half a pixel, draws nothing. A mask larger than a quarter of the atlas's `max_size` (512 px with the default 2,048 px atlas) is refused as `TooBig`. The painter keeps ids for at most 1,024 icons (`MAX_ICONS`, internal); past that its tables start over.

### `IconProblem`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum IconProblem {
    TooBig,
    Malformed,
}

impl IconProblem {
    pub fn kind(self) -> &'static str;
}
```

| Variant | `kind()` | When |
| --- | --- | --- |
| `TooBig` | `"IconTooBig"` | Its mask would be larger than a quarter of the atlas's largest side. |
| `Malformed` | `"IconMalformed"` | Its path data does not parse or breaks a limit above, or its view box or stroke width is not a positive, finite size. |

`draw_icon` returns a problem the first time it happens for an icon, then `None` for that problem on later calls, whatever the size; it draws nothing and keeps nothing in the atlas for that icon. A malformed icon is never parsed again. `kind()` is a fixed name for a warning log, never the icon's data. `framebind-core` reports each one once.

## Colour emoji

Colour glyphs are drawn from, in this order of preference within one font: colour bitmaps (`sbix`, or `CBDT` with `CBLC`), then `COLR` with a `CPAL` palette, then the plain outline. The `COLR` version is chosen for each glyph: its version 1 paint graph where it has one that reads, else its version 0 layers. Colour bitmaps with 32-bit pixels are drawn as well as PNGs.

- Font choice: a grapheme that asks for emoji presentation (an Emoji_Presentation character, a regional-indicator pair, or a character with VS16) tries the emoji families (`lang="und-Zsye"`) before the primary font. The first one that has the whole cluster and can draw it in colour wins; an outline-only emoji font is used only when no colour one has it. Android 13 and later list the COLRv1 Noto Color Emoji first, and that is the one used.
- Spaces and punctuation next to an emoji go with the surrounding text's font, not the emoji font.
- `COLR` version 1 glyphs are painted on the CPU from read-fonts' walk of the paint graph, at the weight drawn (palette 0, premultiplied sRGB interpolation as browsers and Skia do). Limits, all internal: canvas side at most 1,023 px (`MAX_SIDE`), nesting depth 64 (`MAX_DEPTH`), 64 MiB of offscreen layers (`MAX_STACK_BYTES`), a paint budget (`MAX_PAINT_VISITS` = 4,096; `MAX_PAINT_CALLS` = 4 × that + 16), the outline bounds of grey glyphs (`MAX_OUTLINE_POINTS`, `MAX_OUTLINE_MEMORY_BYTES`) for every outline it clips to, 262,144 points for flattening one clip outline that leaves the canvas (`MAX_FLATTEN_POINTS`), 268,435,456 paint visits times canvas pixels (`MAX_PAINT_PIXELS`), and two budgets of work, for the glyph's outlines (`COLOR_OUTLINE_WORK`) and for the passes over its pixels (`COLOR_PASS_WORK`), its gradient stops included. An extend mode or composite mode the format does not define is pad or clear, as the `COLR` chapter asks. A graph past a limit, one read-fonts stops with an error, or one with a palette index past palette 0 is drawn from its outline.
- `COLR` version 0 layers are painted by the same painter, with palette 0 at the weight drawn, by rules of their own. Each layer's outline is drawn at the pixel size in 26.6 fixed point, unhinted, and rasterised y up. The glyph's box is the union of its layers' control boxes at that size, with the left edge rounded down, the bottom edge rounded up and the width and height rounded up, and no padding: up to just under 1 px of ink past the right or the bottom edge is cut. A font with colour bitmaps tries its `COLR` records, of either version, after its bitmaps. A glyph of more than 4,096 layers (`MAX_PAINT_VISITS`), a layer glyph with no outline, a layer outline past the outline bounds, layers past the glyph's budgets of work, or a palette index past palette 0 is drawn from its outline; a glyph whose layers cover nothing is blank.
- Colour bitmaps (`sbix`, or `CBDT` with `CBLC`) are decoded by the crate's own PNG decoder. The strike is the smallest that holds the glyph at or above the size drawn, truncated to whole pixels, else the largest. The bitmap is placed by its bearings: a `CBDT` bitmap's top left corner, an `sbix` bitmap's bottom left corner by its origin offset, and an `sbix` glyph of a font whose family name is "Apple Color Emoji", whose vertical offset is 0, 100 font units lower at the strike's size. It is scaled to the size drawn with a Mitchell filter, its sides and bearings truncated to whole pixels. The decoder reads 8-bit RGBA, RGB, grey and grey with alpha, and palettes of 1, 2, 4 and 8 bits with their transparency; it does not read 16-bit or interlaced images, grey under 8 bits, the colour key of a grey or RGB image, or colour space chunks. A strike's mask bitmaps and `EBDT` strikes are not drawn. Limits, all internal: 1 MiB of PNG (`MAX_STRIKE_PNG_BYTES`), 512 px a side (`MAX_STRIKE_SIDE_PX`, read from the strike's header and from the PNG's, which must agree), 1 MiB for the decoder's buffers (`MAX_STRIKE_DECODE_BYTES`), 64 DEFLATE blocks and one more per KiB of the image's inflated rows (`MAX_STRIKE_DEFLATE_BLOCKS`, `EXTRA_BLOCK_EVERY_BYTES`), 2,048 strikes and index subtables in the font (`MAX_STRIKE_TABLES`), no match past the window the zlib header names, and 1,023 px a side once scaled (`MAX_SIDE`, past which the glyph is not drawn, and its PNG is not decoded). A bitmap past a limit, or a PNG that does not decode (a chunk out of place, a CRC-32 or Adler-32 that differs, image data short of the image or past it), is drawn from the glyph's `COLR` records, else its outline, else it is missing. The decoded and scaled pixels are wiped once the bitmap is made.
- `COLR` layers with palette index 0xFFFF ("text colour") are painted opaque black, so colour glyphs look the same in every text colour; only the text colour's alpha applies.
- Colour glyphs never get synthetic bold and use one sub-pixel bucket.
- When a `COLR` glyph has neither colour nor an outline, it is missing and `TextPainter::emoji_without_color` turns true once.

## Editing

The editing model behind a text field: text, selection and the keyboard's composing range (the underlined word an IME is still working on). Two kinds of callers drive it:

- The keyboard (IME) speaks UTF-16 offsets and follows AOSP's `BaseInputConnection` rules. Every offset it sends is clamped and rounded, so no keyboard input can panic or produce invalid UTF-8.
- The field's own commands (hardware keys, Backspace, arrows, the field menu) work in UTF-8 bytes and whole graphemes.

A caret or selection end always sits on a grapheme boundary. A composing range sits on a char boundary, since keyboards compose inside a word.

### `DEFAULT_MAX_LEN_BYTES`

```rust
pub const DEFAULT_MAX_LEN_BYTES: usize = 1 << 20;
```

The most bytes a buffer holds (1 MiB) unless `EditBuffer::with_max_len` sets another limit.

### `CaretMotion`

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CaretMotion { Left, Right, WordLeft, WordRight, Start, End }
```

| Variant | Moves the caret |
| --- | --- |
| `Left` | One grapheme back, or to the start of a selection. |
| `Right` | One grapheme on, or to the end of a selection. |
| `WordLeft` | Past any whitespace and punctuation back, then to the start of one word. |
| `WordRight` | Past any whitespace and punctuation on, then to the end of one word. |
| `Start` | To the start of the text. |
| `End` | To the end of the text. |

`CaretMotion` is `#[non_exhaustive]`: a `match` on it outside `framebind-text` needs a wildcard arm.

### `EditBuffer`

```rust
pub struct EditBuffer { /* private */ }
```

A text field's text, selection (an anchor, the fixed end, and a focus, the moving end where the caret is drawn) and composing range.

Secret buffers (`new_secret`): the buffer wipes its bytes when they are replaced, before its `String` would reallocate, and when it drops; the keyboard sees one `•` per UTF-16 unit, never the text. This is best effort: a `String` you build from `text()`, `selected_text()` or `cut()` is yours to wipe. `text()`, `selected_text()` and `cut()` return the real text for a secret too; the field, not the buffer, decides never to offer Copy or Cut for one. A clone of a secret buffer is a secret buffer (`Clone` is written by hand: the copy has its own `String`, locked before the text is copied in). A secret buffer's `String` is also kept in RAM when a host installed a page lock ([Locked pages](#locked-pages)).

`Debug` prints only whether the buffer is secret (`EditBuffer { secret: true, .. }` or `EditBuffer { secret: false, .. }`): never the text, a position in it or a length. A plain buffer cannot know whether its field's kind makes it a secret, so it prints no length either.

#### `EditBuffer`: creating and reading

| Signature | What it does |
| --- | --- |
| `pub fn new(text: &str) -> Self` | A buffer holding `text`, cut to `DEFAULT_MAX_LEN_BYTES` on a grapheme boundary, caret at the end. |
| `pub fn new_secret() -> Self` | An empty secret buffer. |
| `pub fn make_secret(&mut self)` | Turns a plain buffer secret, keeping its text, selection, composing range and revision: the text moves into a new `String` and the old one is wiped. Does nothing on a secret buffer. `framebind-core` calls it on the buffer of a field of a secret kind, and `framebind-widgets` before a one-line secret field collapses a line break in a plain buffer. Copies the buffer made while it was plain (an earlier reallocation) are not reached. |
| `pub fn with_max_len(self, bytes: usize) -> Self` | Limits the buffer to `bytes`. Text already past the limit is cut on a grapheme boundary; selection and composing range are clamped. |
| `pub fn text(&self) -> &str` | The whole text. |
| `pub fn is_secret(&self) -> bool` | Whether it was made with `new_secret` or turned secret by `make_secret`. |
| `pub fn selection(&self) -> Range<usize>` | The selection in bytes, start before end; empty when it is just a caret. |
| `pub fn anchor(&self) -> usize` | The selection's fixed end, bytes. |
| `pub fn focus(&self) -> usize` | The selection's moving end (the caret), bytes. |
| `pub fn composing(&self) -> Option<Range<usize>>` | The composing range in bytes, if any. |
| `pub fn revision(&self) -> u64` | Changes on every text change (not on selection-only changes) and only grows. Unique across all buffers: equal revisions mean equal texts (one buffer is an unedited clone of the other). Use it as a cache key. |
| `pub fn selected_text(&self) -> &str` | The selected text, for Copy. |
| `pub fn grapheme_indices(&self) -> impl Iterator<Item = (usize, &str)>` | The graphemes with their byte offsets: the units the caret steps by and `masked` counts. |
| `pub fn word_starts(&self) -> impl Iterator<Item = usize>` | Byte offsets where words start, in order: where `CaretMotion::WordLeft` stops. |

#### `EditBuffer`: field commands (bytes and graphemes)

| Signature | What it does |
| --- | --- |
| `pub fn set_text(&mut self, text: &str)` | Replaces the whole text (cut to the limit). Caret to the end, composition ends. |
| `pub fn insert(&mut self, text: &str)` | Types `text` over the selection, as much of it as fits the limit, caret after it. Ends any composition. |
| `pub fn backspace(&mut self)` | Deletes the selection, or the grapheme before the caret. |
| `pub fn delete_forward(&mut self)` | Deletes the selection, or the grapheme after the caret. |
| `pub fn move_caret(&mut self, m: CaretMotion, extend: bool)` | Moves the caret. With `extend` the anchor stays and the selection grows or shrinks. |
| `pub fn set_caret(&mut self, byte: usize)` | Caret at `byte`, rounded down to a grapheme boundary and clamped. |
| `pub fn select(&mut self, anchor: usize, focus: usize)` | Selects `anchor` to `focus`, each rounded down to a grapheme boundary and clamped. |
| `pub fn select_all(&mut self)` | Selects the whole text and ends any composition. |
| `pub fn select_word_at(&mut self, byte: usize)` | Selects the word at `byte`. Just after a word it selects that word (a double tap after "hello" in "hello," gets "hello"). On whitespace or punctuation away from any word it selects that one grapheme. |
| `pub fn cut(&mut self) -> Zeroizing<String>` | Deletes the selection and returns it, wiped when the returned value drops. Ends any composition. |
| `pub fn collapse_line_breaks(&mut self)` | Turns each line break (`\r\n`, `\r`, `\n`) into one space, for a one-line field. Selection and composition move with the text. A secret's old text is wiped. |

#### `EditBuffer`: keyboard (IME) calls, UTF-16

| Signature | AOSP call | What it does |
| --- | --- | --- |
| `pub fn commit_text(&mut self, text: &str, new_cursor: i32)` | `commitText` | Replaces the composing range, or the selection when there is none, and ends the composition. Caret placed as for `set_composing_text`. |
| `pub fn set_composing_text(&mut self, text: &str, new_cursor: i32)` | `setComposingText` | Like `commit_text`, but the new text becomes the composing range; empty text ends the composition. The caret goes to `end + new_cursor - 1` when `new_cursor` is positive, else to `start + new_cursor`, in UTF-16 against the new text, clamped. |
| `pub fn set_composing_region_utf16(&mut self, start_utf16: usize, end_utf16: usize)` | `setComposingRegion` | Marks existing text as composing. Reversed ends are swapped, both are clamped, equal ends end the composition. |
| `pub fn finish_composing(&mut self)` | `finishComposingText` | Keeps the text and drops the composing mark. |
| `pub fn delete_surrounding_utf16(&mut self, before_utf16: usize, after_utf16: usize)` | `deleteSurroundingText` | Deletes `before_utf16` units before whichever of selection and composing range starts first, and `after_utf16` after whichever ends last. The selection and composing text stay. An end inside a surrogate pair rounds down. |
| `pub fn delete_surrounding_code_points(&mut self, before: usize, after: usize)` | `deleteSurroundingTextInCodePoints` | `delete_surrounding_utf16` counted in code points. |
| `pub fn set_selection_utf16(&mut self, start_utf16: usize, end_utf16: usize)` | `setSelection` | Ignored when either end is past the text, as AOSP does. Ends may be reversed. The composing range is left alone. |
| `pub fn selection_utf16(&self) -> (usize, usize)` | | The selection in UTF-16, start before end. |
| `pub fn composing_utf16(&self) -> Option<(usize, usize)>` | | The composing range in UTF-16. |
| `pub fn len_utf16(&self) -> usize` | | Text length in UTF-16 units. |
| `pub fn text_before_utf16(&self, n: usize) -> String` | `getTextBeforeCursor` | Up to `n` units just before the selection; never ends in half a surrogate pair, so it can be one unit short. For a secret, one `•` per unit. |
| `pub fn text_after_utf16(&self, n: usize) -> String` | `getTextAfterCursor` | The same, after the selection. |
| `pub fn selected_text_for_ime(&self) -> String` | `getSelectedText` | The selected text; for a secret, one `•` per UTF-16 unit. |
| `pub fn text_utf16(&self, start: usize, end: usize) -> String` | iOS `text(in:)` | The text between two UTF-16 offsets. Each is held to the text and, inside a surrogate pair, rounded down to the pair's start; an `end` before `start` gives `""`. For a secret, one `•` per UTF-16 unit. |
| `pub fn byte_of_utf16(&self, units: usize) -> usize` | | The byte offset of a UTF-16 offset: held to the text, and inside a surrogate pair rounded down to the pair's start. |
| `pub fn utf16_of_byte(&self, byte: usize) -> usize` | | The UTF-16 offset of a byte offset; a byte past the text gives its length in UTF-16 units. |

#### `EditBuffer`: masking

A masked secret paints one `•` (U+2022, 3 bytes in UTF-8) per grapheme. These methods map offsets between the text and the masked string, so a field can lay out and hit-test the bullets.

| Signature | What it does |
| --- | --- |
| `pub fn masked(&self) -> String` | One `•` per grapheme. The grapheme count is cached until the text changes. |
| `pub fn masked_of_byte(&self, byte: usize) -> usize` | The byte in `masked()` for a byte of the text; inside a grapheme rounds down. |
| `pub fn masked_of_bytes<const N: usize>(&self, bytes: [usize; N]) -> [usize; N]` | `masked_of_byte` of each of `bytes`, in any order, in one pass over the text. |
| `pub fn byte_of_masked(&self, masked_byte: usize) -> usize` | The byte of the text for a byte in `masked()`; inside a bullet rounds down; past the end gives the text's end. |

Example, the crate's own doc test:

```rust
use framebind_text::EditBuffer;
let mut b = EditBuffer::new_secret();
b.insert("pa\r\nss\nword");
b.set_composing_region_utf16(4, 6); // "ss", in UTF-16 units
b.collapse_line_breaks();
assert_eq!(b.text(), "pa ss word");
assert_eq!(b.selection(), 10..10, "the caret stays at the end");
assert_eq!(b.composing(), Some(3..5));
assert!(b.is_secret());
```

## Locked pages

A secret `EditBuffer` asks a port to keep the pages that hold its bytes in RAM, so a phone that swaps memory to flash never writes a password there ([D-SEC-18](../decisions.md#d-sec-18)). This crate forbids `unsafe` code and names no platform, so the host locks: it installs a `PageLock` once, before any buffer exists, and addresses cross as numbers.

```rust
pub trait PageLock: Send + Sync {
    fn lock(&self, start: usize, len: usize) -> bool;
    fn unlock(&self, start: usize, len: usize);
}
pub fn install_page_lock(lock: &'static dyn PageLock) -> bool;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LockedMemory { NotAvailable, Locked, Partial }
pub fn locked_memory() -> LockedMemory;
```

- An address can carry a tag in its top byte (arm64 heap pointers, and MTE's tag in bits 56 to 59); the crate passes the pointer as it is and the host strips the tag before it counts pages. `PageLock::lock(start, len)` locks the pages under `start..start + len` and returns false when it cannot, in which case no page of the call stays locked. The same page can be locked by several calls at once, so a host counts them (`mlock` does not nest). `unlock` undoes one successful `lock` of exactly that range. Both may be called from any thread that edits or drops a secret buffer, must not panic, and log nothing per call.
- `install_page_lock` installs the process's lock and returns true; a second call returns false and the first lock stays. A buffer made before the call is not locked. `framebind-android` calls it first in `nativeCreate`.
- `locked_memory()` is `NotAvailable` with no lock installed, `Partial` while the lock of a live secret buffer made since the install was refused (that buffer works unlocked, and the status returns to `Locked` when its block is wiped and released), and `Locked` otherwise, also when no secret buffer exists. A buffer made before the install made no call: it is locked by no one and counted by no one, so `Locked` means every secret buffer made after the install is locked. `framebind-core` re-exports `LockedMemory` and `locked_memory` for apps.
- When a buffer calls the port: on the `String` allocation of a secret buffer, taken before the secret is copied in (so no secret byte sits in an unlocked page), when the buffer first grows, on each regrowth (the new block is locked; the old block is wiped, unlocked, then freed), in `make_secret`, in `collapse_line_breaks` and in a clone. Drop wipes, unlocks, then frees. An edit inside the capacity, and a plain buffer, make no call. The lock covers the buffer's own `String` only: a copy another type makes (a keyboard's text, a clip, a layout) has its own wipe and is not locked, and no public lock type exists for an app's own buffers.
- Tests of the buffer side install a lock for their own thread through a `#[cfg(test)]` seam (`secret_memory/seam.rs`); the process-wide lock is never read in this crate's unit tests (the seam replaces it with the thread's own, wholesale; `tests/page_lock_port.rs` reads the shipped path). The seam also writes down, for each lock call, how many bytes the `String` already held, so a test fails when a lock moves after the secret is copied in.

## Hashing: the `hash` module

```rust
#[derive(Clone, Copy, Default)]
pub struct FxHasher { /* private */ }
impl std::hash::Hasher for FxHasher;

pub type FxBuildHasher = BuildHasherDefault<FxHasher>;
pub type FxHashMap<K, V> = HashMap<K, V, FxBuildHasher>;
pub type FxHashSet<T> = HashSet<T, FxBuildHasher>;
```

A fast, non-cryptographic hasher (the FxHash scheme of `rustc-hash` 2) for the framework's own hot maps: glyph keys, icon keys, element and node ids, looked up for every glyph and element on every frame. Std's SipHash cost a fifth of a frame's paint on a phone.

It is not keyed, so someone who chooses the keys can make them collide. Never use it for keys of unbounded variety from outside the framework, such as text or user-supplied keys. Glyph keys are safe because their domain is bounded (65,536 glyphs per font × 4 sub-pixel buckets, in a table the atlas keeps small).

| Item | What it is |
| --- | --- |
| `FxHasher` | The hasher. |
| `FxBuildHasher` | Builds `FxHasher`s. |
| `FxHashMap<K, V>` | A `HashMap` with `FxHasher`, for framework-made keys only. |
| `FxHashSet<T>` | A `HashSet` with `FxHasher`, for framework-made keys only. |

```rust
let mut seen: framebind_text::hash::FxHashMap<u32, usize> = Default::default();
```

## Caught panics: the `unwind` module

```rust
pub fn drop_panic_payload(payload: Box<dyn Any + Send>);
```

Drops a caught panic's payload whose own `Drop` may panic too: that panic is caught, and its payload is leaked rather than dropped. Every framework thread entry, JNI export and loop that runs code it does not own drops a payload it does not re-raise through it (AGENTS.md guideline 53): the font worker (`FontCollection::read_in_background`), `framebind-core`'s delivery, flush, gesture and ticker loops and its `spawn` pool, and `framebind-android`'s JNI guard, app-init guard and render thread. It lives in this crate, the lowest one with such a site, and the crates above reach it here, as they reach `hash`. It is public only because `framebind-core` and `framebind-android` reach it across a crate boundary: the module is `#[doc(hidden)]`, so `cargo doc` does not show it, and an app does not need it and is not meant to call it. It stays in `docs/public-api/framebind-text.txt`, since that list records every `pub` item the sources declare, hidden or not.

---

217 of 217 items in `docs/public-api/framebind-text.txt` covered.
