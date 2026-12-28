#![forbid(unsafe_code)]
//! The Framebind widget gallery: an app that shows every part of the framework on a page of its
//! own.
//!
//! [`gallery`] is the whole app. In a window of [`Density::Compact`](framebind_core::Density), a
//! desktop's, it is a sidebar beside the selected page (`sidebar_form`). In any other window it is
//! a tab bar over the page of the tab shown (`tab_form`).
//!
//! Home, Pages, Fields, Lab and List have a tree for each [`Layout`], built over one state, so a
//! switch keeps every value. Everything the host tells the gallery comes through the app's [`Env`].
//!
//! The Lab page shows the renderer's scene set, which is a measuring tool and not a model for an
//! app. [`LabStart`] starts the gallery on one of its frames.

// On Android `thread_local!` expands to an implementation that the lint misreads, even with `const
// { .. }`.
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
    Align, BuildCx, Direction, ElementId, Env, IconData, LayoutStyle, Semantics, Signal, View,
    Visual, signal, untrack,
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

// Shared by the tests and the Lab page.
mod scene_set;

#[cfg(test)]
mod build_counts;
#[cfg(test)]
mod tests;

/// Shown on the Lab page until the host sends the first statistics line.
const NO_STATS: &str = "ui -- ms · render -- ms · gpu -- ms";

/// The theme choice, as [`Env::dark_override`] holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    /// Follow the system's dark setting.
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    /// Whether the app is dark while the system is `system_dark`.
    pub fn is_dark(self, system_dark: bool) -> bool {
        self.dark_override().unwrap_or(system_dark)
    }

    /// The mode that an [`Env::dark_override`] value stands for.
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

/// The gallery's state and the app's env, handed to every page. UI thread only.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gallery {
    env: Env,
    count: Signal<u32>,
    last_sample: Signal<&'static str>,
    /// Keeps the theme choice for the next start.
    kept_theme: KeptTheme,
    /// The last notification tap heard in this run.
    last_tap: Signal<Option<Tap>>,
    /// The home screen's scroll offset, in dp.
    home_offset: Signal<f32>,
    /// What the Lab page keeps while a scene replaces the shell.
    lab: lab::LabState,
    /// The page or tab shown and the layout, shared by every navigator.
    navigation: Navigation,
    /// The navigator shown. A page opened from another is pushed on it.
    nav: Navigator,
}

#[cfg(test)]
thread_local! {
    /// The gallery built last on this thread, for the tests to drive.
    static PROBE: Cell<Option<Gallery>> = const { Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn probe() -> Option<Gallery> {
    PROBE.with(Cell::get)
}

/// The gallery in the default look.
pub fn gallery() -> impl View {
    gallery_with_looks(DEFAULT_LOOK, DEFAULT_LOOK, Layout::Soft)
}

/// The gallery with a choice of looks.
///
/// `start` is installed for the app when the gallery is built, and `layout` is the layout it starts
/// in. `glass` is what the Lab page's Look control installs for "Glass", together with the Glass
/// layout; its "Soft" installs [`SOFT`](framebind_widgets::SOFT) and the Soft layout.
pub fn gallery_with_looks(start: Look, glass: Look, layout: Layout) -> impl View {
    gallery_starting(StartOn::Home, start, glass, layout, None)
}

/// [`gallery_with_looks`] with `overlay` last in the root, over the pages. The desktop app puts its
/// window bar (`framebind_widgets::window_bar`) there.
pub fn gallery_with_overlay(
    start: Look,
    glass: Look,
    layout: Layout,
    overlay: fn() -> Box<dyn View>,
) -> impl View {
    gallery_starting(StartOn::Home, start, glass, layout, Some(overlay))
}

/// A screen that a lab build starts on instead of the home screen, chosen with the key `open` of
/// the system property `debug.framebind.renderer`.
///
/// The gallery does not depend on the host, so each app crate maps the host's `LabScreen` to this
/// enum. Starts on a frame of the Lab page fill the surface, and Back from them opens the Lab page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabStart {
    /// `open=s6`: a page at rest where only a spinner moves.
    SmallChangeAtRest,
    /// `open=s2`: a card feed to scroll.
    CardFeed,
    /// `open=s3`: a sheet over the card feed. "Done" opens a dialog and "Close" closes it.
    StackedSheets,
    /// `open=s9`: [`LabStart::StackedSheets`] with a dialog that grows out of a pill.
    IslandDialog,
    /// `open=s7`: a card feed whose "Open" buttons push a text page.
    Transition,
    /// `open=s7,dim=blend`: [`LabStart::Transition`] with the page below dimmed by a translucent
    /// black layer instead of darker colours.
    TransitionBlendedDim,
    /// `open=glass_weight`: a full surface of glass for 600 frames, which `scripts/glass-weight.sh`
    /// measures.
    GlassWeight,
    /// `open=https`: [`https_lab`] against [`MEASURE_HOST`].
    Https,
    /// `open=images`: [`images_lab`] with [`MEASURE_HOST`] as the picture host.
    Images,
    /// `open=list` and `open=list_flings`: the List page.
    List,
    /// `open=text`: the Text page.
    Text,
    /// `open=fields`: the Fields page, with no field focused.
    Fields,
}

#[derive(Clone, Copy, Debug)]
enum StartOn {
    Home,
    /// A page, in the shell.
    Page(Page),
    /// A frame of the Lab page, on the whole surface.
    Frame(lab::Choice),
}

impl LabStart {
    /// The start in the default look.
    pub fn root(self) -> Box<dyn View> {
        self.root_with_looks(DEFAULT_LOOK, DEFAULT_LOOK, Layout::Soft)
    }

    /// The start with the looks that [`gallery_with_looks`] takes. The HTTPS and Images screens use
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
        Box::new(gallery_starting(start_on, start, glass, layout, None))
    }
}

/// The TLS server that the HTTPS measurements talk to, as `host:port`. The phone reaches it on the
/// computer through `adb reverse tcp:8443 tcp:8443`.
///
/// Only a gallery built with that server's certificate allows this host. Any other build refuses
/// the request.
pub const MEASURE_HOST: &str = "localhost:8443";

/// The HTTPS plugin's card and its timed runs against `host` (`host` or `host:port`), as a screen
/// of its own in `look`. Back leaves the app.
pub fn https_lab(host: &'static str, look: Look) -> impl View {
    plugins::https::lab::screen(host, look)
}

/// The Images page as a screen of its own in `look`. Back leaves the app.
///
/// The network card fetches its picture from `host` (`host` or `host:port`). Without one it sends
/// nothing.
pub fn images_lab(look: Look, host: Option<&'static str>) -> impl View {
    images::lab(look, host)
}

fn gallery_starting(
    start_on: StartOn,
    start: Look,
    glass: Look,
    layout: Layout,
    overlay: Option<fn() -> Box<dyn View>>,
) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        // Outside `bind_children`, so a shell built again keeps the look chosen on the Lab page.
        set_look(start);
        let (env, count, last_sample, home_offset) =
            (cx.env(), signal(0), signal("none yet"), signal(0.0));
        // Registered at the start, since a tap can be what started the app.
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
        // The root holds the shell, or the Lab frame that replaces it.
        let root = cx.element();
        bind_fill(cx, root);
        cx.bind_children(root, move |cx| {
            let shown = lab.shown();
            // A signal read during the build must not rebuild the whole gallery.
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

/// The sidebar in a `Compact` window, the tab bar in any other. The host sets the density before
/// the first frame.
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

/// Makes `e` a column that fills its parent in the background colour. The renderer clears the
/// surface to the root's background, so the root needs it as well.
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

/// Hides `e` from screen readers.
fn hide_from_readers(cx: &mut BuildCx, e: ElementId) {
    cx.bind_semantics(e, || Semantics {
        hidden: true,
        ..Semantics::default()
    });
}

/// A screen without the gallery's shell: installs `look` and puts what `build` makes in a column
/// inside the safe area.
fn lone_screen(
    look: Look,
    build: impl FnOnce(&mut BuildCx) -> Vec<ElementId> + 'static,
) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        set_look(look);
        let safe_area = cx.env().safe_area;
        let root = cx.element();
        bind_fill(cx, root);
        let content = cx.element();
        cx.bind_layout(content, move || LayoutStyle {
            direction: Direction::Column,
            grow: 1.0,
            padding: safe_area.get(),
            ..LayoutStyle::default()
        });
        let children = build(cx);
        cx.set_children(content, &children);
        cx.set_children(root, &[content]);
        root
    }
}

/// Counts the home screen's builds in tests.
#[cfg(test)]
fn counted_home(home: impl View) -> impl View {
    build_counts::counted(build_counts::Tree::Home, home)
}

#[cfg(not(test))]
fn counted_home(home: impl View) -> impl View {
    home
}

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

    /// The colour of the symbol's tile, from five in turn.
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

    /// The figure at the end of the page's row, if it has one.
    fn count(self) -> Option<String> {
        match self {
            Page::List => Some(list::ITEMS_LABEL.to_owned()),
            Page::Plugins => Some(plugins::PLUGIN_COUNT.to_string()),
            _ => None,
        }
    }

    /// Pushes the page, or selects its row in the sidebar.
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

    /// The page as the root of a navigator.
    fn root(self, g: Gallery) -> Box<dyn View> {
        match self {
            Page::Fields => Box::new(fields::screen(g)),
            Page::Lab => Box::new(lab::screen(g)),
            other => other.pushed(g),
        }
    }
}

/// The Text page's line about colour emoji.
fn color_line(color: Option<bool>) -> String {
    match color {
        None => "color emoji: not drawn yet",
        Some(true) => "color emoji: yes",
        Some(false) => "color emoji: no — an emoji could not be drawn",
    }
    .to_owned()
}

/// The page's bar, with Back when there is a page to go back to.
fn top_bar(g: Gallery, title: &'static str) -> TopBar {
    layout::page_bar(g, title, g.is_pushed())
}

/// A card's title, with a short status at the end of its line.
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

/// A card whose `rows` reach its edges, under padded `lines` and a divider.
fn edge_card<R: Children + 'static>(lines: Flex, rows: R) -> Flex {
    card(EdgeCardParts { lines, rows }).padding(0.0).gap(0.0)
}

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
