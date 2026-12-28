//! The modal dialog: a card over a scrim.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    Align, Axis, BackEvent, BuildCx, Dimension, Direction, Edges, ElementId, Justify, LayoutStyle,
    Offsets, Position, Role, Semantics, Signal, SpringConfig, Ticker, Transform, Urgency, View,
    Visual, WindowSize, announce, memo, on_cleanup, ticker, untrack, warn,
};

use crate::TextValue;
use crate::button::{ButtonVariant, OnContainer, button};
use crate::containers::{fill_parent, hidden, row};
use crate::look::{ThemeSource, theme_source};
use crate::material::MaterialRole;
use crate::overlay_warnings;
use crate::text::text;
use crate::theme::{SPACE, Theme, TypeRole};
use island::ISLAND_SPRING;
use island_view::{Island, build_canvas};
use motion::Motion;

mod island;
mod island_view;
mod motion;

/// Material's dialog width, in dp.
const MAX_WIDTH: f32 = 560.0;
/// The island also needs it, to tell when its shape covers the content.
const CARD_PADDING_DP: f32 = SPACE.xl;
const MAX_ACTIONS: usize = 3;

type Action = (Rc<dyn Fn() -> String>, Box<dyn FnMut()>);

/// A dialog: see [`dialog`].
#[must_use]
pub struct Dialog {
    open: Signal<bool>,
    title: Rc<dyn Fn() -> String>,
    body: Box<dyn View>,
    actions: Vec<Action>,
    dismissible: bool,
    animated: bool,
    motion: DialogMotion,
    island_spring: SpringConfig,
}

/// How a [`Dialog`] moves when it opens and closes. See [`Dialog::motion`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DialogMotion {
    /// A fade with a slide, as Android's Material dialogs have. Every platform uses it today.
    #[default]
    Platform,
    /// The card grows out of a pill at the top centre of the safe area on a slightly bouncy spring,
    /// and its content fades in once the shape covers it. A close reverses this.
    ///
    /// With the default spring it settles after about 1 s at 120 Hz, against 220 ms for
    /// [`DialogMotion::Platform`], and so draws more frames. [`Dialog::island_spring`] sets another
    /// spring.
    ///
    /// - The action buttons take no input until the content shows, about 0.4 s after the dialog
    ///   opens. Controls in the body take no touches in that time, but the keyboard and screen
    ///   readers can reach them.
    /// - A body that draws into the card's padding can show outside the shape for a few frames.
    /// - The pill has a fixed place. It does not follow a camera cutout or the control that opened
    ///   the dialog.
    Island,
}

/// A modal dialog, shown while `open` is true: a card with `title`, `body` and up to three
/// [buttons](Dialog::button), centred in the safe area over a scrim that covers the window.
///
/// It takes no room where it is built. `body` is built once and keeps its state while the dialog is
/// closed.
///
/// While it is open:
/// - The page behind gets no touches and no keyboard focus, and screen readers cannot reach it.
/// - Screen readers announce the title when it opens, and read it as the dialog's name.
/// - Back and a tap on the scrim close it, unless it is not [dismissible](Dialog::dismissible).
///   Back never reaches the page.
///
/// Closing sets `open` to false. The focus then goes back to the element that had it before, if
/// that is still there. The page can be used as soon as the close starts, while the dialog still
/// moves out. [`Dialog::motion`] chooses how it moves. With
/// [`Env::reduce_motion`](framebind_core::Env::reduce_motion) it opens and closes in one frame.
///
/// # Where to build it
///
/// Build it outside any scroll view: one in a scroll view's content disappears when the box around
/// it is scrolled out of view, although `open` stays true. A dialog that is built together with a
/// scroll view's content logs a `DialogInScrollView` warning.
///
/// Build a dialog that another dialog's button opens after that other dialog. The focus then goes
/// back to where it was before the first one opened, and otherwise to nothing.
///
/// Show a [snackbar](crate::Snackbar) after the dialog has closed. One shown while it is open is
/// drawn above the scrim, but the keyboard and screen readers cannot reach it.
///
/// ```
/// use framebind_core::{View, signal};
/// use framebind_widgets::{button, column, dialog, text};
///
/// fn app() -> impl View {
///     let asking = signal(false);
///     column((
///         button("Delete").on_tap(move || asking.set(true)),
///         dialog(asking, "Delete this note?", text("It cannot be undone."))
///             .button("Keep", move || asking.set(false))
///             .button("Delete", move || asking.set(false)),
///     ))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn dialog(
    open: Signal<bool>,
    title: impl Into<TextValue>,
    body: impl View + 'static,
) -> Dialog {
    Dialog {
        open,
        title: title.into().into_reader(),
        body: Box::new(body),
        actions: Vec::new(),
        dismissible: true,
        animated: true,
        motion: DialogMotion::default(),
        island_spring: ISLAND_SPRING,
    }
}

impl Dialog {
    /// Adds a text button at the end of the card. A tap sets `open` to false and then runs `f`, so
    /// an `f` that sets it back to true keeps the dialog open.
    ///
    /// A dialog shows three buttons at most, in the order given. It leaves out the rest and logs a
    /// `DialogButtonsCut` warning.
    pub fn button(mut self, label: impl Into<TextValue>, f: impl FnMut() + 'static) -> Self {
        self.actions.push((label.into().into_reader(), Box::new(f)));
        self
    }

    /// Whether Back and a tap on the scrim close the dialog. True by default. When false, Back does
    /// nothing while it is open.
    pub fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    /// Whether the dialog moves in and out. True by default. When false it opens and closes in one
    /// frame, as it does with `Env::reduce_motion`.
    pub fn animated(mut self, animated: bool) -> Self {
        self.animated = animated;
        self
    }

    /// How the dialog moves. [`DialogMotion::Platform`] by default.
    pub fn motion(mut self, motion: DialogMotion) -> Self {
        self.motion = motion;
        self
    }

    /// The spring of [`DialogMotion::Island`], from the pill to the card. Its default has a
    /// stiffness of 60 and a damping ratio of 0.7. The other motion ignores it.
    ///
    /// A damping ratio below 1 overshoots the card. The fades of the content take the same time
    /// with every spring. Values that [`SpringConfig`] cannot use are replaced as it describes.
    ///
    /// The dialog draws a frame on every display refresh until the spring settles, which takes 20 s
    /// or more for a very slow one.
    pub fn island_spring(mut self, spring: SpringConfig) -> Self {
        self.island_spring = spring;
        self
    }
}

#[derive(Clone)]
enum MotionState {
    Platform(Rc<Motion>),
    Island(Rc<Island>),
}

impl MotionState {
    /// True from the start of a close until the dialog is open again or gone.
    fn leaving(&self) -> Signal<bool> {
        match self {
            MotionState::Platform(m) => m.leaving,
            MotionState::Island(i) => i.leaving,
        }
    }

    /// Counts the exits that ended.
    fn gone(&self) -> Signal<u32> {
        match self {
            MotionState::Platform(m) => m.gone,
            MotionState::Island(i) => i.gone,
        }
    }

    fn is_on_screen(&self) -> bool {
        match self {
            MotionState::Platform(m) => m.is_on_screen(),
            MotionState::Island(i) => i.is_on_screen(),
        }
    }

    fn open(&self, reduce_motion: bool, ticker: Ticker) {
        match self {
            MotionState::Platform(m) => m.open(reduce_motion, ticker),
            MotionState::Island(i) => i.open(reduce_motion, ticker),
        }
    }

    fn close(&self, reduce_motion: bool, ticker: Ticker) {
        match self {
            MotionState::Platform(m) => m.close(reduce_motion, ticker),
            MotionState::Island(i) => i.close(reduce_motion, ticker),
        }
    }

    fn end_exit(&self, ticker: Ticker) {
        match self {
            MotionState::Platform(m) => m.end_exit(ticker),
            MotionState::Island(i) => i.end_exit(ticker),
        }
    }

    fn island(&self) -> Option<&Rc<Island>> {
        match self {
            MotionState::Platform(_) => None,
            MotionState::Island(i) => Some(i),
        }
    }
}

/// The layout of an element that covers the window ([`BuildCx::set_covers_window`]).
fn window_box(size: WindowSize) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(0.0),
            start: Some(0.0),
            ..Offsets::default()
        },
        width: Dimension::Dp(size.width),
        height: Dimension::Dp(size.height),
        ..LayoutStyle::default()
    }
}

impl View for Dialog {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Dialog {
            open,
            title,
            body,
            actions,
            dismissible,
            animated,
            motion: choice,
            island_spring,
        } = self;
        let env = cx.env();
        let (focus, safe_area, window) = (env.focus, env.safe_area, env.window_size);
        let motion = match choice {
            DialogMotion::Platform => MotionState::Platform(Motion::new()),
            DialogMotion::Island => MotionState::Island(Island::new(island_spring)),
        };

        // The dialog's own box, which holds nothing while the dialog is closed.
        let layer = cx.element();
        cx.bind_layout(layer, fill_parent);
        cx.set_pass_through(layer, true);

        let overlay = cx.element();
        cx.bind_layout(overlay, move || window_box(window.get()));
        cx.set_pass_through(overlay, true);
        cx.set_covers_window(overlay, true);
        if let MotionState::Platform(platform) = &motion {
            let shown = Rc::clone(platform);
            cx.bind_visual(overlay, move || Visual::default().opacity(shown.opacity()));
        }
        // A closing dialog is still drawn, but gone for screen readers.
        let leaving = motion.leaving();
        cx.bind_semantics(overlay, move || Semantics {
            hidden: leaving.get(),
            ..Semantics::default()
        });

        let settled = motion.island().map(|i| i.settled);
        let scrim = build_scrim(cx, open, dismissible, leaving, settled);
        let center = build_center(cx, safe_area);
        let card = build_card(cx, &title, body, actions, open, &motion);
        let mover = build_mover(cx, card, &motion);
        cx.set_children(center, &[mover]);
        let driver = match &motion {
            MotionState::Platform(platform) => {
                cx.set_children(overlay, &[scrim, center]);
                let stepper = Rc::clone(platform);
                ticker(move |dt_ms| stepper.step(dt_ms))
            }
            MotionState::Island(island) => {
                let (canvas, driver) = build_canvas(cx, island, mover);
                cx.set_children(overlay, &[scrim, canvas, center]);
                driver
            }
        };
        let opening = Opening {
            layer,
            overlay,
            card,
            open,
            dismissible,
            focus,
            title,
            motion,
            driver,
            reduce_motion: env.reduce_motion,
            animated,
        };
        bind_opening(cx, opening);
        layer
    }
}

fn scrim_look(theme: &Theme) -> Visual {
    Visual::default().background(theme.colors.scrim)
}

/// The scrim takes every touch around the card. With the island (`settled` given) it draws itself
/// only at rest.
fn build_scrim(
    cx: &mut BuildCx,
    open: Signal<bool>,
    dismissible: bool,
    leaving: Signal<bool>,
    settled: Option<Signal<bool>>,
) -> ElementId {
    let source = theme_source(cx);
    let scrim = cx.element();
    cx.bind_layout(scrim, fill_parent);
    // While the dialog closes, touches reach the page.
    cx.bind_pass_through(scrim, move || leaving.get());
    match settled {
        None => cx.bind_visual(scrim, move || scrim_look(&source.get())),
        // The island's canvas draws the scrim while it moves.
        Some(settled) => cx.bind_visual(scrim, move || {
            if settled.get() {
                scrim_look(&source.get())
            } else {
                Visual::default()
            }
        }),
    }
    cx.on_tap(scrim, move || {
        if dismissible {
            open.set(false);
        }
    });
    cx.on_long_press(scrim, || {});
    cx.on_pan(scrim, Axis::Both, |_| {});
    cx.bind_semantics(scrim, hidden);
    scrim
}

fn build_center(cx: &mut BuildCx, safe_area: Signal<Edges>) -> ElementId {
    let center = cx.element();
    cx.bind_layout(center, move || {
        let area = safe_area.get();
        LayoutStyle {
            padding: Edges {
                top: area.top + SPACE.l,
                end: area.end + SPACE.l,
                bottom: area.bottom + SPACE.l,
                start: area.start + SPACE.l,
            },
            align_items: Align::Center,
            justify: Justify::Center,
            ..fill_parent()
        }
    });
    cx.set_pass_through(center, true);
    center
}

/// A box around the card that carries the slide. An element's own visual does not move with its
/// transform, so the card cannot carry it itself.
fn build_mover(cx: &mut BuildCx, card: ElementId, motion: &MotionState) -> ElementId {
    let mover = cx.element();
    cx.bind_layout(mover, || LayoutStyle {
        direction: Direction::Column,
        width: Dimension::Percent(100.0),
        max_width: Dimension::Dp(MAX_WIDTH),
        ..LayoutStyle::default()
    });
    cx.set_pass_through(mover, true);
    cx.set_children(mover, &[card]);
    if let MotionState::Platform(platform) = motion {
        let platform = Rc::clone(platform);
        cx.bind_transform(mover, move || {
            Transform::translate(0.0, platform.offset_dp())
        });
    }
    mover
}

fn card_look(source: ThemeSource) -> Visual {
    let theme = source.get();
    let sheet = source.surface(&theme, MaterialRole::Sheet);
    theme.levels.overlay.visual(&theme.colors, sheet)
}

/// The title, the body and the actions, under a shield that takes their touches while they are not
/// usable.
fn build_card(
    cx: &mut BuildCx,
    title: &Rc<dyn Fn() -> String>,
    body: Box<dyn View>,
    actions: Vec<Action>,
    open: Signal<bool>,
    motion: &MotionState,
) -> ElementId {
    let source = theme_source(cx);
    let card = cx.element();
    let read = Rc::clone(title);
    let heading = text(move || read()).style(TypeRole::Headline).build(cx);
    // The dialog's name says it.
    cx.bind_semantics(heading, hidden);
    let content = body.build(cx);
    let mut kids = vec![heading, content];
    let enabled = motion.island().map(|i| i.actions_enabled);
    kids.extend(build_actions(cx, actions, open, enabled));
    kids.push(build_shield(cx, motion));
    cx.set_children(card, &kids);
    cx.bind_layout(card, || LayoutStyle {
        direction: Direction::Column,
        gap: SPACE.l,
        padding: Edges::all(CARD_PADDING_DP),
        width: Dimension::Percent(100.0),
        ..LayoutStyle::default()
    });
    match motion.island() {
        None => cx.bind_visual(card, move || card_look(source)),
        // While the island moves, its canvas draws the card's surface, and the card fades its
        // content only.
        Some(island) => {
            let island = Rc::clone(island);
            cx.bind_visual(card, move || {
                if island.settled.get() {
                    card_look(source)
                } else {
                    Visual::default().opacity(island.content_opacity())
                }
            });
        }
    }
    // A drag on the card must not scroll what is behind it.
    cx.on_pan(card, Axis::Both, |_| {});
    let named = Rc::clone(title);
    cx.bind_semantics(card, move || Semantics {
        role: Role::Dialog,
        label: Some(named()),
        modal: true,
        // A ring around the whole card would say nothing.
        focus_ring: false,
        ..Semantics::default()
    });
    card
}

/// Takes the touches on the card's parts while the dialog closes, and with the island also until
/// the content shows.
fn build_shield(cx: &mut BuildCx, motion: &MotionState) -> ElementId {
    let shield = cx.element();
    cx.bind_layout(shield, fill_parent);
    let leaving = motion.leaving();
    match motion.island() {
        None => cx.bind_pass_through(shield, move || !leaving.get()),
        Some(island) => {
            let enabled = island.actions_enabled;
            cx.bind_pass_through(shield, move || !leaving.get() && enabled.get());
        }
    }
    shield
}

/// The row of the first [`MAX_ACTIONS`] buttons, or `None` without any.
fn build_actions(
    cx: &mut BuildCx,
    mut actions: Vec<Action>,
    open: Signal<bool>,
    enabled: Option<Signal<bool>>,
) -> Option<ElementId> {
    if actions.len() > MAX_ACTIONS {
        warn("DialogButtonsCut", (actions.len() - MAX_ACTIONS) as u64);
        actions.truncate(MAX_ACTIONS);
    }
    if !actions.is_empty() {
        let buttons: Vec<_> = actions
            .into_iter()
            .map(|(label, mut f)| {
                let action = button(move || label())
                    .variant(ButtonVariant::Plain)
                    .on_container(OnContainer::SHEET)
                    .on_tap(move || {
                        // In this order, an `f` that opens the dialog again keeps it open: the
                        // dialog sees one change, after the whole handler.
                        open.set(false);
                        f();
                    });
                match enabled {
                    Some(enabled) => action.enabled(enabled),
                    None => action,
                }
            })
            .collect();
        return Some(
            row(buttons)
                .wrap()
                .justify(Justify::End)
                .gap(SPACE.s)
                .build(cx),
        );
    }
    None
}

struct Opening {
    layer: ElementId,
    overlay: ElementId,
    card: ElementId,
    open: Signal<bool>,
    dismissible: bool,
    focus: Signal<Option<ElementId>>,
    title: Rc<dyn Fn() -> String>,
    motion: MotionState,
    driver: Ticker,
    reduce_motion: Signal<bool>,
    animated: bool,
}

/// Puts the overlay into the layer on an open and takes it out when the exit has ended. The focus
/// and screen readers follow `open`, so they leave when a close starts.
fn bind_opening(cx: &mut BuildCx, o: Opening) {
    let Opening {
        layer,
        overlay,
        card,
        open,
        dismissible,
        focus,
        title,
        motion,
        driver,
        reduce_motion,
        animated,
    } = o;
    let shown = memo(move || open.get());
    let in_card = cx.within(card);
    let mut was_open = false;
    // Cleared when the dialog is dropped, even while it is open.
    let ending = motion.clone();
    let counted = Rc::new(overlay_warnings::DialogState {
        shown: Cell::new(false),
        end_exit: Box::new(move || ending.end_exit(driver)),
    });
    overlay_warnings::note_dialog_build(&counted);
    let on_drop = Rc::clone(&counted);
    on_cleanup(move || on_drop.shown.set(false));
    let mut before: Option<ElementId> = None;
    cx.bind_children(layer, move |cx| {
        let now = shown.get();
        // Runs again when an exit ends, to take the overlay out.
        motion.gone().get();
        untrack(|| {
            if now != std::mem::replace(&mut was_open, now) {
                let reduce = !animated || reduce_motion.get_untracked();
                if now {
                    overlay_warnings::note_dialog_opened();
                    counted.shown.set(true);
                    before = focus.get_untracked();
                    focus.set(Some(card));
                    announce(title(), Urgency::Polite);
                    motion.open(reduce, driver);
                    // A dialog still on its way out would lie below this one.
                    overlay_warnings::end_dialog_exits();
                } else {
                    counted.shown.set(false);
                    give_focus_back(cx, focus, &mut before, &in_card);
                    // Over another open dialog, an exit would dim and block it.
                    motion.close(reduce || overlay_warnings::a_dialog_shows(), driver);
                }
            }
            if now {
                vec![overlay, build_back(cx, open, dismissible)]
            } else if motion.is_on_screen() {
                vec![overlay]
            } else {
                Vec::new()
            }
        })
    });
}

/// Closes the dialog on Back, or only consumes it when the dialog is not dismissible.
pub(crate) fn build_back(cx: &mut BuildCx, open: Signal<bool>, dismissible: bool) -> ElementId {
    let back = cx.element();
    cx.bind_layout(back, fill_parent);
    cx.set_pass_through(back, true);
    cx.on_back(back, open, move |e| {
        if dismissible && e == BackEvent::Invoked {
            open.set(false);
        }
        true
    });
    back
}

/// Gives the focus back to `before` when what held it closes: a dialog's card or a sidebar's pane.
pub(crate) fn give_focus_back(
    cx: &BuildCx,
    focus: Signal<Option<ElementId>>,
    before: &mut Option<ElementId>,
    in_card: &impl Fn(ElementId) -> bool,
) {
    // Only if the focus did not move elsewhere, and only to an element that is still there.
    let at = focus.get_untracked();
    let ours = at.is_none_or(|f| in_card(f) || !cx.within(f)(f));
    let back = before.take().filter(|b| cx.within(*b)(*b));
    if ours {
        focus.set(back);
    }
}
