#![forbid(unsafe_code)]
//! The widget gallery: a screen stack that exercises the framework on a phone.
//!
//! In a `Compact` window, a desktop's, the gallery is a sidebar of Home and the twelve pages with the
//! selected page beside it (the sidebar form, `sidebar_form`): a row opens its page as the root of a
//! new navigator, the home screen's Pages rows select a sidebar row, and a button above the page hides
//! and shows the sidebar. In a window narrower than 640 dp the sidebar is hidden, the page stays as
//! it is, and the button shows the sidebar over it. In any other window the gallery is a bottom tab
//! bar (Home, Pages, Fields, Lab) over the page of the tab shown (the tab form, `tab_form`). The
//! rest of this page describes the tab form.
//!
//! In the tab form each tab is a navigator of its own with the tab's page as its root: a
//! page opened from a row is pushed on it and the bar stays; a tab switch drops the pushed pages;
//! Back pops a page, shows the Home tab from another tab's root, and is the platform's at the
//! home screen's root. The bar goes while the soft keyboard is up. A frame of the Lab page
//! fills the surface with no bar, and Back from it shows the Lab tab. The Pages tab's page lists
//! the pages as the home screen does.
//!
//! The List, Pages, Fields and Lab pages also have a tree for each [`Layout`]; the List, Fields
//! and Lab trees share one state, so a row deleted, text typed or a run made in one shows in the
//! other. Each Glass tree has inset groups: on the List page (`list_glass`) the rows under time
//! headers, with the bar and Back of the Soft tree; on the Pages page (`pages_glass`) the twelve
//! pages as on the Glass home screen; on the Fields page (`fields_glass`) "Account", "Note" and
//! "States", the fields in form rows (a label, then the field) in the Soft tree's order; on the
//! Lab page (`lab::glass`) "Look", "Frame", one group for each scene, "Calibration" and "Runs".
//! The Pages, Fields and Lab trees have the large title inside the scrolling page at a tab's
//! root.
//!
//! The home screen has a tree for each [`Layout`], both over one state, so a count, the theme
//! and the Reduce motion choice made in one show in the other. The Soft tree is a large title
//! over a scrolling page (so it works in landscape too): a Counter card, a Theme card (the theme
//! control and a Reduce motion switch that the whole app follows) and the Pages as a grouped
//! list. The Glass tree (`home_glass`) has the large title inside the scrolling page, so it
//! scrolls away, the line "Every widget, drawn by Framebind", and three inset groups: Counter,
//! Appearance (the theme control and the Reduce motion switch) and Pages, each row with a
//! coloured tile. In both, the Pages list has one row for each page, which opens:
//! - **List:** in the Soft tree a search field, four filter chips and 10 000 rows (`list`); in
//!   the Glass tree the rows in inset groups under time headers (`list_glass`); both over the
//!   model in `list_data`: a swipe to the right deletes a row and the snackbar's Undo puts it
//!   back, a long press selects it and Back clears the selection first;
//! - **Lists:** the standard bar and one grouped list of screens for the lists of
//!   `framebind-widgets`, a row for each screen built so far (`lists`): Mixed heights, a measured
//!   list of 10,000 notes with two buttons on a `ScrollHandle` (`lists::mixed`), Pull to refresh,
//!   a list whose pull at the top starts a refresh (`lists::refresh`), Grid, a lazy grid of
//!   10,000 square tiles in three columns (`lists::grid`), and Sections, 10,000 rows under hour
//!   headers that stick (`lists::sections`); under them a fixed grid of six tiles; `lists::data`
//!   holds the fixtures the screens share with the Compose twin;
//! - **Gestures:** a card to drag that springs back, a long-press target and a tap counter;
//! - **Motion:** the spring presets side by side, the tween easings, and the motion helpers: show
//!   and hide, a cross-fade and an animated size (`motion`);
//! - **Text:** mixed scripts, emoji with ZWJ sequences and flags, long wrapping paragraphs;
//! - **Fields:** name, email, password and note fields, with a line that echoes them, and a card
//!   of the states of a field: a code, a nickname that a button disables, a read-only field, a
//!   disabled one, one with an error and a search field (`fields`);
//! - **Plugins:** the demo plugin (`framebind-plugin-demo`): calls, an error, cancel and events;
//!   the Live Updates plugin (`framebind-plugin-live-update`): a live update started, stepped
//!   and ended from buttons, with what the phone allows; and the HTTPS plugin's card
//!   (`framebind-plugin-https`), which sends one `GET` to [`MEASURE_HOST`] (`plugins`); then a card
//!   for each platform basic, the notifications plugin's, the secure store plugin's, and the App
//!   settings card, which keeps the theme choice for the next start (`kept_theme`);
//! - **Drawing:** custom-drawn widgets on the canvas element: a line chart fed by a signal
//!   and a row of shapes, and the bundled icons at two sizes (`drawing`);
//! - **Widgets:** icons and icon buttons, a spinner and a progress bar, a dialog and
//!   snackbars, the button variants and the type scale, with controls to try each, and a value
//!   shared with one panel (`widgets`);
//! - **Lab:** the renderer's scene set, one frame at a time (each fills the surface; the
//!   system back gesture returns to the Lab tab), the frame report's numbers, a run of 20 frames
//!   for the lab's replay mode and a run of S6's spinner steps, 30 times over, for partial
//!   redraw (`lab`), and a Look control (a segmented control) that installs the look
//!   [`gallery_with_looks`] was given for "Glass", with the Glass [`Layout`], or `SOFT` for
//!   "Soft", with the Soft one. It is not compared against the native twins.
//!   [`LabStart`] starts the gallery on the Lab page's "S6 Small change: at rest" frame, its
//!   "S2 Card feed: top" frame, its "S3 Stacked sheets: sheet" frame, the same frame with the
//!   dialog in the island motion, its "S7 Transition: feed" frame, or the same frame with the
//!   navigator's dim drawn as a blended black layer; the last four have working buttons;
//! - **Desktop:** "Menus, tooltips, shortcuts": one card for each group of desktop widgets, the
//!   first holding widgets the gallery already has (a list with rows, chips, a slider and a
//!   field) to try with a mouse, a trackpad and the keys (`desktop`). One tree serves both
//!   layouts;
//! - **Images:** a hero, the 36 photos of the app's assets as rows of three thumbnails, two
//!   pictures bundled in the library, a picture with transparent edges over colour, avatars with
//!   photos, illustrations, three photos drawn on a canvas, a picture fetched over the network
//!   (only on [`images_lab`], given a host), and a card of hostile files made in code and
//!   refused (`images`). One tree serves both layouts; [`images_lab`] is the page as a screen of
//!   its own.
//!
//! A page opened from a row has a top bar with a Back button; the Home, Pages, Fields and Lab
//! tabs show their page with a large title. The line with the frame statistics the host sends is
//! on the Lab page only, under the frame report's rows. The host talks to the gallery through the
//! app's [`Env`]: the system's dark setting, the safe area, whether emoji draw in colour and the
//! statistics line are its signals, set with the `App` setters.

// Clippy flags every `thread_local!` on Android as "can be made `const`", even one already
// `const { .. }`: the macro expands to the OS-key implementation there and the lint misreads
// it. The host's clippy still runs the lint on the same code.
#![cfg_attr(
    target_os = "android",
    allow(
        clippy::missing_const_for_thread_local,
        reason = "false positive on Android; the host's clippy still checks it"
    )
)]

#[cfg(test)]
use std::cell::Cell;

use framebind_core::{
    Align, BuildCx, Direction, ElementId, Env, IconData, LayoutStyle, Signal, View, Visual, signal,
    untrack,
};
use framebind_plugin_notifications::Tap;
use framebind_widgets::{
    Children, ColorRole, DEFAULT_LOOK, Flex, Look, Navigator, SPACE, TextValue, TopBar, TypeRole,
    card, divider, icons, row, set_look, spacer, text, theme_source,
};

mod control_states;
mod desktop;
mod drawing;
mod fields;
mod fields_glass;
mod gestures;
mod home;
mod home_glass;
mod home_glass_control;
mod images;
mod kept_theme;
mod lab;
mod layout;
mod list;
mod list_data;
mod list_glass;
mod lists;
mod motion;
mod pages;
mod pages_glass;
mod plugins;
mod section;
mod sidebar_form;
mod tab_form;
mod text;
mod widgets;

use kept_theme::KeptTheme;
pub use layout::Layout;
use tab_form::Navigation;

// The renderer's scene set, which the tests and the lab page both build from.
mod scene_set;

#[cfg(test)]
mod build_counts;
#[cfg(test)]
mod tests;

/// What the Lab page's statistics line shows before the host sends the first one.
const NO_STATS: &str = "ui -- ms · render -- ms · gpu -- ms";

/// The theme the page shows: the system's, or one chosen on the page. It is
/// [`Env::dark_override`] by another name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    /// Follow the system's dark setting.
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    /// Whether the page is dark when the system is `system_dark`.
    pub fn is_dark(self, system_dark: bool) -> bool {
        self.dark_override().unwrap_or(system_dark)
    }

    /// The mode an [`Env::dark_override`] value stands for.
    pub fn from_override(dark: Option<bool>) -> ThemeMode {
        match dark {
            None => ThemeMode::System,
            Some(false) => ThemeMode::Light,
            Some(true) => ThemeMode::Dark,
        }
    }

    /// The [`Env::dark_override`] value for this mode.
    pub fn dark_override(self) -> Option<bool> {
        match self {
            ThemeMode::System => None,
            ThemeMode::Light => Some(false),
            ThemeMode::Dark => Some(true),
        }
    }
}

/// The gallery's own state, made when it is built, and the app's env. `Copy`; UI thread only.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gallery {
    env: Env,
    count: Signal<u32>,
    last_sample: Signal<&'static str>,
    /// Where the theme choice is kept for the next start.
    kept_theme: KeptTheme,
    /// The last tap on a notification that this run heard.
    last_tap: Signal<Option<Tap>>,
    /// The home screen's scroll offset, in dp.
    home_offset: Signal<f32>,
    /// What the lab page keeps while a scene fills the surface and the shell is gone.
    lab: lab::LabState,
    /// The row or the tab shown, the layout and the form: shared by every navigator.
    navigation: Navigation,
    /// The navigator shown, the tab's or the sidebar row's: a page opened over it is pushed on it.
    nav: Navigator,
}

#[cfg(test)]
thread_local! {
    /// The gallery built last on this thread, for the tests to drive. Each test builds one
    /// gallery on its own thread (the test harness runs every test on a thread of its own); a
    /// test that built two would see only the second.
    static PROBE: Cell<Option<Gallery>> = const { Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn probe() -> Option<Gallery> {
    PROBE.with(Cell::get)
}

/// The gallery. What the host tells it comes through the app's [`Env`]; nothing else is
/// needed to drive it.
pub fn gallery() -> impl View {
    gallery_with_looks(DEFAULT_LOOK, DEFAULT_LOOK, Layout::Soft)
}

/// The gallery with `start` as its look, `glass` as the look the Lab page's Look switch installs
/// for "Glass", and `layout` as the layout its pages start in (a [`Look`] cannot be compared, so
/// the caller says which layout goes with `start`). The switch's "Soft" button installs
/// [`SOFT`](framebind_widgets::SOFT) and the Soft layout, its "Glass" button `glass` and the Glass
/// layout. Building the gallery installs `start` for the app ([`set_look`]); a tap on the switch
/// installs another look, and every widget repaints with it and rebuilds nothing; the layout
/// builds each page again once. [`gallery`] is
/// `gallery_with_looks(DEFAULT_LOOK, DEFAULT_LOOK, Layout::Soft)`: it has the default look, and
/// both buttons install that.
pub fn gallery_with_looks(start: Look, glass: Look, layout: Layout) -> impl View {
    gallery_starting(StartOn::Home, start, glass, layout)
}

/// [`gallery_with_looks`] with what `overlay` makes put last in the gallery's root, over its
/// pages: the desktop gallery's window bar (`framebind_widgets::window_bar`), which the desktop
/// app chooses, so the gallery asks no system which one it runs on. It is a child of the root,
/// not of a root of its own, so the gallery's background stays the frame's clear colour.
pub fn gallery_with_overlay(
    start: Look,
    glass: Look,
    layout: Layout,
    overlay: fn() -> Box<dyn View>,
) -> impl View {
    gallery_starting_with(StartOn::Home, start, glass, layout, Some(overlay))
}

/// A screen the lab app starts on in place of the plain gallery: the lab root's choice for the
/// key `open` of the lab property `debug.framebind.renderer`. Each app crate maps the host's
/// `LabScreen` to it in one `match`, since the gallery does not depend on the host; a screen the
/// app does not map gets its plain gallery. [`LabStart::root`] builds the start with the default
/// look, and [`LabStart::root_with_looks`] with the looks [`gallery_with_looks`] takes.
///
/// The first seven start the gallery on a frame of the Lab page, shown on the whole surface as that
/// page shows it; Back from the frame opens the Lab page, as from any frame the page shows. The
/// last three start it on one of its pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabStart {
    /// `open=s6`: the frame "S6 Small change: at rest" (not its "Run S6 × 30" sequence): the
    /// scene runs its 20 frames, then rests with only S6's spinner stepping at its own deadlines.
    SmallChangeAtRest,
    /// `open=s2`: the frame "S2 Card feed: top": the scene runs its 20 frames, then rests with no
    /// timer, and a drag or a fling scrolls the feed like any scroll view.
    CardFeed,
    /// `open=s3`: the frame "S3 Stacked sheets: sheet": the card feed with the opaque sheet over
    /// its lower 60%, and the dialog closed. Unlike the Lab page's own frame it is interactive:
    /// the sheet's "Done" button opens the dialog and the dialog's "Close" button closes it, for a
    /// benchmark workload. Back closes an open dialog, then opens the Lab page.
    StackedSheets,
    /// `open=s9`: the frame "S3 Stacked sheets: sheet" with the dialog in the island motion: the
    /// sheet's "Done" button opens the dialog, which grows out of a pill, and its "Close" button
    /// closes it, for a benchmark workload. Back closes an open dialog, then opens the Lab page.
    IslandDialog,
    /// `open=s7`: the frame "S7 Transition: feed": a navigator whose root is the card feed at its
    /// top. Unlike the Lab page's own frame it is interactive: each card's "Open" button pushes
    /// the text page with the navigator's own transition, and the system back pops it; another
    /// back opens the Lab page.
    Transition,
    /// `open=s7,dim=blend`: [`LabStart::Transition`] with the navigator's dim drawn as a
    /// translucent black layer over the page below, not as a darkened page: the way it drew the
    /// dim before it darkened the page, for a lab run that compares the two in one build.
    TransitionBlendedDim,
    /// `open=glass_weight`: the frame "Calibration: glass: full surface", drawn for 600 frames and not 20,
    /// then at rest: with the lab's `replay` and `glass` keys, the figures the glass weight of the cost
    /// model is worked out from (`scripts/glass-weight.sh`).
    GlassWeight,
    /// `open=https`: [`https_lab`] with the start look, sending to [`MEASURE_HOST`], the measure
    /// server the lab build trusts.
    Https,
    /// `open=images`: [`images_lab`] with the start look and [`MEASURE_HOST`] as its picture
    /// host, for `compare.sh`'s `page:images`.
    Images,
    /// `open=list` and `open=list_flings`: the gallery on its List page, where a tap on its row
    /// shows it (pushed over the Pages tab, or its row of the sidebar).
    List,
    /// `open=text`: the gallery on its Text page, as [`LabStart::List`] is on the List page.
    Text,
    /// `open=fields`: the gallery on its Fields page (the Fields tab, or its row of the
    /// sidebar), with no field focused.
    Fields,
}

/// Where a gallery starts.
#[derive(Clone, Copy, Debug)]
enum StartOn {
    Home,
    /// A page, in the shell.
    Page(Page),
    /// A frame of the Lab page on the whole surface.
    Frame(lab::Choice),
}

impl LabStart {
    /// The start with the default look, as [`gallery`] has it.
    pub fn root(self) -> Box<dyn View> {
        self.root_with_looks(DEFAULT_LOOK, DEFAULT_LOOK, Layout::Soft)
    }

    /// The start with `start` as its look and `glass` behind the Lab page's "Glass" button, as
    /// [`gallery_with_looks`] takes them. The HTTPS and Images screens have no Lab page: they take
    /// `start` alone.
    pub fn root_with_looks(self, start: Look, glass: Look, layout: Layout) -> Box<dyn View> {
        let start_on = match self {
            LabStart::SmallChangeAtRest => StartOn::Frame(lab::Choice::s6_at_rest()),
            LabStart::CardFeed => StartOn::Frame(lab::Choice::s2_top()),
            LabStart::StackedSheets => StartOn::Frame(lab::Choice::s3_sheet()),
            LabStart::IslandDialog => StartOn::Frame(lab::Choice::s9_sheet()),
            LabStart::Transition => StartOn::Frame(lab::Choice::s7_feed()),
            LabStart::TransitionBlendedDim => StartOn::Frame(lab::Choice::s7_feed_blended_dim()),
            LabStart::GlassWeight => StartOn::Frame(lab::Choice::glass_weight()),
            LabStart::List => StartOn::Page(Page::List),
            LabStart::Text => StartOn::Page(Page::Text),
            LabStart::Fields => StartOn::Page(Page::Fields),
            LabStart::Https => return Box::new(https_lab(MEASURE_HOST, start)),
            LabStart::Images => return Box::new(images_lab(start, Some(MEASURE_HOST))),
        };
        Box::new(gallery_starting(start_on, start, glass, layout))
    }
}

/// The measure server of the HTTPS plugin's comparison, `host:port`: a TLS server on the Mac
/// that the phone reaches through `adb reverse tcp:8443 tcp:8443`. It is the gallery app's own
/// lab value, not a framework one: only a gallery build made with the measure server's
/// certificate allows this host in the plugin's platform half (`android/gallery/build.gradle.kts`
/// and the Compose twin's build file name the same value, and the twin's unit tests check
/// that), so in any other build the request is refused.
pub const MEASURE_HOST: &str = "localhost:8443";

/// The HTTPS lab screen, with `look` installed: the HTTPS card and the runs of the HTTPS
/// plugin's native comparison, both sending to the measure server at `host` (`host` or
/// `host:port`). It is a screen of its own, with no tab bar and no gallery under it, as the
/// Compose twin's HTTPS page is; system Back leaves the app. The lab app's lab root builds it
/// for `open=https` in the lab property `debug.framebind.renderer`, with the host of the measure
/// server that build trusts.
pub fn https_lab(host: &'static str, look: Look) -> impl View {
    plugins::https::lab::screen(host, look)
}

/// The Images page as a screen of its own, with `look` installed: its title over its list of
/// pictures, with no tab bar and no gallery under it; system Back leaves the app. The pictures
/// come from the app's assets through the host's asset reader and decoder, and the network card's
/// from `host` (`host` or `host:port`) through the HTTPS plugin; with no host the card sends
/// nothing. The lab app's lab root builds it for `open=images` in the lab property
/// `debug.framebind.renderer`, for `compare.sh`'s `page:images`, with the host of the measure
/// server its build trusts. The page opened from Home has no picture host.
pub fn images_lab(look: Look, host: Option<&'static str>) -> impl View {
    images::lab(look, host)
}

/// The gallery, starting on `start_on`, with the look
/// `start` installed, `glass` behind the Lab page's "Glass" button and `layout` as the layout.
/// Back from a frame shows the Lab tab, also in a gallery started on one.
fn gallery_starting(start_on: StartOn, start: Look, glass: Look, layout: Layout) -> impl View {
    gallery_starting_with(start_on, start, glass, layout, None)
}

/// [`gallery_starting`] with what `overlay` makes last in its root.
fn gallery_starting_with(
    start_on: StartOn,
    start: Look,
    glass: Look,
    layout: Layout,
    overlay: Option<fn() -> Box<dyn View>>,
) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        // Outside `bind_children`: a shell rebuilt after a Lab frame keeps the look the switch
        // installed.
        set_look(start);
        // The state is made here, in the gallery's scope; the navigator hands the home screen
        // its own handle, the one it returns.
        let (env, count, last_sample, home_offset) =
            (cx.env(), signal(0), signal("none yet"), signal(0.0));
        // Heard here, for as long as the app lives: a tap can start the app, before any page shows
        // it.
        let last_tap = signal(None);
        framebind_plugin_notifications::on_tap(move |tap| last_tap.set(Some(tap)));
        let kept_theme = match start_on {
            StartOn::Home => KeptTheme::open(),
            StartOn::Page(_) | StartOn::Frame(_) => KeptTheme::for_lab_start(),
        };
        if let Some(mode) = kept_theme.choice() {
            env.dark_override.set(mode.dark_override());
        }
        let navigation = Navigation::new(cx, layout);
        let frame = match start_on {
            StartOn::Home => None,
            StartOn::Page(page) => {
                navigation.start_on(page);
                None
            }
            StartOn::Frame(frame) => Some(frame),
        };
        let lab = lab::LabState::starting_at(frame, glass, navigation);
        let state = move |nav| Gallery {
            env,
            count,
            last_sample,
            kept_theme,
            last_tap,
            home_offset,
            lab,
            navigation,
            nav,
        };
        // The root holds the shell, or the frame of the lab page that fills the surface in
        // its place. Leaving that frame selects the Lab tab and builds the shell again.
        let root = cx.element();
        bind_fill(cx, root);
        cx.bind_children(root, move |cx| {
            let shown = lab.shown();
            // The build reads nothing that would rebuild the whole gallery.
            untrack(|| {
                let mut kids = match shown {
                    Some(frame) => vec![lab::surface(lab, frame).build(cx)],
                    None => vec![shell(cx, state, navigation)],
                };
                kids.extend(overlay.map(|make| make().build(cx)));
                kids
            })
        });
        root
    }
}

/// The shell around the pages: the sidebar (`sidebar_form`) in a `Compact` window, the tab bar
/// (`tab_form`) in any other. The host sets the density after the first build and before the first
/// frame, so the shell is built for it then; a resize builds nothing.
fn shell(
    cx: &mut BuildCx,
    state: impl Fn(Navigator) -> Gallery + Copy + 'static,
    navigation: Navigation,
) -> ElementId {
    let root = cx.element();
    bind_fill(cx, root);
    cx.bind_children(root, move |cx| {
        let has_sidebar = navigation.has_sidebar.get();
        untrack(|| {
            if has_sidebar {
                vec![sidebar_form::build(cx, state, navigation)]
            } else {
                tab_form::build(cx, state, navigation)
            }
        })
    });
    root
}

/// Makes `e` a column that fills its parent, in the theme background. The renderer clears the
/// surface to the app root's background, so the box that holds the shell or a scene has it too.
fn bind_fill(cx: &mut BuildCx, e: ElementId) {
    let themes = theme_source(cx);
    cx.bind_layout(e, || LayoutStyle {
        direction: Direction::Column,
        grow: 1.0,
        ..LayoutStyle::default()
    });
    cx.bind_visual(e, move || {
        Visual::default().background(themes.get().colors.background)
    });
}

/// The home screen, counted when the tests build it: a look switch must not build it again.
#[cfg(test)]
fn counted_home(home: impl View) -> impl View {
    build_counts::counted(build_counts::Tree::Home, home)
}

#[cfg(not(test))]
fn counted_home(home: impl View) -> impl View {
    home
}

/// The pages the home screen opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    List,
    Lists,
    Gestures,
    Motion,
    Text,
    Fields,
    Plugins,
    Drawing,
    Widgets,
    Lab,
    Desktop,
    Images,
}

impl Page {
    const ALL: [Page; 12] = [
        Page::List,
        Page::Lists,
        Page::Gestures,
        Page::Motion,
        Page::Text,
        Page::Fields,
        Page::Plugins,
        Page::Drawing,
        Page::Widgets,
        Page::Lab,
        Page::Desktop,
        Page::Images,
    ];

    fn title(self) -> &'static str {
        match self {
            Page::List => "List",
            Page::Lists => "Lists",
            Page::Gestures => "Gestures",
            Page::Motion => "Motion",
            Page::Text => "Text",
            Page::Fields => "Fields",
            Page::Plugins => "Plugins",
            Page::Drawing => "Drawing",
            Page::Widgets => "Widgets",
            Page::Lab => "Lab",
            Page::Desktop => "Desktop",
            Page::Images => "Images",
        }
    }

    /// The line under the title in the page's row.
    fn subtitle(self) -> &'static str {
        match self {
            Page::List => "10,000 rows",
            Page::Lists => "Mixed rows, grids, sections",
            Page::Gestures => "Tap, drag, fling",
            Page::Motion => "Springs and tweens",
            Page::Text => "Shaping and wrapping",
            Page::Fields => "Input and secrets",
            Page::Plugins => "Demo and live updates",
            Page::Drawing => "Canvas, charts and icons",
            Page::Widgets => "Controls and dialogs",
            Page::Lab => "The renderer's scene set",
            Page::Desktop => "Menus, tooltips, shortcuts",
            Page::Images => "Photos, avatars, illustrations",
        }
    }

    /// The page's place in [`Page::ALL`].
    fn index(self) -> usize {
        Page::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }

    /// The symbol in the page's row.
    fn icon(self) -> IconData {
        match self {
            Page::List => icons::LIST,
            Page::Lists => icons::LAYOUT_GRID,
            Page::Gestures => icons::HAND,
            Page::Motion => icons::AUDIO_WAVEFORM,
            Page::Text => icons::TYPE,
            Page::Fields => icons::TEXT_CURSOR_INPUT,
            Page::Plugins => icons::PLUG,
            Page::Drawing => icons::PENCIL,
            Page::Widgets => icons::LAYERS,
            Page::Lab => icons::FLASK_CONICAL,
            Page::Desktop => icons::MENU,
            Page::Images => icons::IMAGE,
        }
    }

    /// The colour of the symbol's tile: the five system colours in turn, in the order of
    /// [`Page::ALL`]. A look that draws neutral tiles ignores it.
    fn tile(self) -> ColorRole {
        const TILES: [ColorRole; 5] = [
            ColorRole::TileBlue,
            ColorRole::TileOrange,
            ColorRole::TilePurple,
            ColorRole::TileIndigo,
            ColorRole::TileGreen,
        ];
        TILES[self.index() % TILES.len()]
    }

    /// The figure at the end of the page's row, for the pages that have one: the List's rows and
    /// the plugins.
    fn count(self) -> Option<String> {
        match self {
            Page::List => Some(list::ITEMS_LABEL.to_owned()),
            Page::Plugins => Some(plugins::PLUGIN_COUNT.to_string()),
            _ => None,
        }
    }

    /// Opens the page from a row: pushes it, or selects its row in the sidebar. Its
    /// state is made when it is built, in its own scope, and freed when it goes.
    fn open(self, g: Gallery) {
        if g.navigation.has_sidebar.get_untracked() {
            g.navigation.select(self);
        } else {
            g.nav.push(move || self.pushed(g));
        }
    }

    /// The page over another one, with Back in its bar.
    fn pushed(self, g: Gallery) -> Box<dyn View> {
        match self {
            Page::List => Box::new(list::screen(g)),
            Page::Lists => Box::new(lists::screen(g)),
            Page::Gestures => Box::new(gestures::screen(g)),
            Page::Motion => Box::new(motion::screen(g)),
            Page::Text => Box::new(text::screen(g)),
            Page::Fields => Box::new(fields::pushed(g)),
            Page::Plugins => Box::new(plugins::screen(g)),
            Page::Drawing => Box::new(drawing::screen(g)),
            Page::Widgets => Box::new(widgets::screen(g)),
            Page::Lab => Box::new(lab::pushed(g)),
            Page::Desktop => Box::new(desktop::screen(g)),
            Page::Images => Box::new(images::screen(g)),
        }
    }

    /// The page as the root of a navigator. The bars of the pages that are not a tab's root ask
    /// whether they are pushed ([`Gallery::is_pushed`]).
    fn root(self, g: Gallery) -> Box<dyn View> {
        match self {
            Page::Fields => Box::new(fields::screen(g)),
            Page::Lab => Box::new(lab::screen(g)),
            other => other.pushed(g),
        }
    }
}

/// The Text page's line about color emoji, for what the host reported.
fn color_line(color: Option<bool>) -> String {
    match color {
        None => "color emoji: not drawn yet",
        Some(true) => "color emoji: yes",
        Some(false) => "color emoji: no — an emoji could not be drawn",
    }
    .to_owned()
}

/// The top bar of a page that is pushed from a row, or that is a root of the sidebar form:
/// [`page_bar`](layout::page_bar), with Back when the navigator has a page to go back to
/// ([`Gallery::is_pushed`]).
fn top_bar(g: Gallery, title: &'static str) -> TopBar {
    layout::page_bar(g, title, g.is_pushed())
}

/// A card's title, with a short status on the right.
fn card_header(title: &'static str, status: impl Into<TextValue>) -> impl View {
    row((
        text(title).style(TypeRole::Headline),
        spacer(),
        text(status)
            .style(TypeRole::Caption)
            .color(ColorRole::OnSurfaceMuted)
            .max_lines(1),
    ))
    .align(Align::Center)
    .gap(SPACE.s)
}

/// A card whose rows reach its edges: `lines` padded `SPACE.l`, then a line across the card and
/// `rows`, with no padding and no gap of the card's own. A row has its own side padding; anything
/// else in `rows` brings its own.
fn edge_card<R: Children + 'static>(lines: Flex, rows: R) -> Flex {
    card(EdgeCardParts { lines, rows }).padding(0.0).gap(0.0)
}

/// What an [`edge_card`] holds, built in order as its children.
struct EdgeCardParts<R> {
    lines: Flex,
    rows: R,
}

impl<R: Children> Children for EdgeCardParts<R> {
    fn build_all(self, cx: &mut BuildCx) -> Vec<ElementId> {
        let lines = self.lines.padding(SPACE.l).build(cx);
        let line = divider().build(cx);
        let rows = self.rows.build_all(cx);
        [lines, line].into_iter().chain(rows).collect()
    }
}
