//! Access to an [`App`]'s internals for the crate's tests.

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
    pub(crate) fn env_for_test(&self) -> crate::Env {
        self.env
    }

    /// The modal element that counts, by the last paint and by the tree alone.
    pub(crate) fn modal_by_paint_and_by_tree(&self) -> (Option<ElementId>, Option<ElementId>) {
        let tree = self.tree.borrow();
        (
            accessibility::modal_root(&tree, &self.hits),
            accessibility::modal_in_tree(&tree),
        )
    }

    /// Linear scans [`painted_placement`](super::hit_path::painted_placement) made on this thread.
    pub(crate) fn placement_scans(&self) -> usize {
        PLACEMENT_SCANS.with(Cell::get)
    }

    /// Hit path fills on this thread that had to grow their list.
    pub(crate) fn kept_path_growths(&self) -> usize {
        KEPT_PATH_GROWTHS.with(Cell::get)
    }

    pub(crate) fn now_ns(&self) -> i64 {
        self.clock.frame_ns()
    }

    pub(crate) fn timer_owners(&self) -> usize {
        self.clock.timer_owners()
    }

    pub(crate) fn spare_scene_room(&self) -> Option<[usize; INSTANCE_KINDS]> {
        self.spare_scene.as_ref().map(Scene::instance_capacities)
    }

    /// Whether `e` holds the parts that few elements have.
    pub(crate) fn has_rare_parts(&self, e: ElementId) -> bool {
        let tree = self.tree.borrow();
        tree.elements.get(e).is_some_and(|el| el.rare.is_made())
    }

    /// The number of layouts text element `e` keeps.
    pub(crate) fn text_layouts_of(&self, e: ElementId) -> usize {
        let tree = self.tree.borrow();
        tree.elements
            .get(e)
            .and_then(|el| el.text.as_ref())
            .map_or(0, crate::element::TextContent::kept_layouts)
    }

    /// The number of boxes the last paint made. Culled elements have none.
    pub(crate) fn painted_count(&self) -> usize {
        self.hits.len()
    }

    pub(crate) fn set_children_ops(&self) -> usize {
        self.tree.borrow().set_children_ops
    }

    pub(crate) fn text_content(&self, e: ElementId) -> Option<String> {
        let tree = self.tree.borrow();
        tree.elements
            .get(e)?
            .text
            .as_ref()
            .map(|t| t.content.clone())
    }

    pub(crate) fn edit_content_work(&self) -> usize {
        self.tree.borrow().edit_content_work
    }

    /// Runs `f` with a [`BuildCx`] outside any scope, then flushes. For handlers and bindings added
    /// after the build.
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

    /// Runs `f` in the runtime with no flush after it, like a write from code the app did not run.
    pub(crate) fn write_without_flush<R>(&mut self, f: impl FnOnce() -> R) -> R {
        self.rt.enter(f)
    }

    /// `e`'s last painted box, `(x, y, w, h)` in absolute dp.
    pub(crate) fn hit_box(&self, e: ElementId) -> Option<(f32, f32, f32, f32)> {
        self.hits
            .iter()
            .find(|h| h.id == e)
            .map(|h| (h.x, h.y, h.w, h.h))
    }

    pub(crate) fn a11y_node(&self, e: ElementId) -> Option<accesskit::NodeId> {
        self.a11y_ids.get(e)
    }

    /// What `e`'s text input shows accessibility services.
    pub(crate) fn a11y_field(&self, e: ElementId) -> Option<FieldText> {
        self.a11y_fields().remove(&e)
    }

    /// Weak handles to every layout text element `e` keeps.
    pub(crate) fn kept_layouts_of(&self, e: ElementId) -> Vec<Weak<framebind_text::TextLayout>> {
        self.tree
            .borrow()
            .kept_text_layouts(e)
            .iter()
            .map(Rc::downgrade)
            .collect()
    }

    /// The room of the tables of kept text input values and of runs.
    pub(crate) fn a11y_table_capacities(&self) -> (usize, usize) {
        (
            self.a11y_cache.borrow().capacity(),
            self.a11y_texts.capacity(),
        )
    }

    /// The number of text inputs whose runs the last accessibility tree kept for its actions.
    pub(crate) fn a11y_runs_kept(&self) -> usize {
        self.a11y_texts.len()
    }

    /// Recycled scenes overwritten before they dropped, on this thread.
    pub(crate) fn scene_wipes(&self) -> usize {
        super::wipe::SCENE_WIPES.with(Cell::get)
    }

    pub(crate) fn a11y_cache_is_empty(&self) -> bool {
        self.a11y_cache.borrow().is_empty()
    }

    pub(crate) fn a11y_key(
        &self,
        id: accesskit::NodeId,
    ) -> Option<(ElementId, accessibility::Part)> {
        self.a11y_ids.key(id)
    }

    /// Gives `e` the transform `t` without a binding, to check that the tree clamps it.
    pub(crate) fn set_transform_directly(&self, e: ElementId, t: Transform) {
        self.tree.borrow_mut().set_transform(e, t);
    }

    pub(crate) fn children_of(&self, e: ElementId) -> Vec<ElementId> {
        let tree = self.tree.borrow();
        tree.elements
            .get(e)
            .map_or_else(Vec::new, |el| el.children.clone())
    }

    pub(crate) fn semantics_of(&self, e: ElementId) -> Option<Semantics> {
        self.tree.borrow().semantics_of(e)
    }

    pub(crate) fn take_a11y_dirty(&self) -> bool {
        std::mem::take(&mut self.tree.borrow_mut().a11y_dirty)
    }

    /// Calls `e`'s `on_activate` and flushes. False without one, or while its enabled value is
    /// false.
    pub(crate) fn activate(&mut self, e: ElementId) -> bool {
        let ran = self.activation_open(e) && self.call_at(e, &activate_slot, |h| h());
        self.flush();
        ran
    }

    /// Calls `e`'s `on_scroll_page` and flushes. `None` without one.
    pub(crate) fn scroll_page(&mut self, e: ElementId, step: ScrollStep) -> Option<bool> {
        let mut moved = None;
        self.call(e, scroll_page_slot, |h| moved = Some(h(step)));
        self.flush();
        moved
    }

    pub(crate) fn a11y_action_labels(&self, e: ElementId) -> Vec<String> {
        let tree = self.tree.borrow();
        tree.elements.get(e).map_or_else(Vec::new, |el| {
            el.rare
                .a11y_actions
                .iter()
                .map(|a| a.label.clone())
                .collect()
        })
    }
}
