//! The sparkline.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutStyle, MAX_POLYLINE_POINTS, Role, Semantics, View, memo,
};
use framebind_widgets::{ColorRole, TextValue, theme_source};

/// The chart's height in dp: part of the design. It holds no text.
const HEIGHT: f32 = 32.0;

/// The line's width in dp. The line keeps half of it from the edges, so its round caps are not
/// clipped.
const STROKE: f32 = 2.0;

/// A small line chart: see [`sparkline`].
pub struct Sparkline {
    values: Rc<dyn Fn() -> Vec<f32>>,
    color: ColorRole,
    label: TextValue,
    no_data: TextValue,
    describe: Describe,
}

/// What a screen reader hears as the value of a chart with values: made from the count, the
/// lowest, the highest and the latest value drawn.
type Describe = Rc<dyn Fn(usize, f32, f32, f32) -> String>;

/// The default value: "1 value, last 3", or "12 values, low 1, high 5, last 3".
fn describe_in_english(count: usize, low: f32, high: f32, last: f32) -> String {
    if count == 1 {
        format!("1 value, last {last}")
    } else {
        format!("{count} values, low {low}, high {high}, last {last}")
    }
}

/// A line chart of `values()`, oldest first, from the lowest value at the bottom to the
/// highest at the top, filling its width.
///
/// - No values draw nothing; a screen reader hears [`Sparkline::no_data`] ("No data").
/// - One value is a dot in the middle; values all equal are a flat line in the middle.
/// - A value that is not finite (NaN, ±∞) is left out, and the line joins its neighbours.
/// - Past [`MAX_POLYLINE_POINTS`] values, only the latest that many are drawn (and read).
///
/// `values` runs in a memo, not in the paint: only when what it reads changes. The chart
/// repaints then, and a steady frame allocates nothing.
///
/// To a screen reader it is one image named by [`Sparkline::label`], whose value gives the
/// count, the range and the latest value ("12 values, low 1, high 5, last 3"; an app in
/// another language passes its own sentence with [`Sparkline::describe`]).
pub fn sparkline(values: impl Fn() -> Vec<f32> + 'static) -> Sparkline {
    Sparkline {
        values: Rc::new(values),
        color: ColorRole::Primary,
        label: TextValue::from("Trend"),
        no_data: TextValue::from("No data"),
        describe: Rc::new(describe_in_english),
    }
}

impl Sparkline {
    /// The line's colour; [`ColorRole::Primary`] by default.
    pub fn color(mut self, role: ColorRole) -> Self {
        self.color = role;
        self
    }

    /// What a screen reader calls the chart; "Trend" by default. A fixed text (`"Weekly
    /// steps"`), a `String`, or a closure that follows the signals it reads.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = label.into();
        self
    }

    /// What a screen reader hears as the value of a chart with no values; "No data" by
    /// default.
    pub fn no_data(mut self, words: impl Into<TextValue>) -> Self {
        self.no_data = words.into();
        self
    }

    /// The sentence a screen reader hears as the value of a chart with values, made from the
    /// count, the lowest, the highest and the latest value drawn, in that order (values left
    /// out or cut are not counted). It runs when the values change, not per frame. By default
    /// "1 value, last 3" or "12 values, low 1, high 5, last 3".
    pub fn describe(mut self, f: impl Fn(usize, f32, f32, f32) -> String + 'static) -> Self {
        self.describe = Rc::new(f);
        self
    }
}

/// The values drawn: finite ones only, the latest [`MAX_POLYLINE_POINTS`] of them, with their
/// range.
#[derive(Clone, Debug, PartialEq)]
struct Series {
    values: Vec<f32>,
    low: f32,
    high: f32,
}

impl Series {
    fn new(mut values: Vec<f32>) -> Series {
        values.retain(|v| v.is_finite());
        let extra = values.len().saturating_sub(MAX_POLYLINE_POINTS);
        values.drain(..extra);
        let low = values.iter().copied().fold(f32::INFINITY, f32::min);
        let high = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        Series { values, low, high }
    }

    /// The numbers a screen reader's value is made of: the count, the range and the latest
    /// value; `None` with no values.
    fn reading(&self) -> Option<(usize, f32, f32, f32)> {
        let last = *self.values.last()?;
        Some((self.values.len(), self.low, self.high, last))
    }
}

impl View for Sparkline {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Sparkline {
            values,
            color,
            label,
            no_data,
            describe,
        } = self;
        let label = label.into_reader();
        let no_data = no_data.into_reader();
        let source = theme_source(cx);
        let series = memo(move || Series::new(values()));
        // The points of the last paint, kept so a steady paint reuses their room.
        let points: RefCell<Vec<(f32, f32)>> = RefCell::default();
        let style = LayoutStyle {
            height: Dimension::Dp(HEIGHT),
            ..LayoutStyle::default()
        };
        let chart = cx.canvas(style, move |p| {
            let ink = source.get().colors.get(color);
            let (w, h) = p.size();
            let inset = STROKE / 2.0;
            let (width, height) = ((w - STROKE).max(0.0), (h - STROKE).max(0.0));
            series.with(|s| {
                let mut points = points.borrow_mut();
                points.clear();
                // In f64, so the range of two huge values of opposite signs stays finite.
                let (low, span) = (f64::from(s.low), f64::from(s.high) - f64::from(s.low));
                let last = s.values.len().saturating_sub(1);
                for (i, &v) in s.values.iter().enumerate() {
                    // One value sits in the middle; so does every value of a flat series.
                    let x = if last == 0 {
                        w / 2.0
                    } else {
                        inset + width * i as f32 / last as f32
                    };
                    let y = if span > 0.0 {
                        let up = ((f64::from(v) - low) / span) as f32;
                        inset + height * (1.0 - up)
                    } else {
                        h / 2.0
                    };
                    points.push((x, y));
                }
                match points.as_slice() {
                    [] => {}
                    // A line of zero length is a dot.
                    [only] => p.line(*only, *only, STROKE, ink),
                    all => p.polyline(all, STROKE, ink),
                }
            });
        });
        cx.bind_semantics(chart, move || Semantics {
            role: Role::Image,
            label: Some(label()),
            // The numbers are copied out of the memo first: the app's closures run after its
            // borrow ends, so one that reads the chart's values reads them while nothing holds it.
            value: Some(match series.with(Series::reading) {
                None => no_data(),
                Some((count, low, high, last)) => describe(count, low, high, last),
            }),
            ..Semantics::default()
        });
        chart
    }
}
