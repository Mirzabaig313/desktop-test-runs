// Portions derived from accesskit_ios 0.3.0. Copyright 2026 The AccessKit Authors. Used under the MIT licence; see THIRD-PARTY.md.
// Derived from the Flutter engine. Copyright 2013 The Flutter Authors. All rights reserved. BSD-style licence; see THIRD-PARTY.md.

//! An element's way to its node: a weak reference to the shared state and the node's id. VoiceOver
//! may keep an element longer than its node or the host. Such an element answers nothing.
//!
//! A [`Lookup`] has no drop glue. `objc2` drops a class's ivars before the superclass's `dealloc`,
//! which can ask `accessibilityContainer` and so read the ivars again
//! (<https://github.com/flutter/flutter/issues/87247>). The element's `Drop` runs earlier and calls
//! [`Lookup::release`], after which every read answers nothing from ivars that are still valid.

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

/// Its owner calls [`Lookup::release`] before it goes. Without that the weak count leaks.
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

    /// Drops the weak reference. From then on the lookup answers nothing.
    pub(crate) fn release(&self) {
        if self.released.replace(true) {
            return;
        }
        // SAFETY: `released` was false, so nothing took the `Weak` out before, and `shared()` never
        // reads it again. The field is a `ManuallyDrop`, so the bits left behind are not dropped.
        let shared = unsafe { std::ptr::read(&*self.shared) };
        drop(shared);
    }

    pub(crate) fn node(&self) -> NodeId {
        self.node
    }

    pub(crate) fn shared(&self) -> Option<Rc<Shared<E>>> {
        if self.released.get() {
            return None;
        }
        self.shared.upgrade()
    }

    /// Runs `body` as one question. `None` once the glue is gone or the lookup released, and for a
    /// panic in `body`, which is logged as `panic=element`: the system called through an
    /// `extern "C-unwind"` method, and a panic must not unwind into its frames.
    pub(crate) fn ask<T>(&self, body: impl FnOnce(&Rc<Shared<E>>) -> Option<T>) -> Option<T> {
        let shared = self.shared()?;
        let _question = shared.question();
        catch_unwind(AssertUnwindSafe(|| body(&shared))).unwrap_or_else(|payload| {
            drop_panic_payload(payload);
            log::process_error("panic=element");
            None
        })
    }

    /// What holds the element, which UIKit calls its container and AppKit its parent.
    pub(crate) fn container(&self, shared: &Shared<E>, nested: NestedControls) -> Option<Target> {
        self.read(shared, |node| {
            holder(node, nested).map_or(Target::View, |parent| Target::Element(parent.locate().0))
        })
    }

    /// Queues `action` when the node takes it. True when queued.
    pub(crate) fn act(
        &self,
        shared: &Shared<E>,
        action: Action,
        supported: impl FnOnce(&NodeRef) -> bool,
    ) -> bool {
        self.read(shared, supported) == Some(true) && shared.queue(self.node, action)
    }

    /// Queues a click on the node `action` when it is one of this node's extra actions now. True
    /// when queued.
    pub(crate) fn perform(&self, shared: &Shared<E>, action: NodeId) -> bool {
        let owned = self.read(shared, |node| {
            custom_actions(node).any(|(extra, _)| extra == action)
        });
        owned == Some(true) && shared.queue(action, Action::Click)
    }

    /// Reads the node. `None` when the tree is borrowed or gone, or no longer has the node.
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
