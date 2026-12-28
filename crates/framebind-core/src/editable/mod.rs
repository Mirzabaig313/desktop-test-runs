//! The editable text element: shows an [`EditBuffer`] and answers questions about positions from
//! its last paint ([`BuildCx::editable`]).
//!
//! The layout is in physical px. [`Editable`] and [`EditGeometry`] speak the element's own dp, from
//! the top-left of its border box, and byte offsets are always those of the real text, masked or
//! not.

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

/// As wide as Android's. An empty editor gets at least this width.
pub(crate) const CARET_WIDTH_DP: f32 = 2.0;
/// The thickness of the underline under composing text.
const UNDERLINE_DP: f32 = 1.0;

const TRANSPARENT: Rgba = Rgba(0, 0, 0, 0);

/// The colours an editable paints with. Build them with [`EditColors::new`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct EditColors {
    /// The caret. To blink, make it transparent instead of hiding the caret: the draw order then
    /// stays the same.
    pub caret: Rgba,
    /// The highlight behind selected text.
    pub selection: Rgba,
    /// The underline under the keyboard's composing text.
    pub composing: Rgba,
}

impl EditColors {
    /// The three colours. Resolve theme colours before you pass them.
    pub const fn new(caret: Rgba, selection: Rgba, composing: Rgba) -> Self {
        EditColors {
            caret,
            selection,
            composing,
        }
    }

    /// Sets [`EditColors::caret`].
    #[must_use]
    pub const fn with_caret(self, caret: Rgba) -> EditColors {
        EditColors { caret, ..self }
    }

    /// Sets [`EditColors::selection`].
    #[must_use]
    pub const fn with_selection(self, selection: Rgba) -> EditColors {
        EditColors { selection, ..self }
    }

    /// Sets [`EditColors::composing`].
    #[must_use]
    pub const fn with_composing(self, composing: Rgba) -> EditColors {
        EditColors { composing, ..self }
    }
}

/// Where an editable's caret and selection are, written after each paint. Lengths are in the
/// element's own dp as laid out, unless a field says window dp.
/// [`window_origin`](EditGeometry::window_origin) and [`zoom`](EditGeometry::zoom) convert to the
/// window.
///
/// `Debug` leaves out everything that measures the text.
#[derive(Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct EditGeometry {
    /// The caret's box (x, y, w, h) at the moving end of the selection, whether or not the caret
    /// shows.
    pub caret: [f32; 4],
    /// The bottom of the selection's start (x, y), for its handle.
    pub selection_start: (f32, f32),
    /// The bottom of the selection's end (x, y), for its handle.
    pub selection_end: (f32, f32),
    /// The box around the whole selection. `None` when nothing is selected.
    pub selection_bounds: Option<[f32; 4]>,
    /// The width of the text with its trailing spaces, for horizontal scrolling.
    pub content_width: f32,
    /// Where the top-left of the element's border box was painted, in window dp. A local point is
    /// drawn at this plus [`zoom`](EditGeometry::zoom) times the point.
    pub window_origin: (f32, f32),
    /// How much larger the element is drawn than it is laid out, from the
    /// [scales](crate::Transform::scale) of its ancestors.
    pub zoom: f32,
    /// The window's width in window dp.
    pub window_width: f32,
    /// The visible box (x, y, w, h in window dp) of the nearest clipping scroller. Handles and
    /// menus that are [on top](BuildCx::set_on_top) are cut off at its edges.
    pub scroller: Option<[f32; 4]>,
    /// The height of one line, font scale included.
    pub line_height: f32,
    /// The buffer's revision at this paint. 0 before the first paint, which no buffer has.
    pub revision: u64,
    /// The selection at this paint in bytes of the real text: (anchor, focus).
    pub selection: (usize, usize),
}

impl Default for EditGeometry {
    /// The geometry before the first paint.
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
    /// Whether this is the geometry of `b`'s current text and selection. After an edit it is not,
    /// until the next paint. A widget hides its handles and menu until then.
    pub fn is_for(&self, b: &EditBuffer) -> bool {
        self.revision == b.revision() && self.selection == (b.anchor(), b.focus())
    }
}

/// What the editable paints, in bytes of the painted content, which is bullets while masked.
/// `Debug` leaves out every offset.
#[derive(Clone, PartialEq)]
pub(crate) struct EditMarks {
    pub selection: Range<usize>,
    /// The moving end of the selection.
    pub caret: usize,
    pub composing: Option<Range<usize>>,
    pub caret_visible: bool,
    pub colors: EditColors,
    /// The buffer's revision and its (anchor, focus) in the real text, passed on to the geometry.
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

/// What the last paint used, so that queries answer for what the user saw.
pub(crate) struct Painted {
    pub layout: Rc<TextLayout>,
    /// The top-left of the content box in the element's own dp.
    pub content_origin: (f32, f32),
    /// Physical px per dp.
    pub scale: f32,
    /// The layout is that of the bullets.
    pub masked: bool,
    /// The revision of the text laid out, if known.
    pub revision: Option<u64>,
    pub geometry: EditGeometry,
}

/// What a text element has once it is an editor.
pub(crate) struct EditDecor {
    /// The content is the buffer's bullets.
    pub masked: bool,
    /// The content came from a secret buffer and has to be wiped.
    pub secret: bool,
    /// The revision and masking the content was made for.
    pub content_key: Option<(u64, bool)>,
    pub marks: EditMarks,
    pub geometry: Signal<EditGeometry>,
    pub painted: Option<Painted>,
}

impl EditDecor {
    pub fn new(geometry: Signal<EditGeometry>) -> Self {
        EditDecor {
            masked: false,
            secret: false,
            content_key: None,
            // Replaced before the first paint.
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

/// A signal needs a sized value, and this keeps [`Editable`] `Copy`.
struct TreeRef(Weak<RefCell<Tree>>);

/// A handle that answers questions about positions in an editable's text.
///
/// The answers come from the last paint, so they match what the user saw and can be one frame
/// behind an edit. They are `None` before the first paint and after the element is removed.
///
/// Use it inside the app's runtime: in handlers, effects and [`App::update`](crate::App::update).
/// The queries are untracked. To react to paints, read [`Editable::geometry`].
#[derive(Clone, Copy)]
pub struct Editable {
    id: ElementId,
    tree: Signal<TreeRef>,
    buffer: Signal<EditBuffer>,
    geometry: Signal<EditGeometry>,
}

/// Leaves out the text, which can be a secret.
impl fmt::Debug for Editable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Editable")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// A copy of a buffer's text. A secret is wiped when it drops, also during a panic.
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

/// A copy of [`Painted`], so that the tree is not borrowed during a query.
struct Snapshot {
    layout: Rc<TextLayout>,
    origin: (f32, f32),
    scale: f32,
    masked: bool,
    revision: Option<u64>,
}

impl Editable {
    /// A handle that answers `None` to everything.
    fn dead(id: ElementId, buffer: Signal<EditBuffer>) -> Editable {
        Editable {
            id,
            tree: signal(TreeRef(Weak::new())),
            buffer,
            geometry: signal(EditGeometry::default()),
        }
    }

    /// The byte of the real text nearest to the point (`x`, `y`) in local dp. A point above or
    /// below the text counts as on the first or last line. A point past the end of a wrapped line
    /// stays on that line.
    pub fn offset_at(&self, x: f32, y: f32) -> Option<usize> {
        untrack(|| {
            let p = self.snapshot()?;
            let (lx, ly) = p.to_layout(x, y);
            self.real_byte(p.layout.offset_at(lx, ly), &p)
        })
    }

    /// The box `[x, y, width, height]` of `range` on its first line, in local dp. An empty range
    /// gives the caret's box. `None` before the first paint and once the element or the buffer is
    /// gone.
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

    /// The byte `lines` lines below `byte`, or above when negative, nearest to `goal_x` in local
    /// dp. Also returns the goal for the next call, so that moving through a short line comes back
    /// to the same column. Without a goal the caret's own x is used.
    ///
    /// Past the first line it goes to the start of the text, and past the last to the end.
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

    /// Whether the caret at `byte` is on the last line, or on the first when `down` is false.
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

    /// The start of the line that holds `byte`, or its end. The end of a wrapped line is before its
    /// trailing space, so that the caret stays on the line.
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

    /// Whether the point (`x`, `y`) in local dp is on the text: on a line, between its start and
    /// the end of its last glyph. Trailing spaces and empty lines are not.
    pub fn on_text(&self, x: f32, y: f32) -> Option<bool> {
        untrack(|| {
            let p = self.snapshot()?;
            let (lx, ly) = p.to_layout(x, y);
            let layout = &p.layout;
            if !(ly >= 0.0 && layout.line_px > 0.0) {
                return Some(false);
            }
            // Not negative here, so the cast rounds down.
            let row = (ly / layout.line_px) as usize;
            Some(
                layout
                    .lines
                    .get(row)
                    .is_some_and(|l| !l.glyphs.is_empty() && (0.0..=l.width).contains(&lx)),
            )
        })
    }

    /// The geometry of the last paint. The signal belongs to the editor. Read it from the element's
    /// scope or a scope below it, because it is disposed with the element or when a later editor
    /// replaces this one.
    pub fn geometry(&self) -> Signal<EditGeometry> {
        self.geometry
    }

    /// The element that shows the buffer.
    pub fn id(&self) -> ElementId {
        self.id
    }

    /// Calls `f` with a copy of the buffer's text. `f` may read or change the buffer. The copy of a
    /// secret is wiped after the call. `None` once the buffer is gone. The read is untracked.
    pub fn with_text<R>(&self, f: impl FnOnce(&str) -> R) -> Option<R> {
        if !self.buffer.is_alive() {
            return None;
        }
        let editor_secret = self.holds_secret();
        let copy = untrack(|| {
            self.buffer.with(|b| {
                // The exact capacity, because growing would free a block without wiping it.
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

    /// Whether the element's content is a secret. Also true while the tree is borrowed and cannot
    /// be read, so that a copy is wiped to be safe.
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

    #[cfg(test)]
    pub(crate) fn painted_revision(&self) -> Option<u64> {
        untrack(|| self.snapshot()?.revision)
    }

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

    /// From a byte of the real text to one of the painted content.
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

    /// From a byte of the painted content to a grapheme boundary of the real text.
    fn real_byte(&self, content: usize, p: &Snapshot) -> Option<usize> {
        if !self.buffer.is_alive() {
            return None;
        }
        Some(self.buffer.with(|b| {
            if p.masked {
                b.byte_of_masked(content)
            } else if p.revision == Some(b.revision()) {
                content
            } else {
                // The paint is older than the buffer. Counting the graphemes before the byte rounds
                // it down to a boundary of the new text.
                b.byte_of_masked(b.masked_of_byte(content))
            }
        }))
    }
}

impl Snapshot {
    fn to_layout(&self, x: f32, y: f32) -> (f32, f32) {
        (
            (x - self.origin.0) * self.scale,
            (y - self.origin.1) * self.scale,
        )
    }
}

impl BuildCx<'_> {
    /// Turns a text element into an editor over `buffer`. It paints the selection, the glyphs, the
    /// underline of composing text and, while `caret_visible()` is true, the caret, in that order.
    /// The colours come from `colors()` and follow the element's opacity.
    ///
    /// While `masked()` is true the element shows [`EditBuffer::masked`]. [`Editable`] still takes
    /// and gives offsets of the real text. A change of the text causes a layout. A change of the
    /// selection, the caret or the colours only repaints. The content given to [`BuildCx::text`] is
    /// ignored from now on.
    ///
    /// The caret is also drawn over a selection. A widget that does not want this makes
    /// `caret_visible()` false meanwhile.
    ///
    /// A later call on `e` replaces the earlier editor, whose handle then answers `None`. `buffer`
    /// must outlive the element. For an `e` that is removed or not a text element, the handle
    /// answers `None`.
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
                // Borrowed and not cloned, because it can be a secret.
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
                // No paint follows that would publish it.
                if let Some(g) = restamped
                    && geometry.is_alive()
                    && geometry.with(|old| *old != g)
                {
                    geometry.set(g);
                }
            });
            handle
        };
        // The editor has a scope of its own inside the element's, which a later editor disposes.
        let mut made = None;
        self.rebind(
            e,
            |element| &mut element.rare.editable_binding,
            || made = Some(build()),
        );
        match made {
            // The editor's first run can remove the element.
            Some(handle) if handle.tree.is_alive() => handle,
            _ => Editable::dead(e, buffer),
        }
    }
}

/// The marks for `b`, in bytes of the text that is shown.
fn edit_marks(b: &EditBuffer, masked: bool, caret_visible: bool, colors: EditColors) -> EditMarks {
    let s = b.selection();
    let composing = b.composing();
    let c = composing.clone().unwrap_or(0..0);
    let real = [s.start, s.end, b.focus(), c.start, c.end];
    // Masked together, to go through the text once.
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

/// Where and how an editor is painted.
pub(crate) struct EditPlace {
    /// The top-left of the content box in physical px, as drawn.
    pub origin: (f32, f32),
    /// The same point in the element's own dp.
    pub content_origin: (f32, f32),
    /// The physical px per dp of the layout.
    pub scale: f32,
    /// The scale of the ancestors' transforms. It enlarges the finished layout about `origin`.
    pub zoom: f32,
    /// In dp.
    pub window_width: f32,
    /// The visible box of the nearest clipping scroller, in window dp.
    pub scroller: Option<[f32; 4]>,
    /// Already faded by `opacity`.
    pub color: Rgba,
    /// For the colours of the marks.
    pub opacity: f32,
}

/// Paints an editable's text and marks, and records what queries need.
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

/// What the geometry reuses from [`push_marks`]: the selection's boxes in layout px and the caret's
/// box.
struct PushedMarks {
    selected: Vec<[f32; 4]>,
    caret: CaretBox,
}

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
    // From layout px at the content origin to the window.
    let rect = |r: [f32; 4]| Rect {
        x: origin.0 + zoom * r[0],
        y: origin.1 + zoom * r[1],
        w: zoom * r[2],
        h: zoom * r[3],
    };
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
    // Pushed even when it is transparent in a blink. A quad that comes and goes would move
    // everything drawn after it, and the renderer would redraw the whole screen.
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
    // `width` leaves out trailing spaces, and a line's last stop does not.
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
    /// Counts how often a paint asks for the selection's boxes.
    pub(crate) static SELECTION_RECTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// In layout px.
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

/// The most characters in one accessibility text run. AccessKit's word starts are `u8` character
/// indices.
const RUN_CHARS: usize = u8::MAX as usize;

/// In the masked content and in the value of a masked run.
const BULLET_LEN: usize = '\u{2022}'.len_utf8();

/// An editor's text as accessibility text runs, one per line of its last paint. A line of more than
/// [`RUN_CHARS`] characters is cut into several.
///
/// A character is a grapheme of the buffer, the unit of the caret and of the bullets. A grapheme
/// over 255 bytes does not fit AccessKit's lengths and counts as one character per `char`, unless
/// it is masked.
pub(crate) struct TextRuns {
    pub runs: Vec<TextRun>,
}

pub(crate) struct TextRun {
    /// Its bytes of the buffer's text, with the hard break that ends the line.
    pub bytes: Range<usize>,
    /// The byte at which each character starts.
    starts: Vec<usize>,
    /// Each character's length in the run's value, in UTF-8 bytes.
    pub lengths: Vec<u8>,
    /// The indices of the characters that start a word. Empty while masked.
    pub word_starts: Vec<u8>,
    /// The box `[x, y, w, h]` in the editor's own dp. `None` when the last paint is not of this
    /// text.
    pub rect: Option<[f32; 4]>,
    /// It is on the same line as the run before it.
    pub continues: bool,
}

impl TextRuns {
    /// The run and the character index of `byte`. A byte at which a run starts belongs to that run,
    /// and a byte inside a character rounds down.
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

    /// The byte of character `index` in run `run`, the inverse of [`TextRuns::a11y_text_position`].
    /// An index past the end gives the run's end. `None` for a run that does not exist.
    pub(crate) fn a11y_text_byte(&self, run: u32, index: usize) -> Option<usize> {
        let run = self.runs.get(usize::try_from(run).ok()?)?;
        Some(run.starts.get(index).copied().unwrap_or(run.bytes.end))
    }
}

/// The painted line that the runs lie on.
struct LinePlace<'a> {
    line: &'a TextLine,
    index: usize,
    painted: &'a Painted,
    /// The layout is of the bullets, so its bytes count graphemes.
    bullets: bool,
}

impl LinePlace<'_> {
    /// The box in local dp of the characters between two positions, each a grapheme index with its
    /// byte in the text.
    fn rect(&self, (from, from_byte): (usize, usize), (to, to_byte): (usize, usize)) -> [f32; 4] {
        let content = |g: usize, byte: usize| if self.bullets { g * BULLET_LEN } else { byte };
        let (lo, hi) = (content(from, from_byte), content(to, to_byte));
        let carets = &self.line.carets;
        let first = carets.partition_point(|&(b, _)| b < lo);
        // The stops of right-to-left text run the other way, so take the span of all of them.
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
    /// The byte at which grapheme `g` starts, or the end of the text.
    fn byte(&self, g: usize) -> usize {
        self.graphemes.get(g).map_or(self.len, |&(i, _)| i)
    }

    /// Adds the runs of the line with graphemes `from..to`.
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

    /// Adds the character at byte `at` to `run`, which carries the grapheme and byte it starts at.
    /// A full run is finished first.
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
                // Below [`RUN_CHARS`], so it fits.
                run.word_starts.push(run.starts.len() as u8);
            }
        }
        run.starts.push(at);
        // A longer grapheme comes in as single `char`s.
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

/// What the result of [`Tree::a11y_text_runs`] depends on. Equal keys give equal runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RunsKey {
    revision: u64,
    masked: bool,
    /// The layout's address, the bits of its content origin and scale, and whether it is of the
    /// bullets.
    paint: Option<(usize, u32, u32, u32, bool)>,
}

#[cfg(test)]
thread_local! {
    /// Counts the calls of [`Tree::a11y_text_runs`].
    pub(crate) static RUNS_CUT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Tree {
    /// The editor's last paint if it shows `b`'s current text, and whether it is of the bullets.
    fn current_paint(&self, editor: ElementId, b: &EditBuffer) -> Option<(&Painted, bool)> {
        self.elements
            .get(editor)
            .and_then(|e| e.text.as_ref())
            .and_then(|t| {
                let edit = t.edit.as_ref()?;
                let p = edit.painted.as_ref()?;
                let current =
                    edit.content_key.map(|(r, _)| r) == Some(b.revision()) && t.lays_out(&p.layout);
                current.then_some((p, edit.masked))
            })
    }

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

    /// The text runs of `b`, the buffer that `editor` shows. `masked` can differ from what is
    /// painted, because a secret config masks a plain buffer in the tree.
    ///
    /// When the last paint is not of the current text, the whole text is one line without a box
    /// until the next paint.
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
        // The grapheme that a line starts at.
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

/// Appends the geometry of every painted editor to `out` and forgets the editors that are gone.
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
