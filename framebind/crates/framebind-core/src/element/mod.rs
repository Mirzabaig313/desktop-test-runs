//! The element arena: one entry per element, mirrored by a node in the [`LayoutTree`].
//!
//! The arena lives in an `Rc<RefCell<Tree>>` that the [`App`](crate::App) owns. Effects and scope
//! cleanups hold a `Weak` to it. No borrow of the tree may be held while user code runs.

use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use framebind_layout::{Dimension, Edges, LayoutFrame, LayoutStyle, LayoutTree, NodeId};
use framebind_render::color::Rgba;
use framebind_text::hash::{FxHashMap, FxHashSet};
use framebind_text::{EditBuffer, TextStyle};

use crate::activation::EnabledValue;
use crate::autofill::AutofillSlot;
use crate::canvas::Canvas;
use crate::cursor::Cursor;
use crate::editable::{EditDecor, EditGeometry, EditMarks};
use crate::icon::IconContent;
use crate::view::ImageContent;

use crate::gesture::{Axis, PanEvent};
use crate::input::BackEvent;
use crate::reactive::{Memo, Scope, Signal};
use crate::scroll_input::AxisScroll;
use crate::semantics::{A11yAction, Adjust, ScrollStep, Semantics};
use crate::style::{
    GlassStyle, PlainVisual, Transform, Visual, clamped_edges, clamped_transform, length, offset,
    opacity,
};
use crate::text_input::{
    EditFilter, EnterAction, Key, KeyEvent, MenuAction, Modifiers, TextInputSlot,
};

mod text_content;

pub(crate) use text_content::{TextAdjust, TextContent, wipe};
#[cfg(test)]
pub(crate) use text_content::{wipe_counter_gone, wipes};

/// Handle to an element. `Copy` and `!Send`.
///
/// A handle to a removed element stays dead, and so does one used in another [`App`](crate::App)
/// than its own: a query returns `None`, and a binding or handler does nothing.
///
/// ```compile_fail,E0277
/// // element_id_is_not_send
/// fn assert_send<T: Send>() {}
/// assert_send::<framebind_core::ElementId>();
/// ```
///
/// The same check with `Copy` compiles:
///
/// ```
/// fn assert_copy<T: Copy>() {}
/// assert_copy::<framebind_core::ElementId>();
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ElementId {
    index: u32,
    generation: u32,
    /// The id of the [`Elements`] arena that made it.
    tree: u32,
    _marker: PhantomData<*const ()>,
}

pub(crate) type TapHandler = Box<dyn FnMut()>;
pub(crate) type PressHandler = Box<dyn FnMut(bool)>;
pub(crate) type LongPressHandler = Box<dyn FnMut()>;
/// Gets a pointer position in the element's local dp.
pub(crate) type PointHandler = Box<dyn FnMut(f32, f32)>;
pub(crate) type PanHandler = Box<dyn FnMut(PanEvent)>;
/// Returns whether it swallows the touch. The result is ignored for [`DownCall::End`].
pub(crate) type DownHandler = Box<dyn FnMut(DownCall) -> bool>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DownCall {
    /// A touch went down on the element or below it.
    Down,
    /// The touch the element swallowed ended without its own pan taking it.
    End,
}
/// Gets whether the pointer is over the element.
pub(crate) type HoverHandler = Box<dyn FnMut(bool)>;
pub(crate) type BackHandler = Box<dyn FnMut(BackEvent) -> bool>;
pub(crate) type ActionHandler = Box<dyn FnMut(EnterAction)>;
pub(crate) type MenuHandler = Box<dyn FnMut(MenuAction)>;
/// Gets a rect to show as `(top, bottom)` in the element's local dp along its scroll axis.
pub(crate) type RevealHandler = Box<dyn FnMut(f32, f32)>;
/// Extra room to show below a text input's caret, in dp.
pub(crate) type RevealBelow = Rc<dyn Fn() -> f32>;
pub(crate) type ActivateHandler = Box<dyn FnMut()>;
/// Returns whether it takes the key.
pub(crate) type KeyHandler = Box<dyn FnMut(KeyEvent) -> bool>;
/// Gets an arrow key about to move the focus and the child of the element that holds it.
pub(crate) type ArrowHandler = Box<dyn FnMut((Key, ElementId)) -> bool>;
pub(crate) type AdjustHandler = Box<dyn FnMut(Adjust)>;

/// The keys a text input gives up while its own menu shows. The handler is `None` while a call has
/// it out.
pub(crate) struct MenuKeys {
    pub shown: Memo<bool>,
    pub handler: Option<KeyHandler>,
}

/// Key handlers that few elements have, boxed together to keep the others small.
#[derive(Default)]
pub(crate) struct RareKeys {
    pub menu: Option<MenuKeys>,
    pub arrow: Option<ArrowHandler>,
}

/// One shortcut of an element. The handler is `None` while a call has it out.
pub(crate) struct ShortcutSlot {
    pub key: Key,
    pub mods: Modifiers,
    pub handler: Option<ActivateHandler>,
}
/// Returns whether the view moved.
pub(crate) type ScrollPageHandler = Box<dyn FnMut(ScrollStep) -> bool>;
/// Returns whether the view moved, or for a `Begin` whether it takes the scroll.
pub(crate) type ScrollInputHandler = Box<dyn FnMut(AxisScroll) -> bool>;

pub(crate) struct Element {
    pub node: NodeId,
    /// The scope that created the element. Its bindings run inside it.
    pub scope: Option<Scope>,
    pub parent: Option<ElementId>,
    pub children: Vec<ElementId>,
    pub style: LayoutStyle,
    /// Its [`Visual`] without the glass ([`Visual::split`]).
    pub visual: PlainVisual,
    /// [`Visual::glass`], boxed because few elements have one.
    pub glass: Option<Box<GlassStyle>>,
    pub text: Option<TextContent>,
    pub canvas: Option<Canvas>,
    pub icon: Option<IconContent>,
    /// Boxed because few elements are images.
    pub image: Option<Box<ImageContent>>,
    pub on_tap: Option<TapHandler>,
    pub on_tap_at: Option<PointHandler>,
    pub on_double_tap_at: Option<PointHandler>,
    pub on_press: Option<PressHandler>,
    pub on_long_press: Option<LongPressHandler>,
    pub on_long_press_at: Option<PointHandler>,
    /// Gets the moves after the element's long press won.
    pub on_long_press_drag: Option<PanHandler>,
    pub on_pan: Option<PanHandler>,
    /// The axis `on_pan` follows.
    pub pan_axis: Axis,
    /// A scroll container. Presses below it show late.
    pub scrollable: bool,
    /// Called when a touch goes down on the element or below it, and when one it swallowed ends.
    pub on_down: Option<DownHandler>,
    pub on_hover_change: Option<HoverHandler>,
    pub cursor: Option<Cursor>,
    /// The paint transform of the element's children, clamped and finite.
    pub transform: Transform,
    /// Whether input passes through the element's own box to what is below it.
    pub pass_through: bool,
    /// How far past its box a touch still hits it, per side, in laid-out dp. Finite and not
    /// negative.
    pub hit_outset: Edges,
    /// Painted after the whole tree, without its ancestors' clips.
    pub on_top: bool,
    /// Painted on top from the window's corner.
    pub covers_window: bool,
    pub on_back: Option<BackHandler>,
    pub back_enabled: Option<Signal<bool>>,
    /// The element's layout frame, made on first request.
    pub frame_signal: Option<Signal<LayoutFrame>>,
    pub text_input: Option<TextInputSlot>,
    /// Whether the element is or once was a secret's, so that no glass may show it or its
    /// descendants ([`Tree::mark_secret_box`]).
    pub secret_box: bool,
    /// Marked by the app ([`BuildCx::mark_secret`](crate::BuildCx::mark_secret)). Not drawn while
    /// secrets are hidden.
    pub marked_secret: bool,
    /// Its text input masks its secret while secrets are hidden, so it is drawn then
    /// ([`BuildCx::mark_self_masking`](crate::BuildCx::mark_self_masking)).
    pub masks_itself: bool,
    pub on_ime_action: Option<ActionHandler>,
    pub on_menu: Option<MenuHandler>,
    /// Shared, so it runs with no tree borrow held.
    pub edit_filter: Option<Rc<EditFilter>>,
    /// Scrolls to show the focused element.
    pub on_reveal: Option<RevealHandler>,
    pub reveal_below: Option<RevealBelow>,
    /// `None` gives the defaults ([`Tree::semantics_of`]).
    pub semantics: Option<Semantics>,
    // The scopes the current bindings run in. A later binding of the same kind disposes the old
    // one.
    pub semantics_binding: Option<Scope>,
    pub layout_binding: Option<Scope>,
    pub visual_binding: Option<Scope>,
    pub transform_binding: Option<Scope>,
    pub pass_through_binding: Option<Scope>,
    pub hit_outset_binding: Option<Scope>,
    pub editable_binding: Option<Scope>,
    /// What an accessibility click does.
    pub on_activate: Option<ActivateHandler>,
    pub on_scroll_page: Option<ScrollPageHandler>,
    pub on_scroll_input: Option<ScrollInputHandler>,
    /// The axis `on_scroll_input` follows.
    pub scroll_input_axis: Axis,
    pub on_secondary_click_at: Option<PointHandler>,
    pub on_context_key: Option<ActivateHandler>,
    pub on_key: Option<KeyHandler>,
    pub rare_keys: Option<Box<RareKeys>>,
    pub on_adjust: Option<AdjustHandler>,
    /// Whether its members are one Tab stop.
    pub focus_group: bool,
    /// Whether it is one accessibility node, named by its descendants.
    pub merge_semantics: bool,
    /// At most one for each key with its modifiers.
    pub shortcuts: Vec<ShortcutSlot>,
    /// `(offset, max)` along the scroll axis, in dp.
    pub scroll_position: Option<(f32, f32)>,
    pub scroll_position_binding: Option<Scope>,
    pub children_binding: Option<Scope>,
    pub a11y_actions: Vec<A11yAction>,
    /// `None` runs the activation handlers always.
    pub enabled: Option<EnabledValue>,
    /// Scratch stamp for [`Tree::set_children`].
    mark: u32,
}

struct Slot {
    generation: u32,
    element: Option<Element>,
}

/// Never 0, and unique per process.
static NEXT_TREE: AtomicU32 = AtomicU32::new(1);

pub(crate) struct Elements {
    slots: Vec<Slot>,
    free: Vec<u32>,
    by_node: FxHashMap<NodeId, ElementId>,
    /// This arena's id, stamped on every handle it hands out.
    tree: u32,
}

impl Default for Elements {
    fn default() -> Self {
        Elements {
            slots: Vec::new(),
            free: Vec::new(),
            by_node: FxHashMap::default(),
            tree: NEXT_TREE.fetch_add(1, Ordering::Relaxed),
        }
    }
}

impl Elements {
    /// `id`'s slot, if `id` is this arena's and still alive.
    fn slot_of(&self, id: ElementId) -> Option<&Slot> {
        let slot = self.slots.get(id.index as usize)?;
        (id.tree == self.tree && slot.generation == id.generation).then_some(slot)
    }

    fn slot_of_mut(&mut self, id: ElementId) -> Option<&mut Slot> {
        let slot = self.slots.get_mut(id.index as usize)?;
        (id.tree == self.tree && slot.generation == id.generation).then_some(slot)
    }

    pub fn get(&self, id: ElementId) -> Option<&Element> {
        self.slot_of(id)?.element.as_ref()
    }

    pub fn get_mut(&mut self, id: ElementId) -> Option<&mut Element> {
        self.slot_of_mut(id)?.element.as_mut()
    }

    pub fn contains(&self, id: ElementId) -> bool {
        self.get(id).is_some()
    }

    pub fn by_node(&self, node: NodeId) -> Option<ElementId> {
        self.by_node.get(&node).copied()
    }

    fn insert(&mut self, element: Element) -> ElementId {
        let node = element.node;
        let id = if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            slot.element = Some(element);
            ElementId {
                index,
                generation: slot.generation,
                tree: self.tree,
                _marker: PhantomData,
            }
        } else {
            let index = u32::try_from(self.slots.len()).expect("more than u32::MAX elements");
            self.slots.push(Slot {
                generation: 0,
                element: Some(element),
            });
            ElementId {
                index,
                generation: 0,
                tree: self.tree,
                _marker: PhantomData,
            }
        };
        self.by_node.insert(node, id);
        id
    }

    fn take(&mut self, id: ElementId) -> Option<Element> {
        let slot = self.slot_of_mut(id)?;
        let element = slot.element.take()?;
        slot.generation = slot.generation.wrapping_add(1);
        // A slot whose generation wrapped is retired, so an old handle never matches it.
        if slot.generation != 0 {
            self.free.push(id.index);
        }
        self.by_node.remove(&element.node);
        Some(element)
    }

    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Element> {
        self.slots.iter().filter_map(|s| s.element.as_ref())
    }

    /// The number of live elements. Every one has an entry in `by_node`.
    pub(crate) fn live(&self) -> usize {
        self.by_node.len()
    }

    fn all_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        self.slots.iter_mut().filter_map(|s| s.element.as_mut())
    }
}

pub(crate) struct Tree {
    pub elements: Elements,
    pub layout: LayoutTree,
    pub root: Option<ElementId>,
    /// Physical px per dp, finite and positive.
    pub scale: f32,
    /// The user's font scale, in 0.5..=3.
    pub font_scale: f32,
    /// The user's font weight adjustment, in -999..=999.
    pub font_weight_adjustment: i32,
    pub layout_dirty: bool,
    pub paint_dirty: bool,
    /// Whether every text is laid out anew since the last paint, so all of its glyphs may be new.
    pub text_renewed: bool,
    /// Whether the accessibility tree may differ from the last one built. Repaints that a service
    /// cannot see leave it, such as a change of colours or a caret blink.
    pub a11y_dirty: bool,
    /// Whether the change is one a screen reader follows as it happens, such as a focus move or
    /// typed text. See `App::accessibility_urgency`.
    pub a11y_urgent: bool,
    /// The element with the keyboard focus ring, and the ring's colour.
    pub ring: Option<(ElementId, Rgba)>,
    /// Whether secrets are left out of the paint ([`Tree::set_hide_secrets`]).
    pub hide_secrets: bool,
    /// Elements made since the last paint began.
    pub unpainted: FxHashSet<ElementId>,
    /// Elements with a frame signal, in the order they got it. Some may be gone.
    pub framed: Vec<ElementId>,
    /// Editable elements, in the order they became editors. Some may be gone.
    pub edited: Vec<ElementId>,
    /// Elements that got a back handler, latest last. Some may be gone.
    pub back_targets: Vec<ElementId>,
    /// Elements that got a shortcut, latest last. Some may be gone.
    pub shortcut_targets: Vec<ElementId>,
    /// The content insets that are not zero. Kept beside the elements, since few have one.
    content_insets: FxHashMap<ElementId, (f32, f32)>,
    /// The elements marked by [`BuildCx::set_pinned`](crate::BuildCx::set_pinned).
    pinned: FxHashSet<ElementId>,
    /// Autofill state of the fields with a hint.
    pub autofill: FxHashMap<ElementId, AutofillSlot>,
    stamp: u32,
    /// Text measurements since the tree was made.
    pub measure_calls: u64,
    /// Layout passes since the tree was made.
    pub layout_passes: u64,
    /// Times an editor's content was compared or rebuilt.
    #[cfg(test)]
    pub edit_content_work: usize,
    /// Child visits and ancestor steps of `set_children`.
    #[cfg(test)]
    pub set_children_ops: usize,
}

impl Tree {
    pub fn new() -> Self {
        Tree {
            elements: Elements::default(),
            layout: LayoutTree::new(),
            root: None,
            scale: 1.0,
            font_scale: 1.0,
            font_weight_adjustment: 0,
            layout_dirty: true,
            paint_dirty: true,
            text_renewed: true,
            a11y_dirty: true,
            a11y_urgent: false,
            ring: None,
            hide_secrets: false,
            unpainted: FxHashSet::default(),
            framed: Vec::new(),
            edited: Vec::new(),
            back_targets: Vec::new(),
            shortcut_targets: Vec::new(),
            content_insets: FxHashMap::default(),
            pinned: FxHashSet::default(),
            autofill: FxHashMap::default(),
            stamp: 0,
            measure_calls: 0,
            layout_passes: 0,
            #[cfg(test)]
            edit_content_work: 0,
            #[cfg(test)]
            set_children_ops: 0,
        }
    }

    /// Whether `e` lies in `root`'s subtree, `root` included. False when either is gone.
    pub fn within(&self, e: ElementId, root: ElementId) -> bool {
        let mut cur = Some(e);
        // `Tree::set_children` refuses cycles. The bound is a second guard.
        for _ in 0..=self.elements.len() {
            let Some(id) = cur else { break };
            if id == root {
                return self.elements.contains(root);
            }
            cur = self.elements.get(id).and_then(|el| el.parent);
        }
        false
    }

    fn changed(&mut self, layout: bool) {
        self.layout_dirty |= layout;
        self.paint_dirty = true;
        self.a11y_dirty = true;
    }

    pub fn new_element(&mut self, text: Option<TextContent>, scope: Option<Scope>) -> ElementId {
        let style = LayoutStyle::default();
        let node = self.layout.new_node(style, text.is_some());
        self.changed(true);
        let id = self.elements.insert(Element {
            node,
            scope,
            parent: None,
            children: Vec::new(),
            style,
            visual: Visual::default().split().0,
            glass: None,
            text,
            canvas: None,
            icon: None,
            image: None,
            on_tap: None,
            on_tap_at: None,
            on_double_tap_at: None,
            on_press: None,
            on_long_press: None,
            on_long_press_at: None,
            on_long_press_drag: None,
            on_pan: None,
            pan_axis: Axis::Both,
            scrollable: false,
            on_down: None,
            on_hover_change: None,
            cursor: None,
            transform: Transform::IDENTITY,
            pass_through: false,
            hit_outset: Edges::ZERO,
            on_top: false,
            covers_window: false,
            on_back: None,
            back_enabled: None,
            frame_signal: None,
            text_input: None,
            secret_box: false,
            marked_secret: false,
            masks_itself: false,
            on_ime_action: None,
            on_menu: None,
            edit_filter: None,
            on_reveal: None,
            reveal_below: None,
            semantics: None,
            semantics_binding: None,
            layout_binding: None,
            visual_binding: None,
            transform_binding: None,
            pass_through_binding: None,
            hit_outset_binding: None,
            editable_binding: None,
            on_activate: None,
            on_scroll_page: None,
            on_scroll_input: None,
            scroll_input_axis: Axis::Both,
            on_secondary_click_at: None,
            on_context_key: None,
            on_key: None,
            rare_keys: None,
            on_adjust: None,
            focus_group: false,
            merge_semantics: false,
            shortcuts: Vec::new(),
            scroll_position: None,
            scroll_position_binding: None,
            children_binding: None,
            a11y_actions: Vec::new(),
            enabled: None,
            mark: 0,
        });
        self.unpainted.insert(id);
        id
    }

    /// Removes one element. Its children stay alive and detached, since they belong to their own
    /// scopes. Returns the element, so that the caller drops its handlers with no borrow held.
    pub fn remove(&mut self, id: ElementId) -> Option<Element> {
        let element = self.elements.take(id)?;
        self.content_insets.remove(&id);
        self.pinned.remove(&id);
        self.autofill.remove(&id);
        // Searched from the end: a scope removes its elements in reverse creation order, so
        // disposing a long list stays linear.
        if let Some(parent) = element.parent.and_then(|p| self.elements.get_mut(p))
            && let Some(i) = parent.children.iter().rposition(|c| *c == id)
        {
            parent.children.remove(i);
        }
        for &child in &element.children {
            if let Some(child) = self.elements.get_mut(child) {
                child.parent = None;
            }
        }
        // Detached first, since `LayoutTree::remove` takes the whole subtree.
        self.layout.set_children(element.node, &[]);
        self.layout.remove(element.node);
        if self.root == Some(id) {
            self.root = None;
        }
        self.changed(true);
        Some(element)
    }

    /// Sets the room that bars floating over the scroller `id` cover at the start and the end of
    /// its viewport, in dp along its scroll axis. Lengths that are negative or not finite become 0.
    pub fn set_content_inset(&mut self, id: ElementId, (start, end): (f32, f32)) {
        let valid = |dp: f32| if dp.is_finite() { dp.max(0.0) } else { 0.0 };
        let inset = (valid(start), valid(end));
        if inset == self.content_inset(id) || !self.elements.contains(id) {
            return;
        }
        if inset == (0.0, 0.0) {
            self.content_insets.remove(&id);
        } else {
            self.content_insets.insert(id, inset);
        }
    }

    /// The [content inset](Tree::set_content_inset) of `id`, or (0, 0).
    pub fn content_inset(&self, id: ElementId) -> (f32, f32) {
        self.content_insets.get(&id).copied().unwrap_or_default()
    }

    pub fn set_pinned(&mut self, id: ElementId, on: bool) {
        if on && self.elements.contains(id) {
            self.pinned.insert(id);
        } else {
            self.pinned.remove(&id);
        }
        self.changed(false);
    }

    pub fn is_pinned(&self, id: ElementId) -> bool {
        !self.pinned.is_empty() && self.pinned.contains(&id)
    }

    pub fn in_pinned(&self, e: ElementId) -> bool {
        self.pinned.iter().any(|&pinned| self.within(e, pinned))
    }

    #[cfg(test)]
    pub fn content_inset_count(&self) -> usize {
        self.content_insets.len()
    }

    /// Replaces the children of `parent`, in paint order. Dead ids, duplicates, `parent` itself and
    /// its ancestors are ignored. A child that had another parent is moved. Dropped children stay
    /// alive, detached. [`LayoutTree::set_children`] has the same rules, so the two trees stay
    /// mirrors.
    ///
    /// Marks on the elements replace searches, so the cost is linear in the children, the depth,
    /// and the children of old parents.
    pub fn set_children(&mut self, parent: ElementId, children: &[ElementId]) {
        let Some((parent_node, canvas)) = self.elements.get(parent).map(|e| {
            let leaf = e.canvas.is_some() || e.icon.is_some() || e.image.is_some();
            (e.node, leaf)
        }) else {
            return;
        };
        // These draw their whole box themselves and stay layout leaves.
        let children = if canvas { &[] } else { children };
        // Three stamps for one `mark` field: an element is never both an ancestor and a kept child.
        let ancestor = self.stamps();
        let kept = ancestor + 1;
        let moved_from = ancestor + 2;
        let mut cur = Some(parent);
        let mut steps = 0usize;
        while let Some(id) = cur {
            let Some(e) = self.elements.get_mut(id) else {
                break;
            };
            e.mark = ancestor;
            cur = e.parent;
            self.count_op();
            steps += 1;
            if steps > self.elements.len() {
                break; // a cycle, which this function refuses
            }
        }
        let mut next: Vec<ElementId> = Vec::with_capacity(children.len());
        let mut nodes = Vec::with_capacity(children.len());
        for &c in children {
            self.count_op();
            if let Some(e) = self.elements.get_mut(c)
                && e.mark != ancestor
                && e.mark != kept
            {
                e.mark = kept;
                next.push(c);
                nodes.push(e.node);
            }
        }
        let old = std::mem::take(
            &mut self
                .elements
                .get_mut(parent)
                .expect("checked above")
                .children,
        );
        for o in old {
            self.count_op();
            if let Some(e) = self.elements.get_mut(o)
                && e.mark != kept
            {
                e.parent = None;
            }
        }
        let mut old_parents = Vec::new();
        for &c in &next {
            self.count_op();
            let Some(e) = self.elements.get_mut(c) else {
                continue;
            };
            if let Some(p) = e.parent.replace(parent)
                && p != parent
                && let Some(pe) = self.elements.get_mut(p)
                && pe.mark != moved_from
            {
                pe.mark = moved_from;
                old_parents.push(p);
            }
        }
        // Keep the children that still name this one as their parent.
        for p in old_parents {
            let Some(pe) = self.elements.get_mut(p) else {
                continue;
            };
            let mut kids = std::mem::take(&mut pe.children);
            #[cfg(test)]
            {
                self.set_children_ops += kids.len();
            }
            kids.retain(|&k| self.elements.get(k).is_some_and(|e| e.parent == Some(p)));
            self.elements.get_mut(p).expect("checked above").children = kids;
        }
        self.elements
            .get_mut(parent)
            .expect("checked above")
            .children = next;
        self.layout.set_children(parent_node, &nodes);
        self.changed(true);
    }

    /// Returns the first of three consecutive stamps that no element holds.
    fn stamps(&mut self) -> u32 {
        if self.stamp > u32::MAX - 3 {
            for e in self.elements.all_mut() {
                e.mark = 0;
            }
            self.stamp = 0;
        }
        let first = self.stamp + 1;
        self.stamp += 3;
        first
    }

    #[inline]
    fn count_op(&mut self) {
        #[cfg(test)]
        {
            self.set_children_ops += 1;
        }
    }

    /// Every live frame signal with its element's current layout frame. Forgets elements that are
    /// gone.
    pub fn frame_signals(&mut self) -> Vec<(Signal<LayoutFrame>, LayoutFrame)> {
        let Tree {
            elements,
            layout,
            framed,
            ..
        } = self;
        let mut out = Vec::with_capacity(framed.len());
        framed.retain(|&id| {
            match elements
                .get(id)
                .and_then(|e| e.frame_signal.map(|s| (s, e.node)))
            {
                Some((s, node)) => {
                    out.push((s, layout.frame(node)));
                    true
                }
                None => false,
            }
        });
        out
    }

    /// Sets the layout style. An icon's automatic width and height become its size plus its
    /// padding.
    pub fn set_layout(&mut self, id: ElementId, mut style: LayoutStyle) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        if let Some(icon) = e.icon {
            let p = style.padding;
            if style.width == Dimension::Auto {
                style.width = Dimension::Dp(length(icon.size + length(p.start) + length(p.end)));
            }
            if style.height == Dimension::Auto {
                style.height = Dimension::Dp(length(icon.size + length(p.top) + length(p.bottom)));
            }
        }
        if e.style == style {
            return;
        }
        e.style = style;
        let node = e.node;
        self.layout.set_style(node, style);
        self.changed(true);
    }

    pub fn set_visual(&mut self, id: ElementId, visual: Visual) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        let (visual, glass) = visual.split();
        if e.glass.as_deref() != glass.as_ref() {
            match (e.glass.as_deref_mut(), glass) {
                (Some(kept), Some(new)) => *kept = new,
                (_, new) => e.glass = new.map(Box::new),
            }
            self.paint_dirty = true;
        }
        if e.visual != visual {
            // The accessibility tree sees a clip, a shadow's reach (paint culls by it) and an
            // opacity of 0, but no colours, borders, radii or other opacities.
            let reach = |v: &PlainVisual| v.shadow.map(|s| (length(s.blur), offset(s.dy)));
            let faded = |v: &PlainVisual| opacity(v.opacity) <= 0.0;
            let seen = e.visual.clip != visual.clip
                || reach(&e.visual) != reach(&visual)
                || faded(&e.visual) != faded(&visual);
            e.visual = visual;
            self.paint_dirty = true;
            self.a11y_dirty |= seen;
        }
    }

    /// Sets the paint transform of `id`'s children, clamped. Repaints without a relayout.
    pub fn set_transform(&mut self, id: ElementId, t: Transform) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        let t = clamped_transform(t);
        if e.transform != t {
            e.transform = t;
            self.changed(false);
        }
    }

    /// Sets whether `id`'s own box passes input through. Read by each hit test, so it needs no
    /// repaint.
    pub fn set_pass_through(&mut self, id: ElementId, through: bool) {
        if let Some(e) = self.elements.get_mut(id) {
            e.pass_through = through;
        }
    }

    /// Sets how far past its box `id` is hit, per side. Repaints, since the hit boxes are recorded
    /// at paint.
    pub fn set_hit_outset(&mut self, id: ElementId, outset: Edges) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        let outset = clamped_edges(outset);
        if e.hit_outset != outset {
            e.hit_outset = outset;
            self.paint_dirty = true;
        }
    }

    /// Makes `id` a canvas. Hands `canvas` back when `id` is gone, for the caller to drop with no
    /// borrow held, since its callback is user code.
    #[must_use]
    pub fn set_canvas(&mut self, id: ElementId, canvas: Canvas) -> Option<Canvas> {
        let Some(e) = self.elements.get_mut(id) else {
            return Some(canvas);
        };
        e.canvas = Some(canvas);
        self.paint_dirty = true;
        None
    }

    /// Makes `id` an icon element showing `icon` at `size` dp, transparent until its colour is set.
    /// Call it before setting the layout.
    pub fn set_icon(&mut self, id: ElementId, icon: framebind_text::IconData, size: f32) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        e.icon = Some(IconContent {
            data: icon,
            size: length(size),
            color: Rgba(0, 0, 0, 0),
        });
        self.paint_dirty = true;
    }

    /// Makes `id` an image element showing `content`.
    pub fn set_image(&mut self, id: ElementId, content: ImageContent) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        e.image = Some(Box::new(content));
        self.paint_dirty = true;
    }

    /// Sets an icon element's colour. Only repaints.
    pub fn set_icon_color(&mut self, id: ElementId, color: Rgba) {
        let Some(icon) = self.elements.get_mut(id).and_then(|e| e.icon.as_mut()) else {
            return;
        };
        if icon.color != color {
            icon.color = color;
            self.paint_dirty = true;
        }
    }

    /// Sets whether `id` paints on top of the whole tree. An element that is not on top does not
    /// cover the window either.
    pub fn set_on_top(&mut self, id: ElementId, on_top: bool) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        if e.on_top != on_top {
            e.on_top = on_top;
            e.covers_window &= on_top;
            self.changed(false);
        }
    }

    /// Sets whether `id` paints on top from the window's corner.
    pub fn set_covers_window(&mut self, id: ElementId, covers: bool) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        if e.covers_window != covers {
            e.covers_window = covers;
            e.on_top = covers;
            self.changed(false);
        }
    }

    /// Makes `e` the latest back target and forgets every id that has no handler any more. Runs
    /// only during a build, when no handler is lent out to a call.
    pub fn register_back_target(&mut self, e: ElementId) {
        let elements = &self.elements;
        self.back_targets
            .retain(|&t| t != e && elements.get(t).is_some_and(|el| el.on_back.is_some()));
        self.back_targets.push(e);
    }

    /// Makes `e` the latest shortcut target and forgets every id that has no shortcut any more.
    pub fn register_shortcut_target(&mut self, e: ElementId) {
        let elements = &self.elements;
        self.shortcut_targets
            .retain(|&t| t != e && elements.get(t).is_some_and(|el| !el.shortcuts.is_empty()));
        self.shortcut_targets.push(e);
    }

    /// The live element whose back handler was registered last.
    pub fn back_target(&mut self) -> Option<ElementId> {
        while let Some(&id) = self.back_targets.last() {
            if self.elements.get(id).is_some_and(|e| e.on_back.is_some()) {
                return Some(id);
            }
            self.back_targets.pop();
        }
        None
    }

    /// Sets a text element's content. A secret's old content is wiped, and so is `content` when it
    /// is not kept.
    pub fn set_text_content(&mut self, id: ElementId, mut content: String) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        let node = e.node;
        let Some(text) = e.text.as_mut() else { return };
        let secret = text.holds_secret();
        // An editor's content follows its buffer (`set_edit_content`).
        if text.edit.is_some() || text.content == content {
            if secret {
                wipe(&mut content);
            }
            return;
        }
        let mut old = std::mem::replace(&mut text.content, content);
        if secret {
            wipe(&mut old);
        }
        text.invalidate();
        self.layout.mark_dirty(node);
        self.changed(true);
    }

    pub fn set_text_style(&mut self, id: ElementId, mut style: TextStyle, color: Rgba) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        let node = e.node;
        let Some(text) = e.text.as_mut() else { return };
        style.editable |= text.edit.is_some();
        let relayout = text.style != style;
        if relayout {
            let was_secret = text.holds_secret();
            text.style = style;
            text.invalidate();
            text.drop_plain_layouts(was_secret);
            self.layout.mark_dirty(node);
        }
        if relayout || text.color != color {
            text.color = color;
            self.changed(relayout);
        }
    }

    /// Marks text element `id` as the editor of a secret text input, for good. Its content is laid
    /// out sensitive and wiped from now on, whatever its buffer.
    pub fn mark_secret_input(&mut self, id: ElementId) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        let node = e.node;
        let Some(text) = e.text.as_mut() else { return };
        let was_secret = text.holds_secret();
        text.secret_input = true;
        if text.drop_plain_layouts(was_secret) {
            self.layout.mark_dirty(node);
            self.changed(true);
        }
    }

    /// Marks element `id` as the box of a secret, for good. The paint draws no glass over it or its
    /// descendants, which may draw what was typed.
    pub fn mark_secret_box(&mut self, id: ElementId) {
        if let Some(e) = self.elements.get_mut(id)
            && !std::mem::replace(&mut e.secret_box, true)
        {
            self.changed(false);
        }
    }

    /// Marks element `id` as a secret, for good. It is not drawn while secrets are hidden, and no
    /// glass is drawn over it.
    pub fn mark_secret(&mut self, id: ElementId) {
        self.mark_secret_box(id);
        if let Some(e) = self.elements.get_mut(id)
            && !std::mem::replace(&mut e.marked_secret, true)
        {
            self.changed(false);
        }
    }

    /// Sets whether the paint draws a solid shape in place of each secret.
    pub fn set_hide_secrets(&mut self, hide: bool) {
        if std::mem::replace(&mut self.hide_secrets, hide) != hide {
            self.changed(false);
        }
    }

    /// Makes text element `id` an editor (see [`BuildCx::editable`](crate::BuildCx::editable)).
    pub fn make_editable(&mut self, id: ElementId, geometry: Signal<EditGeometry>) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        let node = e.node;
        let Some(text) = e.text.as_mut() else { return };
        let secret = text.edit.as_ref().is_some_and(|d| d.secret);
        let first = text.edit.is_none();
        let mut decor = EditDecor::new(geometry);
        decor.secret = secret;
        text.edit = Some(decor);
        if !text.style.editable {
            text.style.editable = true;
            text.invalidate();
            self.layout.mark_dirty(node);
            self.changed(true);
        }
        // Only once: a later editor's geometry is read through the same element.
        if first {
            self.edited.push(id);
        }
    }

    /// Sets an editor's content to `buffer`'s text, or its bullets when `masked`. Does nothing when
    /// the revision and `masked` are unchanged. A secret's old content is wiped.
    pub fn set_edit_content(&mut self, id: ElementId, buffer: &EditBuffer, masked: bool) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        let node = e.node;
        let Some(text) = e.text.as_mut() else { return };
        let was_secret = text.holds_secret();
        let field_secret = text.style.sensitive || text.secret_input;
        let Some(edit) = text.edit.as_mut() else {
            return;
        };
        // Revisions are unique across buffers, so a new buffer in the signal never matches.
        let key = (buffer.revision(), masked);
        if edit.content_key == Some(key) {
            return;
        }
        edit.content_key = Some(key);
        edit.masked = masked;
        #[cfg(test)]
        {
            self.edit_content_work += 1;
        }
        let next = if masked {
            let bullets = buffer.masked();
            (text.content != bullets).then_some(bullets)
        } else {
            // A new string of the exact size. Growing the old one could free a secret's bytes
            // unwiped.
            (text.content != buffer.text()).then(|| {
                let mut s = String::with_capacity(buffer.text().len());
                s.push_str(buffer.text());
                s
            })
        };
        let Some(next) = next else {
            edit.secret |= buffer.is_secret();
            // The last paint's layout is of this buffer's text too. Without this, queries would
            // treat it as stale until the next paint.
            if let Some(p) = edit.painted.as_mut()
                && text.layouts.iter().any(|(_, l)| Rc::ptr_eq(l, &p.layout))
            {
                p.revision = Some(key.0);
                p.masked = masked;
            }
            if text.drop_plain_layouts(was_secret) {
                self.layout.mark_dirty(node);
                self.changed(true);
            }
            return;
        };
        let old = std::mem::replace(&mut text.content, next);
        let wipe_old = field_secret || edit.secret || buffer.is_secret();
        edit.secret = buffer.is_secret();
        text.drop_plain_layouts(was_secret);
        text.retire_content(old, wipe_old);
        text.invalidate();
        self.layout.mark_dirty(node);
        self.changed(true);
    }

    /// Sets an editor's selection, composition, caret and colours. Repaints without a relayout.
    ///
    /// When only the buffer's revision and real selection changed, for example behind the same
    /// bullets, the painted geometry is updated in place with no repaint and returned for the
    /// caller to publish.
    pub fn set_edit_marks(&mut self, id: ElementId, marks: EditMarks) -> Option<EditGeometry> {
        let edit = self
            .elements
            .get_mut(id)
            .and_then(|e| e.text.as_mut())
            .and_then(|t| t.edit.as_mut())?;
        if edit.marks == marks {
            return None;
        }
        let shows_the_same = EditMarks {
            revision: marks.revision,
            real: marks.real,
            ..edit.marks.clone()
        } == marks;
        if shows_the_same
            && let Some(p) = edit.painted.as_mut()
            && p.revision == Some(marks.revision)
            && (p.geometry.revision, p.geometry.selection) == (edit.marks.revision, edit.marks.real)
        {
            p.geometry.revision = marks.revision;
            p.geometry.selection = marks.real;
            edit.marks = marks;
            return Some(p.geometry);
        }
        // The accessibility tree holds the selection and the composition, but no caret blink or
        // colours.
        let seen = edit.marks.selection != marks.selection
            || edit.marks.caret != marks.caret
            || edit.marks.composing != marks.composing;
        edit.marks = marks;
        self.paint_dirty = true;
        self.a11y_dirty |= seen;
        self.a11y_urgent |= seen;
        None
    }

    /// Physical px per text dp, with the user's font scale.
    pub fn text_scale(&self) -> f32 {
        self.scale * self.font_scale
    }

    /// What the user's text settings do to every text style.
    pub fn text_adjust(&self) -> TextAdjust {
        TextAdjust {
            scale: self.text_scale(),
            weight: self.font_weight_adjustment,
        }
    }

    /// Changes the scale and lays out every text again.
    pub fn set_scale(&mut self, scale: f32) {
        if self.scale == scale {
            return;
        }
        self.scale = scale;
        self.relayout_text();
    }

    /// Changes the font scale and lays out every text again.
    pub fn set_font_scale(&mut self, font_scale: f32) {
        if self.font_scale == font_scale {
            return;
        }
        self.font_scale = font_scale;
        self.relayout_text();
    }

    /// Changes the font weight adjustment and lays out every text again, since advances change with
    /// the weight.
    pub fn set_font_weight_adjustment(&mut self, adjustment: i32) {
        if self.font_weight_adjustment == adjustment {
            return;
        }
        self.font_weight_adjustment = adjustment;
        self.relayout_text();
    }

    /// Drops the cached layouts of every text element and canvas and marks the texts for layout.
    pub fn relayout_text(&mut self) {
        let mut nodes = Vec::new();
        for e in self.elements.all_mut() {
            if let Some(canvas) = e.canvas.as_mut() {
                canvas.clear_texts();
            }
            if let Some(text) = e.text.as_mut() {
                text.invalidate();
                nodes.push(e.node);
            }
        }
        for node in nodes {
            self.layout.mark_dirty(node);
        }
        self.text_renewed = true;
        self.changed(true);
    }

    /// Drops each editor's last painted layout. Its position queries answer `None` until its next
    /// paint.
    pub fn forget_painted_layouts(&mut self) {
        for e in self.elements.all_mut() {
            if let Some(edit) = e.text.as_mut().and_then(|t| t.edit.as_mut()) {
                edit.painted = None;
            }
        }
    }

    /// Every layout text element `id` keeps, its editor's painted one included.
    #[cfg(test)]
    pub(crate) fn kept_text_layouts(&self, id: ElementId) -> Vec<Rc<framebind_text::TextLayout>> {
        let Some(text) = self.elements.get(id).and_then(|e| e.text.as_ref()) else {
            return Vec::new();
        };
        let painted = text.edit.as_ref().and_then(|d| d.painted.as_ref());
        text.layouts
            .iter()
            .map(|(_, l)| Rc::clone(l))
            .chain(painted.map(|p| Rc::clone(&p.layout)))
            .collect()
    }
}
