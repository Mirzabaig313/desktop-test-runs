//! The element arena: one entry per element, mirrored by a node in the [`LayoutTree`].
//!
//! The arena lives in an `Rc<RefCell<Tree>>` that the [`App`](crate::App) owns. Effects and
//! scope cleanups hold a `Weak` to it. The rule that keeps this re-entrant: no borrow of the
//! tree is held while user code runs (view builders, bound closures, event handlers).
//! [`Editable`](crate::Editable) queries follow the same rule from the other side: they borrow
//! the tree only while they read it, so they work from inside an event handler.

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

/// Handle to an element. `Copy` and `!Send`; generational, so a handle to a removed element
/// stays dead after its slot is reused. It also names the [`App`](crate::App) that made it: a
/// handle given to another app is refused there as if its element were removed (a query gives
/// `None`, a binding or handler does nothing), so it can never act on that app's element in
/// the same slot.
///
/// ```compile_fail,E0277
/// // element_id_is_not_send
/// fn assert_send<T: Send>() {}
/// assert_send::<framebind_core::ElementId>();
/// ```
///
/// The same check with `Copy` compiles, so the failure above is the `Send` bound:
///
/// ```
/// fn assert_copy<T: Copy>() {}
/// assert_copy::<framebind_core::ElementId>();
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ElementId {
    index: u32,
    generation: u32,
    /// The [`Elements`] arena that made it (see [`Elements::tree`]).
    tree: u32,
    _marker: PhantomData<*const ()>,
}

pub(crate) type TapHandler = Box<dyn FnMut()>;
pub(crate) type PressHandler = Box<dyn FnMut(bool)>;
pub(crate) type LongPressHandler = Box<dyn FnMut()>;
/// Called with a pointer position in the element's local dp.
pub(crate) type PointHandler = Box<dyn FnMut(f32, f32)>;
pub(crate) type PanHandler = Box<dyn FnMut(PanEvent)>;
/// Called at a touch's `Down`, where it returns whether it swallows the touch, and at the end
/// of a touch it swallowed (see [`BuildCx::on_down_and_end`](crate::BuildCx::on_down_and_end)),
/// where its return is not read.
pub(crate) type DownHandler = Box<dyn FnMut(DownCall) -> bool>;

/// Why a [`DownHandler`] is called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DownCall {
    /// A touch went down on the element or below it.
    Down,
    /// The touch the element swallowed ended without its own pan taking it.
    End,
}
/// Called with whether the pointer is now over the element.
pub(crate) type HoverHandler = Box<dyn FnMut(bool)>;
pub(crate) type BackHandler = Box<dyn FnMut(BackEvent) -> bool>;
pub(crate) type ActionHandler = Box<dyn FnMut(EnterAction)>;
pub(crate) type MenuHandler = Box<dyn FnMut(MenuAction)>;
/// Called with a rect to show, `(top, bottom)` in the element's local dp along its scroll axis.
pub(crate) type RevealHandler = Box<dyn FnMut(f32, f32)>;
/// The extra room below a text input's caret that a reveal shows (see
/// [`BuildCx::bind_reveal_below`](crate::BuildCx::bind_reveal_below)).
pub(crate) type RevealBelow = Rc<dyn Fn() -> f32>;
pub(crate) type ActivateHandler = Box<dyn FnMut()>;
/// Called with a key for the focused element or one inside it; returns true when it takes the
/// key (see [`BuildCx::on_key`](crate::BuildCx::on_key)).
pub(crate) type KeyHandler = Box<dyn FnMut(KeyEvent) -> bool>;
/// An arrow key about to move the focus, and the child of the element that holds it.
pub(crate) type ArrowHandler = Box<dyn FnMut((Key, ElementId)) -> bool>;
/// Called with what a user asks of an adjustable element (see
/// [`BuildCx::on_adjust`](crate::BuildCx::on_adjust)).
pub(crate) type AdjustHandler = Box<dyn FnMut(Adjust)>;

/// The keys a text input gives up while its own menu shows (see
/// [`BuildCx::on_menu_key`](crate::BuildCx::on_menu_key)). The handler is `None` only while a call
/// has it out.
pub(crate) struct MenuKeys {
    pub shown: Memo<bool>,
    pub handler: Option<KeyHandler>,
}

/// The key handlers few elements have, in one box, so that the others pay one word for both.
#[derive(Default)]
pub(crate) struct RareKeys {
    pub menu: Option<MenuKeys>,
    /// See [`BuildCx::on_arrow_key`](crate::BuildCx::on_arrow_key).
    pub arrow: Option<ArrowHandler>,
}

/// One shortcut of an element: the key and the exact modifiers that run its handler. The
/// handler is `None` only while a call has it out.
pub(crate) struct ShortcutSlot {
    pub key: Key,
    pub mods: Modifiers,
    pub handler: Option<ActivateHandler>,
}
/// Returns true when the view moved.
pub(crate) type ScrollPageHandler = Box<dyn FnMut(ScrollStep) -> bool>;
/// Returns true when the view moved; for a `Begin`, true means it takes the scroll.
pub(crate) type ScrollInputHandler = Box<dyn FnMut(AxisScroll) -> bool>;

pub(crate) struct Element {
    pub node: NodeId,
    /// The scope that created the element; its bindings run inside it.
    pub scope: Option<Scope>,
    pub parent: Option<ElementId>,
    pub children: Vec<ElementId>,
    /// The last layout style set, kept for its padding (paint places text in the content box).
    pub style: LayoutStyle,
    /// Its [`Visual`] but the glass, which is kept apart ([`Visual::split`]).
    pub visual: PlainVisual,
    /// [`Visual::glass`]: boxed, as few elements have one. A change of the style is written into
    /// the box, so an animated glass allocates once.
    pub glass: Option<Box<GlassStyle>>,
    pub text: Option<TextContent>,
    /// Set for a canvas element (see [`BuildCx::canvas`](crate::BuildCx::canvas)): its paint
    /// callback draws its content. A canvas keeps no children.
    pub canvas: Option<Canvas>,
    /// Set for an icon element (see [`BuildCx::icon`](crate::BuildCx::icon)): it draws the icon
    /// in its content box. An icon keeps no children.
    pub icon: Option<IconContent>,
    /// Set for an image element (see [`BuildCx::image`](crate::BuildCx::image)): it draws its
    /// picture in its content box. Boxed: few elements are images. An image keeps no children.
    pub image: Option<Box<ImageContent>>,
    pub on_tap: Option<TapHandler>,
    pub on_tap_at: Option<PointHandler>,
    pub on_double_tap_at: Option<PointHandler>,
    pub on_press: Option<PressHandler>,
    pub on_long_press: Option<LongPressHandler>,
    pub on_long_press_at: Option<PointHandler>,
    /// Follows the pointer after the element's long press won (see
    /// [`BuildCx::on_long_press_drag`](crate::BuildCx::on_long_press_drag)).
    pub on_long_press_drag: Option<PanHandler>,
    pub on_pan: Option<PanHandler>,
    /// The axis `on_pan` follows (meaningless without it).
    pub pan_axis: Axis,
    /// A scroll container: presses below it show late (see
    /// [`BuildCx::set_scrollable`](crate::BuildCx::set_scrollable)).
    pub scrollable: bool,
    /// Called when a touch goes down on the element or below it; true swallows the touch's
    /// press, tap and long press (see [`BuildCx::on_down`](crate::BuildCx::on_down)). Called
    /// again when a touch it swallowed ends (see
    /// [`BuildCx::on_down_and_end`](crate::BuildCx::on_down_and_end)).
    pub on_down: Option<DownHandler>,
    /// Called when the pointer enters or leaves the element, and makes it the hovered one (see
    /// [`BuildCx::on_hover_change`](crate::BuildCx::on_hover_change)).
    pub on_hover_change: Option<HoverHandler>,
    /// The cursor the element asks for while the pointer is over it or below it (see
    /// [`BuildCx::set_cursor`](crate::BuildCx::set_cursor)).
    pub cursor: Option<Cursor>,
    /// The paint transform of the element's children, always clamped and finite (see
    /// [`BuildCx::bind_transform`](crate::BuildCx::bind_transform)).
    pub transform: Transform,
    /// Its own box is never a hit target: input there reaches what is below it (see
    /// [`BuildCx::bind_pass_through`](crate::BuildCx::bind_pass_through)).
    pub pass_through: bool,
    /// How far past its box a touch still hits it, per side, in dp as laid out and already
    /// clamped to finite and non-negative (see
    /// [`BuildCx::bind_hit_outset`](crate::BuildCx::bind_hit_outset)).
    pub hit_outset: Edges,
    /// Painted after the whole tree, without its ancestors' clips (see
    /// [`BuildCx::set_on_top`](crate::BuildCx::set_on_top)).
    pub on_top: bool,
    /// Painted on top from the window's corner (see
    /// [`BuildCx::set_covers_window`](crate::BuildCx::set_covers_window)).
    pub covers_window: bool,
    /// The back handler and the signal that says whether it would handle a back now (see
    /// [`BuildCx::on_back`](crate::BuildCx::on_back)).
    pub on_back: Option<BackHandler>,
    pub back_enabled: Option<Signal<bool>>,
    /// The element's layout frame as a signal, made on first request
    /// ([`BuildCx::frame_signal`](crate::BuildCx::frame_signal)) in the element's scope.
    pub frame_signal: Option<Signal<LayoutFrame>>,
    /// The element is a text input (see [`BuildCx::text_input`](crate::BuildCx::text_input)),
    /// with its editor action and menu handlers.
    pub text_input: Option<TextInputSlot>,
    /// Its text input is, or once was, a secret's, or the app marked it
    /// ([`Tree::mark_secret_box`]): no glass shows its box or what it and its descendants draw.
    pub secret_box: bool,
    /// The app marked it ([`BuildCx::mark_secret`](crate::BuildCx::mark_secret)): it and its
    /// descendants are not drawn while secrets are hidden ([`Tree::hide_secrets`]).
    pub marked_secret: bool,
    /// Its text input shows its secret masked while secrets are hidden
    /// ([`BuildCx::mark_self_masking`](crate::BuildCx::mark_self_masking)), so it is drawn then.
    pub masks_itself: bool,
    pub on_ime_action: Option<ActionHandler>,
    pub on_menu: Option<MenuHandler>,
    /// What its text input takes (see
    /// [`BuildCx::set_edit_filter`](crate::BuildCx::set_edit_filter)); shared, so it runs with no
    /// tree borrow held.
    pub edit_filter: Option<Rc<EditFilter>>,
    /// Scrolls to show the focused caret (see [`BuildCx::on_reveal`](crate::BuildCx::on_reveal)).
    pub on_reveal: Option<RevealHandler>,
    /// The room a reveal of this text input's caret adds below it (see
    /// [`BuildCx::bind_reveal_below`](crate::BuildCx::bind_reveal_below)).
    pub reveal_below: Option<RevealBelow>,
    /// Bound with [`BuildCx::bind_semantics`](crate::BuildCx::bind_semantics); `None` gives the defaults
    /// ([`Tree::semantics_of`]).
    pub semantics: Option<Semantics>,
    /// The scope the current semantics binding runs in: a later binding disposes it.
    pub semantics_binding: Option<Scope>,
    /// The scopes the current layout, visual, transform and pass-through bindings run in (see
    /// [`BuildCx::bind_layout`](crate::BuildCx::bind_layout) and the others): a later binding
    /// of the same kind disposes its one.
    pub layout_binding: Option<Scope>,
    pub visual_binding: Option<Scope>,
    pub transform_binding: Option<Scope>,
    pub pass_through_binding: Option<Scope>,
    pub hit_outset_binding: Option<Scope>,
    /// The scope the current editor's bindings run in (see
    /// [`BuildCx::editable`](crate::BuildCx::editable)): a later editor disposes it.
    pub editable_binding: Option<Scope>,
    /// What an accessibility click does (see
    /// [`BuildCx::on_activate`](crate::BuildCx::on_activate)).
    pub on_activate: Option<ActivateHandler>,
    /// See [`BuildCx::on_scroll_page`](crate::BuildCx::on_scroll_page).
    pub on_scroll_page: Option<ScrollPageHandler>,
    /// See [`BuildCx::on_scroll_input`](crate::BuildCx::on_scroll_input).
    pub on_scroll_input: Option<ScrollInputHandler>,
    /// The axis `on_scroll_input` follows (meaningless without it).
    pub scroll_input_axis: Axis,
    /// See [`BuildCx::on_secondary_click_at`](crate::BuildCx::on_secondary_click_at).
    pub on_secondary_click_at: Option<PointHandler>,
    /// See [`BuildCx::on_context_key`](crate::BuildCx::on_context_key).
    pub on_context_key: Option<ActivateHandler>,
    /// See [`BuildCx::on_key`](crate::BuildCx::on_key).
    pub on_key: Option<KeyHandler>,
    /// See [`BuildCx::on_menu_key`](crate::BuildCx::on_menu_key), a text field's, and
    /// [`BuildCx::on_arrow_key`](crate::BuildCx::on_arrow_key), a container's. Boxed: few elements
    /// have either.
    pub rare_keys: Option<Box<RareKeys>>,
    /// See [`BuildCx::on_adjust`](crate::BuildCx::on_adjust).
    pub on_adjust: Option<AdjustHandler>,
    /// Its members are one Tab stop (see [`BuildCx::set_focus_group`](crate::BuildCx::set_focus_group)).
    pub focus_group: bool,
    /// It is one accessibility node, named by its descendants (see
    /// [`BuildCx::set_merge_semantics`](crate::BuildCx::set_merge_semantics)).
    pub merge_semantics: bool,
    /// The key bindings of [`BuildCx::on_shortcut`](crate::BuildCx::on_shortcut), at most one
    /// for each key with its modifiers.
    pub shortcuts: Vec<ShortcutSlot>,
    /// `(offset, max)` along the scroll axis, in dp (see
    /// [`BuildCx::bind_scroll_position`](crate::BuildCx::bind_scroll_position)).
    pub scroll_position: Option<(f32, f32)>,
    /// The scope the current scroll-position binding runs in: a later binding disposes it.
    pub scroll_position_binding: Option<Scope>,
    /// The scope the current [`bind_children`](crate::BuildCx::bind_children) or
    /// [`bind_keyed_children`](crate::BuildCx::bind_keyed_children) binding runs in: a later one
    /// disposes it.
    pub children_binding: Option<Scope>,
    /// Extra actions, in the order they were added (see
    /// [`BuildCx::accessibility_action`](crate::BuildCx::accessibility_action)).
    pub a11y_actions: Vec<A11yAction>,
    /// What the activation handlers follow (see
    /// [`BuildCx::bind_enabled`](crate::BuildCx::bind_enabled)); `None` runs them always.
    pub enabled: Option<EnabledValue>,
    /// Scratch stamp for [`Tree::set_children`]; meaningless outside it.
    mark: u32,
}

struct Slot {
    generation: u32,
    element: Option<Element>,
}

/// Arena ids, so an element handle from one app is told from another's. Never 0, and unique
/// per process (as the reactive runtimes' ids are).
static NEXT_TREE: AtomicU32 = AtomicU32::new(1);

pub(crate) struct Elements {
    slots: Vec<Slot>,
    free: Vec<u32>,
    by_node: FxHashMap<NodeId, ElementId>,
    /// This arena's id, stamped on every handle it hands out: a handle with another one is
    /// from another app and finds nothing here.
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
    /// `id`'s slot, when `id` is this arena's and still names it.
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
        // A slot whose generation wrapped is retired, so an ancient handle cannot come back.
        if slot.generation != 0 {
            self.free.push(id.index);
        }
        self.by_node.remove(&element.node);
        Some(element)
    }

    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }

    /// Every live element.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Element> {
        self.slots.iter().filter_map(|s| s.element.as_ref())
    }

    /// Live elements (every one has a layout node in `by_node`).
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
    /// Viewport scale (physical px per dp), always finite and positive.
    pub scale: f32,
    /// The user's font scale, always in 0.5..=3.
    pub font_scale: f32,
    /// The user's font weight adjustment (a bold text setting: +300), always in -999..=999:
    /// every text is laid out and drawn at its weight plus this (see [`TextAdjust`]).
    pub font_weight_adjustment: i32,
    pub layout_dirty: bool,
    pub paint_dirty: bool,
    /// Every text is laid out anew since the last paint, so all of its glyphs may be new; true
    /// before the first.
    pub text_renewed: bool,
    /// The accessibility tree may differ from the last one built: set by every change to
    /// layout, children, text, transforms, on-top or the viewport, by a visual change of clip,
    /// of a shadow's reach, or of opacity to or from 0, by an editor's selection (with its
    /// caret) or composition, by a semantics or action-label change, by a text input's kind or
    /// buffer text, and by handlers that change an element's defaults or actions. Repaints a
    /// service cannot see leave it: colours (a shadow's too), borders, radii, other opacity
    /// changes, a caret blink, a theme change, `App::repaint_all`.
    pub a11y_dirty: bool,
    /// The change `a11y_dirty` marks is one a screen reader follows as it happens, so no
    /// platform holds it back (see `App::accessibility_urgency`): set with it by a focus move,
    /// an editor's selection or composition, a text input's kind or buffer text, a live
    /// element's semantics, and an accessibility action that ran. Cleared when the change is
    /// taken.
    pub a11y_urgent: bool,
    /// The element the paint draws the keyboard focus ring around, and its colour: set by
    /// the app after each flush (see `App::sync_ring`). A change repaints only.
    pub ring: Option<(ElementId, Rgba)>,
    /// Secrets are not drawn, as the screen is captured ([`Tree::set_hide_secrets`]).
    pub hide_secrets: bool,
    /// Elements made since the last paint began: not in its boxes yet, though they may be
    /// on screen at the next one (see `accessibility::shown_or_new`).
    pub unpainted: FxHashSet<ElementId>,
    /// Elements that have a frame signal (some may be gone since), in the order they got it.
    pub framed: Vec<ElementId>,
    /// Editable elements (some may be gone since), in the order they became editors.
    pub edited: Vec<ElementId>,
    /// Elements that got a back handler (some may be gone since), latest last. Each
    /// registration drops the ids with no handler ([`Tree::register_back_target`]), so the
    /// list holds at most one id for each live handler plus the ones that went since the last
    /// registration.
    pub back_targets: Vec<ElementId>,
    /// Elements that got a shortcut (some may be gone since), latest last
    /// ([`Tree::register_shortcut_target`]).
    pub shortcut_targets: Vec<ElementId>,
    /// The content insets of the live scrollers with one that is not zero
    /// ([`Tree::set_content_inset`]): beside the elements, because few have one and every
    /// element pays for what is inline in it.
    content_insets: FxHashMap<ElementId, (f32, f32)>,
    /// The live elements marked by [`BuildCx::set_pinned`](crate::BuildCx::set_pinned): beside the
    /// elements, as the content insets are.
    pinned: FxHashSet<ElementId>,
    /// What autofill keeps for the live fields with a hint: beside the elements, as the content
    /// insets are.
    pub autofill: FxHashMap<ElementId, AutofillSlot>,
    /// The last stamp handed out by [`Tree::stamps`].
    stamp: u32,
    /// Text measurements since the tree was made (see
    /// [`AppCounts::measure_calls`](crate::testing::AppCounts::measure_calls)).
    pub measure_calls: u64,
    /// Layout passes since the tree was made (see
    /// [`AppCounts::layout_passes`](crate::testing::AppCounts::layout_passes)).
    pub layout_passes: u64,
    /// Times an editor's content was compared or rebuilt (past its revision check).
    #[cfg(test)]
    pub edit_content_work: usize,
    /// Work done by `set_children` (child visits and ancestor steps), for complexity tests.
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

    /// Whether `e` lies in `root`'s subtree (`root` included), on-top descendants too. False
    /// when either is gone.
    pub fn within(&self, e: ElementId, root: ElementId) -> bool {
        let mut cur = Some(e);
        // `Tree::set_children` refuses cycles; the bound is a second guard.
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

    /// Removes one element (not its children, which stay alive and detached: they belong to
    /// their own scopes). Returns it so the caller drops its handlers with no borrow held.
    pub fn remove(&mut self, id: ElementId) -> Option<Element> {
        let element = self.elements.take(id)?;
        self.content_insets.remove(&id);
        self.pinned.remove(&id);
        self.autofill.remove(&id);
        // Searched from the end: a scope removes its elements last-created first, which for a
        // built list is the last child, so disposing a long list stays linear.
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
        // Detach the children first: `LayoutTree::remove` takes the whole subtree.
        self.layout.set_children(element.node, &[]);
        self.layout.remove(element.node);
        if self.root == Some(id) {
            self.root = None;
        }
        self.changed(true);
        Some(element)
    }

    /// Sets the room at the start and the end of the scroller `id`'s viewport that bars floating
    /// over it cover, in its local dp along its scroll axis (see
    /// [`BuildCx::bind_content_inset`](crate::BuildCx::bind_content_inset)). A length that is
    /// not finite or is negative is 0; no entry is kept for (0, 0) or a removed element.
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

    /// The [content inset](Tree::set_content_inset) of `id`: (0, 0) without one.
    pub fn content_inset(&self, id: ElementId) -> (f32, f32) {
        self.content_insets.get(&id).copied().unwrap_or_default()
    }

    /// Marks `id` as pinned over its siblings, or not.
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

    /// Whether `e` is a pinned element or inside one.
    pub fn in_pinned(&self, e: ElementId) -> bool {
        self.pinned.iter().any(|&pinned| self.within(e, pinned))
    }

    /// How many elements have a content inset.
    #[cfg(test)]
    pub fn content_inset_count(&self) -> usize {
        self.content_insets.len()
    }

    /// Replaces the children of `parent`, in paint order. Dead ids, duplicates, `parent` itself
    /// and its ancestors are ignored; a child that had another parent is moved; dropped
    /// children stay alive, detached. The same rules as [`LayoutTree::set_children`], so the
    /// two trees stay mirrors.
    ///
    /// O(k + depth + the sibling counts of the moved children's old parents): element marks
    /// replace `contains`, and `parent`'s ancestor chain is walked once, not once per child.
    pub fn set_children(&mut self, parent: ElementId, children: &[ElementId]) {
        let Some((parent_node, canvas)) = self.elements.get(parent).map(|e| {
            let leaf = e.canvas.is_some() || e.icon.is_some() || e.image.is_some();
            (e.node, leaf)
        }) else {
            return;
        };
        // A canvas, an icon or an image draws its whole box itself and stays a layout leaf: it
        // takes no children.
        let children = if canvas { &[] } else { children };
        // One `mark` field serves three sequential phases, each with its own fresh stamp; an
        // element is never both an ancestor of `parent` and a kept child, so those cannot clash.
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
                break; // cannot happen (cycles are refused); belt and braces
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
        // The kept-child marks are not needed past this point.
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
        // Each old parent once: keep the children that still name it as their parent.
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

    /// Three consecutive stamps no element holds yet; returns the first. Before the counter
    /// would wrap, every mark is reset, so an old mark never matches a new stamp.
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

    /// Every live frame signal with its element's current layout frame. Forgets elements that
    /// are gone.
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

    /// An icon element's width and height left on auto are its size plus its padding, so its
    /// content box is the icon's size (see [`BuildCx::icon`](crate::BuildCx::icon)).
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
            // What the accessibility tree reads: a clip and a shadow's reach (paint culls by
            // what an element draws) change what is painted, and an opacity of 0 leaves the
            // element out. Colours (a shadow's too), borders, radii and other opacities change
            // nothing a service sees.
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

    /// Sets the paint transform of `id`'s children: a repaint, never a relayout. `t` is
    /// clamped first (see [`BuildCx::bind_transform`](crate::BuildCx::bind_transform)), so
    /// what is stored is finite and the change check below never compares a NaN.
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

    /// Whether `id`'s own box passes input through. Read when input is hit tested, so it needs
    /// no repaint.
    pub fn set_pass_through(&mut self, id: ElementId, through: bool) {
        if let Some(e) = self.elements.get_mut(id) {
            e.pass_through = through;
        }
    }

    /// Sets how far past its box `id` is hit, per side. The hit boxes are recorded at paint,
    /// so a change repaints (it moves no box and no accessibility bound, so nothing else is
    /// dirty); one that clamps to the stored value does not.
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

    /// Makes `id` a canvas painting with `canvas` (see
    /// [`BuildCx::canvas`](crate::BuildCx::canvas)). Called once, right after it is made.
    /// Hands `canvas` back when `id` is gone, for the caller to drop with no borrow held (its
    /// callback is user code).
    #[must_use]
    pub fn set_canvas(&mut self, id: ElementId, canvas: Canvas) -> Option<Canvas> {
        let Some(e) = self.elements.get_mut(id) else {
            return Some(canvas);
        };
        e.canvas = Some(canvas);
        self.paint_dirty = true;
        None
    }

    /// Makes `id` an icon element showing `icon` at `size` dp (see
    /// [`BuildCx::icon`](crate::BuildCx::icon)), transparent until its colour is set. Called once,
    /// right after it is made, before its layout is set.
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

    /// Makes `id` an image element showing `content` (see
    /// [`BuildCx::image`](crate::BuildCx::image)). Called once, right after it is made.
    pub fn set_image(&mut self, id: ElementId, content: ImageContent) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        e.image = Some(Box::new(content));
        self.paint_dirty = true;
    }

    /// An icon element's colour: a repaint, never a relayout, and nothing a screen reader sees.
    pub fn set_icon_color(&mut self, id: ElementId, color: Rgba) {
        let Some(icon) = self.elements.get_mut(id).and_then(|e| e.icon.as_mut()) else {
            return;
        };
        if icon.color != color {
            icon.color = color;
            self.paint_dirty = true;
        }
    }

    /// Whether `id` paints on top of the whole tree: a repaint, never a relayout. What is not on
    /// top does not cover the window either.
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

    /// Whether `id` paints on top from the window's corner: a repaint, never a relayout.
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

    /// Makes `e`, which has just got a back handler, the latest target, and forgets every id
    /// that has none any more (a removed element, or one whose handler is gone) wherever it
    /// sits in the list, not only at its end. A navigator or a scene rebuilt over and over
    /// leaves its dead handlers under the live ones of the next build, where
    /// [`Tree::back_target`] never reaches them; pruning here keeps the list at one id for
    /// each live handler. The order of the live ones does not change. A handler lent out
    /// during [`App::back`](crate::App::back) leaves its slot empty, but registration runs only
    /// during a build, after the call has put the handler back, so a lent handler is never
    /// dropped here.
    pub fn register_back_target(&mut self, e: ElementId) {
        let elements = &self.elements;
        self.back_targets
            .retain(|&t| t != e && elements.get(t).is_some_and(|el| el.on_back.is_some()));
        self.back_targets.push(e);
    }

    /// Records that `e` got a shortcut, as the latest one: the list keeps one id for each live
    /// element with shortcuts, in the order they were last registered. Registration runs in a
    /// build, after a call has put its handler back, so a slot a call has lent out is never
    /// pruned here (the slot stays when its handler is out).
    pub fn register_shortcut_target(&mut self, e: ElementId) {
        let elements = &self.elements;
        self.shortcut_targets
            .retain(|&t| t != e && elements.get(t).is_some_and(|el| !el.shortcuts.is_empty()));
        self.shortcut_targets.push(e);
    }

    /// The live element whose back handler was registered last, forgetting the dead ones
    /// after it.
    pub fn back_target(&mut self) -> Option<ElementId> {
        while let Some(&id) = self.back_targets.last() {
            if self.elements.get(id).is_some_and(|e| e.on_back.is_some()) {
                return Some(id);
            }
            self.back_targets.pop();
        }
        None
    }

    /// A text element's content. A secret's old content is wiped, and so is `content` when it
    /// is not kept (see [`TextContent::holds_secret`]).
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
            // A style that turns sensitive: the paragraph cache holds the plain paragraphs.
            text.drop_plain_layouts(was_secret);
            self.layout.mark_dirty(node);
        }
        if relayout || text.color != color {
            text.color = color;
            self.changed(relayout);
        }
    }

    /// Marks text element `id` as the editor of a text input whose kind is a secret
    /// ([`BuildCx::text_input`](crate::BuildCx::text_input)), for good: from now on its content
    /// is laid out sensitive and wiped as a secret's, whatever its buffer.
    ///
    /// When that turns its content secret, the layouts made while it was plain go at once (see
    /// [`TextContent::drop_plain_layouts`]) and it lays out again.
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

    /// Marks element `id` as the box of a secret, for good, so the paint walk draws no glass over
    /// it ([`Visual::glass`]): the box of a text input that holds a secret, or of what an app
    /// marks. Its descendants count too, as a field may draw what was typed in elements of its
    /// own.
    pub fn mark_secret_box(&mut self, id: ElementId) {
        if let Some(e) = self.elements.get_mut(id)
            && !std::mem::replace(&mut e.secret_box, true)
        {
            self.changed(false);
        }
    }

    /// Marks element `id` as what an app says is a secret, for good: a secret's box for glass, and
    /// not drawn while secrets are hidden.
    pub fn mark_secret(&mut self, id: ElementId) {
        self.mark_secret_box(id);
        if let Some(e) = self.elements.get_mut(id)
            && !std::mem::replace(&mut e.marked_secret, true)
        {
            self.changed(false);
        }
    }

    /// Whether the paint draws a solid shape in place of each secret. A change repaints.
    pub fn set_hide_secrets(&mut self, hide: bool) {
        if std::mem::replace(&mut self.hide_secrets, hide) != hide {
            self.changed(false);
        }
    }

    /// Makes text element `id` an editor (see [`BuildCx::editable`](crate::BuildCx::editable)):
    /// it lays out with `editable: true` from now on.
    pub fn make_editable(&mut self, id: ElementId, geometry: Signal<EditGeometry>) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        let node = e.node;
        let Some(text) = e.text.as_mut() else { return };
        // A second editor on the element keeps knowing that the content may be a secret.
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
        // Once: a later editor's geometry is read through the same element.
        if first {
            self.edited.push(id);
        }
    }

    /// An editor's content: `buffer`'s text, or its bullets when `masked`. Does nothing when
    /// the buffer's revision and `masked` are the ones it last saw (a selection-only change),
    /// and relayouts only when the content differs. A secret's old content is wiped (see
    /// [`TextContent::holds_secret`]).
    pub fn set_edit_content(&mut self, id: ElementId, buffer: &EditBuffer, masked: bool) {
        let Some(e) = self.elements.get_mut(id) else {
            return;
        };
        let node = e.node;
        let Some(text) = e.text.as_mut() else { return };
        let was_secret = text.holds_secret();
        // A secret field or a sensitive style, whatever the buffer.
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
            // A fresh string of the exact size: growing the old one in place could reallocate
            // and free a secret's bytes unwiped.
            (text.content != buffer.text()).then(|| {
                let mut s = String::with_capacity(buffer.text().len());
                s.push_str(buffer.text());
                s
            })
        };
        let Some(next) = next else {
            edit.secret |= buffer.is_secret();
            // Nothing to lay out again, so the last paint's layout is of this buffer's text
            // too: say so now, or queries take the slow path for a stale paint until the next.
            if let Some(p) = edit.painted.as_mut()
                && text.layouts.iter().any(|(_, l)| Rc::ptr_eq(l, &p.layout))
            {
                p.revision = Some(key.0);
                p.masked = masked;
            }
            // The same text, now from a secret buffer: the plain layouts of it go.
            if text.drop_plain_layouts(was_secret) {
                self.layout.mark_dirty(node);
                self.changed(true);
            }
            return;
        };
        let old = std::mem::replace(&mut text.content, next);
        let wipe_old = field_secret || edit.secret || buffer.is_secret();
        edit.secret = buffer.is_secret();
        // A flip with the text replaced (a plain buffer swapped for a secret one as the mask
        // comes on): the plain layouts go now, and the old text waits for the next layout to
        // forget its cached paragraphs.
        text.drop_plain_layouts(was_secret);
        text.retire_content(old, wipe_old);
        text.invalidate();
        self.layout.mark_dirty(node);
        self.changed(true);
    }

    /// An editor's selection, composition, caret and colours: a repaint, never a relayout.
    ///
    /// When only the buffer revision and selection the marks were made from change (a new
    /// buffer with the same text, a masked edit behind the same bullets), what shows does not:
    /// if the last paint is of this text, its geometry is restamped in place with no repaint,
    /// and returned for the caller to publish.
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
        // The selection (with its moving end) and the composition are in the accessibility
        // tree; a caret blink and colours are not, so a blinking caret never rebuilds it.
        let seen = edit.marks.selection != marks.selection
            || edit.marks.caret != marks.caret
            || edit.marks.composing != marks.composing;
        edit.marks = marks;
        self.paint_dirty = true;
        self.a11y_dirty |= seen;
        self.a11y_urgent |= seen;
        None
    }

    /// Physical px per text dp: text sizes are dp, scaled by the user's font scale.
    pub fn text_scale(&self) -> f32 {
        self.scale * self.font_scale
    }

    /// What the user's text settings do to every text style: the text scale and the font
    /// weight adjustment.
    pub fn text_adjust(&self) -> TextAdjust {
        TextAdjust {
            scale: self.text_scale(),
            weight: self.font_weight_adjustment,
        }
    }

    /// Changes the scale; every text is measured again at the new physical size.
    pub fn set_scale(&mut self, scale: f32) {
        if self.scale == scale {
            return;
        }
        self.scale = scale;
        self.relayout_text();
    }

    /// Changes the font scale; every text is measured again at the new size.
    pub fn set_font_scale(&mut self, font_scale: f32) {
        if self.font_scale == font_scale {
            return;
        }
        self.font_scale = font_scale;
        self.relayout_text();
    }

    /// Changes the font weight adjustment; every text is measured again at its new weight (a
    /// variable face's advances change with it).
    pub fn set_font_weight_adjustment(&mut self, adjustment: i32) {
        if self.font_weight_adjustment == adjustment {
            return;
        }
        self.font_weight_adjustment = adjustment;
        self.relayout_text();
    }

    /// Drops every text element's cached layouts and marks it for layout: the text is
    /// measured again at the next layout (a new size or weight, new fonts, or caches wiped on
    /// lock). Canvases drop the text layouts they keep too (each is laid out again when it is
    /// next drawn).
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

    /// Drops each editor's last painted layout (a sensitive one wipes itself): the wipe for a
    /// lock or the background leaves none of what was shown. The editor's position queries
    /// answer `None` until its next paint, as before its first.
    pub fn forget_painted_layouts(&mut self) {
        for e in self.elements.all_mut() {
            if let Some(edit) = e.text.as_mut().and_then(|t| t.edit.as_mut()) {
                edit.painted = None;
            }
        }
    }

    /// Every layout text element `id` keeps: its laid-out widths and its editor's painted one.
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
