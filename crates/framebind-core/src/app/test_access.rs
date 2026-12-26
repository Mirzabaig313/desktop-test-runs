//! What the crate's tests read and drive of an [`App`] that the public API does not offer.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use framebind_render::scene::{INSTANCE_KINDS, Scene};

use super::App;
use super::handlers::{activate_slot, scroll_page_slot};
use super::hit_path::{KEPT_PATH_GROWTHS, PLACEMENT_SCANS};
use crate::accessibility::{self, FieldText};
use crate::element::ElementId;
use crate::semantics::{ScrollStep, Semantics};
use crate::style::Transform;
use crate::view::BuildCx;

impl App {
    /// The modal element that counts, by the last paint ([`accessibility::modal_root`], which the
    /// focus order and the accessibility tree use) and by the tree alone
    /// ([`accessibility::modal_in_tree`], which a focus request uses).
    pub(crate) fn modal_by_paint_and_by_tree(&self) -> (Option<ElementId>, Option<ElementId>) {
        let tree = self.tree.borrow();
        (
            accessibility::modal_root(&tree, &self.hits),
            accessibility::modal_in_tree(&tree),
        )
    }

    /// How many linear scans [`painted_placement`](super::hit_path::painted_placement) made on this thread.
    pub(crate) fn placement_scans(&self) -> usize {
        PLACEMENT_SCANS.with(Cell::get)
    }

    /// How many hit path fills on this thread had to grow the list they filled.
    pub(crate) fn kept_path_growths(&self) -> usize {
        KEPT_PATH_GROWTHS.with(Cell::get)
    }

    pub(crate) fn now_ns(&self) -> i64 {
        self.clock.frame_ns()
    }

    pub(crate) fn timer_owners(&self) -> usize {
        self.clock.timer_owners()
    }

    /// The recycled scene's room ([`Scene::instance_capacities`]), if one is kept.
    pub(crate) fn spare_scene_room(&self) -> Option<[usize; INSTANCE_KINDS]> {
        self.spare_scene.as_ref().map(Scene::instance_capacities)
    }

    /// The layouts text element `e` keeps: it grows when a paint makes one.
    pub(crate) fn text_layouts_of(&self, e: ElementId) -> usize {
        let tree = self.tree.borrow();
        tree.elements
            .get(e)
            .and_then(|el| el.text.as_ref())
            .map_or(0, crate::element::TextContent::kept_layouts)
    }

    /// The boxes the last paint made, one per painted (not culled) element.
    pub(crate) fn painted_count(&self) -> usize {
        self.hits.len()
    }

    pub(crate) fn set_children_ops(&self) -> usize {
        self.tree.borrow().set_children_ops
    }

    /// A text element's content, as it will be laid out.
    pub(crate) fn text_content(&self, e: ElementId) -> Option<String> {
        let tree = self.tree.borrow();
        tree.elements
            .get(e)?
            .text
            .as_ref()
            .map(|t| t.content.clone())
    }

    /// See `Tree::edit_content_work`.
    pub(crate) fn edit_content_work(&self) -> usize {
        self.tree.borrow().edit_content_work
    }

    /// Runs `f` with a [`BuildCx`] on the app's tree, outside any scope, then flushes: for
    /// handlers and bindings added after the build.
    pub(crate) fn with_cx<R>(&mut self, f: impl FnOnce(&mut BuildCx) -> R) -> R {
        let env = self.env;
        let r = self.rt.enter(|| {
            f(&mut BuildCx {
                tree: &self.tree,
                env,
            })
        });
        self.flush();
        r
    }

    /// Runs `f` in the runtime with no flush after it, as a write from code the app did not
    /// run (another thread's value, a host callback) lands before the next call into the app.
    pub(crate) fn write_without_flush<R>(&mut self, f: impl FnOnce() -> R) -> R {
        self.rt.enter(f)
    }

    /// `e`'s painted box from the last paint, `(x, y, w, h)` in absolute dp.
    pub(crate) fn hit_box(&self, e: ElementId) -> Option<(f32, f32, f32, f32)> {
        self.hits
            .iter()
            .find(|h| h.id == e)
            .map(|h| (h.x, h.y, h.w, h.h))
    }

    /// `e`'s accessibility node id, if a build gave it one and `e` was alive at the last build.
    pub(crate) fn a11y_node(&self, e: ElementId) -> Option<accesskit::NodeId> {
        self.a11y_ids.get(e)
    }

    /// What `e`'s text input shows accessibility services, as the next tree build sees it.
    pub(crate) fn a11y_field(&self, e: ElementId) -> Option<FieldText> {
        self.a11y_fields().remove(&e)
    }

    /// Weak handles to every layout text element `e` keeps (its laid-out widths and its
    /// editor's painted one), so holding them keeps nothing alive.
    pub(crate) fn kept_layouts_of(&self, e: ElementId) -> Vec<Weak<framebind_text::TextLayout>> {
        self.tree
            .borrow()
            .kept_text_layouts(e)
            .iter()
            .map(Rc::downgrade)
            .collect()
    }

    /// The room of the table of kept text input values and of the table of runs, for tests
    /// that a wipe frees them.
    pub(crate) fn a11y_table_capacities(&self) -> (usize, usize) {
        (
            self.a11y_cache.borrow().capacity(),
            self.a11y_texts.capacity(),
        )
    }

    /// How many text inputs' runs the last accessibility tree left for its actions.
    pub(crate) fn a11y_runs_kept(&self) -> usize {
        self.a11y_texts.len()
    }

    /// How many recycled scenes were overwritten before they dropped, on this thread.
    pub(crate) fn scene_wipes(&self) -> usize {
        super::wipe::SCENE_WIPES.with(Cell::get)
    }

    /// Whether no text input's value is kept between builds.
    pub(crate) fn a11y_cache_is_empty(&self) -> bool {
        self.a11y_cache.borrow().is_empty()
    }

    /// See `A11yIds::key`.
    pub(crate) fn a11y_key(
        &self,
        id: accesskit::NodeId,
    ) -> Option<(ElementId, accessibility::Part)> {
        self.a11y_ids.key(id)
    }

    /// Gives `e` the transform `t` straight to the tree, as `bind_transform` does after its
    /// binding runs, to check the tree draws only a clamped one.
    pub(crate) fn set_transform_directly(&self, e: ElementId, t: Transform) {
        self.tree.borrow_mut().set_transform(e, t);
    }

    /// `e`'s children, in order.
    pub(crate) fn children_of(&self, e: ElementId) -> Vec<ElementId> {
        let tree = self.tree.borrow();
        tree.elements
            .get(e)
            .map_or_else(Vec::new, |el| el.children.clone())
    }

    /// See `Tree::semantics_of`.
    pub(crate) fn semantics_of(&self, e: ElementId) -> Option<Semantics> {
        self.tree.borrow().semantics_of(e)
    }

    /// `Tree::a11y_dirty`, cleared.
    pub(crate) fn take_a11y_dirty(&self) -> bool {
        std::mem::take(&mut self.tree.borrow_mut().a11y_dirty)
    }

    /// Calls `e`'s `on_activate` and flushes; false without one, or while its enabled value
    /// is false (see [`BuildCx::bind_enabled`]), as a real activation is.
    pub(crate) fn activate(&mut self, e: ElementId) -> bool {
        let ran =
            self.activation_open(e) && self.call_at(e, &|el| Some(activate_slot(el)), |h| h());
        self.flush();
        ran
    }

    /// Calls `e`'s `on_scroll_page` and flushes; `None` without one.
    pub(crate) fn scroll_page(&mut self, e: ElementId, step: ScrollStep) -> Option<bool> {
        let mut moved = None;
        self.call(e, scroll_page_slot, |h| moved = Some(h(step)));
        self.flush();
        moved
    }

    /// The labels of `e`'s extra actions, in order.
    pub(crate) fn a11y_action_labels(&self, e: ElementId) -> Vec<String> {
        let tree = self.tree.borrow();
        tree.elements.get(e).map_or_else(Vec::new, |el| {
            el.a11y_actions.iter().map(|a| a.label.clone()).collect()
        })
    }
}
