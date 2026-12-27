//! A text field's touch selection: the caret and selection handles, and the floating menu of
//! Cut, Copy, Paste and Select all (Android's insertion and selection controllers and its
//! floating toolbar).
//!
//! Every part is an on-top child of the field's box, so it paints above later siblings and
//! outside the field's clip, and is hit where it shows. Each sits inside a wrapper that is
//! never hit itself, whose transform places it from the editable's [`EditGeometry`], so
//! following the selection repaints without a relayout. After an edit or a selection change
//! the geometry is a frame behind the buffer, until the next paint: the handles and the menu
//! hide until it catches up ([`EditGeometry::is_for`]), rather than show a frame at the old
//! place.
//!
//! To accessibility services the handles are hidden (a reader selects through the field
//! itself), and the menu's buttons are buttons named by their labels.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    Axis, BuildCx, Cursor, Dimension, Direction, EditBuffer, EditGeometry, Editable, ElementId,
    EnabledValue, Key, LayoutFrame, LayoutStyle, MAX_DP, Memo, MenuAction, Offsets, PanEvent,
    PanPhase, Position, Signal, Transform, Urgency, View, Visual, WindowSize, after, announce,
    effect, memo, signal, untrack,
};

use crate::button::{ButtonVariant, OnContainer, button};
use crate::containers::{hidden, raised_sheet};
use crate::field::geometry::TextPlace;
use crate::field::input::menu;
use crate::field::{edit, is_enabled, is_read_only, read};
use crate::look::ThemeSource;

/// A handle's teardrop, square, in dp.
const HANDLE: f32 = 22.0;
/// The touch box around a teardrop reaches this far past it on the left, right and bottom.
const HANDLE_SLACK: f32 = HANDLE / 2.0;
/// The caret handle hides this long after the last touch or edit (Android's 4 s).
const CARET_HANDLE_MS: u32 = 4_000;
/// The menu's distance from the selection, in dp.
const MENU_GAP: f32 = 8.0;

/// Which handles may show. One signal for the two, so a field holds no more than it did with the
/// caret's alone.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Handles {
    /// The caret's was shown by a tap (it shows while the selection is a caret).
    pub caret: bool,
    /// The selection was made or last changed with a finger or a pen, so its two show. A mouse, a
    /// trackpad and a hardware key show none, as in GTK's and Chromium's fields.
    pub selection: bool,
}

/// What the field and its handles and menu share.
#[derive(Clone, Copy)]
pub(crate) struct Touch {
    pub handles: Signal<Handles>,
    /// The menu was asked for. It shows while the field has the focus and nothing is dragged.
    pub menu: Signal<bool>,
    /// Where a right click asked for the menu, in the field's local dp; `None`: over the text.
    pub menu_at: Signal<Option<(f32, f32)>>,
    /// The item the keys chose last, by its place; `None` in a menu the pointer opened, which
    /// leaves the keys to the field. Held to the last item where the menu has fewer.
    pub highlight: Signal<Option<usize>>,
    /// A handle, or a long press, is being dragged.
    pub dragging: Signal<bool>,
    /// Bumped on every tap on the field and every touch of a handle: the caret handle's 4 s
    /// start again.
    pub touched: Signal<u64>,
}

impl Touch {
    pub(crate) fn new() -> Touch {
        Touch {
            handles: signal(Handles {
                caret: false,
                selection: true,
            }),
            menu: signal(false),
            menu_at: signal(None),
            highlight: signal(None),
            dragging: signal(false),
            touched: signal(0),
        }
    }

    /// Sets `s` to `v` unless it already holds it, so nothing re-runs for nothing.
    pub(crate) fn put<T: PartialEq + Clone + 'static>(s: Signal<T>, v: T) {
        if s.get_untracked() != v {
            s.set(v);
        }
    }

    /// Lets the caret's handle show, or not.
    pub(crate) fn put_caret_handle(self, caret: bool) {
        let handles = self.handles.get_untracked();
        Touch::put(self.handles, Handles { caret, ..handles });
    }

    /// Notes whether a finger or a pen (`by_touch`) made or changed the selection. The touch tools
    /// go with the touch: the handles and the menu.
    pub(crate) fn selected_by(self, by_touch: bool) {
        let handles = self.handles.get_untracked();
        if handles.selection && !by_touch {
            Touch::put(self.menu, false);
        }
        let caret = handles.caret && by_touch;
        Touch::put(
            self.handles,
            Handles {
                caret,
                selection: by_touch,
            },
        );
    }

    /// Shows the menu at `at` in the field's local dp, or over the text when there is none.
    pub(crate) fn open_menu(self, at: Option<(f32, f32)>) {
        Touch::put(self.menu_at, at);
        Touch::put(self.highlight, None);
        Touch::put(self.menu, true);
    }

    /// Shows the menu over the text with its first item highlighted: the context-menu key.
    pub(crate) fn open_menu_by_key(self) {
        Touch::put(self.menu_at, None);
        Touch::put(self.highlight, Some(0));
        Touch::put(self.menu, true);
    }

    pub(crate) fn touch(self) {
        self.touched
            .set(self.touched.get_untracked().wrapping_add(1));
    }
}

/// What the handles and the menu read.
#[derive(Clone, Copy)]
pub(crate) struct Controls {
    pub buffer: Signal<EditBuffer>,
    pub editable: Editable,
    pub place: TextPlace,
    pub field_frame: Signal<LayoutFrame>,
    pub focused: Memo<bool>,
    pub secret: bool,
    pub revealed: Signal<bool>,
    pub source: ThemeSource,
    pub touch: Touch,
    /// The field's enabled value; `None`: always enabled.
    pub enabled: Option<EnabledValue>,
    /// What the field follows while it is read-only; `None`: never.
    pub read_only: Option<Memo<bool>>,
    /// Whether the platform takes the copy of a shown secret.
    pub secret_copies: Signal<bool>,
    /// Whether the platform shows a handle under a plain caret
    /// ([`Env::caret_handle`](framebind_core::Env)).
    pub has_caret_handle: Signal<bool>,
    /// Whether the user last acted with a finger or a pen
    /// ([`Env::touch_input`](framebind_core::Env)).
    pub touch_input: Signal<bool>,
    /// Copy and Cut may be offered ([`TextField::allow_copy`](crate::TextField::allow_copy)).
    pub copy_allowed: bool,
}

impl Controls {
    /// A touch placed the caret (`placed`), or selected: the caret handle shows, or goes. Where the
    /// platform has none it never shows, and neither does it after a mouse's click or in a
    /// read-only field, which has no caret to place.
    pub(crate) fn show_caret_handle(&self, placed: bool) {
        let shows = placed
            && self.has_caret_handle.get_untracked()
            && self.touch_input.get_untracked()
            && !untrack(|| is_read_only(self.read_only));
        self.touch.put_caret_handle(shows);
    }
}

/// The handles and the menu of `field`, as children for its box (after its other children).
pub(crate) fn build(cx: &mut BuildCx, field: ElementId, c: Controls) -> Vec<ElementId> {
    caret_handle_timer(c);
    vec![
        handle(cx, c, Which::Caret),
        handle(cx, c, Which::Start),
        handle(cx, c, Which::End),
        selection_menu(cx, field, c),
    ]
}

/// Hides the caret handle 4 s after the last touch or edit, unless its menu shows or it is
/// being dragged. The timer belongs to the effect's run, so the next run drops it.
fn caret_handle_timer(c: Controls) {
    let Touch {
        handles,
        menu,
        dragging,
        touched,
        ..
    } = c.touch;
    effect(move || {
        touched.get();
        read(c.buffer, |_| ());
        if handles.get().caret && !menu.get() && !dragging.get() {
            after(CARET_HANDLE_MS, move || {
                handles.try_update(|h| h.caret = false);
            });
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Caret,
    /// The selection's start: the teardrop hangs left of its tip.
    Start,
    /// The selection's end: the teardrop hangs right of its tip.
    End,
}

impl Which {
    /// The tip in the text's local dp: the bottom of the caret or of that selection end.
    fn tip(self, g: &EditGeometry) -> (f32, f32) {
        match self {
            Which::Caret => (g.caret[0] + g.caret[2] / 2.0, g.caret[1] + g.caret[3]),
            Which::Start => g.selection_start,
            Which::End => g.selection_end,
        }
    }

    /// The teardrop's left edge from the tip.
    fn left(self) -> f32 {
        match self {
            Which::Caret => -HANDLE / 2.0,
            Which::Start => -HANDLE,
            Which::End => 0.0,
        }
    }

    /// The corners: the tip's is square, so the teardrop points at the text. The caret's
    /// handle is round, since the renderer draws no rotated shapes.
    fn radii(self) -> [f32; 4] {
        let r = HANDLE / 2.0;
        match self {
            Which::Caret => [r; 4],
            Which::Start => [r, 0.0, r, r],
            Which::End => [0.0, r, r, r],
        }
    }
}

/// Where a drag of a handle began, in the field's local dp.
struct Grab {
    /// The handle's tip then.
    tip: (f32, f32),
    /// The height of the tip's line then.
    line: f32,
    /// The selection end that stays put (a selection handle's other end).
    fixed: usize,
    /// The offset last moved to, so a move within one caret stop changes nothing.
    last: Option<usize>,
}

/// One handle: a 22 dp `Primary` teardrop hanging from its tip, in a touch box 11 dp wider on
/// each side and 11 dp deeper. The caret handle shows after a tap while the selection is a
/// caret; the selection handles show while there is a selection a finger or a pen made. Each hides
/// while its tip is scrolled out of the text's view.
fn handle(cx: &mut BuildCx, c: Controls, which: Which) -> ElementId {
    let geometry = c.editable.geometry();
    let tip = memo(move || {
        if !c.focused.get() {
            return None;
        }
        let g = geometry.get();
        let (caret, current) = read(c.buffer, |b| (b.selection().is_empty(), g.is_for(b)));
        let shown = current
            && match which {
                // A read-only field has no caret to place.
                Which::Caret => caret && c.touch.handles.get().caret && !is_read_only(c.read_only),
                Which::Start | Which::End => !caret && c.touch.handles.get().selection,
            };
        let (x, y) = which.tip(&g);
        (shown && c.place.shows(x, y)).then(|| c.place.to_field(x, y))
    });
    // The touch box's top-left in the field's local dp.
    let origin = move |(x, y): (f32, f32)| (x + which.left() - HANDLE_SLACK, y);

    let wrapper = cx.element();
    let hit = cx.element();
    let drop = cx.element();
    // A handle is a touch tool: a screen reader moves the caret and the selection itself.
    cx.bind_semantics(wrapper, hidden);
    cx.set_children(wrapper, &[hit]);
    cx.set_children(hit, &[drop]);
    cx.bind_layout(wrapper, || at_origin(Dimension::Dp(0.0)));
    cx.bind_transform(wrapper, move || {
        let (x, y) = tip.get().map_or((0.0, 0.0), origin);
        Transform::translate(x, y)
    });
    cx.bind_layout(hit, || LayoutStyle {
        width: Dimension::Dp(HANDLE + 2.0 * HANDLE_SLACK),
        height: Dimension::Dp(HANDLE + HANDLE_SLACK),
        ..at_origin(Dimension::Auto)
    });
    cx.set_on_top(hit, true);
    cx.bind_pass_through(hit, move || tip.get().is_none());
    cx.bind_layout(drop, || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(HANDLE_SLACK),
            top: Some(0.0),
            ..Offsets::default()
        },
        width: Dimension::Dp(HANDLE),
        height: Dimension::Dp(HANDLE),
        ..LayoutStyle::default()
    });
    // The teardrop is never hit itself: touches on it reach the touch box.
    cx.set_pass_through(drop, true);
    let source = c.source;
    cx.bind_visual(drop, move || {
        let theme = source.get();
        let fill = theme.colors.get(theme.controls.accent_fill);
        let fill = tip.get().map(|_| fill);
        Visual::default().background(fill).radii(which.radii())
    });
    bind_handle_touches(cx, hit, c, which, tip);
    wrapper
}

/// The touch box's handlers: a tap (on the caret handle it shows or hides the menu), a long
/// press that does nothing, and a drag ([`drag_handle`]) whether it pans at once or follows
/// the long press.
fn bind_handle_touches(
    cx: &mut BuildCx,
    hit: ElementId,
    c: Controls,
    which: Which,
    tip: Memo<Option<(f32, f32)>>,
) {
    let touch = c.touch;
    cx.on_tap(hit, move || {
        touch.touch();
        // On Android a tap on the caret handle shows or hides its menu.
        if which == Which::Caret {
            if touch.menu.get_untracked() {
                touch.menu.set(false);
            } else {
                touch.open_menu(None);
            }
        }
    });
    // A handle held still past 500 ms is still dragged, never long-pressed into a new word.
    cx.on_long_press(hit, || {});
    // A drag that starts at once pans; one held still first is the long press's drag.
    let drag = Rc::new(RefCell::new(drag_handle(c, which, tip)));
    let held = Rc::clone(&drag);
    cx.on_long_press_drag(hit, move |e| (held.borrow_mut())(e));
    cx.on_pan(hit, Axis::Both, move |e| (drag.borrow_mut())(e));
}

/// What a drag of the handle `which`, whose tip `tip` gives, does: it moves its end of the
/// selection (or the caret) with the finger. While the field is disabled a move changes
/// nothing (a pan is not gated by the core); its end always clears the grab.
fn drag_handle(
    c: Controls,
    which: Which,
    tip: Memo<Option<(f32, f32)>>,
) -> impl FnMut(PanEvent) + 'static {
    let (touch, geometry) = (c.touch, c.editable.geometry());
    let mut grab: Option<Grab> = None;
    move |e: PanEvent| {
        touch.touch();
        match e.phase {
            PanPhase::Start | PanPhase::Update => {
                if !untrack(|| is_enabled(c.enabled)) {
                    return;
                }
                let g = grab.get_or_insert_with(|| {
                    // A long-press drag has no Start: its first move begins the grab.
                    let tip = tip.get_untracked().unwrap_or_default();
                    let fixed = read(c.buffer, |b| match which {
                        Which::Start => b.selection().end,
                        Which::End | Which::Caret => b.selection().start,
                    });
                    Touch::put(touch.dragging, true);
                    Grab {
                        tip,
                        line: geometry.get_untracked().caret[3],
                        fixed,
                        last: None,
                    }
                });
                // The point follows the finger from the tip's line, wherever in the touch box
                // the finger grabbed it, so the end neither jumps nor changes line at the
                // grab; and the finger, below the tip, does not cover the text.
                // The tip and the line are in the field's dp; the finger's distances are in
                // screen dp, which the field is drawn `zoom` times as large in.
                let x = g.tip.0 + e.dx / e.zoom;
                let y = g.tip.1 - g.line / 2.0 + e.dy / e.zoom;
                let (x, y) = c.place.to_text(x, y);
                let Some(at) = c.editable.offset_at(x, y) else {
                    return;
                };
                if g.last == Some(at) || (which != Which::Caret && at == g.fixed) {
                    return;
                }
                g.last = Some(at);
                let fixed = g.fixed;
                edit(c.buffer, |b| match which {
                    Which::Caret => b.set_caret(at),
                    // Past the other end they cross over: that end stays the anchor.
                    Which::Start | Which::End => b.select(fixed, at),
                });
            }
            // `End`, `Cancel`, and a phase added later: the drag is over.
            _ => {
                grab = None;
                Touch::put(touch.dragging, false);
            }
        }
    }
}

/// An absolute box at the parent's top-left, `size` square.
fn at_origin(size: Dimension) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(0.0),
            top: Some(0.0),
            ..Offsets::default()
        },
        width: size,
        height: size,
        ..LayoutStyle::default()
    }
}

/// The actions that apply now, in menu order; empty while the menu is hidden, and while the
/// geometry is not yet of the buffer as it is (see the module docs). Cut and Copy need a
/// selection, Paste always shows (an empty clipboard pastes nothing), and Select all
/// shows unless everything is selected. A secret never offers Cut, and offers Copy only while it is
/// revealed and the platform takes such a copy ([`Env::secret_copies`](framebind_core::Env)). A
/// field that does not allow copy offers neither. A read-only field offers neither Cut nor Paste.
fn actions(c: Controls) -> Vec<MenuAction> {
    if !c.touch.menu.get() || c.touch.dragging.get() || !c.focused.get() {
        return Vec::new();
    }
    let revealed = c.revealed.get();
    let read_only = is_read_only(c.read_only);
    let g = c.editable.geometry().get();
    read(c.buffer, |b| {
        if !g.is_for(b) {
            return Vec::new();
        }
        let secret = c.secret || b.is_secret();
        let selection = b.selection();
        // Copy and Cut need a selection and a field that allows them.
        let copyable = !selection.is_empty() && c.copy_allowed;
        let mut out = Vec::with_capacity(4);
        if copyable && !secret && !read_only {
            out.push(MenuAction::Cut);
        }
        if copyable && (!secret || (revealed && c.secret_copies.get())) {
            out.push(MenuAction::Copy);
        }
        if !read_only {
            out.push(MenuAction::Paste);
        }
        if selection.len() < b.text().len() {
            out.push(MenuAction::SelectAll);
        }
        out
    })
}

fn label(a: MenuAction) -> &'static str {
    match a {
        MenuAction::Cut => "Cut",
        MenuAction::Copy => "Copy",
        MenuAction::Paste => "Paste",
        MenuAction::SelectAll => "Select all",
    }
}

/// The menu: a row of text buttons in the look's sheet material and raised level, 8 dp above the selection (or the
/// caret), or 8 dp below it and its handles when the window has no room above. Centred on
/// the selection, kept inside the field when it fits, and inside the window: never past its
/// right edge, nor (for a menu wider than the window) its left. A right click opens it at the
/// pointer instead ([`place_at_pointer`]).
/// Tapping an action runs it and hides the menu, and so do the keys ([`follow_menu_keys`]).
fn selection_menu(cx: &mut BuildCx, field: ElementId, c: Controls) -> ElementId {
    let actions = memo(move || actions(c));
    let wrapper = cx.element();
    let row = cx.element();
    cx.set_children(wrapper, &[row]);
    // As large as layout goes, so the row is never squeezed (an absolute box gets the room its
    // parent leaves it), and never hit itself.
    cx.bind_layout(wrapper, || at_origin(Dimension::Dp(MAX_DP)));
    cx.set_pass_through(wrapper, true);
    cx.bind_layout(row, || LayoutStyle {
        direction: Direction::Row,
        ..at_origin(Dimension::Auto)
    });
    let row_frame = cx.frame_signal(row);
    let place = menu_place(c, actions, row_frame, cx.env().window_size);
    cx.bind_transform(wrapper, move || {
        let (x, y) = place.get().unwrap_or_default();
        Transform::translate(x, y)
    });
    cx.set_on_top(row, true);
    // Buttons, not text: the field's own cursor ends here.
    cx.set_cursor(row, Cursor::Default);
    cx.bind_pass_through(row, move || actions.with(Vec::is_empty));
    let source = c.source;
    cx.bind_visual(row, move || {
        if actions.with(Vec::is_empty) {
            return Visual::default();
        }
        raised_sheet(source)
    });
    // Holding a button selects no word under it, and a right click on one opens no new menu.
    cx.on_long_press(row, || {});
    cx.on_secondary_click_at(row, |_, _| {});
    menu_buttons(cx, row, c, actions);
    follow_menu_keys(cx, field, c, actions);
    wrapper
}

/// Where the menu's row goes in the field's local dp (`None` while it offers no action): see
/// [`selection_menu`] for the rules.
fn menu_place(
    c: Controls,
    actions: Memo<Vec<MenuAction>>,
    row_frame: Signal<LayoutFrame>,
    window: Signal<WindowSize>,
) -> Memo<Option<(f32, f32)>> {
    let geometry = c.editable.geometry();
    memo(move || {
        if actions.with(Vec::is_empty) {
            return None;
        }
        let g = geometry.get();
        let [x, y, w, h] = g.selection_bounds.unwrap_or(g.caret);
        let (size, field) = (row_frame.get(), c.field_frame.get());
        if let Some(at) = c.touch.menu_at.get() {
            let origin = c.place.to_field(0.0, 0.0);
            return Some(place_at_pointer(
                at,
                (size.w, size.h),
                origin,
                &g,
                window.get(),
            ));
        }
        let (left, top) = c.place.to_field(x, y);
        // The menu shows inside what shows of the field's scroller, which cuts it (or inside
        // the window): a top and bottom edge and a left and right one, in window dp.
        let (area_top, area_bottom, area_left, area_right) = match g.scroller {
            Some([sx, sy, sw, sh]) => (
                sy.max(0.0),
                sy + sh,
                sx.max(0.0),
                (sx + sw).min(g.window_width),
            ),
            None => (0.0, f32::INFINITY, 0.0, g.window_width),
        };
        // The fit is judged in window dp as drawn: the menu, its gap and the handles are laid
        // out in the field's dp and drawn `zoom` times as large (the field may be in a scaled
        // subtree). Places in the field's own dp are moved by what the drawn move is in them.
        let z = g.zoom;
        // Above the text when it fits, else below it, else (a short scroller) at the top.
        let window_y = g.window_origin.1 + z * y;
        let above = window_y - z * MENU_GAP - z * size.h;
        let below = window_y + z * h + z * HANDLE + z * MENU_GAP;
        let window_top = if above >= area_top {
            above
        } else if below + z * size.h <= area_bottom {
            below
        } else {
            area_top
        };
        let top = top + (window_top - window_y) / z;
        // The field's own left edge in the window, from the text's.
        let field_left = g.window_origin.0 - z * c.place.to_field(0.0, 0.0).0;
        let mut left = left + w / 2.0 - size.w / 2.0;
        if size.w <= field.w {
            left = left.clamp(0.0, field.w - size.w);
        }
        // The area's sides in the field's local dp; the left one wins when both cannot.
        let (min_left, max_left) = (
            (area_left - field_left) / z,
            (area_right - field_left) / z - size.w,
        );
        Some((left.min(max_left).max(min_left), top))
    })
}

/// The place, in the field's local dp, of a menu of `size` that a right click asked for at `at`
/// there: its top left corner at the pointer, its bottom edge at the pointer when it does not fit
/// below, and moved to stay inside `window` (and inside what shows of the field's scroller, which
/// cuts it). `text_origin` is where the text's own origin is in the field.
fn place_at_pointer(
    at: (f32, f32),
    size: (f32, f32),
    text_origin: (f32, f32),
    g: &EditGeometry,
    window: WindowSize,
) -> (f32, f32) {
    let z = g.zoom;
    let field = (
        g.window_origin.0 - z * text_origin.0,
        g.window_origin.1 - z * text_origin.1,
    );
    let (x, y) = (field.0 + z * at.0, field.1 + z * at.1);
    let (w, h) = (z * size.0, z * size.1);
    let [left, top, right, bottom] = match g.scroller {
        Some([sx, sy, sw, sh]) => [
            sx.max(0.0),
            sy.max(0.0),
            (sx + sw).min(window.width),
            (sy + sh).min(window.height),
        ],
        None => [0.0, 0.0, window.width, window.height],
    };
    let y = if y + h <= bottom { y } else { y - h };
    // The left and the top edge win when both cannot.
    let x = x.min(right - w).max(left);
    let y = y.min(bottom - h).max(top);
    ((x - field.0) / z, (y - field.1) / z)
}

/// The item the keys chose, in a menu of `count` items.
fn highlighted(c: Controls, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    c.touch.highlight.get().map(|at| at.min(last))
}

/// Closes the menu and runs `action`.
fn choose(c: Controls, action: MenuAction) {
    Touch::put(c.touch.menu, false);
    let read_only = untrack(|| is_read_only(c.read_only));
    menu(
        action,
        c.buffer,
        c.secret,
        c.revealed,
        c.copy_allowed,
        read_only,
    );
}

/// The keys of the menu of `field`, which keeps the focus and its selection. In a menu a key
/// opened, the arrows, Home and End move the highlight and stop at the ends, and Return and Space
/// choose the highlighted item. Escape closes a menu however it was opened. Tab closes it and goes
/// on; typing closes it as any edit does. Each item the highlight comes to is said to a screen
/// reader, whose own focus stays in the field.
fn follow_menu_keys(
    cx: &mut BuildCx,
    field: ElementId,
    c: Controls,
    actions: Memo<Vec<MenuAction>>,
) {
    let shown = memo(move || actions.with(|a| !a.is_empty()));
    // The item the highlight is on; subscribes what runs now.
    let chosen = move || actions.with(|a| a.get(highlighted(c, a.len())?).copied());
    let mut said = None;
    effect(move || {
        // The item with its place, "Copy, 2 of 4", as a native menu's item is said.
        let placed = actions.with(|a| {
            let at = highlighted(c, a.len())?;
            Some((*a.get(at)?, at + 1, a.len()))
        });
        let action = placed.map(|(action, ..)| action);
        if let Some((action, place, count)) = placed.filter(|_| action != said) {
            announce(
                format!("{}, {place} of {count}", label(action)),
                Urgency::Polite,
            );
        }
        said = action;
    });
    cx.on_menu_key(field, shown, move |e| {
        let close = || Touch::put(c.touch.menu, false);
        if e.key == Key::Escape {
            close();
            return true;
        }
        let count = untrack(|| actions.with(Vec::len));
        let Some(at) = untrack(|| highlighted(c, count)) else {
            return false;
        };
        let to = match e.key {
            Key::Up | Key::Left => at.saturating_sub(1),
            Key::Down | Key::Right => (at + 1).min(count - 1),
            Key::Home => 0,
            Key::End => count - 1,
            Key::Enter | Key::Char(' ') => {
                // A held key chooses nothing: it may be the one that opened the menu.
                if let Some(action) = untrack(chosen).filter(|_| !e.repeat) {
                    choose(c, action);
                }
                return true;
            }
            // `on_menu_key` hands `f` only the keys above and Escape, taken first; `Key` has
            // more, so the match needs an arm, and a key it never gets goes on.
            _ => return false,
        };
        Touch::put(c.touch.highlight, Some(to));
        true
    });
}

/// The menu's buttons in `row`, one text button per action in `actions`: a tap hides the menu
/// and runs it.
fn menu_buttons(cx: &mut BuildCx, row: ElementId, c: Controls, actions: Memo<Vec<MenuAction>>) {
    cx.bind_children(row, move |cx| {
        actions
            .get()
            .into_iter()
            .enumerate()
            .map(|(place, a)| {
                button(move || label(a).to_owned())
                    .variant(ButtonVariant::Plain)
                    .on_container(OnContainer::SHEET)
                    .highlighted(move || highlighted(c, actions.with(Vec::len)) == Some(place))
                    .on_tap(move || choose(c, a))
                    .build(cx)
            })
            .collect()
    });
}
