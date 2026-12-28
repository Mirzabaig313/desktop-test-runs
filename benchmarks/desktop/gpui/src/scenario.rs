//! The command line and the steps of each scenario (SPEC.md, "Start" and "Scenarios").

use std::io::Write as _;
use std::time::Duration;

/// The quiet time between the first frame and `begin`, so that start-up work is not counted.
pub const SETTLE: Duration = Duration::from_secs(1);
/// The time between `end` and the exit.
pub const LINGER: Duration = Duration::from_secs(1);

/// 10 s in steps of 16 ms.
const SCROLL_STEPS: u32 = 625;
const SCROLL_BY: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Run {
    Rest,
    Scroll,
    Sort,
    Search,
    Live,
}

/// What one step does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Nothing,
    /// The table's scroll position, in points from its top.
    ScrollTo(f32),
    ToggleSort,
    ToggleSearch,
    Tick(u32),
}

impl Run {
    /// How many steps there are and how far apart. Step `n` is due `n` intervals after `begin`,
    /// and `end` one interval after the last step.
    pub fn plan(self) -> (u32, Duration) {
        match self {
            Self::Rest => (1, Duration::from_secs(10)),
            Self::Scroll => (SCROLL_STEPS, Duration::from_millis(16)),
            Self::Sort | Self::Search => (20, Duration::from_millis(250)),
            Self::Live => (100, Duration::from_millis(100)),
        }
    }

    pub fn step(self, n: u32) -> Step {
        match self {
            Self::Rest => Step::Nothing,
            // Down for the first half and up again for the second.
            Self::Scroll => Step::ScrollTo(SCROLL_BY * (n + 1).min(SCROLL_STEPS - 1 - n) as f32),
            Self::Sort => Step::ToggleSort,
            Self::Search => Step::ToggleSearch,
            Self::Live => Step::Tick(n),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub rows: usize,
    /// Without a scenario the app stays open for a person to use.
    pub run: Option<Run>,
    /// `--table all`: every row is a real element.
    pub all_rows: bool,
}

impl Options {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self { rows: 1_000, run: None, all_rows: false };
        for pair in args.chunks(2) {
            let [name, value] = pair else { return Err(format!("{} needs a value", pair[0])) };
            match (name.as_str(), value.as_str()) {
                ("--rows", n) => options.rows = n.parse().map_err(|e| format!("--rows {n}: {e}"))?,
                ("--run", "rest") => options.run = Some(Run::Rest),
                ("--run", "scroll") => options.run = Some(Run::Scroll),
                ("--run", "sort") => options.run = Some(Run::Sort),
                ("--run", "search") => options.run = Some(Run::Search),
                ("--run", "live") => options.run = Some(Run::Live),
                ("--table", "all") => options.all_rows = true,
                ("--table", "virtual") => options.all_rows = false,
                _ => return Err(format!("unknown option {name} {value}")),
            }
        }
        Ok(options)
    }
}

/// Writes one mark to standard output at once.
pub fn mark(name: &str) {
    let mut out = std::io::stdout().lock();
    if let Err(error) = writeln!(out, "{name}").and_then(|()| out.flush()) {
        eprintln!("dashboard: cannot write the mark {name}: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests;
