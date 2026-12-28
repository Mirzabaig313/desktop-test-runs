//! A text element's content and its layouts, and the wipe that clears a secret's bytes.

#[cfg(test)]
use std::cell::Cell;
use std::rc::Rc;

use framebind_render::color::Rgba;
use framebind_text::{TextLayout, TextPainter, TextStyle, TextTurn};
use zeroize::Zeroize;

use crate::editable::EditDecor;

/// Text layouts kept per element. Measuring may ask for a few widths before the final one.
const TEXT_LAYOUTS_KEPT: usize = 4;

/// Tolerance in physical px for a width that went through dp and back.
const WIDTH_EPSILON_PX: f32 = 0.01;

/// A text element's content and its layouts.
///
/// A content that may be a secret ([`TextContent::holds_secret`]) is laid out sensitive, so the
/// painter does not cache it, and is wiped whenever it is replaced or dropped.
///
/// A content that turns secret after it was laid out plain drops its plain layouts at once
/// ([`TextContent::drop_plain_layouts`]). Plain layouts do not wipe themselves, so their memory
/// goes back to the allocator as it is. The painter's cached plain paragraphs are wiped when a
/// sensitive layout of the same text begins. Earlier contents that were laid out plain, such as
/// each step of typing, stay in that cache until it evicts and wipes them.
pub(crate) struct TextContent {
    pub content: String,
    /// `px` is in dp, and `weight` is without the user's adjustment. [`TextAdjust`] applies both
    /// for a layout.
    pub style: TextStyle,
    pub color: Rgba,
    /// Layouts for the current content and style, keyed on the max width in physical px (`None` is
    /// unbounded). Shared, so an editor can keep the one it painted.
    pub(super) layouts: Vec<(Option<f32>, Rc<TextLayout>)>,
    /// What became of the text in the last frame that drew it, for the painter.
    pub turn: TextTurn,
    /// Set for an editor ([`BuildCx::editable`](crate::BuildCx::editable)).
    pub edit: Option<Box<EditDecor>>,
    /// Whether this is the editor of a secret text input. Never cleared, so a content kept from
    /// then on is wiped.
    pub secret_input: bool,
    /// Whether the content turned secret after it was laid out plain and has not been laid out
    /// since.
    plain_layouts_dropped: bool,
    /// A text laid out plain and then replaced while the content turned secret. The next layout
    /// evicts its cached paragraphs and wipes it.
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

/// The wipe counter of a thread. Its destructor lets a test reach a wipe that runs after the
/// counter is gone.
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

/// The number of [`wipe`] calls on this thread.
#[cfg(test)]
pub(crate) fn wipes() -> usize {
    WIPES.with(|w| w.0.get())
}

/// Whether this thread's wipe counter was torn down already.
#[cfg(test)]
pub(crate) fn wipe_counter_gone() -> bool {
    WIPES.try_with(|_| ()).is_err()
}

/// Overwrites all of `s`'s capacity with zeros and empties it. Best effort.
pub(crate) fn wipe(s: &mut String) {
    s.zeroize();
    // `try_with`: a wipe may run in a drop at thread exit.
    #[cfg(test)]
    let _ = WIPES.try_with(|w| w.0.set(w.0.get() + 1));
}

/// The user's text settings: `scale` is physical px per text dp, and `weight` is added to a style's
/// weight, which is then clamped to 1..=1000.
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
        // In 1..=1000, so the cast is exact.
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

    /// Whether the content may be a secret: its style is [`TextStyle::sensitive`], or it is the
    /// editor of a secret field or a secret buffer.
    pub fn holds_secret(&self) -> bool {
        self.style.sensitive || self.secret_input || self.edit.as_ref().is_some_and(|e| e.secret)
    }

    pub fn invalidate(&mut self) {
        self.layouts.clear();
    }

    #[cfg(test)]
    pub(crate) fn kept_layouts(&self) -> usize {
        self.layouts.len()
    }

    /// Whether a paint shows a secret in the clear and not as an editor's bullets.
    pub fn shows_secret(&self) -> bool {
        self.holds_secret() && !self.edit.as_ref().is_some_and(|e| e.masked)
    }

    /// Drops every layout made while the content was plain, if it has just turned secret. Returns
    /// whether it did, so that the caller marks the element for layout.
    pub fn drop_plain_layouts(&mut self, was_secret: bool) -> bool {
        if was_secret || !self.holds_secret() {
            return false;
        }
        let painted = self.edit.as_mut().and_then(|e| e.painted.take());
        // A field that was never laid out plain left nothing in the paragraph cache.
        self.plain_layouts_dropped |= painted.is_some() || !self.layouts.is_empty();
        self.layouts.clear();
        true
    }

    /// Takes the content an editor just replaced. If it was laid out plain and has just turned
    /// secret, it is kept for the next layout to forget. Otherwise it drops, wiped if `wipe_it`.
    pub fn retire_content(&mut self, mut old: String, wipe_it: bool) {
        if self.plain_layouts_dropped && self.plain_text_to_forget.is_none() {
            self.plain_text_to_forget = Some(old);
        } else if wipe_it {
            wipe(&mut old);
        }
    }

    /// Whether `layout` is one of the current content and style.
    pub fn lays_out(&self, layout: &Rc<TextLayout>) -> bool {
        self.layouts.iter().any(|(_, l)| Rc::ptr_eq(l, layout))
    }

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
            // A sensitive layout of the old text evicts and wipes the paragraphs that a plain
            // layout cached.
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

    pub fn measure(
        &mut self,
        painter: &mut TextPainter,
        adjust: TextAdjust,
        max_width_px: Option<f32>,
    ) -> &TextLayout {
        // The width went through dp and back. Without slack a snug label would get an ellipsis.
        let max_width_px = max_width_px.map(|w| w + WIDTH_EPSILON_PX);
        let i = self.layout_at(painter, adjust, max_width_px);
        &self.layouts[i].1
    }

    /// The layout to paint in a content box `width_px` wide. Reuses a measured one that breaks its
    /// lines the same way: it was made for at least this width, and every line fits.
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
