//! The password-strength meter.

use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutStyle, PaintRect, Role, Semantics, View,
};
use framebind_widgets::{ColorRole, SPACE, TextValue, TypeRole, theme_source};

/// The highest score [`strength_meter`] shows; a higher one shows as this.
pub const MAX_STRENGTH: u8 = 4;

/// The bar's height in dp: part of the design, as a divider's 1 dp is. The word under it is
/// text, so its height follows the font scale.
const BAR_HEIGHT: f32 = 6.0;

/// The default word for each score, 0 to [`MAX_STRENGTH`]. The paint never reads a word: only
/// the word's text binding and the semantics binding do, when the score changes.
const WORDS: [&str; MAX_STRENGTH as usize + 1] = ["Too weak", "Weak", "Fair", "Good", "Strong"];

/// A password-strength meter: see [`strength_meter`].
pub struct StrengthMeter {
    score: Rc<dyn Fn() -> u8>,
    label: TextValue,
    words: [TextValue; MAX_STRENGTH as usize + 1],
    describe: Describe,
}

/// What a screen reader hears as the meter's value: made from the score's word and the score.
type Describe = Rc<dyn Fn(&str, u8) -> String>;

/// The default value: "Weak, 1 of 4".
fn describe_in_english(word: &str, score: u8) -> String {
    format!("{word}, {score} of {MAX_STRENGTH}")
}

/// A meter of four segments, `score()` of them filled, with the score's word under them. A
/// score over [`MAX_STRENGTH`] shows as `MAX_STRENGTH`. A weak score (1 or 2) fills with
/// `Danger`, a good one (3 or 4) with `Primary`; empty segments are `Outline`.
///
/// To a screen reader it is one image named by [`StrengthMeter::label`] ("Password strength"
/// by default), whose value is the word and the score ("Weak, 1 of 4"; set by
/// [`StrengthMeter::describe`]). The framework has no
/// meter role; an image with a value is what the component contract gives a canvas that means
/// something. The words are [`StrengthMeter::words`]; an app in another language passes its
/// own.
///
/// `score` is read while painting, so it must not allocate: read a signal or a memo.
pub fn strength_meter(score: impl Fn() -> u8 + 'static) -> StrengthMeter {
    StrengthMeter {
        score: Rc::new(score),
        label: TextValue::from("Password strength"),
        words: WORDS.map(TextValue::from),
        describe: Rc::new(describe_in_english),
    }
}

impl StrengthMeter {
    /// What a screen reader calls the meter; "Password strength" by default. A fixed text, a
    /// `String`, or a closure that follows the signals it reads.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = label.into();
        self
    }

    /// The word shown under the bar and read in the value, for each score from 0 to
    /// [`MAX_STRENGTH`]; by default "Too weak", "Weak", "Fair", "Good", "Strong".
    pub fn words(mut self, words: [impl Into<TextValue>; MAX_STRENGTH as usize + 1]) -> Self {
        self.words = words.map(Into::into);
        self
    }

    /// The sentence a screen reader hears as the meter's value, made from the score's word
    /// and the score held to 0..=[`MAX_STRENGTH`]. It runs when the score changes, not per
    /// frame. By default "Weak, 1 of 4".
    pub fn describe(mut self, f: impl Fn(&str, u8) -> String + 'static) -> Self {
        self.describe = Rc::new(f);
        self
    }
}

/// `score` held to 0..=[`MAX_STRENGTH`].
fn level(score: u8) -> u8 {
    score.min(MAX_STRENGTH)
}

/// The colour role filled segments and the word take at `level`.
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

        // The bar: four segments with gaps of the smallest spacing step.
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

        // The word: a text element, so its height follows the font scale and bold text.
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

        // Meaning: one image with the level as its value; the bar and the word are not read
        // on their own.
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
