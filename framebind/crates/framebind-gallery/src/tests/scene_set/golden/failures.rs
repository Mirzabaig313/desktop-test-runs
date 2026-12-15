//! The images of the frames that fail the golden hashes: a few of them, each scene drawn once.

use std::io;
use std::path::PathBuf;

use framebind_render::testing::reference::Image;

use super::measured::Measured;

/// The most images a run writes, in files (a phone-size PPM is up to 10 MB): a change that
/// moves every frame, such as a theme colour, would otherwise write 160 of them.
pub(super) const MAX_FAILURE_IMAGES: usize = 8;

/// What was written for the failing frames.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct FailureImages {
    /// One line per image: the frame's key and where the file is, or why it is not written.
    pub(super) lines: Vec<String>,
    /// The failing frames left without an image, because of the cap.
    pub(super) skipped: usize,
}

impl FailureImages {
    /// The report: the lines, then how many frames got no image.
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

/// Writes the images of the first `cap` of the `failing` frames. The frames of one scene at one
/// configuration in one theme are drawn in one run of the scene: `draw(first, names)` gives the
/// images of the frames of `first`'s scene, configuration and theme called `names`, in that
/// order, and `write(key, image)` puts one image in a file.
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
