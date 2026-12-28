//! What the glue and the elements share on the main thread. The system calls an element outside any
//! export, so an element holds a `Weak<Shared>`.
//!
//! Every borrow is a `try_borrow`, so a call from inside another finds nothing and does not panic
//! into the system. No borrow is held while the hook runs or while an element is dropped, since
//! both can come back here.

use std::cell::{Cell, RefCell, RefMut};
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::fmt;
use std::ptr::NonNull;

use accesskit::{Action, NodeId, TreeId};
use accesskit_consumer::Tree;

use super::mapping::ElementRule;

/// Most element actions that wait for a flush. A person never fills the queue, so a full one means
/// that no flush runs. Further actions are refused and counted.
pub(crate) const MAX_QUEUED_ACTIONS: usize = 32;

/// The shell's hook, a C function and its context. It only schedules a flush on the main queue, and
/// is never called under a borrow of [`Shared`].
#[derive(Clone, Copy)]
pub(crate) struct Hook {
    call: extern "C" fn(*mut c_void),
    context: *mut c_void,
}

impl Hook {
    pub(crate) fn new(call: extern "C" fn(*mut c_void), context: *mut c_void) -> Hook {
        Hook { call, context }
    }

    pub(crate) fn run(self) {
        (self.call)(self.context);
    }
}

/// An element's action, waiting for the flush.
#[derive(Clone, Copy)]
pub(super) struct Queued {
    pub(super) node: NodeId,
    pub(super) action: Action,
}

pub(crate) struct Shared<E> {
    tree: RefCell<Option<Tree>>,
    elements: RefCell<HashMap<NodeId, E>>,
    view: Cell<Option<NonNull<c_void>>>,
    hook: Cell<Option<Hook>>,
    actions: RefCell<VecDeque<Queued>>,
    refused: Cell<u32>,
    /// Pixels per point of the held tree.
    scale: Cell<f64>,
    /// The element VoiceOver's cursor is on.
    platform_focus: Cell<Option<NodeId>>,
    activated: Cell<bool>,
    deactivated: Cell<bool>,
    flush_scheduled: Cell<bool>,
    retry_wanted: Cell<bool>,
    /// An action changed the app, or panicked and may have. Not in the flush's answer, which a
    /// panic in a later action would lose.
    frame_wanted: Cell<bool>,
    /// Questions and element methods that run now.
    busy: Cell<u32>,
}

impl<E> Default for Shared<E> {
    fn default() -> Shared<E> {
        Shared {
            tree: RefCell::new(None),
            elements: RefCell::new(HashMap::new()),
            view: Cell::new(None),
            hook: Cell::new(None),
            actions: RefCell::new(VecDeque::new()),
            refused: Cell::new(0),
            scale: Cell::new(1.0),
            platform_focus: Cell::new(None),
            activated: Cell::new(false),
            deactivated: Cell::new(false),
            flush_scheduled: Cell::new(false),
            retry_wanted: Cell::new(false),
            frame_wanted: Cell::new(false),
            busy: Cell::new(0),
        }
    }
}

/// Held while a question or an element method runs. When the last one ends, it calls the hook for a
/// flush that found the state busy.
pub(crate) struct Question<'a, E> {
    shared: &'a Shared<E>,
}

impl<E> Drop for Question<'_, E> {
    fn drop(&mut self) {
        let busy = self.shared.busy.get().saturating_sub(1);
        self.shared.busy.set(busy);
        if busy == 0 && self.shared.retry_wanted.replace(false) {
            self.shared.call_hook();
        }
    }
}

/// Held while a flush runs the queued actions. A panic leaves the rest in the queue, and the drop
/// then asks for another flush.
pub(super) struct Running<'a, E> {
    shared: &'a Shared<E>,
}

impl<E> Drop for Running<'_, E> {
    fn drop(&mut self) {
        if self.shared.queued() > 0 {
            self.shared.schedule();
        }
    }
}

impl<E> Shared<E> {
    pub(crate) fn question(&self) -> Question<'_, E> {
        self.busy.set(self.busy.get().saturating_add(1));
        Question { shared: self }
    }

    /// `None` while there is no tree or it is borrowed.
    pub(crate) fn read_tree<T>(&self, read: impl FnOnce(&Tree) -> T) -> Option<T> {
        let tree = self.tree.try_borrow().ok()?;
        tree.as_ref().map(read)
    }

    /// `None` while the map is borrowed.
    pub(crate) fn read_elements<T>(
        &self,
        read: impl FnOnce(&HashMap<NodeId, E>) -> T,
    ) -> Option<T> {
        self.elements.try_borrow().ok().map(|map| read(&map))
    }

    /// Keeps `element` for `node`. False while the map is borrowed. An element it replaces is
    /// dropped after the borrow.
    pub(crate) fn insert_element(&self, node: NodeId, element: E) -> bool {
        let Ok(mut map) = self.elements.try_borrow_mut() else {
            return false;
        };
        let old = map.insert(node, element);
        drop(map);
        drop(old);
        true
    }

    /// Queues `action` for the next flush. Refused before attach, for a node that is not in the
    /// tree, while the tree or the queue is borrowed, and when the queue is full. The first action
    /// after a flush calls the hook.
    pub(crate) fn queue(&self, node: NodeId, action: Action) -> bool {
        if !self.is_attached() {
            return false;
        }
        let held = self.read_tree(|tree| {
            tree.state()
                .node_by_tree_local_id(node, TreeId::ROOT)
                .is_some()
        });
        if held != Some(true) {
            return false;
        }
        let Ok(mut actions) = self.actions.try_borrow_mut() else {
            return false;
        };
        if actions.len() >= MAX_QUEUED_ACTIONS {
            self.refused.set(self.refused.get().saturating_add(1));
            return false;
        }
        actions.push_back(Queued { node, action });
        drop(actions);
        if !self.flush_scheduled.replace(true) {
            self.call_hook();
        }
        true
    }

    #[cfg(any(test, target_os = "ios"))]
    pub(crate) fn set_platform_focus(&self, node: Option<NodeId>) {
        self.platform_focus.set(node);
    }

    /// The host view's address, from attach until the glue is dropped.
    pub(crate) fn view(&self) -> Option<NonNull<c_void>> {
        self.view.get()
    }

    pub(crate) fn scale(&self) -> f64 {
        self.scale.get()
    }
}

impl<E: Clone> Shared<E> {
    /// The element of `node`, made with `make` and kept when the map has none. `None` for the root,
    /// which the view stands for, for a node that is hidden or not in the tree, and while the tree
    /// or the map is borrowed. A node that turned hidden keeps its element, but it is not handed
    /// out. No borrow is held while `make` runs.
    pub(crate) fn element_or_make(
        &self,
        node: NodeId,
        make: impl FnOnce() -> Option<E>,
    ) -> Option<E> {
        let listed = self.read_tree(|tree| {
            tree.state()
                .node_by_tree_local_id(node, TreeId::ROOT)
                .is_some_and(|found| {
                    !found.is_root() && ElementRule::of(&found) != ElementRule::Hidden
                })
        })?;
        if !listed {
            return None;
        }
        if let Some(kept) = self.read_elements(|map| map.get(&node).cloned())? {
            return Some(kept);
        }
        let element = make()?;
        self.insert_element(node, element.clone())
            .then_some(element)
    }
}

impl<E> Shared<E> {
    /// Keeps the view and the hook. False for a second attach.
    pub(super) fn attach(&self, view: NonNull<c_void>, hook: Hook) -> bool {
        let Ok(mut actions) = self.actions.try_borrow_mut() else {
            return false;
        };
        if self.view.get().is_some() {
            return false;
        }
        actions.reserve_exact(MAX_QUEUED_ACTIONS);
        self.view.set(Some(view));
        self.hook.set(Some(hook));
        true
    }

    pub(super) fn detach(&self) {
        self.view.set(None);
        self.hook.set(None);
    }

    pub(super) fn is_attached(&self) -> bool {
        self.view.get().is_some()
    }

    pub(super) fn is_tree_borrowed(&self) -> bool {
        self.tree.try_borrow_mut().is_err()
    }

    pub(super) fn has_tree(&self) -> bool {
        self.read_tree(|_| ()).is_some()
    }

    pub(super) fn is_busy(&self) -> bool {
        self.busy.get() > 0
    }

    pub(super) fn tree_mut(&self) -> Option<RefMut<'_, Option<Tree>>> {
        self.tree.try_borrow_mut().ok()
    }

    pub(super) fn set_scale(&self, scale: f64) {
        self.scale.set(scale);
    }

    pub(super) fn platform_focus(&self) -> Option<NodeId> {
        self.platform_focus.get()
    }

    /// Asks the flush to turn accessibility on or off.
    pub(super) fn ask_activation(&self, active: bool) {
        self.activated.set(active);
        self.deactivated.set(!active);
        self.schedule();
    }

    /// Takes what the flush was asked for: `Some(true)` to build, `Some(false)` to turn off.
    pub(super) fn take_activation(&self) -> Option<bool> {
        if self.deactivated.replace(false) {
            return Some(false);
        }
        self.activated.replace(false).then_some(true)
    }

    /// Keeps the flush asked for and retries it when the running question ends.
    pub(super) fn answer_busy(&self) {
        self.flush_scheduled.set(true);
        self.retry_wanted.set(true);
    }

    pub(super) fn running(&self) -> Running<'_, E> {
        Running { shared: self }
    }

    /// Runs one action. A frame is wanted when it answers true and when it panics.
    pub(super) fn run_action(&self, action: impl FnOnce() -> bool) {
        let before = self.frame_wanted.replace(true);
        let wanted = action();
        self.frame_wanted.set(before || wanted);
    }

    pub(super) fn take_frame_wanted(&self) -> bool {
        self.frame_wanted.replace(false)
    }

    pub(super) fn begin_flush(&self) {
        self.flush_scheduled.set(false);
    }

    pub(super) fn queued(&self) -> usize {
        self.actions.try_borrow().map_or(0, |actions| actions.len())
    }

    pub(super) fn pop_action(&self) -> Option<Queued> {
        self.actions.try_borrow_mut().ok()?.pop_front()
    }

    pub(super) fn clear_actions(&self) {
        if let Ok(mut actions) = self.actions.try_borrow_mut() {
            actions.clear();
        }
    }

    /// Takes the tree and every element out. The caller drops the elements, with no borrow held.
    pub(super) fn drop_tree(&self) -> HashMap<NodeId, E> {
        let (tree, elements) = (self.tree.try_borrow_mut(), self.elements.try_borrow_mut());
        // Only the glue's own calls drop the tree. They run inside an export, and no element calls
        // an export while it holds a borrow. A failure would keep the app's text in memory.
        debug_assert!(
            tree.is_ok() && elements.is_ok(),
            "the tree or the map is borrowed while the glue drops them"
        );
        let tree = tree.ok().and_then(|mut tree| tree.take());
        let elements = elements.ok().map(|mut map| std::mem::take(&mut *map));
        self.platform_focus.set(None);
        drop(tree);
        elements.unwrap_or_default()
    }

    /// Takes the elements of `removed` out of the map. The caller drops them, with no borrow held.
    pub(super) fn take_elements(&self, removed: &[NodeId]) -> Vec<E> {
        let Ok(mut map) = self.elements.try_borrow_mut() else {
            return Vec::new();
        };
        removed.iter().filter_map(|id| map.remove(id)).collect()
    }

    fn schedule(&self) {
        if !self.flush_scheduled.replace(true) {
            self.call_hook();
        }
    }

    fn call_hook(&self) {
        if let Some(hook) = self.hook.get() {
            hook.run();
        }
    }
}

#[cfg(test)]
impl<E> Shared<E> {
    pub(crate) fn refused(&self) -> u32 {
        self.refused.get()
    }

    pub(crate) fn flush_scheduled(&self) -> bool {
        self.flush_scheduled.get()
    }

    pub(crate) fn retry_wanted(&self) -> bool {
        self.retry_wanted.get()
    }

    pub(crate) fn frame_wanted(&self) -> bool {
        self.frame_wanted.get()
    }

    pub(crate) fn hold_elements(&self) -> RefMut<'_, HashMap<NodeId, E>> {
        self.elements.borrow_mut()
    }

    pub(crate) fn hold_tree(&self) -> RefMut<'_, Option<Tree>> {
        self.tree.borrow_mut()
    }

    pub(crate) fn is_free(&self) -> bool {
        self.tree.try_borrow_mut().is_ok()
            && self.elements.try_borrow_mut().is_ok()
            && self.actions.try_borrow_mut().is_ok()
    }
}

/// Counts and flags only, since the tree and the elements hold the app's text.
impl<E> fmt::Debug for Shared<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let elements = self.elements.try_borrow().map(|map| map.len()).ok();
        f.debug_struct("Shared")
            .field("tree", &self.tree.try_borrow().map(|t| t.is_some()).ok())
            .field("elements", &elements)
            .field("attached", &self.view.get().is_some())
            .field("queued", &self.queued())
            .field("refused", &self.refused.get())
            .field("flush_scheduled", &self.flush_scheduled.get())
            .field("retry_wanted", &self.retry_wanted.get())
            .field("busy", &self.busy.get())
            .finish()
    }
}
