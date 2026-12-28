//! The renderer's scene set: fixed screens for the golden hashes and the GPU measurements. It is a
//! measuring tool and not a model for an app. The scenes use only the public API of
//! `framebind-core` and `framebind-widgets`.
//!
//! - **S1** the List page: opaque rows and text at fractional offsets.
//! - **S2** a feed of cards: rounded fills with a 1 dp line.
//! - **S3** cards, an opaque sheet and a dialog: hidden content and a translucent scrim.
//! - **S4** a page of text: glyph area and atlas growth.
//! - **S5** a form: borders, the focus border and the caret.
//! - **S6** S2 with a spinner: a few pixels change while the rest stays.
//! - **S7** a navigator sliding from S2 to S4: two whole pages move.
//! - **S8** a dialog at scale 0.95: fractional boxes and glyphs.
//! - **S9** S3 with the island dialog part way: a growing rounded shape on a canvas.
//! - **S10** the feed under three glass bars.
//! - **S11** a glass sheet, the widest blur.
//! - **S12** every glass material over a picture, text and stripes.
//! - **S13** the cases where glass is drawn as its solid fallback.
//! - [`Calibration`] one class of pixels each, for its cost on a GPU.
//!
//! A scene is built once, and [`Step`]s lead from one of its frames to the next. Time is only what
//! the caller passes in.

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

// Only the tests choose a display. On a phone the Lab page uses the phone's own.

/// A status bar and a gesture handle, in dp.
#[cfg(test)]
pub(crate) const SAFE_AREA: Edges = Edges {
    top: 48.0,
    end: 0.0,
    bottom: 24.0,
    start: 0.0,
};

/// A phone's display.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Config {
    pub(crate) name: &'static str,
    pub(crate) width_px: u32,
    pub(crate) height_px: u32,
    /// Physical px per dp.
    pub(crate) scale: f32,
}

#[cfg(test)]
impl Config {
    pub(crate) const POCO: Config = Config {
        name: "Poco X8 Pro",
        width_px: 1268,
        height_px: 2756,
        scale: 3.25,
    };
    pub(crate) const PIXEL_6: Config = Config {
        name: "Pixel 6",
        width_px: 1080,
        height_px: 2400,
        scale: 2.625,
    };
    pub(crate) const ALL: [Config; 2] = [Config::POCO, Config::PIXEL_6];
}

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
    /// Every scene, for the tests and the Lab page.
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

    /// In the order they are reached.
    pub(crate) fn frames(self) -> &'static [Frame] {
        frames::of(self)
    }
}

/// The handles that a scene's steps move. Make it inside the runtime, before the scene is built. UI
/// thread only.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Controls {
    /// The scroll offset, in dp.
    pub(crate) offset: Signal<f32>,
    pub(crate) sheet: Signal<bool>,
    pub(crate) dialog: Signal<bool>,
    pub(crate) focus: FocusHandle,
    pub(crate) nav: Signal<Option<Navigator>>,
    /// Whether S3's "Done" and S7's "Open" do something. Only the starts with `open=` set it.
    pub(crate) interactive: bool,
    /// Whether S3's dialog moves as the island.
    pub(crate) island: bool,
    /// Whether S3's dialog opens at once at its rest look. The Lab page sets it for a frame at
    /// rest, since the island's motion outlasts the run that is timed.
    pub(crate) settled: bool,
    /// Whether S7's navigator dims the page below with a translucent black layer
    /// (`navigator_with_blended_dim`) instead of darker colours.
    pub(crate) blended_dim: bool,
    /// How far S11's sheet has risen, as a share of its height.
    pub(crate) rise: Signal<f32>,
    /// What the bars of S10 and S12 are made of.
    pub(crate) material: Signal<Material>,
    /// Whether S13 shows its password field and not its stacked bars.
    pub(crate) secret: Signal<bool>,
    /// Whether every glass surface is drawn as a plain box in its fallback's colours. Only a test
    /// sets it.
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

    /// Makes one of the scene's own steps, at `scale` physical px per dp. Ignores the host's steps.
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

/// A predictive back from the left edge, held at `fraction`.
#[cfg(test)]
pub(crate) fn back_held(fraction: f32) -> [BackEvent; 2] {
    [
        BackEvent::Started {
            edge: framebind_core::BackEdge::Left,
        },
        BackEvent::Progress { fraction },
    ]
}

/// The root view of `id`. S1 is the whole gallery and only the tests build it here; the Lab page
/// opens the List page itself.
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

/// A scene's root: its children inside the safe area, on the clear colour.
fn root<C: Children + 'static>(children: C) -> Flex {
    column(children)
        .grow(1.0)
        .safe_area()
        .background(ColorRole::Background)
}
