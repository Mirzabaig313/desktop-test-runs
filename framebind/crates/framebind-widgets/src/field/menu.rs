//! The caret and selection handles of a text field, and its menu of Cut, Copy, Paste and Select
//! all, after Android's.
//!
//! Each part sits in a wrapper that a transform places from the editable's [`EditGeometry`], so
//! following the selection repaints without a layout. The geometry is a frame behind the buffer
//! after an edit. The parts hide until it catches up ([`EditGeometry::is_for`]) and are not drawn
//! at the old place.
//!
//! The handles are hidden from screen readers, which select through the field.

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

/// The side of a handle, in dp.
const HANDLE: f32 = 22.0;
/// How far the touch area reaches past a handle on the left, the right and the bottom.
const HANDLE_SLACK: f32 = HANDLE / 2.0;
/// How long the caret's handle stays after the last touch or edit. Android's value.
const CARET_HANDLE_MS: u32 = 4_000;
/// The space between the menu and the selection, in dp.
const MENU_GAP: f32 = 8.0;

/// Which handles may show. One signal for both keeps the field small.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Handles {
    /// Shown by a tap. It hides while there is a selection.
    pub caret: bool,
    /// A finger or a pen made or last changed the selection. Mice, trackpads and hardware keys show
    /// no handles.
    pub selection: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Touch {
    pub handles: Signal<Handles>,
    /// Whether the menu was asked for. It hides while something is dragged or the field has no
    /// focus.
    pub menu: Signal<bool>,
    /// Where a right click asked for the menu, in the field's dp. `None` is over the text.
    pub menu_at: Signal<Option<(f32, f32)>>,
    /// The index of the item the keys chose. `None` for a menu the pointer opened, which leaves the
    /// keys to the field. It can be past the end of a menu that shrank.
    pub highlight: Signal<Option<usize>>,
    pub dragging: Signal<bool>,
    /// Counts the taps on the field and the touches of a handle, which restart the caret handle's
    /// timer.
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

    /// Sets `s` only if its value changes, so nothing runs again without need.
    pub(crate) fn put<T: PartialEq + Clone + 'static>(s: Signal<T>, v: T) {
        if s.get_untracked() != v {
            s.set(v);
        }
    }

    pub(crate) fn put_caret_handle(self, caret: bool) {
        let handles = self.handles.get_untracked();
        Touch::put(self.handles, Handles { caret, ..handles });
    }

    /// Notes whether a finger or a pen made the selection. If not, the handles and the menu go.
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

    /// Shows the menu at `at` in the field's dp, or over the text for `None`.
    pub(crate) fn open_menu(self, at: Option<(f32, f32)>) {
        Touch::put(self.menu_at, at);
        Touch::put(self.highlight, None);
        Touch::put(self.menu, true);
    }

    /// Shows the menu over the text with its first item highlighted, for the context-menu key.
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
    pub enabled: Option<EnabledValue>,
    pub read_only: Option<Memo<bool>>,
    pub secret_copies: Signal<bool>,
    /// Whether the platform shows a handle under a plain caret
    /// ([`Env::caret_handle`](framebind_core::Env)).
    pub has_caret_handle: Signal<bool>,
    /// Whether the user last acted with a finger or a pen
    /// ([`Env::touch_input`](framebind_core::Env)).
    pub touch_input: Signal<bool>,
    pub copy_allowed: bool,
}

impl Controls {
    /// Shows the caret's handle if a touch placed the caret, and hides it otherwise. It never shows
    /// after a mouse click, in a read-only field, or on a platform without one.
    pub(crate) fn show_caret_handle(&self, placed: bool) {
        let shows = placed
            && self.has_caret_handle.get_untracked()
            && self.touch_input.get_untracked()
            && !untrack(|| is_read_only(self.read_only));
        self.touch.put_caret_handle(shows);
    }
}

pub(crate) fn build(cx: &mut BuildCx, field: ElementId, c: Controls) -> Vec<ElementId> {
    caret_handle_timer(c);
    vec![
        handle(cx, c, Which::Caret),
        handle(cx, c, Which::Start),
        handle(cx, c, Which::End),
        selection_menu(cx, field, c),
    ]
}

/// Hides the caret's handle after a while, unless its menu shows or it is dragged. The timer
/// belongs to one run of the effect, and the next run drops it.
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
    /// Hangs left of its tip.
    Start,
    /// Hangs right of its tip.
    End,
}

impl Which {
    /// The bottom of the caret or of that end of the selection, in the text's dp.
    fn tip(self, g: &EditGeometry) -> (f32, f32) {
        match self {
            Which::Caret => (g.caret[0] + g.caret[2] / 2.0, g.caret[1] + g.caret[3]),
            Which::Start => g.selection_start,
            Which::End => g.selection_end,
        }
    }

    /// The handle's left edge, from the tip.
    fn left(self) -> f32 {
        match self {
            Which::Caret => -HANDLE / 2.0,
            Which::Start => -HANDLE,
            Which::End => 0.0,
        }
    }

    /// The corner at the tip is square, so the handle points at the text. The caret's is round,
    /// since the renderer draws no rotated shapes.
    fn radii(self) -> [f32; 4] {
        let r = HANDLE / 2.0;
        match self {
            Which::Caret => [r; 4],
            Which::Start => [r, 0.0, r, r],
            Which::End => [0.0, r, r, r],
        }
    }
}

/// Where a drag of a handle began, in the field's dp.
struct Grab {
    tip: (f32, f32),
    /// The height of the tip's line.
    line: f32,
    /// The end of the selection that stays put.
    fixed: usize,
    /// The last offset, so a move within one character changes nothing.
    last: Option<usize>,
}

/// One handle in a larger touch area. It hides while its tip is scrolled out of view.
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
    let origin = move |(x, y): (f32, f32)| (x + which.left() - HANDLE_SLACK, y);

    let wrapper = cx.element();
    let hit = cx.element();
    let drop = cx.element();
    // Screen readers move the caret and the selection themselves.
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
    // Touches on the handle reach the touch area.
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

/// The touch area's handlers.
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
        // As on Android.
        if which == Which::Caret {
            if touch.menu.get_untracked() {
                touch.menu.set(false);
            } else {
                touch.open_menu(None);
            }
        }
    });
    // A handle held still must not select the word below it.
    cx.on_long_press(hit, || {});
    // A drag that starts at once is a pan. One that starts after a pause belongs to the long press.
    let drag = Rc::new(RefCell::new(drag_handle(c, which, tip)));
    let held = Rc::clone(&drag);
    cx.on_long_press_drag(hit, move |e| (held.borrow_mut())(e));
    cx.on_pan(hit, Axis::Both, move |e| (drag.borrow_mut())(e));
}

/// Moves the caret or one end of the selection with the finger. The core does not stop a pan on a
/// disabled field, so a move changes nothing then, but the end still clears the grab.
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
                    // The drag after a long press has no `Start`.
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
                // Follow the finger from the middle of the tip's line, wherever it grabbed the
                // handle. The end then neither jumps at the start nor hides under the finger.
                //
                // The finger's distances are in screen dp, in which the field is drawn `zoom` times
                // as large.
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
                    // Past the other end the two cross over.
                    Which::Start | Which::End => b.select(fixed, at),
                });
            }
            // `End`, `Cancel` and any later phase end the drag.
            _ => {
                grab = None;
                Touch::put(touch.dragging, false);
            }
        }
    }
}

/// An absolute, square box at the parent's top left corner.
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

/// The actions that apply now, in menu order, or none while the menu is hidden. Paste always shows,
/// as an empty clipboard pastes nothing. A secret is never cut, and is copied only while it shows
/// and the platform takes sensitive copies ([`Env::secret_copies`](framebind_core::Env)).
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

/// The menu: a row of text buttons over the selection or the caret, or at the pointer after a right
/// click.
fn selection_menu(cx: &mut BuildCx, field: ElementId, c: Controls) -> ElementId {
    let actions = memo(move || actions(c));
    let wrapper = cx.element();
    let row = cx.element();
    cx.set_children(wrapper, &[row]);
    // As large as layout allows, because an absolute box gets no more room than its parent has and
    // would squeeze the row.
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
    // The field's text cursor ends here.
    cx.set_cursor(row, Cursor::Default);
    cx.bind_pass_through(row, move || actions.with(Vec::is_empty));
    let source = c.source;
    cx.bind_visual(row, move || {
        if actions.with(Vec::is_empty) {
            return Visual::default();
        }
        raised_sheet(source)
    });
    // Presses on a button must not reach the text under it.
    cx.on_long_press(row, || {});
    cx.on_secondary_click_at(row, |_, _| {});
    menu_buttons(cx, row, c, actions);
    follow_menu_keys(cx, field, c, actions);
    wrapper
}

/// Where the menu goes in the field's dp, or `None` without any action. It goes above the
/// selection, or below it and its handles when there is no room above. It is centred on the
/// selection and stays inside the window and, where it fits, inside the field.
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
        // The part of the window where the menu can show, in window dp. The field's scroller cuts
        // it.
        let (area_top, area_bottom, area_left, area_right) = match g.scroller {
            Some([sx, sy, sw, sh]) => (
                sy.max(0.0),
                sy + sh,
                sx.max(0.0),
                (sx + sw).min(g.window_width),
            ),
            None => (0.0, f32::INFINITY, 0.0, g.window_width),
        };
        // Whether it fits is decided in window dp. A field in a scaled subtree is drawn `zoom`
        // times as large, with its menu, the gap and the handles.
        let z = g.zoom;
        // Above if it fits, else below, else at the top.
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
        // The field's left edge in the window.
        let field_left = g.window_origin.0 - z * c.place.to_field(0.0, 0.0).0;
        let mut left = left + w / 2.0 - size.w / 2.0;
        if size.w <= field.w {
            left = left.clamp(0.0, field.w - size.w);
        }
        // The left side wins when both cannot be kept.
        let (min_left, max_left) = (
            (area_left - field_left) / z,
            (area_right - field_left) / z - size.w,
        );
        Some((left.min(max_left).max(min_left), top))
    })
}

/// The place of a menu of `size` that a right click at `at` opened, all in the field's dp. The menu
/// hangs from the pointer, or stands on it when it does not fit below, and stays inside the window
/// and the field's scroller. `text_origin` is the text's origin in the field.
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
    // The left and the top edge win when both cannot be kept.
    let x = x.min(right - w).max(left);
    let y = y.min(bottom - h).max(top);
    ((x - field.0) / z, (y - field.1) / z)
}

/// The index of the highlighted item, in a menu of `count` items.
fn highlighted(c: Controls, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    c.touch.highlight.get().map(|at| at.min(last))
}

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

/// The keys of the menu. The focus stays in the field, so each item that gets the highlight is
/// announced. Escape closes any menu. The other keys work only in a menu that a key opened. Tab
/// closes the menu and moves on, and typing closes it as any edit does.
fn follow_menu_keys(
    cx: &mut BuildCx,
    field: ElementId,
    c: Controls,
    actions: Memo<Vec<MenuAction>>,
) {
    let shown = memo(move || actions.with(|a| !a.is_empty()));
    // Tracked.
    let chosen = move || actions.with(|a| a.get(highlighted(c, a.len())?).copied());
    let mut said = None;
    effect(move || {
        // "Copy, 2 of 4", as native menus read it.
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
                // The key that opened the menu may still be held.
                if let Some(action) = untrack(chosen).filter(|_| !e.repeat) {
                    choose(c, action);
                }
                return true;
            }
            // `on_menu_key` passes no other key.
            _ => return false,
        };
        Touch::put(c.touch.highlight, Some(to));
        true
    });
}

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
