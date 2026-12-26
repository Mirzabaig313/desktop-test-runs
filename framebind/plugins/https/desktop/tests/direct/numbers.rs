//! The numbers of one side's requests, and what a difference between two sides means.

/// One request's cost, in ms.
#[derive(Clone, Copy)]
pub struct Cost {
    pub wall: f64,
    /// The process's CPU time, every thread's.
    pub cpu: f64,
}

/// The order statistics of one side's values.
pub struct Summary {
    pub median: f64,
    pub p95: f64,
    pub min: f64,
    pub max: f64,
    /// The distance between the quartiles: the spread a difference is held against.
    pub spread: f64,
}

/// The value at `part` (0 to 1) of `sorted`, by nearest rank.
fn at(sorted: &[f64], part: f64) -> f64 {
    let rank = (part * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn median(sorted: &[f64]) -> f64 {
    let half = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        f64::midpoint(sorted[half - 1], sorted[half])
    } else {
        sorted[half]
    }
}

fn sorted(values: impl IntoIterator<Item = f64>) -> Vec<f64> {
    let mut values: Vec<f64> = values.into_iter().collect();
    values.sort_by(f64::total_cmp);
    values
}

pub fn summary(values: impl IntoIterator<Item = f64>) -> Summary {
    let values = sorted(values);
    Summary {
        median: median(&values),
        p95: at(&values, 0.95),
        min: values[0],
        max: values[values.len() - 1],
        spread: at(&values, 0.75) - at(&values, 0.25),
    }
}

/// Prints one row of a side: `what` and `side`, then the order statistics.
pub fn row(what: &str, side: &str, values: impl IntoIterator<Item = f64>) {
    let s = summary(values);
    println!(
        "| {what} | {side} | {:.2} | {:.2} | {:.2} to {:.2} | {:.2} |",
        s.median, s.p95, s.min, s.max, s.spread
    );
}

/// Prints the median of the pairs' differences, the half less the direct call, and how it stands
/// against the larger spread of the two sides.
pub fn verdict(what: &str, half: &[f64], direct: &[f64]) {
    let difference = median(&sorted(half.iter().zip(direct).map(|(h, d)| h - d)));
    let (h, d) = (
        summary(half.iter().copied()),
        summary(direct.iter().copied()),
    );
    let spread = h.spread.max(d.spread);
    let reads = if difference > spread {
        "behind"
    } else if difference < -spread {
        "ahead"
    } else {
        "level"
    };
    println!(
        "  {what}: half less direct {difference:+.2} ({:+.1} %), spread {spread:.2}: {reads}",
        difference / d.median * 100.0
    );
}
