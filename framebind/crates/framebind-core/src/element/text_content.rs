//! A text element's content and its layouts, and the wipe that clears a secret's bytes.

#[cfg(test)]
use std::cell::Cell;
use std::rc::Rc;

use framebind_render::color::Rgba;
#[cfg(doc)]
use framebind_text::EditBuffer;
use framebind_text::{TextLayout, TextPainter, TextStyle, TextTurn};
use zeroize::Zeroize;

#[cfg(doc)]
use super::Tree;
use crate::editable::EditDecor;

/// Text layouts kept per text element: measuring may ask for a few widths before the final one.
const TEXT_LAYOUTS_KEPT: usize = 4;

/// A width tolerance in physical px for float noise between a measured width and the final
/// box (the box width went through dp and back).
const WIDTH_EPSILON_PX: f32 = 0.01;

/// A text element's content and its layouts.
///
/// Its content may be a secret ([`TextContent::holds_secret`]): text in a
/// [`TextStyle::sensitive`] style, or an editor that shows a secret field or a secret buffer
/// ([`EditBuffer::is_secret`]) while it is revealed. Such a content is laid out sensitive (no
/// paragraph cache entry, nothing sent to the font reading thread) and wiped (with [`wipe`])
/// whenever it is replaced, when an editor masks it again, and when the element goes. The
/// cached [`TextLayout`]s of a secret hold its glyph ids and positions (not its bytes); being
/// laid out sensitive, each wipes them when its last `Rc` drops (see [`TextStyle::sensitive`]
/// for what the shaper keeps), and
/// [`App::wipe_sensitive`](crate::App::wipe_sensitive) (the lock path) and
/// [`App::clear_text_caches`](crate::App::clear_text_caches) drop every element's at once.
///
/// A content that turns secret after it was laid out plain (a secret kind, a secret buffer, a
/// sensitive style; [`TextContent::drop_plain_layouts`]) drops the plain layouts at once, its
/// editor's painted one included, and lays out again. Those layouts carry no flag, so they are
/// not wiped: their copies are left to the allocator. The plain paragraphs the painter cached
/// go, wiped, when a sensitive layout of the same text begins: the content's next layout when
/// the text stayed the same, or a sensitive layout of the old text made first when the flip
/// also replaced it ([`TextContent::retire_content`]). Contents laid out plain before the
/// current one (each step of typing) stay cached until the cache's own eviction, which wipes
/// them; so does the old text of an element removed before its next layout.
///
/// The other way round: the secret field's mark ([`Self::secret_input`]) is never cleared, and a
/// secret buffer stays a secret; a style that stops being sensitive makes the next layouts
/// plain and cacheable again.
pub(crate) struct TextContent {
    pub content: String,
    /// `px` is in dp and `weight` before the user's adjustment; layouts use the style as
    /// [`TextAdjust`] makes it.
    pub style: TextStyle,
    pub color: Rgba,
    /// Layouts in physical px, keyed on the max width in physical px (`None` = unbounded). They
    /// are valid for the current content, style and [`TextAdjust`]: changing any of those clears
    /// them, which is the same as keying on all of them. Shared, so an editor keeps the one it
    /// painted.
    pub(super) layouts: Vec<(Option<f32>, Rc<TextLayout>)>,
    /// What became of the text in the last frame that drew it, for the painter.
    pub turn: TextTurn,
    /// Set once the element is an editor ([`BuildCx::editable`](crate::BuildCx::editable)).
    pub edit: Option<EditDecor>,
    /// The element is the editor of a text input whose kind is a secret
    /// ([`Tree::mark_secret_input`]): its content is a secret whatever its buffer. Never
    /// cleared, so a content kept from then on is wiped.
    pub secret_input: bool,
    /// The content turned secret after it was laid out plain ([`Self::drop_plain_layouts`]),
    /// and the next layout has not run: a content replaced until then is kept to be forgotten
    /// ([`Self::retire_content`]).
    plain_layouts_dropped: bool,
    /// The text laid out plain before a flip that also replaced it: the next layout makes a
    /// sensitive layout of it first, which evicts its cached paragraphs, then wipes it.
    plain_text_to_forget: Option<String>,
}

impl Drop for TextContent {
    fn drop(&mut self) {
        if self.holds_secret() {
            wipe(&mut self.content);
        }
        if let Some(old) = self.plain_text_to_forget.as_mut() {
            wipe(old);
        }
    }
}

/// The wipe counter of a thread. It has a destructor, as most thread-locals do, so at thread
/// exit it can go before a destructor that still wipes: the case [`wipe`]'s `try_with` is for,
/// which its test then exercises (a counter without one is never torn down).
#[cfg(test)]
struct WipeCount(Cell<usize>);

#[cfg(test)]
impl Drop for WipeCount {
    fn drop(&mut self) {}
}

#[cfg(test)]
thread_local! {
    static WIPES: WipeCount = const { WipeCount(Cell::new(0)) };
}

/// How many times [`wipe`] ran on this thread, for tests that check every path wipes.
#[cfg(test)]
pub(crate) fn wipes() -> usize {
    WIPES.with(|w| w.0.get())
}

/// Whether this thread's wipe counter was torn down already (its thread is ending).
#[cfg(test)]
pub(crate) fn wipe_counter_gone() -> bool {
    WIPES.try_with(|_| ()).is_err()
}

/// Overwrites `s`'s bytes (its whole capacity) with zeros and empties it. Best effort, as
/// `EditBuffer` does for its own bytes.
pub(crate) fn wipe(s: &mut String) {
    s.zeroize();
    // `try_with`: a wipe may run in a drop while the thread's locals are being torn down.
    #[cfg(test)]
    let _ = WIPES.try_with(|w| w.0.set(w.0.get() + 1));
}

/// What the user's text settings make of a text element's style on its way to the painter: its
/// size in dp times `scale` (physical px per text dp, [`Tree::text_scale`]), and its weight
/// plus `weight` (the user's font weight adjustment), held to 1..=1000.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextAdjust {
    pub scale: f32,
    pub weight: i32,
}

impl TextAdjust {
    pub(crate) fn apply(self, style: &TextStyle) -> TextStyle {
        let (min, max) = (framebind_text::weight::MIN, framebind_text::weight::MAX);
        let weight = (i32::from(style.weight).saturating_add(self.weight))
            .clamp(i32::from(min), i32::from(max));
        // Clamped to 1..=1000 just above, so the cast is exact.
        style
            .with_size(style.size * self.scale)
            .with_weight(weight as u16)
    }
}

fn same_width(a: Option<f32>, b: Option<f32>) -> bool {
    a.map(f32::to_bits) == b.map(f32::to_bits)
}

impl TextContent {
    pub fn new() -> Self {
        TextContent {
            content: String::new(),
            style: TextStyle::default(),
            color: Rgba(0, 0, 0, 0),
            layouts: Vec::new(),
            turn: TextTurn::default(),
            edit: None,
            secret_input: false,
            plain_layouts_dropped: false,
            plain_text_to_forget: None,
        }
    }

    /// Whether the content may be a secret: its style is [`TextStyle::sensitive`], or it is
    /// the editor of a secret field ([`Self::secret_input`]) or of a secret buffer. The
    /// keyboard and accessibility side key on the field or the buffer the same way
    /// ([`InputKind::holds_secret`](crate::InputKind)); the style adds text that is no field.
    pub fn holds_secret(&self) -> bool {
        self.style.sensitive || self.secret_input || self.edit.as_ref().is_some_and(|e| e.secret)
    }

    pub fn invalidate(&mut self) {
        self.layouts.clear();
    }

    /// How many layouts the element keeps, for tests that a repaint made none.
    #[cfg(test)]
    pub(crate) fn kept_layouts(&self) -> usize {
        self.layouts.len()
    }

    /// Whether a paint shows a secret's text as it is: a secret that is not an editor's bullets.
    pub fn shows_secret(&self) -> bool {
        self.holds_secret() && !self.edit.as_ref().is_some_and(|e| e.masked)
    }

    /// When the content has just turned secret (`was_secret` false, [`Self::holds_secret`] now
    /// true), drops every layout made while it was plain, the editor's painted one included.
    /// Returns whether it did, so the caller marks the element for layout. A plain layout does
    /// not wipe itself: what it held is left to the allocator. The cached paragraphs of the
    /// text go at the next layout (see the type's docs). Called on the rare event of a flip,
    /// never per frame.
    pub fn drop_plain_layouts(&mut self, was_secret: bool) -> bool {
        if was_secret || !self.holds_secret() {
            return false;
        }
        let painted = self.edit.as_mut().and_then(|e| e.painted.take());
        // Only a text that was laid out plain left paragraphs in the cache: a field built
        // secret (never laid out yet) forgets nothing.
        self.plain_layouts_dropped |= painted.is_some() || !self.layouts.is_empty();
        self.layouts.clear();
        true
    }

    /// Takes the content an editor just replaced. When it was laid out plain and has just
    /// turned secret ([`Self::drop_plain_layouts`]), it is kept until the next layout, which
    /// forgets its cached paragraphs and then wipes it; otherwise it is wiped when `wipe_it`
    /// says so, and dropped.
    pub fn retire_content(&mut self, mut old: String, wipe_it: bool) {
        if self.plain_layouts_dropped && self.plain_text_to_forget.is_none() {
            self.plain_text_to_forget = Some(old);
        } else if wipe_it {
            wipe(&mut old);
        }
    }

    /// Whether `layout` is one kept for the current content, style and text scale (each
    /// change of those drops them all): a paint with it showed what the element holds now.
    pub fn lays_out(&self, layout: &Rc<TextLayout>) -> bool {
        self.layouts.iter().any(|(_, l)| Rc::ptr_eq(l, layout))
    }

    /// `adjust` is what the user's text settings do to the style ([`Tree::text_adjust`]).
    fn layout_at(
        &mut self,
        painter: &mut TextPainter,
        adjust: TextAdjust,
        max_width_px: Option<f32>,
    ) -> usize {
        if let Some(i) = self
            .layouts
            .iter()
            .position(|(w, _)| same_width(*w, max_width_px))
        {
            return i;
        }
        let mut style = adjust.apply(&self.style);
        style.sensitive = self.holds_secret();
        if std::mem::take(&mut self.plain_layouts_dropped)
            && let Some(mut old) = self.plain_text_to_forget.take()
        {
            // A sensitive layout of the old text evicts the paragraphs a plain layout of it
            // cached, wiped, and wipes itself; the content's own layout below does the same for
            // the text it holds now.
            drop(painter.layout(&old, &style.with_sensitive(true), None));
            wipe(&mut old);
        }
        let layout = painter.layout(&self.content, &style, max_width_px);
        if self.layouts.len() == TEXT_LAYOUTS_KEPT {
            self.layouts.remove(0);
        }
        self.layouts.push((max_width_px, Rc::new(layout)));
        self.layouts.len() - 1
    }

    /// The layout for a measure query, in physical px.
    pub fn measure(
        &mut self,
        painter: &mut TextPainter,
        adjust: TextAdjust,
        max_width_px: Option<f32>,
    ) -> &TextLayout {
        // A width from layout went through dp and back, so it can come out a hair below the
        // text's own width: the same slack as `for_paint`, or a snug label gets an ellipsis.
        let max_width_px = max_width_px.map(|w| w + WIDTH_EPSILON_PX);
        let i = self.layout_at(painter, adjust, max_width_px);
        &self.layouts[i].1
    }

    /// The layout to paint in a content box `width_px` wide.
    ///
    /// Reuses a measured layout when it is the one a layout at `width_px` would give: greedy
    /// line breaking at a max width `m >= width_px` gives the same lines as at `width_px` when
    /// every line fits in `width_px`. Otherwise lays out again (with a hair of slack, so a
    /// width that went through dp and back does not wrap its last word).
    pub fn for_paint(
        &mut self,
        painter: &mut TextPainter,
        adjust: TextAdjust,
        width_px: f32,
    ) -> &Rc<TextLayout> {
        let fits = |(m, l): &(Option<f32>, Rc<TextLayout>)| {
            m.is_none_or(|m| m >= width_px - WIDTH_EPSILON_PX)
                && l.width <= width_px + WIDTH_EPSILON_PX
        };
        let i = match self.layouts.iter().rposition(fits) {
            Some(i) => i,
            None => self.layout_at(painter, adjust, Some(width_px + WIDTH_EPSILON_PX)),
        };
        &self.layouts[i].1
    }
}
