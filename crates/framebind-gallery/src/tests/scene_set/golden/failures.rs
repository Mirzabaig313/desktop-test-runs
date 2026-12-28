//! Writes the images of frames that fail the golden hashes.

use std::io;
use std::path::PathBuf;

use framebind_render::testing::reference::Image;

use super::measured::Measured;

/// A phone-size image is up to 10 MB, and a changed theme colour fails 160 frames.
pub(super) const MAX_FAILURE_IMAGES: usize = 8;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct FailureImages {
    /// A line per image: the frame's key, and the file or why there is none.
    pub(super) lines: Vec<String>,
    /// The failing frames over the cap.
    pub(super) skipped: usize,
}

impl FailureImages {
    pub(super) fn report(&self) -> Vec<String> {
        let mut report = self.lines.clone();
        if self.skipped > 0 {
            report.push(format!(
                "{} more failing frames have no image: at most {MAX_FAILURE_IMAGES} are written a run",
                self.skipped
            ));
        }
        report
    }
}

/// Writes the images of the first `cap` of `failing`. Frames of the same scene, configuration and
/// theme are drawn in one run: `draw(first, names)` returns the images of `names` in order, and
/// `write(key, image)` saves one.
pub(super) fn write_failure_images(
    failing: &[&Measured],
    cap: usize,
    mut draw: impl FnMut(&Measured, &[&str]) -> Vec<Image>,
    mut write: impl FnMut(&str, &Image) -> io::Result<PathBuf>,
) -> FailureImages {
    let kept = &failing[..failing.len().min(cap)];
    let mut runs: Vec<Vec<&Measured>> = Vec::new();
    for m in kept {
        let same_run = |first: &&Measured| {
            (first.scene, first.config, first.dark) == (m.scene, m.config, m.dark)
        };
        match runs.iter_mut().find(|run| same_run(&run[0])) {
            Some(run) => run.push(m),
            None => runs.push(vec![m]),
        }
    }
    let mut lines = Vec::new();
    for run in &runs {
        let names: Vec<&str> = run.iter().map(|m| m.frame).collect();
        for (m, image) in run.iter().zip(draw(run[0], &names)) {
            let key = m.image_key().join(" | ");
            lines.push(match write(&key, &image) {
                Ok(path) => format!("{key}: image at {}", path.display()),
                Err(e) => format!("{key}: image not written: {e}"),
            });
        }
    }
    FailureImages {
        lines,
        skipped: failing.len() - kept.len(),
    }
}
