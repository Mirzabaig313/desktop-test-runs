//! The order of the retention check's frames, and what a check found.
//!
//! First comes a frame cleared to a marker colour. The frames after it are cleared to a filler
//! colour, which differs from the marker, and so does the app's background. So an image that lost
//! the marker cannot pass for one that kept it. Each image is presented before the next is
//! acquired, since an app may hold only a few at once.

use crate::color::Rgba;
use crate::renderer_config::RetentionCheck;

/// The check gives up after this many frames. A driver that hands out its images in turn brings the
/// marker back after as many frames as it has images.
pub(in crate::vulkan) const MAX_RETENTION_FRAMES: u32 = 8;

/// Magenta. Each channel is 0 or 255, which sRGB encodes exactly, and red equals blue, so RGBA and
/// BGRA swapchains hold the same bytes.
pub(super) const MARKER_RGB: [u8; 3] = [255, 0, 255];

/// Green, for an app whose background is [`MARKER_RGB`].
const ALTERNATE_RGB: [u8; 3] = [0, 255, 0];

/// A marker that differs from the app's background.
pub(super) fn marker_clear(app_clear: Rgba) -> Rgba {
    pure_colour(first_other([MARKER_RGB, ALTERNATE_RGB], rgb_of(app_clear)))
}

/// A filler that differs from `marker`.
pub(super) fn filler_clear(marker: Rgba) -> Rgba {
    pure_colour(first_other(
        [FILLER_RGB, FILLER_ALTERNATE_RGB],
        rgb_of(marker),
    ))
}

const FILLER_RGB: [u8; 3] = [0, 0, 255];

/// Yellow, for a marker that is [`FILLER_RGB`].
const FILLER_ALTERNATE_RGB: [u8; 3] = [255, 255, 0];

fn rgb_of(colour: Rgba) -> [u8; 3] {
    [colour.0, colour.1, colour.2]
}

fn first_other(candidates: [[u8; 3]; 2], avoid: [u8; 3]) -> [u8; 3] {
    if candidates[0] == avoid {
        candidates[1]
    } else {
        candidates[0]
    }
}

fn pure_colour(rgb: [u8; 3]) -> Rgba {
    Rgba(rgb[0], rgb[1], rgb[2], 255)
}

/// What a frame of the check does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::vulkan) enum FrameKind {
    /// Draws the app's scene.
    Ordinary,
    /// Clears to the marker's colour.
    Marker,
    /// Clears to the filler's colour.
    Filler,
    /// Copies the image to a buffer, then clears to the filler's colour.
    CopyThenFiller,
    /// Loads the image and draws nothing.
    Hold,
}

impl FrameKind {
    pub(in crate::vulkan) fn draws_scene(self) -> bool {
        self != FrameKind::Hold
    }

    /// Whether the frame needs a copy or a barrier before its render pass.
    pub(in crate::vulkan) fn records_before_pass(self) -> bool {
        matches!(self, FrameKind::CopyThenFiller | FrameKind::Hold)
    }

    /// The other lab passes run only on the app's own frames.
    pub(in crate::vulkan) fn runs_lab_passes(self) -> bool {
        self == FrameKind::Ordinary
    }
}

/// Why a check ended without a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    /// The surface does not allow `TRANSFER_SRC`.
    NoTransferUsage,
    /// The marker's image did not come back in time.
    BoundReached,
    /// A frame failed, a frame began before the marker was presented, or there is no swapchain.
    FrameFailed,
    /// The copy could not be made or read.
    CopyFailed,
    /// The driver did not give the image's handle.
    ImageUnavailable,
    /// The GPU may still write an earlier check's buffer.
    BufferStranded,
}

impl Why {
    /// The reason in the look check's line.
    fn word(self) -> &'static str {
        match self {
            Why::NoTransferUsage => "no_transfer_usage",
            Why::BoundReached => "bound_reached",
            Why::FrameFailed => "frame_failed",
            Why::CopyFailed => "copy_failed",
            Why::ImageUnavailable => "image_unavailable",
            Why::BufferStranded => "buffer_stranded",
        }
    }
}

/// How a check ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    /// The marker's image came back and was copied.
    Copied,
    /// The look check drew `frames` frames after the marker.
    Looked {
        frames: u32,
    },
    Unknown(Why),
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Marker,
    /// The marker was submitted but not presented yet.
    MarkerPresenting {
        image: u32,
    },
    /// The byte check waits for the marker's image.
    Waiting {
        image: u32,
        frames: u32,
    },
    /// The look check holds its images.
    Holding {
        frames: u32,
    },
    Done(Outcome),
}

/// The order of the check on one swapchain.
pub(super) struct Sequence {
    mode: RetentionCheck,
    phase: Phase,
    /// Bit `i` is set when image `i` was drawn since the check began. The look check cannot load an
    /// image that was never drawn, which is still in `UNDEFINED`.
    seen: u64,
}

impl Sequence {
    pub(super) fn new(mode: RetentionCheck) -> Self {
        Self {
            mode,
            phase: Phase::Marker,
            seen: 0,
        }
    }

    /// A check that ends before it begins.
    pub(super) fn refused(mode: RetentionCheck, why: Why) -> Self {
        Self {
            mode,
            phase: Phase::Done(Outcome::Unknown(why)),
            seen: 0,
        }
    }

    pub(super) fn is_running(&self) -> bool {
        !matches!(self.phase, Phase::Done(_))
    }

    /// `None` while the check runs.
    pub(super) fn outcome(&self) -> Option<Outcome> {
        match self.phase {
            Phase::Done(outcome) => Some(outcome),
            _ => None,
        }
    }

    /// Ends the check without a result, unless it has ended already.
    pub(super) fn abandon(&mut self, why: Why) {
        if self.is_running() {
            self.phase = Phase::Done(Outcome::Unknown(why));
        }
    }

    /// The frame just begun could not be set up. This replaces a result that the frame has already
    /// given.
    pub(super) fn fail_setup(&mut self, why: Why) {
        let ended_by_this_frame = matches!(
            self.phase,
            Phase::Done(Outcome::Copied | Outcome::Looked { .. })
        );
        if ended_by_this_frame || self.is_running() {
            self.phase = Phase::Done(Outcome::Unknown(why));
        }
    }

    /// Returns what the frame in `image` does.
    pub(super) fn begin_frame(&mut self, image: u32) -> FrameKind {
        match self.phase {
            Phase::Marker => {
                self.mark_seen(image);
                self.phase = Phase::MarkerPresenting { image };
                FrameKind::Marker
            }
            // The marker was not presented, so the order is broken.
            Phase::MarkerPresenting { .. } => {
                self.abandon(Why::FrameFailed);
                FrameKind::Ordinary
            }
            Phase::Waiting {
                image: marker,
                frames,
            } => self.waiting_frame(marker, frames + 1, image),
            Phase::Holding { frames } => self.holding_frame(frames + 1, image),
            Phase::Done(_) => FrameKind::Ordinary,
        }
    }

    /// The frame just begun was presented.
    pub(super) fn frame_presented(&mut self) {
        if let Phase::MarkerPresenting { image } = self.phase {
            self.phase = match self.mode {
                RetentionCheck::Look => Phase::Holding { frames: 0 },
                RetentionCheck::Bytes => Phase::Waiting { image, frames: 0 },
            };
        }
    }

    /// The next frame of the byte check. `frames` is its number after the marker.
    fn waiting_frame(&mut self, marker: u32, frames: u32, image: u32) -> FrameKind {
        if image == marker {
            self.phase = Phase::Done(Outcome::Copied);
            return FrameKind::CopyThenFiller;
        }
        self.phase = if frames >= MAX_RETENTION_FRAMES {
            Phase::Done(Outcome::Unknown(Why::BoundReached))
        } else {
            Phase::Waiting {
                image: marker,
                frames,
            }
        };
        FrameKind::Filler
    }

    /// The next frame of the look check. An image that was not drawn yet gets the marker first.
    fn holding_frame(&mut self, frames: u32, image: u32) -> FrameKind {
        let kind = if self.was_seen(image) {
            FrameKind::Hold
        } else {
            FrameKind::Marker
        };
        self.mark_seen(image);
        self.phase = if frames >= MAX_RETENTION_FRAMES {
            Phase::Done(Outcome::Looked { frames })
        } else {
            Phase::Holding { frames }
        };
        kind
    }

    fn mark_seen(&mut self, image: u32) {
        if let Some(bit) = 1_u64.checked_shl(image) {
            self.seen |= bit;
        }
    }

    fn was_seen(&self, image: u32) -> bool {
        1_u64
            .checked_shl(image)
            .is_some_and(|bit| self.seen & bit != 0)
    }
}

/// What a check found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reading {
    /// The image still equals the marker.
    Kept,
    /// Some pixels differ from the marker.
    NotKept { differing: u64 },
    /// The byte check has no result.
    Unknown,
    /// The look check drew its frames.
    Looked { frames: u32 },
    /// The look check could not draw all its frames.
    LookUnknown(Why),
}

/// Counts the pixels that differ from `rgb`. An opaque swapchain need not store alpha, so it is not
/// compared.
fn count_differing(bytes: &[u8], rgb: [u8; 3]) -> u64 {
    let differing = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[..3] != rgb);
    differing.count() as u64
}

/// Compares a copied image with the marker. An empty one is unknown, not kept.
pub(super) fn reading_of_bytes(bytes: &[u8], rgb: [u8; 3]) -> Reading {
    if bytes.len() < 4 {
        return Reading::Unknown;
    }
    match count_differing(bytes, rgb) {
        0 => Reading::Kept,
        differing => Reading::NotKept { differing },
    }
}

/// The log line of a check. `usage` is the surface's `supportedUsageFlags`, and `differing` is 0
/// when nothing was compared.
pub(super) fn retention_line(images: u32, usage: u32, reading: Reading) -> String {
    match reading {
        Reading::Looked { frames } => {
            format!("retention look images={images} usage={usage} frames={frames}")
        }
        Reading::LookUnknown(why) => format!(
            "retention look images={images} usage={usage} frames=unknown reason={}",
            why.word()
        ),
        Reading::Kept => format!("retention images={images} usage={usage} kept=1 differing=0"),
        Reading::NotKept { differing } => {
            format!("retention images={images} usage={usage} kept=0 differing={differing}")
        }
        Reading::Unknown => {
            format!("retention images={images} usage={usage} kept=unknown differing=0")
        }
    }
}
