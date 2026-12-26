//! Where secrets are drawn, as the paint walk meets them: what a glass surface drawn after them
//! must not show through.
//!
//! A glass surface shows what is drawn before it, blurred, so a blurred password under a bar
//! would still give away its length and shape. The walk notes the box of each secret it paints,
//! and a glass surface whose reach meets one draws its solid fallback. Only what is painted
//! before the surface counts: what is painted after it, a password field on a glass sheet, lies on
//! the glass and is in no backdrop of it.
//!
//! A picture is told to the renderer as well ([`Picture::secret`](framebind_render::scene::Picture::secret)):
//! its glass plan turns a surface that would show one solid, also when this walk does not. Neither knows of a
//! picture that is not marked. A picture on a canvas that is a secret only through its sensitive text is not
//! marked for the renderer: this walk alone, with its box of the whole canvas, holds it and the text.

use framebind_render::geometry::Rect;

use crate::element::ElementId;
use crate::view::BuildCx;
use crate::warnings::warn;

/// The most secrets one frame keeps the boxes of, for the glass painted after them
/// ([`Visual::glass`](crate::Visual::glass)): past it every later glass element of the frame
/// draws its fallback, and the app queues one `GlassSecretsFull` warning. A secret inside the
/// box of one painted before it (a field's text in the field's box) takes no place of its own.
pub const MAX_GLASS_SECRETS: usize = 16;

/// The warning for a glass surface that draws its fallback because a frame painted more than
/// [`MAX_GLASS_SECRETS`] secrets before it. Given once in an app's life, with a count of 1.
pub(crate) const WARN_GLASS_SECRETS: &str = "GlassSecretsFull";

/// The edges of a box in whole physical px: left, top, right, bottom.
#[derive(Clone, Copy, Default)]
struct PixelEdges([f32; 4]);

impl PixelEdges {
    /// The whole pixels `r` touches.
    fn around(r: Rect) -> Self {
        Self([
            r.x.floor(),
            r.y.floor(),
            (r.x + r.w).ceil(),
            (r.y + r.h).ceil(),
        ])
    }

    /// Whether the boxes meet, a shared edge included. A NaN in either meets everything: each
    /// test is for being apart, which no NaN passes.
    fn meets(self, other: Self) -> bool {
        let ([ax0, ay0, ax1, ay1], [bx0, by0, bx1, by1]) = (self.0, other.0);
        let apart = ax1 < bx0 || bx1 < ax0 || ay1 < by0 || by1 < ay0;
        !apart
    }

    /// Whether `inner` lies in this box.
    fn holds(self, inner: Self) -> bool {
        let ([ax0, ay0, ax1, ay1], [bx0, by0, bx1, by1]) = (self.0, inner.0);
        ax0 <= bx0 && ay0 <= by0 && ax1 >= bx1 && ay1 >= by1
    }
}

/// The boxes of the secrets painted so far in one paint, in a fixed list: noting one allocates
/// nothing.
#[derive(Default)]
pub(crate) struct SecretRects {
    rects: [PixelEdges; MAX_GLASS_SECRETS],
    len: usize,
    /// One more was painted than the list holds.
    full: bool,
    /// [`WARN_GLASS_SECRETS`] was given. The one value kept from paint to paint.
    warned: bool,
}

impl SecretRects {
    /// Forgets every box: a paint starts.
    pub(crate) fn begin(&mut self) {
        *self = SecretRects {
            warned: self.warned,
            ..SecretRects::default()
        };
    }

    /// Notes a secret drawn in `r` (physical px). A box inside one noted before takes no room.
    pub(crate) fn note(&mut self, r: Rect) {
        let edges = PixelEdges::around(r);
        if self.rects[..self.len].iter().any(|kept| kept.holds(edges)) {
            return;
        }
        match self.rects.get_mut(self.len) {
            Some(free) => {
                *free = edges;
                self.len += 1;
            }
            None => self.full = true,
        }
    }

    /// Whether a glass surface that shows what is drawn in `reach` (physical px) could show a
    /// secret painted before it. True too when the list overflowed, which warns the first time.
    /// Must run inside the runtime, as the paint walk does.
    pub(crate) fn show_through(&mut self, reach: Rect) -> bool {
        if self.full && !self.warned {
            self.warned = true;
            warn(WARN_GLASS_SECRETS, 1);
        }
        #[cfg(test)]
        if BLIND.get() {
            return false;
        }
        let reach = PixelEdges::around(reach);
        self.full || self.rects[..self.len].iter().any(|r| r.meets(reach))
    }
}

#[cfg(test)]
thread_local! {
    /// The walk marks no surface on this thread, so a test sees what the renderer does by itself.
    pub(crate) static BLIND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl BuildCx<'_> {
    /// Marks `e` as a secret for glass, for good: a glass surface ([`Visual::glass`]) painted
    /// after it that could show it draws its solid fallback. `e`'s box counts, and so does
    /// everything its descendants draw, inside the box or past it.
    ///
    /// For what the framework cannot tell is a secret: a code drawn on a canvas as shapes, a
    /// picture of a document, an icon that stands for a value, a plain text that shows a copy of a
    /// secret. A secret field and text in a [`TextStyle::sensitive`](crate::TextStyle) style
    /// need no mark. The mark does nothing else: it wipes nothing and hides nothing from
    /// accessibility services. A removed `e` is ignored.
    ///
    /// [`Visual::glass`]: crate::Visual::glass
    pub fn mark_secret(&mut self, e: ElementId) {
        self.tree.borrow_mut().mark_secret_box(e);
    }
}
