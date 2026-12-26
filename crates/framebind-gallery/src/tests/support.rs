//! The test steps the gallery's test files share (rule 94): on the `Phone` harness, following a
//! new shell, tapping a node, and a list row's swipe and long press; on the `TestApp` harness, a
//! probe of the theme source; and an HTTPS plugin reply. The helpers that read the accessibility
//! tree are in `accessibility/mod.rs`.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::Role;
use framebind_core::{BuildCx, ElementId, PointerPhase, View};
use framebind_plugin_https::platform::ReplyWriter;
use framebind_widgets::{ThemeSource, theme_source};

use super::{MS, Phone, SCALE, node_box};
use crate::probe;

impl Phone {
    /// A long press at the point `(x, y)` px: held until it fires, then lifted.
    pub(super) fn long_press(&mut self, x: f32, y: f32) {
        self.touch(PointerPhase::Down, x, y, 400);
        self.now += 500 * MS;
        self.app.frame(self.now);
        self.touch(PointerPhase::Up, x, y, 16);
        self.settle();
    }
}

/// The navigator shown is a new one (a tab, a resize, a scene left): the phone's handle follows
/// it.
pub(super) fn refresh(p: &mut Phone) {
    p.g = probe().expect("the shell is built");
}

/// Taps the one node of `role` named `name` and settles.
pub(super) fn tap_node(p: &mut Phone, role: Role, name: &str) {
    let b = node_box(p, role, name);
    p.tap(b);
    p.settle();
}

/// The box (`[x, y, w, h]`, px) of the list row named `title`.
pub(super) fn row_box(p: &mut Phone, title: &str) -> [f32; 4] {
    node_box(p, Role::ListItem, title)
}

/// A swipe to the right across the list row named `title`, as the old List page's test made it.
pub(super) fn swipe_delete(p: &mut Phone, title: &str) {
    let b = row_box(p, title);
    let y = b[1] + b[3] / 2.0;
    p.drag((40.0 * SCALE, y), (360.0 * SCALE, y), 10, 16);
    p.settle();
}

/// A long press on the middle of the list row named `title`.
pub(super) fn long_press_row(p: &mut Phone, title: &str) {
    let b = row_box(p, title);
    p.long_press(b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
}

/// A view that keeps the theme source it was built with.
pub(crate) fn theme_probe(kept: Rc<Cell<Option<ThemeSource>>>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        kept.set(Some(theme_source(cx)));
        cx.element()
    }
}

/// An HTTPS reply with `status`, no kept header and `body`, written by the plugin's reply writer.
pub(super) fn https_reply(status: u32, body: &[u8]) -> Vec<u8> {
    let cap = u32::try_from(body.len()).expect("a small body");
    let mut reply =
        ReplyWriter::new(i64::from(status), &[], body.len(), cap).expect("a valid status");
    reply.push_body(body).expect("the body fits its cap");
    reply.finish()
}
