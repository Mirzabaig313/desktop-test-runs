//! The frames of every scene, and the steps that lead to each.

use super::SceneId;
use super::glass::material::Material;

/// What happens before a frame is drawn. [`Controls::apply`](super::Controls::apply) makes the
/// scene's own steps. The caller makes the host's: `FontScale`, `BackHeld`, `NextDeadline` and
/// `Frames`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Step {
    /// The scroll view moves to this offset, in dp.
    ScrollTo(f32),
    /// The scroll view moves down by this many physical px.
    ScrollByPx(f32),
    FontScale(f32),
    ShowSheet,
    OpenDialog,
    /// The glass sheet rises to this share of its height.
    RaiseSheet(f32),
    UseMaterial(Material),
    /// The password field shows under the top bar.
    ShowSecret,
    Focus,
    /// The navigator pushes the text page.
    Push,
    /// A predictive back from the left edge is held at this fraction.
    BackHeld(f32),
    /// Time moves to the app's next deadline, and one frame is drawn there.
    NextDeadline,
    /// This many display frames are drawn, one vsync apart.
    Frames(u32),
}

impl Step {
    /// Whether only the host can make the step. The Lab page shows a frame without such steps.
    #[cfg(test)]
    pub(crate) const fn is_host(self) -> bool {
        match self {
            Step::FontScale(_) | Step::BackHeld(_) | Step::NextDeadline | Step::Frames(_) => true,
            Step::ScrollTo(_)
            | Step::ScrollByPx(_)
            | Step::ShowSheet
            | Step::OpenDialog
            | Step::RaiseSheet(_)
            | Step::UseMaterial(_)
            | Step::ShowSecret
            | Step::Focus
            | Step::Push => false,
        }
    }
}

/// A timer that stays pending while a frame is at rest. Any other frame at rest has no deadline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Timer {
    Caret,
    Spinner,
    /// The navigator gives up on a predictive back that gets no more events.
    BackTimeout,
}

impl Timer {
    /// How long the timer waits, in ms.
    #[cfg(test)]
    pub(crate) fn wait_ms(self) -> u32 {
        match self {
            // The caret is on for 500 ms, then off for 500 ms.
            Timer::Caret => 500,
            // The lead dot passes the spinner's 8 dots once a second.
            Timer::Spinner => 125,
            Timer::BackTimeout => 5_000,
        }
    }
}

/// A frame of a scene, drawn either at rest or while something moves.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    /// Unique within its scene. Tests look a frame up by it.
    pub(crate) name: &'static str,
    /// The steps from the scene's previous frame to this one.
    pub(crate) steps: &'static [Step],
    /// Drawn once nothing moves, or else as the last frame that the steps drew.
    pub(crate) at_rest: bool,
    pub(crate) timer: Option<Timer>,
}

const fn at_rest(name: &'static str, steps: &'static [Step]) -> Frame {
    Frame {
        name,
        steps,
        at_rest: true,
        timer: None,
    }
}

const fn with_timer(name: &'static str, steps: &'static [Step], timer: Timer) -> Frame {
    Frame {
        timer: Some(timer),
        ..at_rest(name, steps)
    }
}

const fn moving(name: &'static str, steps: &'static [Step]) -> Frame {
    Frame {
        at_rest: false,
        ..at_rest(name, steps)
    }
}

/// The middle of the list, with the rows at both ends clipped.
const LIST_SCROLL_DP: f32 = 1_000.0 * crate::list::ROW_HEIGHT + 36.25;
/// A fractional offset past the first cards.
const FEED_SCROLL_DP: f32 = 437.3;
const TEXT_SCROLL_DP: f32 = 611.7;

const LIST_FRAMES: &[Frame] = &[
    at_rest("top", &[]),
    at_rest("scrolled", &[Step::ScrollTo(LIST_SCROLL_DP)]),
    at_rest("scrolled 1 px down", &[Step::ScrollByPx(1.0)]),
];

const FEED_FRAMES: &[Frame] = &[
    at_rest("top", &[]),
    at_rest("scrolled", &[Step::ScrollTo(FEED_SCROLL_DP)]),
    at_rest("scrolled 1 px down", &[Step::ScrollByPx(1.0)]),
];

const SHEETS_FRAMES: &[Frame] = &[
    at_rest("cards", &[]),
    at_rest("sheet", &[Step::ShowSheet]),
    at_rest("dialog", &[Step::OpenDialog]),
];

const TEXT_FRAMES: &[Frame] = &[
    at_rest("top", &[]),
    at_rest("scrolled", &[Step::ScrollTo(TEXT_SCROLL_DP)]),
    at_rest(
        "top at font scale 1.3",
        &[Step::ScrollTo(0.0), Step::FontScale(1.3)],
    ),
    at_rest(
        "scrolled at font scale 1.3",
        &[Step::ScrollTo(TEXT_SCROLL_DP)],
    ),
];

const FORM_FRAMES: &[Frame] = &[
    at_rest("no focus", &[]),
    with_timer("caret on", &[Step::Focus], Timer::Caret),
    with_timer("caret off", ONE_DEADLINE, Timer::Caret),
];

const ONE_DEADLINE: &[Step] = &[Step::NextDeadline];

const fn spinner_step(name: &'static str) -> Frame {
    with_timer(name, ONE_DEADLINE, Timer::Spinner)
}

const SMALL_CHANGE_FRAMES: &[Frame] = &[
    with_timer("at rest", &[], Timer::Spinner),
    spinner_step("step 1"),
    spinner_step("step 2"),
    spinner_step("step 3"),
    spinner_step("step 4"),
    spinner_step("step 5"),
    spinner_step("step 6"),
    spinner_step("step 7"),
    spinner_step("step 8"),
    spinner_step("step 9"),
    spinner_step("step 10"),
];

const TRANSITION_FRAMES: &[Frame] = &[
    at_rest("feed", &[]),
    moving("slide frame 3", &[Step::Push, Step::Frames(3)]),
    moving("slide frame 6", &[Step::Frames(3)]),
    moving("slide frame 9", &[Step::Frames(3)]),
    at_rest("text page", &[]),
    with_timer(
        "back held half way",
        &[Step::BackHeld(0.5)],
        Timer::BackTimeout,
    ),
];

const DIALOG_SCALED_FRAMES: &[Frame] = &[at_rest("settled", &[Step::ShowSheet, Step::OpenDialog])];

/// On the island's default spring the shape is then about 40% of the way from the pill to the card,
/// and the content is still hidden. With fewer frames the shape is still fading in, and a test
/// reads it by its colour.
const ISLAND_PART_WAY_FRAMES: u32 = 10;

const ISLAND_FRAMES: &[Frame] = &[
    moving(
        "part way",
        &[
            Step::ShowSheet,
            Step::OpenDialog,
            Step::Frames(ISLAND_PART_WAY_FRAMES),
        ],
    ),
    at_rest("settled", &[]),
];

const GLASS_BARS_FRAMES: &[Frame] = &[
    at_rest("scrolled", &[Step::ScrollTo(FEED_SCROLL_DP)]),
    at_rest("scrolled 1 px down", &[Step::ScrollByPx(1.0)]),
    // Only at the top is the spinner on screen.
    with_timer("top", &[Step::ScrollTo(0.0)], Timer::Spinner),
    spinner_step("spinner only"),
];

const GLASS_SHEET_FRAMES: &[Frame] = &[
    at_rest("half way", &[Step::RaiseSheet(0.5)]),
    at_rest("settled", &[Step::RaiseSheet(1.0)]),
];

const GLASS_MATERIALS_FRAMES: &[Frame] = &[
    at_rest("regular", &[]),
    at_rest("clear", &[Step::UseMaterial(Material::Clear)]),
    at_rest("blur", &[Step::UseMaterial(Material::Blur)]),
    at_rest(
        "reduce transparency",
        &[Step::UseMaterial(Material::ReducedTransparency)],
    ),
];

const GLASS_FALLBACK_FRAMES: &[Frame] = &[
    at_rest("five layers", &[]),
    at_rest("over a secret", &[Step::ShowSecret]),
];

const CALIBRATION_FRAMES: &[Frame] = &[at_rest("full surface", &[])];

pub(super) fn of(id: SceneId) -> &'static [Frame] {
    match id {
        SceneId::List => LIST_FRAMES,
        SceneId::CardFeed => FEED_FRAMES,
        SceneId::StackedSheets => SHEETS_FRAMES,
        SceneId::TextPage => TEXT_FRAMES,
        SceneId::Form => FORM_FRAMES,
        SceneId::SmallChange => SMALL_CHANGE_FRAMES,
        SceneId::Transition => TRANSITION_FRAMES,
        SceneId::DialogScaled => DIALOG_SCALED_FRAMES,
        SceneId::IslandDialog => ISLAND_FRAMES,
        SceneId::GlassBars => GLASS_BARS_FRAMES,
        SceneId::GlassSheet => GLASS_SHEET_FRAMES,
        SceneId::GlassMaterials => GLASS_MATERIALS_FRAMES,
        SceneId::GlassFallback => GLASS_FALLBACK_FRAMES,
        SceneId::Calibration(_) => CALIBRATION_FRAMES,
    }
}
