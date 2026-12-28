//! The secrets a glass surface must not show through.
//!
//! Glass shows what was drawn before it, blurred, and a blurred password still gives away its
//! length and shape. The paint walk notes the box of each secret, and a glass surface that could
//! show one draws its solid fallback. What is painted after the surface lies on top of it and does
//! not count.
//!
//! The renderer also checks the pictures marked with
//! [`Picture::secret`](framebind_render::scene::Picture::secret). It does not know a picture on a
//! canvas that is a secret only because of its sensitive text. This walk covers that case with the
//! box of the whole canvas.

use framebind_render::geometry::Rect;

use crate::element::ElementId;
use crate::view::BuildCx;
use crate::warnings::warn;

/// The most secrets kept per frame for the [glass](crate::Visual::glass) painted after them. Past
/// it, every later glass surface of the frame draws its fallback, and the app raises one
/// `GlassSecretsFull` warning. A secret inside the box of an earlier one does not count.
pub const MAX_GLASS_SECRETS: usize = 16;

pub(crate) const WARN_GLASS_SECRETS: &str = "GlassSecretsFull";

/// Left, top, right and bottom in whole physical px.
#[derive(Clone, Copy, Default)]
struct PixelEdges([f32; 4]);

impl PixelEdges {
    /// The pixels that `r` touches.
    fn around(r: Rect) -> Self {
        Self([
            r.x.floor(),
            r.y.floor(),
            (r.x + r.w).ceil(),
            (r.y + r.h).ceil(),
        ])
    }

    /// A shared edge counts as meeting. The comparison asks whether the boxes are apart, so a NaN
    /// meets everything.
    fn meets(self, other: Self) -> bool {
        let ([ax0, ay0, ax1, ay1], [bx0, by0, bx1, by1]) = (self.0, other.0);
        let apart = ax1 < bx0 || bx1 < ax0 || ay1 < by0 || by1 < ay0;
        !apart
    }

    fn holds(self, inner: Self) -> bool {
        let ([ax0, ay0, ax1, ay1], [bx0, by0, bx1, by1]) = (self.0, inner.0);
        ax0 <= bx0 && ay0 <= by0 && ax1 >= bx1 && ay1 >= by1
    }
}

/// The secrets painted so far, in a fixed list so that noting one does not allocate.
#[derive(Default)]
pub(crate) struct SecretRects {
    rects: [PixelEdges; MAX_GLASS_SECRETS],
    len: usize,
    /// More were painted than the list holds.
    full: bool,
    /// [`WARN_GLASS_SECRETS`] was raised. Kept between paints.
    warned: bool,
    /// The last finished paint noted a secret.
    painted: bool,
    on_screen: bool,
}

impl SecretRects {
    /// Starts a paint.
    pub(crate) fn begin(&mut self) {
        *self = SecretRects {
            warned: self.warned,
            painted: self.painted,
            on_screen: self.on_screen,
            ..SecretRects::default()
        };
    }

    /// Ends a paint. The result is kept apart from the boxes, which a wipe can clear before the
    /// frame is handed over.
    pub(crate) fn end(&mut self) {
        self.painted = self.len > 0;
    }

    /// The painted frame goes to the renderer. A frame lost to a panic never gets here, and the
    /// frame before it stays on the screen.
    pub(crate) fn handed_over(&mut self) {
        self.on_screen = self.painted;
    }

    /// Whether the last frame handed over showed a secret, or a paint since then noted one.
    pub(crate) fn on_screen(&self) -> bool {
        self.on_screen
    }

    /// `r` is in physical px.
    pub(crate) fn note(&mut self, r: Rect) {
        self.on_screen = true;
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

    /// Whether glass that shows what is drawn in `reach` (physical px) could show a secret. Must
    /// run inside the runtime.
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
    /// Turns the walk's check off on this thread, for tests of the renderer's own check.
    pub(crate) static BLIND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl BuildCx<'_> {
    /// Marks `e` as a secret, for good. The mark covers its box and everything its descendants
    /// draw. A removed `e` is ignored.
    ///
    /// - A glass surface ([`Visual::glass`]) that could show it draws its solid fallback.
    /// - While [`Env::secrets_hidden`](crate::Env::secrets_hidden) is true, for example when an
    ///   iPhone's screen is recorded, a solid shape is drawn in its place. Layout, touches and the
    ///   accessibility tree do not change. A box as wide as its content still tells the length, so
    ///   give it a fixed size.
    /// - On an iPhone whose app turned the privacy cover off, `e` stays out of the picture iOS
    ///   keeps of the app.
    ///
    /// **The element shows again when the capture ends.** An app that reveals a secret on demand
    /// should close it when `Env::secrets_hidden` turns true. Offer a copy button that needs no
    /// reveal, for a system that reports a capture by mistake.
    ///
    /// Mark what the framework cannot recognise: a code drawn as shapes, a picture of a document, a
    /// plain text with a copy of a secret. A secret field and text in a
    /// [`TextStyle::sensitive`](crate::TextStyle) style need no mark. **What is not marked shows in
    /// a capture**, also in a snackbar or a dialog that repeats a marked value. Mark the value and
    /// not the card around it: a menu or a sheet built inside a marked card is hidden too and still
    /// takes touches.
    ///
    /// The mark wipes nothing and hides nothing from accessibility services.
    ///
    /// [`Visual::glass`]: crate::Visual::glass
    pub fn mark_secret(&mut self, e: ElementId) {
        self.tree.borrow_mut().mark_secret(e);
    }

    /// Declares that the text input `e` masks its secret itself while
    /// [`Env::secrets_hidden`](crate::Env::secrets_hidden) is true, in every element it draws. It
    /// is then drawn with its bullets. Without this call, a solid shape takes its place.
    ///
    /// For widgets that build their own field. `secret_field` calls it. An editor that is not
    /// masked is still drawn as a solid shape, and so is an `e` marked with
    /// [`BuildCx::mark_secret`]. A removed `e` is ignored.
    pub fn mark_self_masking(&mut self, e: ElementId) {
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            element.masks_itself = true;
        }
    }
}
