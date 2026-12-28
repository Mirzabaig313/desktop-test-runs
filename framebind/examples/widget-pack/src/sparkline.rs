//! A small line chart.

use std::cell::RefCell;

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutStyle, MAX_POLYLINE_POINTS, Role, Semantics, View, memo,
};
use framebind_widgets::{ColorRole, TextValue, theme_source};

/// In dp.
const HEIGHT: f32 = 32.0;

/// The line's width in dp. The line stays half of it inside the edges, so its round caps are not
/// clipped.
const STROKE: f32 = 2.0;

/// The view that [`sparkline`] makes.
pub struct Sparkline {
    values: Box<dyn Fn() -> Vec<f32>>,
    color: ColorRole,
    label: TextValue,
    no_data: TextValue,
    describe: Describe,
}

/// Makes the accessibility value from the count and the lowest, the highest and the latest value.
type Describe = Box<dyn Fn(usize, f32, f32, f32) -> String>;

fn describe_in_english(count: usize, low: f32, high: f32, last: f32) -> String {
    if count == 1 {
        format!("1 value, last {last}")
    } else {
        format!("{count} values, low {low}, high {high}, last {last}")
    }
}

/// A line chart of `values()`, oldest first, that fills its width.
///
/// - No values draw nothing.
/// - One value is a dot in the middle, and equal values are a flat line in the middle.
/// - NaN and infinite values are left out.
/// - Only the latest [`MAX_POLYLINE_POINTS`] values are drawn.
///
/// `values` runs in a memo, so only when a signal it reads changes. A screen reader reads one
/// image, such as "Trend, 12 values, low 1, high 5, last 3".
pub fn sparkline(values: impl Fn() -> Vec<f32> + 'static) -> Sparkline {
    Sparkline {
        values: Box::new(values),
        color: ColorRole::Primary,
        label: TextValue::from("Trend"),
        no_data: TextValue::from("No data"),
        describe: Box::new(describe_in_english),
    }
}

impl Sparkline {
    /// The line's colour. [`ColorRole::Primary`] by default.
    pub fn color(mut self, role: ColorRole) -> Self {
        self.color = role;
        self
    }

    /// What a screen reader calls the chart: a fixed text or a closure that reads signals. "Trend"
    /// by default.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = label.into();
        self
    }

    /// What a screen reader reads for a chart without values. "No data" by default.
    pub fn no_data(mut self, words: impl Into<TextValue>) -> Self {
        self.no_data = words.into();
        self
    }

    /// Makes the value that a screen reader reads from the count and the lowest, the highest and
    /// the latest of the drawn values, in that order. "12 values, low 1, high 5, last 3" by
    /// default. It runs when the values change, not on every frame.
    pub fn describe(mut self, f: impl Fn(usize, f32, f32, f32) -> String + 'static) -> Self {
        self.describe = Box::new(f);
        self
    }
}

/// The values to draw and their range.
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

    /// The count, the lowest, the highest and the latest value.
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
        // Kept between paints, so a steady paint allocates nothing.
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
                // In `f64`, so the span of two huge values of opposite signs is finite.
                let (low, span) = (f64::from(s.low), f64::from(s.high) - f64::from(s.low));
                let last = s.values.len().saturating_sub(1);
                for (i, &v) in s.values.iter().enumerate() {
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
                    [only] => p.line(*only, *only, STROKE, ink),
                    all => p.polyline(all, STROKE, ink),
                }
            });
        });
        cx.bind_semantics(chart, move || Semantics {
            role: Role::Image,
            label: Some(label()),
            // `describe` runs after the memo's borrow ends, so it may read the same values.
            value: Some(match series.with(Series::reading) {
                None => no_data(),
                Some((count, low, high, last)) => describe(count, low, high, last),
            }),
            ..Semantics::default()
        });
        chart
    }
}
