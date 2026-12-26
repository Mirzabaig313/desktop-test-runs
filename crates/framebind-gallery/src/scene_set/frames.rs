//! The frames of every scene: the steps that reach each one, whether it is drawn at rest or
//! moving, and the timer a frame at rest keeps.

use super::SceneId;
use super::glass::material::Material;

/// What happens before a frame is drawn. The scene's steps go through
/// [`Controls::apply`](super::Controls::apply); the host's (`FontScale`, `BackHeld`,
/// `NextDeadline`, `Frames`) are the caller's to make.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Step {
    /// The scroll view moves to this offset, in dp.
    ScrollTo(f32),
    /// The scroll view moves down by this many physical px.
    ScrollByPx(f32),
    /// The host sets this font scale.
    FontScale(f32),
    /// The opaque sheet shows (S3).
    ShowSheet,
    /// The dialog opens (S3).
    OpenDialog,
    /// The glass sheet rises to this share of its height (S11).
    RaiseSheet(f32),
    /// The bars are made of this material (S12).
    UseMaterial(Material),
    /// The password field shows under the top bar (S13).
    ShowSecret,
    /// The form's first field takes the focus (S5).
    Focus,
    /// The navigator pushes the text page (S7).
    Push,
    /// The host starts a predictive back from the left edge and holds it at this fraction.
    BackHeld(f32),
    /// Time moves to the app's next deadline, where one frame is drawn.
    NextDeadline,
    /// This many display frames are drawn, one vsync apart.
    Frames(u32),
}

impl Step {
    /// Whether the host makes the step (the font scale, a held back, time) and not the scene:
    /// app code cannot, so the lab page shows a frame without it. The tests use it to tell the
    /// frames the page can make exactly from the others.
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

/// A timer a frame at rest keeps pending. Every other frame at rest has no deadline at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Timer {
    /// The focused field's caret blink.
    Caret,
    /// The spinner's next step.
    Spinner,
    /// The navigator's timeout of a held predictive back.
    BackTimeout,
}

impl Timer {
    /// The timer's time, in ms: the caret's half blink and the back gesture's timeout from
    /// when they are set, the spinner's step (its steps fall on a grid of this step on the
    /// frame clock).
    #[cfg(test)]
    pub(crate) fn wait_ms(self) -> u32 {
        match self {
            // Half a blink: the text field's caret is on 500 ms, then off 500 ms.
            Timer::Caret => 500,
            // A step: the spinner's lead dot goes round its 8 dots once a second.
            Timer::Spinner => 125,
            // The navigator drops a predictive back with no event for 5 s.
            Timer::BackTimeout => 5_000,
        }
    }
}

/// A frame of a scene: the steps that reach it, and whether it is drawn at rest (frames until
/// nothing moves, after which none is wanted) or moving (the last frame the steps drew).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    /// What the frame shows; unique within its scene, and how tests look it up.
    pub(crate) name: &'static str,
    /// The steps from the previous frame of the scene (or from the scene as built) to this
    /// one, applied in order.
    pub(crate) steps: &'static [Step],
    /// Drawn once nothing moves (true), or as the last frame its steps drew (false).
    pub(crate) at_rest: bool,
    /// The timer still pending at rest, if any.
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

/// The List meter's offset: a middle-of-list frame with both end rows clipped.
const LIST_SCROLL_DP: f32 = 1_000.0 * crate::list::ROW_HEIGHT + 36.25;
/// A fractional offset into the card feed, past its first cards.
const FEED_SCROLL_DP: f32 = 437.3;
/// A fractional offset into the text page.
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

/// One step: to the app's next deadline.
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

/// How many frames the island's "part way" frame steps from the dialog's open, at 16.7 ms each:
/// on the island's default spring (stiffness 60) the shape's bottom edge is then about 40% of
/// the way from the pill to the card (0.38), and the content, which waits for the shape to
/// cover it, is still hidden. Eleven frames give 0.44. With nine or fewer the shape is under 35%
/// of its travel and still fading in, so its fill is not the surface colour the test reads it
/// by.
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
    // The spinner is on the screen at the top only.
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

/// The frames of `id`, in the order they are reached.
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
