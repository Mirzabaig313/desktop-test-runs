//! A password-strength meter.

use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutStyle, PaintRect, Role, Semantics, View,
};
use framebind_widgets::{ColorRole, SPACE, TextValue, TypeRole, theme_source};

/// The highest score that [`strength_meter`] shows.
pub const MAX_STRENGTH: u8 = 4;

/// In dp.
const BAR_HEIGHT: f32 = 6.0;

const WORDS: [&str; MAX_STRENGTH as usize + 1] = ["Too weak", "Weak", "Fair", "Good", "Strong"];

/// The view that [`strength_meter`] makes.
pub struct StrengthMeter {
    score: Rc<dyn Fn() -> u8>,
    label: TextValue,
    words: [TextValue; MAX_STRENGTH as usize + 1],
    describe: Describe,
}

/// Makes the accessibility value from the score's word and the score.
type Describe = Box<dyn Fn(&str, u8) -> String>;

fn describe_in_english(word: &str, score: u8) -> String {
    format!("{word}, {score} of {MAX_STRENGTH}")
}

/// A bar of four segments, `score()` of them filled, with a word for the score under it. A score
/// over [`MAX_STRENGTH`] shows as `MAX_STRENGTH`.
///
/// A score of 1 or 2 fills with [`ColorRole::Danger`], a higher one with [`ColorRole::Primary`]. A
/// screen reader reads one image, such as "Password strength, Weak, 1 of 4".
///
/// `score` runs on every paint, so it should only read a signal or a memo.
pub fn strength_meter(score: impl Fn() -> u8 + 'static) -> StrengthMeter {
    StrengthMeter {
        score: Rc::new(score),
        label: TextValue::from("Password strength"),
        words: WORDS.map(TextValue::from),
        describe: Box::new(describe_in_english),
    }
}

impl StrengthMeter {
    /// What a screen reader calls the meter: a fixed text or a closure that reads signals.
    /// "Password strength" by default.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = label.into();
        self
    }

    /// The word for each score from 0 to [`MAX_STRENGTH`]: "Too weak", "Weak", "Fair", "Good" and
    /// "Strong" by default.
    pub fn words(mut self, words: [impl Into<TextValue>; MAX_STRENGTH as usize + 1]) -> Self {
        self.words = words.map(Into::into);
        self
    }

    /// Makes the value that a screen reader reads from the word and the score, which is at most
    /// [`MAX_STRENGTH`]. "Weak, 1 of 4" by default. It runs when the score changes, not on every
    /// frame.
    pub fn describe(mut self, f: impl Fn(&str, u8) -> String + 'static) -> Self {
        self.describe = Box::new(f);
        self
    }
}

fn level(score: u8) -> u8 {
    score.min(MAX_STRENGTH)
}

/// The colour of the filled segments and of the word.
fn ink(level: u8) -> ColorRole {
    match level {
        0 => ColorRole::OnSurfaceMuted,
        1 | 2 => ColorRole::Danger,
        _ => ColorRole::Primary,
    }
}

impl View for StrengthMeter {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let StrengthMeter {
            score,
            label,
            words,
            describe,
        } = self;
        let label = label.into_reader();
        let words = Rc::new(words);
        let source = theme_source(cx);
        let root = cx.element();

        let read = Rc::clone(&score);
        let bar_style = LayoutStyle {
            height: Dimension::Dp(BAR_HEIGHT),
            ..LayoutStyle::default()
        };
        let bar = cx.canvas(bar_style, move |p| {
            let colors = source.get().colors;
            let n = level(read());
            let (filled, empty) = (colors.get(ink(n)), colors.outline);
            let (w, h) = p.size();
            let segments = f32::from(MAX_STRENGTH);
            let gap = SPACE.xs;
            let seg = ((w - (segments - 1.0) * gap) / segments).max(0.0);
            for i in 0..MAX_STRENGTH {
                let x = f32::from(i) * (seg + gap);
                let color = if i < n { filled } else { empty };
                p.fill_rect(PaintRect::new(x, 0.0, seg, h), [h / 2.0; 4], color);
            }
        });

        // A text element, so its height follows the font scale.
        let (read, style, shown) = (Rc::clone(&score), Rc::clone(&score), Rc::clone(&words));
        let word = cx.text(
            move || shown[usize::from(level(read()))].get(),
            move || {
                let t = source.get();
                let n = level(style());
                (
                    t.type_scale.get(TypeRole::Caption).text_style(),
                    t.colors.get(ink(n)),
                )
            },
        );
        cx.set_children(root, &[bar, word]);
        cx.bind_layout(root, || LayoutStyle {
            gap: SPACE.xs,
            ..LayoutStyle::default()
        });

        // There is no meter role, so the root is an image with a value. Its parts are hidden, or
        // the word would be read twice.
        cx.bind_semantics(root, move || {
            let n = level(score());
            Semantics {
                role: Role::Image,
                label: Some(label()),
                value: Some(describe(&words[usize::from(n)].get(), n)),
                ..Semantics::default()
            }
        });
        let hidden = || Semantics {
            hidden: true,
            ..Semantics::default()
        };
        cx.bind_semantics(bar, hidden);
        cx.bind_semantics(word, hidden);
        root
    }
}
