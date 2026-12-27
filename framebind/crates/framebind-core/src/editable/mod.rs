//! The editable text element: a text element that shows an [`EditBuffer`] and answers
//! position queries from its own layout (see [`BuildCx::editable`]).
//!
//! Units: the layout is in physical px, the element's frame in dp. Everything this module
//! hands out ([`Editable`] answers, [`EditGeometry`]) is in the element's local dp, from its
//! border box's top-left; byte offsets are always the real text's, masked or not.

use std::cell::RefCell;
use std::fmt;
use std::ops::Range;
use std::rc::{Rc, Weak};

use framebind_render::color::Rgba;
use framebind_render::geometry::Rect;
use framebind_render::scene::{Quad, Scene};
use framebind_text::{CaretBox, EditBuffer, TextLayout, TextLine, TextPainter, TextTurn};

use crate::element::{ElementId, TextContent, Tree, wipe};
use crate::reactive::{Signal, effect, signal, untrack};
use crate::style::fade;
use crate::view::BuildCx;

/// The caret's width (Android's text cursor is 2 dp). Paint gives an editor at least this
/// much room, so an empty one still shows its caret.
pub(crate) const CARET_WIDTH_DP: f32 = 2.0;
/// The composition underline's thickness.
const UNDERLINE_DP: f32 = 1.0;

const TRANSPARENT: Rgba = Rgba(0, 0, 0, 0);

/// The colours an editable paints with. The widget picks them (the theme's primary colour,
/// the selection at alpha 0x55); the element paints whatever it gets.
///
/// More colours may come, so outside this crate it is built with [`EditColors::new`] and
/// changed with its `with_*` setters; the fields stay readable and assignable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct EditColors {
    /// The caret. With alpha 0 it is still pushed while `caret_visible()` is true, and paints
    /// no pixel: a blinking caret uses that for its off half.
    pub caret: Rgba,
    /// The selection's highlight, painted behind the text.
    pub selection: Rgba,
    /// The underline under the keyboard's composing text.
    pub composing: Rgba,
}

impl EditColors {
    /// The colours of an editable text, in this order: `caret`, the caret's colour;
    /// `selection`, the highlight painted behind selected text; `composing`, the underline
    /// under the keyboard's composing text. All three are final colours (resolve theme roles
    /// first).
    pub const fn new(caret: Rgba, selection: Rgba, composing: Rgba) -> Self {
        EditColors {
            caret,
            selection,
            composing,
        }
    }

    /// With [`EditColors::caret`] set.
    #[must_use]
    pub const fn with_caret(self, caret: Rgba) -> EditColors {
        EditColors { caret, ..self }
    }

    /// With [`EditColors::selection`] set.
    #[must_use]
    pub const fn with_selection(self, selection: Rgba) -> EditColors {
        EditColors { selection, ..self }
    }

    /// With [`EditColors::composing`] set.
    #[must_use]
    pub const fn with_composing(self, composing: Rgba) -> EditColors {
        EditColors { composing, ..self }
    }
}

/// Geometry of an editable in its own local dp (as laid out, whatever scale it is drawn at),
/// published after each paint. [`window_origin`](EditGeometry::window_origin) and
/// [`zoom`](EditGeometry::zoom) say where that dp is drawn.
///
/// Its `Debug` prints the line height, the window's width and the revision only: the caret's
/// and the selection's places, the text's width and the selection's offsets measure the text.
#[derive(Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct EditGeometry {
    /// The caret's box at the selection's moving end: x, y, w, h. Set whether or not the caret
    /// is showing, so a handle or the keyboard's cursor anchor can follow it.
    pub caret: [f32; 4],
    /// The bottom of the selection's start end (x, y), for its handle.
    pub selection_start: (f32, f32),
    /// The bottom of the selection's end end (x, y), for its handle.
    pub selection_end: (f32, f32),
    /// The union of the selection's boxes; `None` when the selection is a caret.
    pub selection_bounds: Option<[f32; 4]>,
    /// The text's own width, trailing spaces included, for horizontal scrolling.
    pub content_width: f32,
    /// Where the element's local origin (its border box's top-left) was painted, in window
    /// dp as drawn, with every ancestor's transform. A local point shows at this plus
    /// [`zoom`](EditGeometry::zoom) times the point. A selection menu uses it to see whether
    /// it fits above the text.
    pub window_origin: (f32, f32),
    /// The factor the element's local dp is drawn larger or smaller by (a
    /// [scale](crate::Transform::scale) on it or on an ancestor); 1 when there is none. The
    /// distances in this struct that are in local dp (the caret, the selection's ends and
    /// bounds, the content width, the line height) are `zoom` times as long on the screen. The
    /// window's width and the scroller are in window dp and do not change with it.
    pub zoom: f32,
    /// The window's width in dp, so a selection menu can keep inside it on the right.
    pub window_width: f32,
    /// What shows of the element's nearest clipping scroller (x, y, w, h in window dp), or
    /// `None` outside one. On-top tools (handles, a selection menu) are cut at that box's
    /// edges (see [`BuildCx::set_on_top`]), so a menu keeps inside it: below the text when
    /// there is no room above, and within its sides.
    pub scroller: Option<[f32; 4]>,
    /// The height of one line of the text as it was laid out (its size, line height and the
    /// font scale), so a widget sizes by lines without restating how text is measured.
    pub line_height: f32,
    /// The buffer revision this paint showed (0 before the first paint: no revision is 0).
    pub revision: u64,
    /// The selection this paint showed, as real-text bytes: (anchor, focus).
    pub selection: (usize, usize),
}

impl Default for EditGeometry {
    /// Geometry before any paint: nothing placed, drawn at a zoom of 1.
    fn default() -> EditGeometry {
        EditGeometry {
            caret: [0.0; 4],
            selection_start: (0.0, 0.0),
            selection_end: (0.0, 0.0),
            selection_bounds: None,
            content_width: 0.0,
            window_origin: (0.0, 0.0),
            zoom: 1.0,
            window_width: 0.0,
            scroller: None,
            line_height: 0.0,
            revision: 0,
            selection: (0, 0),
        }
    }
}

impl fmt::Debug for EditGeometry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditGeometry")
            .field("line_height", &self.line_height)
            .field("window_width", &self.window_width)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl EditGeometry {
    /// Whether this is the geometry of `b`'s text and selection as they are now. It is not
    /// for a frame after an edit or a selection change, until the next paint: what a widget
    /// places by it (a handle, a menu) is hidden until then rather than shown a frame at the
    /// old place.
    pub fn is_for(&self, b: &EditBuffer) -> bool {
        self.revision == b.revision() && self.selection == (b.anchor(), b.focus())
    }
}

/// What the editable paints, in bytes of the painted content (the bullets while masked).
///
/// Its `Debug` prints whether the caret shows, the colours and the revision only, never an
/// offset.
#[derive(Clone, PartialEq)]
pub(crate) struct EditMarks {
    pub selection: Range<usize>,
    /// The selection's moving end, where the caret is drawn.
    pub caret: usize,
    pub composing: Option<Range<usize>>,
    pub caret_visible: bool,
    pub colors: EditColors,
    /// The buffer revision and real-text (anchor, focus) these marks were made from, which
    /// the geometry is stamped with.
    pub revision: u64,
    pub real: (usize, usize),
}

impl fmt::Debug for EditMarks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditMarks")
            .field("caret_visible", &self.caret_visible)
            .field("colors", &self.colors)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

/// What the last paint of an editable used, so queries answer for what the user saw.
pub(crate) struct Painted {
    /// Shared with the text's layout cache: kept here it costs a count, not a copy.
    pub layout: Rc<TextLayout>,
    /// The content box's top-left in the element's local dp (its padding).
    pub content_origin: (f32, f32),
    /// Physical px per dp at that paint.
    pub scale: f32,
    /// The layout is of the bullets, not of the text.
    pub masked: bool,
    /// The buffer revision the layout's text is from (`None`: unknown).
    pub revision: Option<u64>,
    pub geometry: EditGeometry,
}

/// The edit decoration a text element carries once it is an editor.
pub(crate) struct EditDecor {
    /// The content holds the buffer's bullets rather than its text.
    pub masked: bool,
    /// The content came from a secret buffer, so it is wiped when it goes.
    pub secret: bool,
    /// The buffer revision and masking the content was last made for; `None` before that.
    pub content_key: Option<(u64, bool)>,
    pub marks: EditMarks,
    pub geometry: Signal<EditGeometry>,
    /// `None` before the first paint.
    pub painted: Option<Painted>,
}

impl EditDecor {
    pub fn new(geometry: Signal<EditGeometry>) -> Self {
        EditDecor {
            masked: false,
            secret: false,
            content_key: None,
            // Replaced by the editor's first marks before anything paints.
            marks: EditMarks {
                selection: 0..0,
                caret: 0,
                composing: None,
                caret_visible: false,
                colors: EditColors {
                    caret: TRANSPARENT,
                    selection: TRANSPARENT,
                    composing: TRANSPARENT,
                },
                revision: 0,
                real: (0, 0),
            },
            geometry,
            painted: None,
        }
    }
}

/// The tree as a value a signal can hold, so [`Editable`] stays `Copy`.
struct TreeRef(Weak<RefCell<Tree>>);

/// A Copy handle the widget keeps to ask its element about positions. Every query answers
/// from the layout of the element's last paint, so it agrees with what the user saw (and may
/// be a frame behind an edit that has not been painted yet). It is `None` before the first
/// paint and after the element is removed.
///
/// Call it inside the app's runtime (event handlers, effects, [`App::update`](crate::App::update)).
/// Queries read nothing reactively: an effect that asks is not re-run by later paints (read
/// [`Editable::geometry`] for that). They borrow the tree only while they read it, so they
/// work from inside event handlers.
#[derive(Clone, Copy)]
pub struct Editable {
    id: ElementId,
    tree: Signal<TreeRef>,
    buffer: Signal<EditBuffer>,
    geometry: Signal<EditGeometry>,
}

/// The element and no text: the buffer may hold a secret.
impl fmt::Debug for Editable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Editable")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// A copy of a buffer's text that is wiped when it goes, if it is a secret's (the buffer's or
/// the editor's, see [`Editable::with_text`]): on the way out of [`Editable::with_text`],
/// whether its `f` returned or panicked.
struct TextCopy {
    text: String,
    secret: bool,
}

impl Drop for TextCopy {
    fn drop(&mut self) {
        if self.secret {
            wipe(&mut self.text);
        }
    }
}

/// A copy of what [`Painted`] holds, taken under a short borrow.
struct Snapshot {
    layout: Rc<TextLayout>,
    origin: (f32, f32),
    scale: f32,
    masked: bool,
    revision: Option<u64>,
}

impl Editable {
    /// A handle whose queries are all `None` and whose geometry never changes.
    fn dead(id: ElementId, buffer: Signal<EditBuffer>) -> Editable {
        Editable {
            id,
            tree: signal(TreeRef(Weak::new())),
            buffer,
            geometry: signal(EditGeometry::default()),
        }
    }

    /// The real-text byte nearest to the point (`x`, `y`) in local dp. `y` picks the line
    /// (clamped to the first and last), `x` the nearest caret stop on it; a point past the end
    /// of a soft-wrapped line stays on that line.
    pub fn offset_at(&self, x: f32, y: f32) -> Option<usize> {
        untrack(|| {
            let p = self.snapshot()?;
            let (lx, ly) = p.to_layout(x, y);
            self.real_byte(p.layout.offset_at(lx, ly), &p)
        })
    }

    /// The box of the real-text byte `range` on its first line, as the last paint drew it:
    /// `[x, y, width, height]` in local dp. A range that runs on to a later line ends where
    /// the first line's last stop is; an empty range is the caret's box. `None` before the
    /// first paint and once the element or buffer is gone. It allocates nothing: two caret
    /// lookups, not the selection's rectangles.
    pub(crate) fn range_box(&self, range: Range<usize>) -> Option<[f32; 4]> {
        untrack(|| {
            let p = self.snapshot()?;
            let from = p.layout.caret(self.content_byte(range.start, p.masked)?);
            let (x0, width) = if range.is_empty() {
                (from.x, CARET_WIDTH_DP)
            } else {
                let to = p.layout.caret(self.content_byte(range.end, p.masked)?);
                let end_x = if to.line == from.line {
                    to.x
                } else {
                    let line = p.layout.lines.get(from.line);
                    line.and_then(|l| l.carets.last())
                        .map_or(from.x, |&(_, x)| x)
                };
                let (lo, hi) = (from.x.min(end_x), from.x.max(end_x));
                (lo, (hi - lo) / p.scale)
            };
            Some([
                p.origin.0 + x0 / p.scale,
                p.origin.1 + from.top / p.scale,
                width,
                (from.bottom - from.top) / p.scale,
            ])
        })
    }

    /// The byte `lines` lines below `byte` (above when negative), nearest to `goal_x` (local
    /// dp; the caret's own x when `None`), and the goal to pass to the next motion, so a run of
    /// Up/Down through a short line comes back to the same column. Moving past the first line
    /// goes to the start of the text and past the last to its end, as Android does.
    pub fn line_motion(
        &self,
        byte: usize,
        lines: i32,
        goal_x: Option<f32>,
    ) -> Option<(usize, f32)> {
        untrack(|| {
            let p = self.snapshot()?;
            let caret = p.layout.caret(self.content_byte(byte, p.masked)?);
            let goal = goal_x.unwrap_or(p.origin.0 + caret.x / p.scale);
            let last = p.layout.lines.len().saturating_sub(1) as i64;
            // i64 holds any line index plus any i32.
            let target = caret.line as i64 + i64::from(lines);
            let to = if target < 0 {
                0
            } else if target > last {
                p.layout.lines.last().map_or(0, |l| l.range.end)
            } else {
                let y = (target as f32 + 0.5) * p.layout.line_px;
                p.layout.offset_at((goal - p.origin.0) * p.scale, y)
            };
            Some((self.real_byte(to, &p)?, goal))
        })
    }

    /// Whether the caret at `byte` is on the last line of the last paint (the first one when
    /// `!down`): the line Down (Up) has no line past.
    pub(crate) fn on_edge_line(&self, byte: usize, down: bool) -> Option<bool> {
        untrack(|| {
            let p = self.snapshot()?;
            let line = p.layout.caret(self.content_byte(byte, p.masked)?).line;
            Some(if down {
                line + 1 >= p.layout.lines.len()
            } else {
                line == 0
            })
        })
    }

    /// The start (Home) or end (End) of the line the caret at `byte` is on. The end of a
    /// soft-wrapped line is the stop before the wrap (before its trailing space), so the caret
    /// stays on that line, as Android's `Selection.moveToRightEdge` does.
    pub fn line_edge(&self, byte: usize, end: bool) -> Option<usize> {
        untrack(|| {
            let p = self.snapshot()?;
            let caret = p.layout.caret(self.content_byte(byte, p.masked)?);
            let line = p.layout.lines.get(caret.line)?;
            let to = if !end {
                line.range.start
            } else {
                let soft = p
                    .layout
                    .lines
                    .get(caret.line + 1)
                    .is_some_and(|n| n.range.start == line.range.end);
                match line.carets.len() {
                    n if soft && n > 1 => line.carets[n - 2].0,
                    _ => line.range.end,
                }
            };
            self.real_byte(to, &p)
        })
    }

    /// Whether the point (`x`, `y`) in local dp is on the text itself: on one of its lines,
    /// between the start of the line and the end of its last glyph (trailing spaces left
    /// out). An empty line, a point past a line's end, and points above the first or below
    /// the last line are off the text. Android's `Editor.isPositionOnText` makes the same
    /// test, there to choose between selecting a word and placing the caret.
    pub fn on_text(&self, x: f32, y: f32) -> Option<bool> {
        untrack(|| {
            let p = self.snapshot()?;
            let (lx, ly) = p.to_layout(x, y);
            let layout = &p.layout;
            if !(ly >= 0.0 && layout.line_px > 0.0) {
                return Some(false);
            }
            // `ly` is at least 0 here (not NaN), so the cast floors it, saturating.
            let row = (ly / layout.line_px) as usize;
            Some(
                layout
                    .lines
                    .get(row)
                    .is_some_and(|l| !l.glyphs.is_empty() && (0.0..=l.width).contains(&lx)),
            )
        })
    }

    /// The element's geometry, written after each paint that changes it. It belongs to the
    /// editor, inside the element's scope, and is disposed with the element or when a later
    /// editor replaces this one, so read it only from the element's scope or one below it (as
    /// [`BuildCx::frame_signal`]).
    pub fn geometry(&self) -> Signal<EditGeometry> {
        self.geometry
    }

    /// The element that shows the buffer.
    pub fn id(&self) -> ElementId {
        self.id
    }

    /// Calls `f` with a copy of the buffer's text, taken under a short read of the buffer, so
    /// `f` runs with no borrow of it held and may read or change it. The copy is wiped after
    /// the call when it is a secret's: a secret buffer's, or the text of an editor whose
    /// content is a secret (a secret field over a plain buffer, a sensitive style). `None` once
    /// the buffer is gone. Reads nothing reactively.
    pub fn with_text<R>(&self, f: impl FnOnce(&str) -> R) -> Option<R> {
        if !self.buffer.is_alive() {
            return None;
        }
        let editor_secret = self.holds_secret();
        let copy = untrack(|| {
            self.buffer.with(|b| {
                // Exactly its size, so nothing is reallocated (and freed unwiped) on the way.
                let mut text = String::with_capacity(b.text().len());
                text.push_str(b.text());
                TextCopy {
                    text,
                    secret: editor_secret || b.is_secret(),
                }
            })
        });
        Some(f(&copy.text))
    }

    /// Whether the element's content is a secret ([`TextContent::holds_secret`]). True when
    /// that cannot be read now (the tree is borrowed): a copy is then wiped to be safe. False
    /// once the element or its tree is gone.
    fn holds_secret(&self) -> bool {
        if !self.tree.is_alive() {
            return false;
        }
        let Some(tree) = untrack(|| self.tree.with(|t| t.0.upgrade())) else {
            return false;
        };
        let Ok(tree) = tree.try_borrow() else {
            return true;
        };
        tree.elements
            .get(self.id)
            .and_then(|e| e.text.as_ref())
            .is_some_and(TextContent::holds_secret)
    }

    /// The buffer revision the last paint's layout is of, for tests.
    #[cfg(test)]
    pub(crate) fn painted_revision(&self) -> Option<u64> {
        untrack(|| self.snapshot()?.revision)
    }

    /// What the last paint used, or `None` (not painted yet, or removed). The tree is
    /// borrowed only while it is read.
    fn snapshot(&self) -> Option<Snapshot> {
        if !self.tree.is_alive() {
            return None;
        }
        let tree = self.tree.with(|t| t.0.upgrade())?;
        let tree = tree.borrow();
        let p = tree
            .elements
            .get(self.id)?
            .text
            .as_ref()?
            .edit
            .as_ref()?
            .painted
            .as_ref()?;
        Some(Snapshot {
            layout: Rc::clone(&p.layout),
            origin: p.content_origin,
            scale: p.scale,
            masked: p.masked,
            revision: p.revision,
        })
    }

    /// A real-text byte as a byte of the painted content.
    fn content_byte(&self, byte: usize, masked: bool) -> Option<usize> {
        if !self.buffer.is_alive() {
            return None;
        }
        Some(if masked {
            self.buffer.with(|b| b.masked_of_byte(byte))
        } else {
            byte
        })
    }

    /// A byte of the painted content `p` as a real-text byte on a grapheme boundary of the
    /// buffer's text. When `p` is a frame older than the buffer (an edit not painted yet), a
    /// byte of the old text is snapped down to a boundary of the new one.
    fn real_byte(&self, content: usize, p: &Snapshot) -> Option<usize> {
        if !self.buffer.is_alive() {
            return None;
        }
        Some(self.buffer.with(|b| {
            if p.masked {
                // Always a boundary: it is the start of a grapheme (or the end).
                b.byte_of_masked(content)
            } else if p.revision == Some(b.revision()) {
                // A caret stop of this very text.
                content
            } else {
                // `masked_of_byte` counts the whole graphemes before the byte and `byte_of_masked`
                // gives back where the next one starts: the boundary at or before it.
                b.byte_of_masked(b.masked_of_byte(content))
            }
        }))
    }
}

impl Snapshot {
    /// Local dp to layout px.
    fn to_layout(&self, x: f32, y: f32) -> (f32, f32) {
        (
            (x - self.origin.0) * self.scale,
            (y - self.origin.1) * self.scale,
        )
    }
}

impl BuildCx<'_> {
    /// Turns a text element into an editor over `buffer`: its content follows the buffer
    /// (masked when `masked()` is true), and it paints selection, composition underline
    /// and, while `caret_visible()` is true, the caret. A caret colour with alpha 0 is pushed
    /// all the same and paints nothing, so a blink can switch the colour and keep the caret's
    /// place in the draw order.
    ///
    /// - **Paint order** inside the element: the selection boxes, the glyphs, the composition
    ///   underline (1 dp at the bottom of its line), then the caret (2 dp wide, at the
    ///   selection's moving end). Colours come from `colors()` and fade with the element's
    ///   opacity. The caret is drawn whenever `caret_visible()` says so, selection or not: the
    ///   widget hides it during a selection and blinks it through the caret's colour.
    /// - **Masking:** while `masked()` is true the element lays out and paints
    ///   [`EditBuffer::masked`]. Offsets cross [`EditBuffer::masked_of_byte`] on the way into the
    ///   layout and [`EditBuffer::byte_of_masked`] on the way out, so [`Editable`] callers only
    ///   ever see real-text offsets.
    /// - **Layout:** the element's text style gets `editable: true`. A change of the text
    ///   relayouts; a change of the selection, the composition, the caret's visibility or the
    ///   colours only repaints. The content given to [`BuildCx::text`] is ignored from now on.
    /// - **Geometry:** [`Editable::geometry`] is written after each paint that changes it.
    ///
    /// One editor per element: a later call on `e` replaces the earlier editor, whose bindings
    /// never run again and whose handle answers `None` from then on. `buffer` must outlive the
    /// element (an editor whose buffer was disposed stops following it and answers `None`).
    /// For an `e` that is removed or not a text element, the handle answers `None` and its
    /// geometry never changes.
    pub fn editable(
        &mut self,
        e: ElementId,
        buffer: Signal<EditBuffer>,
        masked: impl Fn() -> bool + 'static,
        caret_visible: impl Fn() -> bool + 'static,
        colors: impl Fn() -> EditColors + 'static,
    ) -> Editable {
        let is_text = self
            .tree
            .borrow()
            .elements
            .get(e)
            .is_some_and(|el| el.text.is_some());
        if !is_text {
            return Editable::dead(e, buffer);
        }
        let tree = self.tree;
        let build = move || {
            let weak = Rc::downgrade(tree);
            let geometry = signal(EditGeometry::default());
            let handle = Editable {
                id: e,
                tree: signal(TreeRef(weak.clone())),
                buffer,
                geometry,
            };
            tree.borrow_mut().make_editable(e, geometry);
            let masked: Rc<dyn Fn() -> bool> = Rc::new(masked);
            let (t, m) = (weak.clone(), Rc::clone(&masked));
            effect(move || {
                let masked = m();
                if !buffer.is_alive() {
                    return;
                }
                let Some(tree) = t.upgrade() else { return };
                // Read in place, never cloned: the content copies the text only while it is
                // not masked.
                buffer.with(|b| tree.borrow_mut().set_edit_content(e, b, masked));
            });
            effect(move || {
                let masked = masked();
                let caret_visible = caret_visible();
                let colors = colors();
                if !buffer.is_alive() {
                    return;
                }
                let marks = buffer.with(|b| edit_marks(b, masked, caret_visible, colors));
                let Some(tree) = weak.upgrade() else { return };
                let restamped = tree.borrow_mut().set_edit_marks(e, marks);
                // Published here, with no tree borrow held: no paint publishes it.
                if let Some(g) = restamped
                    && geometry.is_alive()
                    && geometry.with(|old| *old != g)
                {
                    geometry.set(g);
                }
            });
            handle
        };
        // The editor's bindings run in a scope of their own inside the element's, kept on the
        // element: a later editor disposes it, so the two never race (as `BuildCx::bind_semantics`
        // does with its binding).
        let mut made = None;
        self.rebind(
            e,
            |element| &mut element.editable_binding,
            || made = Some(build()),
        );
        match made {
            // Its scope lives on unless the element went in the editor's own first run.
            Some(handle) if handle.tree.is_alive() => handle,
            _ => Editable::dead(e, buffer),
        }
    }
}

/// The marks an editable paints over `b`, in shown-text offsets (masked ones while `masked`).
fn edit_marks(b: &EditBuffer, masked: bool, caret_visible: bool, colors: EditColors) -> EditMarks {
    let s = b.selection();
    let composing = b.composing();
    let c = composing.clone().unwrap_or(0..0);
    let real = [s.start, s.end, b.focus(), c.start, c.end];
    // One pass over the text for all five, not one each.
    let [start, end, caret, c_start, c_end] = if masked {
        b.masked_of_bytes(real)
    } else {
        real
    };
    EditMarks {
        selection: start..end,
        caret,
        composing: composing.map(|_| c_start..c_end),
        caret_visible,
        colors,
        revision: b.revision(),
        real: (b.anchor(), b.focus()),
    }
}

/// Where and how an editor is painted: the values of the paint that are not its text.
pub(crate) struct EditPlace {
    /// The content box's top-left in physical px, as drawn.
    pub origin: (f32, f32),
    /// The same point in the element's local dp.
    pub content_origin: (f32, f32),
    /// Physical px per dp that the layout was made at.
    pub scale: f32,
    /// The factor the whole paint is drawn larger or smaller by (an ancestor's
    /// [transform](crate::BuildCx::bind_transform)); 1 when none. The layout is not made again
    /// for it: its glyphs and marks are drawn `zoom` times as large about `origin`.
    pub zoom: f32,
    /// The window's width in dp.
    pub window_width: f32,
    /// What shows of the nearest clipping scroller (window dp), if the editor is in one.
    pub scroller: Option<[f32; 4]>,
    /// The text colour, already faded by `opacity`.
    pub color: Rgba,
    /// The opacity the marks' colours fade with.
    pub opacity: f32,
}

/// Paints an editable's text with its marks (see [`BuildCx::editable`] for the order) and
/// records what it used. `turn` is the text's, for the painter.
pub(crate) fn paint(
    scene: &mut Scene,
    painter: &mut TextPainter,
    edit: &mut EditDecor,
    layout: Rc<TextLayout>,
    place: &EditPlace,
    turn: &mut TextTurn,
) {
    let pushed = push_marks(scene, painter, &edit.marks, &layout, place, turn);
    record_geometry(edit, layout, place, pushed);
}

/// What `push_marks` found out that the geometry needs too: the selection's boxes in layout px
/// and the caret's box.
struct PushedMarks {
    selected: Vec<[f32; 4]>,
    caret: CaretBox,
}

/// Pushes the selection, the glyphs, the composition underline and the caret, in that order.
fn push_marks(
    scene: &mut Scene,
    painter: &mut TextPainter,
    m: &EditMarks,
    layout: &TextLayout,
    place: &EditPlace,
    turn: &mut TextTurn,
) -> PushedMarks {
    let EditPlace {
        origin,
        scale,
        zoom,
        color,
        opacity,
        ..
    } = *place;
    // A box in layout px from the content origin, as drawn.
    let rect = |r: [f32; 4]| Rect {
        x: origin.0 + zoom * r[0],
        y: origin.1 + zoom * r[1],
        w: zoom * r[2],
        h: zoom * r[3],
    };
    // Laid out once, for the fill and for the geometry's bounds.
    let selected = if m.selection.is_empty() {
        Vec::new()
    } else {
        selection_rects(layout, m.selection.clone())
    };
    let selection = fade(m.colors.selection, opacity);
    if selection.3 > 0 {
        for &r in &selected {
            push_fill(scene, rect(r), selection);
        }
    }
    if color.3 > 0 && layout.lines.iter().any(|l| !l.glyphs.is_empty()) {
        painter.draw_field_layout(scene, layout, origin, zoom, color, turn);
    }
    let composing = fade(m.colors.composing, opacity);
    if let Some(c) = m
        .composing
        .clone()
        .filter(|c| !c.is_empty() && composing.3 > 0)
    {
        let thick = UNDERLINE_DP * scale;
        for r in layout.selection_rects(c) {
            push_fill(
                scene,
                rect([r[0], r[1] + r[3] - thick, r[2], thick]),
                composing,
            );
        }
    }
    let caret = layout.caret(m.caret);
    // Pushed even when its colour is transparent (the off half of a blink): a quad that
    // comes and goes changes the draw position of everything after it, so the renderer's
    // damage tracking would see the whole screen change on every blink. Pushed every frame
    // it changes only its own colour bytes, at one place. A transparent quad paints no pixel.
    if m.caret_visible {
        let caret_color = fade(m.colors.caret, opacity);
        let r = [
            caret.x,
            caret.top,
            CARET_WIDTH_DP * scale,
            caret.bottom - caret.top,
        ];
        push_fill(scene, rect(r), caret_color);
    }
    PushedMarks { selected, caret }
}

/// Records what the paint used: the layout and the geometry a widget reads (the caret, the
/// selection's ends and bounds, in the element's local dp).
fn record_geometry(
    edit: &mut EditDecor,
    layout: Rc<TextLayout>,
    place: &EditPlace,
    pushed: PushedMarks,
) {
    let PushedMarks { selected, caret } = pushed;
    let EditPlace {
        origin,
        content_origin,
        scale,
        zoom,
        window_width,
        scroller,
        ..
    } = *place;
    let m = &edit.marks;
    let (ox, oy) = content_origin;
    let bottom = |byte| {
        let c = layout.caret(byte);
        (ox + c.x / scale, oy + c.bottom / scale)
    };
    let bounds = selected
        .into_iter()
        .reduce(|a, b| {
            let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
            let r = (a[0] + a[2]).max(b[0] + b[2]);
            let bt = (a[1] + a[3]).max(b[1] + b[3]);
            [x, y, r - x, bt - y]
        })
        .map(|r| {
            [
                ox + r[0] / scale,
                oy + r[1] / scale,
                r[2] / scale,
                r[3] / scale,
            ]
        });
    // A line's last stop counts trailing spaces, which `width` leaves out.
    let widest_stop = layout
        .lines
        .iter()
        .filter_map(|l| l.carets.last().map(|&(_, x)| x))
        .fold(0.0_f32, f32::max);
    let geometry = EditGeometry {
        caret: [
            ox + caret.x / scale,
            oy + caret.top / scale,
            CARET_WIDTH_DP,
            (caret.bottom - caret.top) / scale,
        ],
        selection_start: bottom(m.selection.start),
        selection_end: bottom(m.selection.end),
        selection_bounds: bounds,
        content_width: layout.width.max(widest_stop) / scale,
        window_origin: (origin.0 / scale - zoom * ox, origin.1 / scale - zoom * oy),
        zoom,
        window_width,
        scroller,
        line_height: layout.line_px / scale,
        revision: m.revision,
        selection: m.real,
    };
    edit.painted = Some(Painted {
        layout,
        content_origin,
        scale,
        masked: edit.masked,
        revision: edit.content_key.map(|(r, _)| r),
        geometry,
    });
}

#[cfg(test)]
thread_local! {
    /// How many times a paint laid out an editor's selection, for the test that it is once.
    pub(crate) static SELECTION_RECTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The selection's boxes in layout px.
fn selection_rects(layout: &TextLayout, selection: Range<usize>) -> Vec<[f32; 4]> {
    #[cfg(test)]
    SELECTION_RECTS.with(|n| n.set(n.get() + 1));
    layout.selection_rects(selection)
}

fn push_fill(scene: &mut Scene, bounds: Rect, fill: Rgba) {
    scene.push_quad(Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: TRANSPARENT,
    });
}

/// The most characters in one accessibility text run. Word starts are `u8` character
/// indices, and a consumer casts a position's index to `u8` to look one up, so every index
/// in a run, its end included, must fit.
const RUN_CHARS: usize = u8::MAX as usize;

/// A bullet's length in the masked content and in a masked run's value.
const BULLET_LEN: usize = '\u{2022}'.len_utf8();

/// An editor's text as accessibility text runs: one per line of its last paint, a line of
/// more than [`RUN_CHARS`] characters cut into several that go on the same line.
///
/// A character is one of the buffer's graphemes, the unit the caret steps by and the bullets
/// count, so a run position and a bullet are the same thing. Only a grapheme too long for a
/// `u8` length (over 255 bytes) is one character per char, and only while the text shows:
/// masked, it is one bullet like any other.
pub(crate) struct TextRuns {
    pub runs: Vec<TextRun>,
}

pub(crate) struct TextRun {
    /// Its bytes of the buffer's text: a line's own bytes, with the hard break that ends it.
    pub bytes: Range<usize>,
    /// Where each of its characters starts in the buffer's text.
    starts: Vec<usize>,
    /// Each character's length in the run's value: its UTF-8 length, or a bullet's.
    pub lengths: Vec<u8>,
    /// The characters that start a word (as the word motions see words); none while masked.
    pub word_starts: Vec<u8>,
    /// Its line's box in the editor's local dp, `[x, y, w, h]`, as wide as its characters.
    /// `None` when the editor's last paint is not of this text.
    pub rect: Option<[f32; 4]>,
    /// It goes on with the line of the run before it.
    pub continues: bool,
}

impl TextRuns {
    /// The run and the character index in it of `byte`, a byte of the text (clamped to it). A
    /// byte where a run starts is that run's first character: a soft-wrapped line's start, or
    /// the line after a hard break (a caret before the break is on the break). A byte inside
    /// a character rounds down to it.
    pub(crate) fn a11y_text_position(&self, byte: usize) -> (u32, usize) {
        let i = self
            .runs
            .partition_point(|r| r.bytes.start <= byte)
            .saturating_sub(1);
        let Some(run) = self.runs.get(i) else {
            return (0, 0);
        };
        let index = if byte >= run.bytes.end {
            run.starts.len()
        } else {
            run.starts.partition_point(|&s| s <= byte).saturating_sub(1)
        };
        (u32::try_from(i).unwrap_or(u32::MAX), index)
    }

    /// The byte of the text at character `index` of run `run`: the inverse of
    /// [`TextRuns::a11y_text_position`]. An index past the run's end is its end; `None` for a
    /// run that does not exist.
    pub(crate) fn a11y_text_byte(&self, run: u32, index: usize) -> Option<usize> {
        let run = self.runs.get(usize::try_from(run).ok()?)?;
        Some(run.starts.get(index).copied().unwrap_or(run.bytes.end))
    }
}

/// What the runs of one line are placed by: the paint's layout line and where it was drawn.
struct LinePlace<'a> {
    line: &'a TextLine,
    index: usize,
    painted: &'a Painted,
    /// The layout is of the bullets, so its bytes count graphemes.
    bullets: bool,
}

impl LinePlace<'_> {
    /// The box, in local dp, of the line's characters from grapheme `from` (at byte `from_byte`
    /// of the text) to grapheme `to` (at `to_byte`).
    fn rect(&self, (from, from_byte): (usize, usize), (to, to_byte): (usize, usize)) -> [f32; 4] {
        let content = |g: usize, byte: usize| if self.bullets { g * BULLET_LEN } else { byte };
        let (lo, hi) = (content(from, from_byte), content(to, to_byte));
        let carets = &self.line.carets;
        let first = carets.partition_point(|&(b, _)| b < lo);
        // Right-to-left text runs its stops the other way, so take the span of all of them.
        let span = carets[first..]
            .iter()
            .take_while(|&&(b, _)| b <= hi)
            .fold(None, |s: Option<(f32, f32)>, &(_, x)| {
                Some(s.map_or((x, x), |(a, b)| (a.min(x), b.max(x))))
            });
        let (x0, x1) = span.unwrap_or_else(|| {
            let x = carets[..first]
                .last()
                .or(carets.first())
                .map_or(0.0, |&(_, x)| x);
            (x, x)
        });
        let p = self.painted;
        let line_px = p.layout.line_px;
        [
            p.content_origin.0 + x0 / p.scale,
            p.content_origin.1 + self.index as f32 * line_px / p.scale,
            (x1 - x0) / p.scale,
            line_px / p.scale,
        ]
    }
}

/// Cuts a text into [`TextRun`]s line by line.
struct Cutter<'a, W: Iterator<Item = usize>> {
    graphemes: &'a [(usize, &'a str)],
    len: usize,
    masked: bool,
    words: std::iter::Peekable<W>,
    runs: Vec<TextRun>,
}

impl<W: Iterator<Item = usize>> Cutter<'_, W> {
    /// The text's byte where grapheme `g` starts (its end past the last).
    fn byte(&self, g: usize) -> usize {
        self.graphemes.get(g).map_or(self.len, |&(i, _)| i)
    }

    /// Adds the runs of the line that holds graphemes `from..to`.
    fn line(&mut self, from: usize, to: usize, place: Option<&LinePlace<'_>>) {
        let start = (from, self.byte(from));
        let mut run = (TextRun::at(start.1, false), start);
        for g in from..to {
            let (offset, grapheme) = self.graphemes[g];
            if self.masked {
                self.push(&mut run, g, offset, BULLET_LEN, place);
            } else if grapheme.len() <= usize::from(u8::MAX) {
                self.push(&mut run, g, offset, grapheme.len(), place);
            } else {
                for (i, c) in grapheme.char_indices() {
                    self.push(&mut run, g, offset + i, c.len_utf8(), place);
                }
            }
        }
        let end = (to, self.byte(to));
        self.finish(run.0, run.1, end, place);
    }

    /// Adds a character of grapheme `g`, at byte `at` and `len` long in the run's value, to
    /// `run` (which started at the grapheme and byte it holds), or to a new run on the same
    /// line when `run` is full.
    fn push(
        &mut self,
        run: &mut (TextRun, (usize, usize)),
        g: usize,
        at: usize,
        len: usize,
        place: Option<&LinePlace<'_>>,
    ) {
        if run.0.starts.len() == RUN_CHARS {
            let full = std::mem::replace(run, (TextRun::at(at, true), (g, at)));
            self.finish(full.0, full.1, (g, at), place);
        }
        let run = &mut run.0;
        if !self.masked {
            while self.words.next_if(|&w| w < at).is_some() {}
            if self.words.next_if_eq(&at).is_some() {
                // Below `RUN_CHARS`, so it fits.
                run.word_starts.push(run.starts.len() as u8);
            }
        }
        run.starts.push(at);
        // At most 255: a longer grapheme comes a char (at most 4 bytes) at a time.
        run.lengths.push(len as u8);
    }

    fn finish(
        &mut self,
        mut run: TextRun,
        start: (usize, usize),
        end: (usize, usize),
        place: Option<&LinePlace<'_>>,
    ) {
        run.bytes.end = end.1;
        run.rect = place.map(|p| p.rect(start, end));
        self.runs.push(run);
    }
}

impl TextRun {
    fn at(byte: usize, continues: bool) -> TextRun {
        TextRun {
            bytes: byte..byte,
            starts: Vec::new(),
            lengths: Vec::new(),
            word_starts: Vec::new(),
            rect: None,
            continues,
        }
    }
}

/// What [`Tree::a11y_text_runs`] reads besides the text: the buffer's revision, the masking,
/// and the editor's last paint while it is of that text (its layout, by identity, and where
/// and at what scale it placed it). Equal keys give equal runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RunsKey {
    revision: u64,
    masked: bool,
    /// The layout's address, its content origin's bits and its scale's bits, and whether it
    /// is of the bullets; `None` when the runs do not come from a paint.
    paint: Option<(usize, u32, u32, u32, bool)>,
}

#[cfg(test)]
thread_local! {
    /// How many times [`Tree::a11y_text_runs`] read a text, for tests of the cache.
    pub(crate) static RUNS_CUT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Tree {
    /// The editor's last paint while it lays out `b`'s text as it is now, and whether that
    /// paint is of the bullets.
    fn current_paint(&self, editor: ElementId, b: &EditBuffer) -> Option<(&Painted, bool)> {
        self.elements
            .get(editor)
            .and_then(|e| e.text.as_ref())
            .and_then(|t| {
                let edit = t.edit.as_ref()?;
                let p = edit.painted.as_ref()?;
                // The content is this text (masked or not), and the paint laid out the
                // content as it is now.
                let current =
                    edit.content_key.map(|(r, _)| r) == Some(b.revision()) && t.lays_out(&p.layout);
                current.then_some((p, edit.masked))
            })
    }

    /// The key of the runs [`Tree::a11y_text_runs`] would cut now.
    pub(crate) fn a11y_runs_key(&self, editor: ElementId, b: &EditBuffer, masked: bool) -> RunsKey {
        RunsKey {
            revision: b.revision(),
            masked,
            paint: self.current_paint(editor, b).map(|(p, bullets)| {
                (
                    Rc::as_ptr(&p.layout) as usize,
                    p.content_origin.0.to_bits(),
                    p.content_origin.1.to_bits(),
                    p.scale.to_bits(),
                    bullets,
                )
            }),
        }
    }

    /// The text runs of `b`, the buffer `editor` shows, `masked` or not: what the tree shows
    /// may differ from what the editor paints (a secret config masks a plain buffer).
    ///
    /// The lines and their boxes come from the editor's last paint while that paint is of
    /// `b`'s text as it is now. Otherwise (an edit not painted yet, an editor never painted, a
    /// relayout pending, or no editor) the whole text is one line with no box, so the runs
    /// still hold the right text until the next paint places them.
    pub(crate) fn a11y_text_runs(
        &self,
        editor: ElementId,
        b: &EditBuffer,
        masked: bool,
    ) -> TextRuns {
        #[cfg(test)]
        RUNS_CUT.with(|n| n.set(n.get() + 1));
        let graphemes: Vec<(usize, &str)> = b.grapheme_indices().collect();
        let mut cut = Cutter {
            graphemes: &graphemes,
            len: b.text().len(),
            masked,
            words: b.word_starts().peekable(),
            runs: Vec::new(),
        };
        let Some((painted, bullets)) = self.current_paint(editor, b) else {
            cut.line(0, graphemes.len(), None);
            return TextRuns { runs: cut.runs };
        };
        let lines = &painted.layout.lines;
        // The grapheme each line starts at; the first line holds anything before it.
        let first = |l: &TextLine| {
            if bullets {
                (l.range.start / BULLET_LEN).min(graphemes.len())
            } else {
                graphemes.partition_point(|&(i, _)| i < l.range.start)
            }
        };
        let mut from = 0;
        for (index, line) in lines.iter().enumerate() {
            let to = lines
                .get(index + 1)
                .map_or(graphemes.len(), first)
                .max(from);
            let place = LinePlace {
                line,
                index,
                painted,
                bullets,
            };
            cut.line(from, to, Some(&place));
            from = to;
        }
        if lines.is_empty() {
            cut.line(0, graphemes.len(), None);
        }
        TextRuns { runs: cut.runs }
    }
}

/// Appends every live editable's geometry from its last paint, with its signal, to `out`.
/// Forgets elements that are gone.
pub(crate) fn painted_geometry(
    tree: &mut Tree,
    out: &mut Vec<(Signal<EditGeometry>, EditGeometry)>,
) {
    let Tree {
        elements, edited, ..
    } = tree;
    edited.retain(|&id| {
        let Some(edit) = elements
            .get(id)
            .and_then(|e| e.text.as_ref())
            .and_then(|t| t.edit.as_ref())
        else {
            return false;
        };
        if let Some(p) = &edit.painted {
            out.push((edit.geometry, p.geometry));
        }
        true
    });
}

#[cfg(test)]
mod tests;
