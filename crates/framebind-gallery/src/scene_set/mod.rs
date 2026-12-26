//! The renderer's scene set: thirteen app shapes and nine calibration scenes, each a view built
//! from the public API of `framebind-core` and `framebind-widgets` only, with the frames that
//! measure it.
//!
//! The List page alone does not stand for an app, so each renderer stage is judged on all the
//! shapes without glass, S1 to S9, and the glass pass on S10 to S13:
//! - **S1 List** ([`SceneId::List`]): the gallery's List page, as the GPU meter opens it:
//!   opaque rows at fractional offsets and their text. Frames: top, scrolled to the meter's
//!   offset, and 1 px further. The page keeps its scroll offset in its own scope; the tests
//!   reach it through the page's test probe, and the lab page builds the page with an offset
//!   of its own.
//! - **S2 Card feed** ([`SceneId::CardFeed`]): a scroll view of cards, each with a title, two
//!   lines of text and a button, at a fractional offset: rounded opaque fills with a 1 dp line
//!   (the default look's card casts no shadow). Frames: top, scrolled, and 1 px further.
//! - **S3 Stacked sheets** ([`SceneId::StackedSheets`]): a page of cards, then an opaque sheet
//!   over its lower 60%, then a dialog with its scrim over both: content hidden under opaque
//!   layers and one translucent full-surface quad. One frame per layer.
//! - **S4 Text page** ([`SceneId::TextPage`]): paragraphs filling the screen: glyph area and
//!   atlas growth. Frames: top and scrolled, at font scale 1 and 1.3.
//! - **S5 Form** ([`SceneId::Form`]): labelled text fields with borders, a masked secret field
//!   and a primary button: borders, the focus border and the caret. Frames: no focus, caret
//!   on, caret off.
//! - **S6 Small change** ([`SceneId::SmallChange`]): S2 at rest with a spinner: the few
//!   pixels that change while the rest stays. Frames: at rest, then ten spinner steps.
//! - **S7 Transition** ([`SceneId::Transition`]): a navigator sliding from S2 to S4, then a
//!   predictive back held half way: two whole pages moving. Frames: three points of the
//!   slide, the pushed page, the held back.
//! - **S8 Dialog at 0.95** ([`SceneId::DialogScaled`]): S3's page with a dialog over it, its
//!   panel drawn at a scale of 0.95 about its centre, settled: fractional boxes, lengths and
//!   glyph quads under a scale, which the other eight never draw. The `dialog` widget does not
//!   scale (its motion is a fade and a slide), so the scene builds a dialog of its own from the
//!   public API and binds `Transform::scale` on a box round the panel: the panel has a border
//!   and an icon the widget's lacks, and its layout copies the widget's and can drift from it.
//!   One frame.
//! - **S9 Island dialog half way** ([`SceneId::IslandDialog`]): S3's page with its dialog in the
//!   island motion (`DialogMotion::Island`): the card grows out of a pill, so the frame shows a
//!   rounded shape part way between the pill and the card, drawn by a canvas, with the content
//!   hidden. The island's state is private to `framebind-widgets`, so the part-way frame
//!   is the real dialog stepped `ISLAND_PART_WAY_FRAMES` frames (in `frames.rs`), 16.7 ms apart,
//!   from its open; on the spring's tuning the shape is then about 40% of the way from the pill to
//!   the card (0.38 measured). Frames:
//!   "part way" and "settled", which draws what S3's settled dialog does. The scene keeps its
//!   name, "half way", from the design.
//! - **S10 Glass bars** ([`SceneId::GlassBars`]): S6's feed with its spinner, to the window's edges,
//!   under a top bar, a floating tab bar and a floating button of glass. Frames: scrolled, 1 px
//!   further, top, and one spinner step (the spinner lies outside every bar's reach, so no blur is
//!   made again).
//! - **S11 Glass sheet** ([`SceneId::GlassSheet`]): the cards under a full-width sheet of the widest
//!   blur. Frames: half way up, and settled.
//! - **S12 Glass materials** ([`SceneId::GlassMaterials`]): three bars over a picture, a paragraph
//!   and stripes, a frame for each material: regular, clear, blur, and what Reduce Transparency
//!   asks for.
//! - **S13 Glass fallback** ([`SceneId::GlassFallback`]): where glass is drawn as its solid fallback.
//!   Frames: five glass layers, the fifth past what the renderer plans; and a password field under
//!   the top bar.
//!
//! The glass scenes need core's `glass` feature: without it the paint walk draws each surface as a
//! quad of its fallback.
//!
//! The calibration scenes ([`Calibration`]) each fill the surface with one class of pixels,
//! to weigh each class's cost on a GPU: a plain quad, a rounded quad, a shadow, a grid of
//! glyphs, a grid of diagonal lines, many small layers (the cost of a draw), a glass surface over a
//! checker, a glass capsule over stripes and text, and nothing.
//!
//! Every text is fixed fixture text. A scene is built once; its frames are reached by
//! [`Step`]s, some the scene's own ([`Controls::apply`]) and some the host's (font scale,
//! back events, time), applied in order. Time is only what the caller passes to the frames.

pub(crate) mod calibration;
mod dialog_scaled;
pub(crate) mod feed;
pub(crate) mod form;
mod frames;
pub(crate) mod glass;
mod sheets;
pub(crate) mod text_page;
mod transition;

#[cfg(test)]
use framebind_core::BackEvent;
#[cfg(test)]
use framebind_core::Edges;
use framebind_core::{FocusHandle, Signal, View, signal};
use framebind_widgets::{Children, ColorRole, Flex, Navigator, column};

pub(crate) use calibration::Calibration;
pub(crate) use frames::{Frame, Step, Timer};
use glass::material::Material;

// The display configurations, the system bars and the host's steps are the tests': on the
// phone the lab page runs on the phone's own display and receives the host's steps itself.

/// The system bars every configuration has: a status bar and a gesture handle, in dp.
#[cfg(test)]
pub(crate) const SAFE_AREA: Edges = Edges {
    top: 48.0,
    end: 0.0,
    bottom: 24.0,
    start: 0.0,
};

/// A phone's display: its size in physical px and its density.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Config {
    /// What the configuration is named after.
    pub(crate) name: &'static str,
    pub(crate) width_px: u32,
    pub(crate) height_px: u32,
    /// Physical px per dp.
    pub(crate) scale: f32,
}

#[cfg(test)]
impl Config {
    /// The Poco X8 Pro: 1268 × 2756 px, density 520.
    pub(crate) const POCO: Config = Config {
        name: "Poco X8 Pro",
        width_px: 1268,
        height_px: 2756,
        scale: 3.25,
    };
    /// The Pixel 6: 1080 × 2400 px, density 420, the GPU meter's configuration.
    pub(crate) const PIXEL_6: Config = Config {
        name: "Pixel 6",
        width_px: 1080,
        height_px: 2400,
        scale: 2.625,
    };
    pub(crate) const ALL: [Config; 2] = [Config::POCO, Config::PIXEL_6];
}

/// A scene of the set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SceneId {
    List,
    CardFeed,
    StackedSheets,
    TextPage,
    Form,
    SmallChange,
    Transition,
    DialogScaled,
    IslandDialog,
    GlassBars,
    GlassSheet,
    GlassMaterials,
    GlassFallback,
    Calibration(Calibration),
}

impl SceneId {
    /// Every scene, the shapes first; the one list the tests and the lab run.
    pub(crate) const ALL: [SceneId; 22] = [
        SceneId::List,
        SceneId::CardFeed,
        SceneId::StackedSheets,
        SceneId::TextPage,
        SceneId::Form,
        SceneId::SmallChange,
        SceneId::Transition,
        SceneId::DialogScaled,
        SceneId::IslandDialog,
        SceneId::GlassBars,
        SceneId::GlassSheet,
        SceneId::GlassMaterials,
        SceneId::GlassFallback,
        SceneId::Calibration(Calibration::PlainQuad),
        SceneId::Calibration(Calibration::RoundedQuad),
        SceneId::Calibration(Calibration::Shadow),
        SceneId::Calibration(Calibration::Glyphs),
        SceneId::Calibration(Calibration::Lines),
        SceneId::Calibration(Calibration::Batches),
        SceneId::Calibration(Calibration::Empty),
        SceneId::Calibration(Calibration::Glass),
        SceneId::Calibration(Calibration::GlassLens),
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            SceneId::List => "S1 List",
            SceneId::CardFeed => "S2 Card feed",
            SceneId::StackedSheets => "S3 Stacked sheets",
            SceneId::TextPage => "S4 Text page",
            SceneId::Form => "S5 Form",
            SceneId::SmallChange => "S6 Small change",
            SceneId::Transition => "S7 Transition",
            SceneId::DialogScaled => "S8 Dialog at 0.95",
            SceneId::IslandDialog => "S9 Island dialog half way",
            SceneId::GlassBars => "S10 Glass bars",
            SceneId::GlassSheet => "S11 Glass sheet",
            SceneId::GlassMaterials => "S12 Glass materials",
            SceneId::GlassFallback => "S13 Glass fallback",
            SceneId::Calibration(c) => c.name(),
        }
    }

    /// The scene's frames, in the order they are reached.
    pub(crate) fn frames(self) -> &'static [Frame] {
        frames::of(self)
    }
}

/// The handles a scene's own steps move. Made inside the runtime, before the scene is built;
/// a scene uses the ones it needs. `Copy`; UI thread only.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Controls {
    /// The scroll offset of the scene's scroll view, in dp.
    pub(crate) offset: Signal<f32>,
    pub(crate) sheet: Signal<bool>,
    pub(crate) dialog: Signal<bool>,
    pub(crate) focus: FocusHandle,
    pub(crate) nav: Signal<Option<Navigator>>,
    /// Whether the scene's own buttons do something: S3's "Done" opens its dialog and S7's
    /// "Open" pushes its text page. False for every scene the tests and the Lab page build, so
    /// their images and trees stay as they were (a button with no handler draws the same).
    pub(crate) interactive: bool,
    /// Whether S3's dialog moves as the island and not as the platform's dialog does: true for
    /// S9, and for the start `open=s9` gives S3's page.
    pub(crate) island: bool,
    /// Whether S3's dialog opens in one frame, at its rest look, even as the island: the Lab
    /// page sets it for a frame at rest, so the run it times is the settled frame and not the
    /// island's enter, which outlasts the run.
    pub(crate) settled: bool,
    /// Whether S7's navigator draws its dim as a translucent black layer over the page below
    /// (`navigator_with_blended_dim`) and not as a darkened page: only the start
    /// `open=s7,dim=blend` gives sets it, for a lab run that compares the two.
    pub(crate) blended_dim: bool,
    /// How far S11's sheet has risen, as a share of its height.
    pub(crate) rise: Signal<f32>,
    /// What S10's and S12's bars are made of: regular glass, which S12's own steps change.
    pub(crate) material: Signal<Material>,
    /// Whether S13 shows its password field under the top bar, and not its five stacked bars.
    pub(crate) secret: Signal<bool>,
    /// Whether the glass scenes draw each surface as a plain box of its fallback's colours: only a
    /// test sets it, to compare the fallback with that box.
    pub(crate) solid_glass: bool,
}

impl Controls {
    pub(crate) fn new() -> Controls {
        Controls {
            offset: signal(0.0),
            sheet: signal(false),
            dialog: signal(false),
            focus: FocusHandle::new(),
            nav: signal(None),
            interactive: false,
            island: false,
            settled: false,
            blended_dim: false,
            rise: signal(0.0),
            material: signal(Material::Regular),
            secret: signal(false),
            solid_glass: false,
        }
    }

    /// Applies one of the scene's own steps, at `scale` physical px per dp. The host's steps
    /// change nothing here.
    pub(crate) fn apply(self, step: Step, scale: f32) {
        match step {
            Step::ScrollTo(dp) => self.offset.set(dp),
            Step::ScrollByPx(px) => self.offset.update(|o| *o += px / scale),
            Step::ShowSheet => self.sheet.set(true),
            Step::OpenDialog => self.dialog.set(true),
            Step::RaiseSheet(share) => self.rise.set(share),
            Step::UseMaterial(material) => self.material.set(material),
            Step::ShowSecret => self.secret.set(true),
            Step::Focus => self.focus.focus(),
            Step::Push => {
                if let Some(nav) = self.nav.get_untracked() {
                    nav.push(transition::pushed);
                }
            }
            Step::FontScale(_) | Step::BackHeld(_) | Step::NextDeadline | Step::Frames(_) => {}
        }
    }
}

/// A host step's back events: a predictive back from the left edge, held at `fraction`.
#[cfg(test)]
pub(crate) fn back_held(fraction: f32) -> [BackEvent; 2] {
    [
        BackEvent::Started {
            edge: framebind_core::BackEdge::Left,
        },
        BackEvent::Progress { fraction },
    ]
}

/// The root view of `id`, moved by `c`. S1 is the whole gallery, whose List page the tests
/// open from the Pages card as a person does; only the tests build it. The lab page opens the
/// List page on its own gallery, and builds every other scene through this function.
pub(crate) fn view(id: SceneId, c: Controls) -> Box<dyn View> {
    match id {
        SceneId::List => Box::new(crate::gallery()),
        SceneId::CardFeed => Box::new(root((feed::page(c.offset, false),))),
        SceneId::StackedSheets => Box::new(sheets::page(c)),
        SceneId::TextPage => Box::new(root((text_page::page(c.offset),))),
        SceneId::Form => Box::new(root((form::page(c.focus),))),
        SceneId::SmallChange => Box::new(root((feed::page(c.offset, true),))),
        SceneId::Transition => Box::new(transition::page(c)),
        SceneId::DialogScaled => Box::new(dialog_scaled::page(c)),
        SceneId::IslandDialog => Box::new(sheets::page(Controls { island: true, ..c })),
        SceneId::GlassBars => Box::new(glass::bars(c)),
        SceneId::GlassSheet => Box::new(glass::sheet(c)),
        SceneId::GlassMaterials => Box::new(glass::materials(c)),
        SceneId::GlassFallback => Box::new(glass::layers(c)),
        SceneId::Calibration(k) => Box::new(calibration::surface(k)),
    }
}

/// A scene's root: its children inside the safe area, over the theme background (the clear
/// colour).
fn root<C: Children + 'static>(children: C) -> Flex {
    column(children)
        .grow(1.0)
        .safe_area()
        .background(ColorRole::Background)
}
