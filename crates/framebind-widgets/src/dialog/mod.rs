//! The modal dialog: a card over a scrim that holds the user until it is closed.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    Align, Axis, BackEvent, BuildCx, Dimension, Direction, Edges, ElementId, Justify, LayoutStyle,
    Offsets, Position, Role, Semantics, Signal, SpringConfig, Ticker, Transform, Urgency, View,
    Visual, WindowSize, announce, memo, on_cleanup, ticker, untrack, warn,
};

use crate::TextValue;
use crate::button::{ButtonVariant, OnContainer, button};
use crate::containers::{hidden, row};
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

/// The widest a dialog's card gets, in dp (Material's dialog width).
const MAX_WIDTH: f32 = 560.0;
/// The card's padding on every side, in dp. The island's gap rule reads it as how far inside the
/// card's box the content is laid out.
const CARD_PADDING_DP: f32 = SPACE.xl;
/// The most actions a dialog shows.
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

/// How a [`Dialog`] moves when it opens and closes; chosen per dialog with [`Dialog::motion`].
///
/// A dialog built without a choice has [`DialogMotion::Platform`]. The choice is read when the
/// dialog is built. [`Dialog::animated`] set to false, and `Env::reduce_motion`, turn off either
/// motion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DialogMotion {
    /// The platform's own dialog motion, and the default: Android's Material motion on every
    /// host there is today (a fade and a slide of 20 dp on the enter, a fade and a slide of 10 dp
    /// on the exit, no scale).
    #[default]
    Platform,
    /// An Apple-style option, not Android's: the card grows out of a pill at the top centre of
    /// the safe area on a slightly bouncy spring, and its content fades in once the shape covers
    /// it. On close the content fades out and the card shrinks back into the pill.
    ///
    /// On its default spring (stiffness 60, damping ratio 0.7, the maintainer's tuning on the
    /// phone; [`Dialog::island_spring`] sets another) it takes about 1 s to settle at 120 Hz and
    /// 1.5 s at 60 Hz, against 220 ms for the platform motion's enter, so it draws more frames.
    /// A frame that moves only the shape, and a frame in which the content also fades, make no
    /// heap operation, as the platform motion's frame. Some frames make some: the first frame
    /// of the enter 15 and the frame on which the actions are enabled 2; the first frame of the
    /// exit 14, the frame on which the actions are disabled again 2 and the last frame of the
    /// exit 12. The dialog asks for no frame at rest. The shape is drawn by a canvas behind the card; the
    /// card's content is never moved or scaled, so it is drawn at its rest size from the first
    /// frame it shows. Its limits:
    ///
    /// - The action buttons take no tap, key or accessibility click until the content shows
    ///   (about 0.4 s after the open starts on the default spring). A control in the dialog's
    ///   own body is guarded from touches only: the keyboard and accessibility services can
    ///   reach it in that time.
    /// - A body that draws into the card's padding can show outside the shape for a few frames.
    /// - The shape starts at a fixed place, below the safe area's top; it does not follow a
    ///   camera cutout or the control that opened the dialog.
    /// - In a window of 0 by 0 it has no place to draw the shape: a few frames after an open
    ///   or a close it ends that motion at once, open and at rest or closed.
    Island,
}

/// A modal dialog, shown while `open` holds true: a `Surface` card at most 560 dp wide,
/// centred inside the safe area, with `title` (Headline type), `body` below it and its
/// [actions](Dialog::button) at the end, over a `Scrim` that covers the window.
///
/// It takes no room where it is built, and when it shows its scrim covers the whole window, the
/// strips under the system bars and a bar beside the page included, and its card is centred in the
/// window, also from inside a padded page: an app does nothing for it. Build it outside any scroll
/// view all the same: one built in the content of a scroll view goes, scrim and card, when the box
/// around it is scrolled wholly out of view, as a wheel over the scrim can do. The page can then be
/// read and touched again, while `open` stays true: Back is still the dialog's, and a tab bar or a
/// sidebar still waits for it. Accessibility services may leave its card out where it lies outside the
/// view. A dialog built while a scroll view builds its content raises a
/// `DialogInScrollView` warning; one built later inside a scroll view, by `bind_children` under
/// it, raises none.
///
/// Do not show a [snackbar](crate::Snackbar) while it is open: one shown then paints above
/// the scrim and takes touches, but is behind the modal dialog for accessibility services and
/// the keyboard. Show it after the dialog closes (an action may do so: the dialog closes
/// first).
///
/// `body` is built once, with the dialog; it stays built while the dialog is closed, so what
/// it holds survives a close and a reopen.
///
/// While it is open:
/// - It holds the user: touches outside the card reach the scrim, never what is behind it,
///   and the keyboard's focus moves into it (to the card) and cannot leave it.
/// - Accessibility services read only the dialog (a dialog named by its title, which is
///   announced, politely, each time it opens) and can reach nothing behind it
///   ([`Semantics::modal`]).
/// - Back closes it, and so does a tap on the scrim, unless it is not
///   [dismissible](Dialog::dismissible); the Back is the dialog's either way, so it never
///   reaches the screen behind.
///
/// With the default [`DialogMotion::Platform`] it fades and slides in and out as Android's
/// Material dialog does (`Animation.Material.Dialog`: `popup_enter_material.xml` and
/// `popup_exit_material.xml`). When it opens, the scrim and the card fade from 0 to 1 and the
/// card rises from 20 dp below its place to its place, over 220 ms along
/// cubic-bezier(0.2, 0, 0, 1). When it closes they fade from 1 to 0 and the card goes 10 dp up
/// from its place, over 150 ms along cubic-bezier(0.3, 0, 1, 1). In each direction the opacity
/// and the slide share one progress value. Nothing scales, and the
/// scrim never moves. The card is in its place exactly, and opaque, once the enter ends, so a
/// settled dialog is the dialog with no motion. The card is hit, and read by accessibility
/// services, where it is drawn. The values are those of the two XML files; a SurfaceFlinger
/// trace of the platform's dialog on one phone (HyperOS 3, Android 16) matches them:
/// `benchmarks/results/android/2026-12-03-poco-dialog-motion.md`. [`Dialog::motion`] with
/// [`DialogMotion::Island`] gives the dialog another motion, in which the card grows out of a
/// pill. What follows holds for both motions, except where a sentence names one.
///
/// A closing dialog stays drawn until the motion ends, but the focus, accessibility services and
/// Back leave when the close starts, the scrim passes touches to the page, and a touch on the
/// card does nothing (the platform motion's card rises; the island's shape shrinks to the pill).
/// Opening again during the exit (or closing during the enter) turns the motion round from where
/// it is, so nothing jumps: the platform motion from the opacity and the offset it has, the
/// island from the shape's place and speed and the content's opacity. While
/// [`Env::reduce_motion`](framebind_core::Env::reduce_motion) is true, or [`Dialog::animated`] is
/// false, it opens and closes in one frame, at its rest look. A dialog that is leaving never dims
/// or takes touches over a dialog that is open: when another dialog opens, or is open when this
/// one closes, its exit ends at once.
///
/// Closing sets `open` to false: the dialog never holds that state itself, and follows
/// `open` whoever sets it. When it closes, the focus goes back to the element that had it
/// before it opened (unless something else took the focus meanwhile), or to nothing when that
/// element is gone or out of the tree (the app clears a focus on a detached element).
///
/// A dialog opened from another dialog's action depends on the order the two were built in.
/// Built after the first one, the first one's close runs first and gives the focus back to its
/// opener; the second one records that opener and gives it back when it closes. Built before
/// the first one, the second one opens first and records the action's button, which then
/// closes with its dialog: when the second one closes, the focus ends on nothing. Build a
/// chained dialog after the one that opens it, or open it after the first has closed.
///
/// When its screen goes, it goes with it, with its scrim and its Back.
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
    /// Adds a text button at the end of the card, named by what `label` reads: a tap sets
    /// `open` to false, then runs `f`. So `f` sees `open` false, and an `f` that sets it back to
    /// true keeps the dialog open (it is not closed and opened again: no second announcement,
    /// and the focus stays where it is). Up to three, in the order given; a fourth and later
    /// ones are left out, with a `DialogButtonsCut` warning for the host's log.
    pub fn button(mut self, label: impl Into<TextValue>, f: impl FnMut() + 'static) -> Self {
        self.actions.push((label.into().into_reader(), Box::new(f)));
        self
    }

    /// Whether Back and a tap on the scrim close the dialog; true by default. When false only
    /// an action (or whoever owns `open`) closes it, and Back does nothing while it is open.
    pub fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    /// Whether the dialog moves in and out, with either [`DialogMotion`]; true by default. When
    /// false it opens and closes in one frame, at its rest look, as it does while
    /// `Env::reduce_motion` is true, whatever that value is: for a frame that is measured or
    /// compared as a settled image.
    pub fn animated(mut self, animated: bool) -> Self {
        self.animated = animated;
        self
    }

    /// This dialog's motion: [`DialogMotion::Platform`] without this call. There is no setting
    /// for every dialog of an app; each dialog that wants [`DialogMotion::Island`] says so.
    pub fn motion(mut self, motion: DialogMotion) -> Self {
        self.motion = motion;
        self
    }

    /// The spring that moves the shape of [`DialogMotion::Island`], in progress from the pill (0)
    /// to the card (1); stiffness 60 and damping ratio 0.7 without this call. It takes effect only
    /// with that motion, and is read when the dialog is built. A softer spring is slower and a
    /// stiffer one quicker; a ratio below 1 overshoots the card and above it does not. The
    /// content's fades (200 ms in, 150 ms out) and the shape's fade-in (over the first 35% of the
    /// travel) are the same for every spring. A value that [`SpringConfig`] cannot use moves as
    /// the spring it makes of it: a stiffness that is not finite or not above 0 is
    /// [`SpringConfig::SNAPPY`]'s, a ratio that is not finite or negative is 1, and both are
    /// clamped.
    ///
    /// The content shows once the shape covers it and stays. A spring with a low damping ratio
    /// swings the shape back under the card after that, so the shape is drawn at no less than
    /// its progress when the content began to show, for as long as the content shows: the content
    /// never leaves the shape, and the shape holds there while the spring swings. The default
    /// spring never goes under that progress, so the floor changes nothing for it.
    ///
    /// A slow spring keeps the dialog asking for a frame on every display refresh while it moves.
    /// On the example card (a 440 dp travel, 120 Hz) a damping ratio of 10 takes 20.5 s to settle
    /// at stiffness 60 and 31.8 s at stiffness 25, the slowest spring [`SpringConfig`] allows
    /// (34.4 s over a 840 dp travel), and a ratio of 0.05 takes 13.6 s at stiffness 60 and 19.2 s
    /// at stiffness 25; a longer travel takes longer.
    pub fn island_spring(mut self, spring: SpringConfig) -> Self {
        self.island_spring = spring;
        self
    }
}

/// The state of the dialog's running motion: the platform's, or the island's.
#[derive(Clone)]
enum MotionState {
    Platform(Rc<Motion>),
    Island(Rc<Island>),
}

impl MotionState {
    /// True from the moment a close starts until the dialog is open again or gone.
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

    /// The island, for the parts that follow it; `None` with the platform motion.
    fn island(&self) -> Option<&Rc<Island>> {
        match self {
            MotionState::Platform(_) => None,
            MotionState::Island(i) => Some(i),
        }
    }
}

/// An absolute box as large as the window, for an element that covers it
/// ([`BuildCx::set_covers_window`]).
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

/// An absolute box `inset` dp inside its parent's box on every side (negative: outside).
fn inset(by: f32) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(by),
            end: Some(by),
            bottom: Some(by),
            start: Some(by),
        },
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

        // The dialog's own box covers its parent and takes no input; while it is closed it
        // holds nothing.
        let layer = cx.element();
        cx.bind_layout(layer, || inset(0.0));
        cx.set_pass_through(layer, true);

        // What shows while it is open, above everything else and over the whole window.
        let overlay = cx.element();
        cx.bind_layout(overlay, move || window_box(window.get()));
        cx.set_pass_through(overlay, true);
        cx.set_covers_window(overlay, true);
        if let MotionState::Platform(platform) = &motion {
            // The one opacity the scrim and the card fade with.
            let shown = Rc::clone(platform);
            cx.bind_visual(overlay, move || Visual::default().opacity(shown.opacity()));
        }
        // A closing dialog is still drawn but is no longer there for accessibility services.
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
                // The canvas draws the scrim and the shape behind the card while it moves.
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

/// The scrim's own look.
fn scrim_look(theme: &Theme) -> Visual {
    Visual::default().background(theme.colors.scrim)
}

/// The scrim: it covers the window around the card, and every touch on it is the dialog's.
/// With the island (`settled` given) it draws its own look only at rest.
fn build_scrim(
    cx: &mut BuildCx,
    open: Signal<bool>,
    dismissible: bool,
    leaving: Signal<bool>,
    settled: Option<Signal<bool>>,
) -> ElementId {
    let source = theme_source(cx);
    let scrim = cx.element();
    cx.bind_layout(scrim, || inset(0.0));
    // A closing dialog takes no touch: it reaches the page.
    cx.bind_pass_through(scrim, move || leaving.get());
    match settled {
        None => cx.bind_visual(scrim, move || scrim_look(&source.get())),
        // While the island moves its canvas draws the scrim.
        Some(settled) => cx.bind_visual(scrim, move || {
            if settled.get() {
                scrim_look(&source.get())
            } else {
                Visual::default()
            }
        }),
    }
    // Every touch on the scrim is the dialog's: none reaches what is behind it.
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

/// The box that centres the card inside the safe area.
fn build_center(cx: &mut BuildCx, safe_area: Signal<Edges>) -> ElementId {
    // Centres the card inside the safe area; touches around the card reach the scrim.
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
            ..inset(0.0)
        }
    });
    cx.set_pass_through(center, true);
    center
}

/// The box round the card that moves it. It has the card's size and place, and with the platform
/// motion the offset (see `Motion::offset_dp`) moves what is inside it. A box's own look does not
/// move with its transform, so the card sits in this one rather than carrying the offset itself.
/// With the island nothing moves it: the canvas draws the shape.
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

/// The card's own look: the look's sheet material at its overlay level.
fn card_look(source: ThemeSource) -> Visual {
    let theme = source.get();
    let sheet = source.surface(&theme, MaterialRole::Sheet);
    theme.levels.overlay.visual(&theme.colors, sheet)
}

/// The card: the title, the body and the actions' row, in the look's sheet material, named by
/// the title.
/// Over its parts lies a shield that takes the touches meant for them while the dialog closes,
/// and with the island also until its content shows.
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
        // While the island moves the canvas draws the card's surface and shadow, and the card
        // only fades its content.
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
    // A drag on the card scrolls nothing behind it.
    cx.on_pan(card, Axis::Both, |_| {});
    let named = Rc::clone(title);
    cx.bind_semantics(card, move || Semantics {
        role: Role::Dialog,
        label: Some(named()),
        modal: true,
        // The card shows the focus by being there; a ring round it would say nothing.
        focus_ring: false,
        ..Semantics::default()
    });
    card
}

/// The shield over the card's parts: it takes their touches while the dialog closes, and with the
/// island also until the actions are enabled (until the content shows).
fn build_shield(cx: &mut BuildCx, motion: &MotionState) -> ElementId {
    let shield = cx.element();
    cx.bind_layout(shield, || inset(0.0));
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

/// The row of text buttons for `actions` (the first [`MAX_ACTIONS`]), or none without any. With
/// `enabled` each button follows it: the island disables them until its content shows.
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
                        // `open` false first: `f` sees it closed, and an `f` that opens it
                        // again keeps it open (the change reaches the dialog only after
                        // the whole handler, as one).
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

/// What [`bind_opening`] needs.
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

/// Opening and closing: the overlay is put in the layer when the dialog opens and stays while it
/// moves out; a Back handler made for each opening goes with it. Focus and accessibility follow
/// `open`, so they leave when a close starts, not when its motion ends.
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
    // What the overlay checks read; not shown once the dialog goes, even while open.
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
                    // A dialog still on its way out is below this one for the user: it ends now.
                    overlay_warnings::end_dialog_exits();
                } else {
                    counted.shown.set(false);
                    give_focus_back(cx, focus, &mut before, &in_card);
                    // Over a dialog that is open it would dim and block it: it goes at once.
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

/// The Back handler of one opening: it closes the dialog, or only takes the Back when the
/// dialog is not dismissible.
pub(crate) fn build_back(cx: &mut BuildCx, open: Signal<bool>, dismissible: bool) -> ElementId {
    let back = cx.element();
    cx.bind_layout(back, || inset(0.0));
    cx.set_pass_through(back, true);
    cx.on_back(back, open, move |e| {
        if dismissible && e == BackEvent::Invoked {
            open.set(false);
        }
        true
    });
    back
}

/// What took the focus has closed (a dialog's card, a sidebar's pane over the page): gives the focus
/// back to `before`, and takes it out.
pub(crate) fn give_focus_back(
    cx: &BuildCx,
    focus: Signal<Option<ElementId>>,
    before: &mut Option<ElementId>,
    in_card: &impl Fn(ElementId) -> bool,
) {
    // Back to where the focus was, unless it moved out of what closed, and
    // only to an element that is still there (else to nothing).
    let at = focus.get_untracked();
    let ours = at.is_none_or(|f| in_card(f) || !cx.within(f)(f));
    let back = before.take().filter(|b| cx.within(*b)(*b));
    if ours {
        focus.set(back);
    }
}
