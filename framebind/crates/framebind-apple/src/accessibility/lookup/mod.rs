// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! An element's way to its node: a weak reference to the shared state and the node's id, read
//! again on every question. UIKit's and AppKit's elements hold one. An element VoiceOver keeps
//! past its node, past `forget_tree` or past the host's destroy answers nothing, and keeps no
//! state alive.
//!
//! A `Lookup` has no drop glue: `objc2` drops a class's ivars before the superclass's `dealloc`
//! runs, and `UIAccessibilityElement`'s `dealloc` can ask `accessibilityContainer` (Flutter issue
//! 87247), which reads the ivars again. So the element's `Drop`, which runs before its ivars go,
//! calls [`Lookup::release`]: the weak reference is dropped there, and every later read answers
//! nothing from ivars that are still valid.

use std::cell::Cell;
use std::mem::ManuallyDrop;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::{Rc, Weak};

use accesskit::{Action, NodeId, TreeId};
use accesskit_consumer::NodeRef;
use framebind_text::unwind::drop_panic_payload;

use super::mapping::{NestedControls, custom_actions, holder};
use super::{Shared, Target};
use crate::log;

#[cfg(test)]
mod tests;

/// The shared state an element reads, held weakly, and its node. Its owner calls
/// [`Lookup::release`] before it goes; a `Lookup` dropped without it keeps the weak count.
pub(crate) struct Lookup<E> {
    /// Read only while `released` is false.
    shared: ManuallyDrop<Weak<Shared<E>>>,
    released: Cell<bool>,
    node: NodeId,
}

impl<E> Lookup<E> {
    pub(crate) fn new(shared: Weak<Shared<E>>, node: NodeId) -> Lookup<E> {
        Lookup {
            shared: ManuallyDrop::new(shared),
            released: Cell::new(false),
            node,
        }
    }

    /// Drops the weak reference; from then on the lookup answers nothing. A second call does
    /// nothing.
    pub(crate) fn release(&self) {
        if self.released.replace(true) {
            return;
        }
        // SAFETY: `released` was false, so this is the one read that takes the `Weak` out, and
        // no read of `shared` follows it (`shared()` checks `released` first). The field is a
        // `ManuallyDrop`, so the bits left behind are never dropped again.
        let shared = unsafe { std::ptr::read(&*self.shared) };
        drop(shared);
    }

    pub(crate) fn node(&self) -> NodeId {
        self.node
    }

    /// The shared state, while the glue lives and the lookup is not released.
    pub(crate) fn shared(&self) -> Option<Rc<Shared<E>>> {
        if self.released.get() {
            return None;
        }
        self.shared.upgrade()
    }

    /// Runs `body` as one question while the glue lives and the lookup is not released; `None`
    /// otherwise. A panic in `body` stops there: the system calls an element through
    /// `extern "C-unwind"` methods, and an unwind into its frames is undefined. The payload is
    /// dropped (a payload whose `Drop` panics too is leaked), a fixed `panic=element` line is
    /// logged, and the answer is `None`.
    pub(crate) fn ask<T>(&self, body: impl FnOnce(&Rc<Shared<E>>) -> Option<T>) -> Option<T> {
        let shared = self.shared()?;
        let _question = shared.question();
        catch_unwind(AssertUnwindSafe(|| body(&shared))).unwrap_or_else(|payload| {
            drop_panic_payload(payload);
            log::process_error("panic=element");
            None
        })
    }

    /// The object that holds the element ([`holder`]), which UIKit calls its container and AppKit
    /// its parent: an element, or the view for a top-level node. `None` for a node the tree does
    /// not hold.
    pub(crate) fn container(&self, shared: &Shared<E>, nested: NestedControls) -> Option<Target> {
        self.read(shared, |node| {
            holder(node, nested).map_or(Target::View, |parent| Target::Element(parent.locate().0))
        })
    }

    /// Queues `action` on the node when `supported` says the node takes it; true when queued.
    pub(crate) fn act(
        &self,
        shared: &Shared<E>,
        action: Action,
        supported: impl FnOnce(&NodeRef) -> bool,
    ) -> bool {
        self.read(shared, supported) == Some(true) && shared.queue(self.node, action)
    }

    /// Queues a click on `action`, a custom action's node, when it is one of this node's extra
    /// actions now; true when queued. Another node's action, or one the tree no longer holds,
    /// is refused.
    pub(crate) fn perform(&self, shared: &Shared<E>, action: NodeId) -> bool {
        let owned = self.read(shared, |node| {
            custom_actions(node).any(|(extra, _)| extra == action)
        });
        owned == Some(true) && shared.queue(action, Action::Click)
    }

    /// Runs `read` on the node in `shared`'s tree. `None` while there is no tree or it is
    /// borrowed, and for a node the tree no longer holds (a stale id).
    pub(crate) fn read<T>(
        &self,
        shared: &Shared<E>,
        read: impl FnOnce(&NodeRef) -> T,
    ) -> Option<T> {
        shared
            .read_tree(|tree| {
                tree.state()
                    .node_by_tree_local_id(self.node, TreeId::ROOT)
                    .map(|node| read(&node))
            })
            .flatten()
    }
}
