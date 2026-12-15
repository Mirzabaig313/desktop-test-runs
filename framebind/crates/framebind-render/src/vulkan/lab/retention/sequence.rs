//! The retention check's decisions, as pure values: which kind of frame each acquired image gets,
//! when the check ends and with what, how a copied image reads, and the log line. Nothing here
//! touches Vulkan, so every path is tested without a device; the Vulkan side (`super`) consumes
//! these values and records what they say.
//!
//! The check is a short run of frames on one swapchain. The marker is a frame cleared to one pure
//! colour. The frames after it are the check's own filler frames, each an empty scene cleared to
//! another pure colour that is never the marker's ([`filler_clear`]), until the marker's image
//! index is acquired again; the copy frame draws the filler too. The check's frames are never the
//! app's scene, so each is different from the marker by construction, and an image that lost the
//! marker and comes back holding one of them, the app's first frame (the marker's colour is
//! never the app's clear, [`marker_clear`]) or any other content cannot match the marker at every
//! compared pixel, except by garbage that happens to be exactly the marker colour at every pixel.
//! Every frame is presented before the next image is acquired: an app may hold only
//! `imageCount - minImageCount` images at once, so the check never acquires an image it does not
//! present. After the byte check the backend draws the app's scene once more.

use crate::color::Rgba;
use crate::renderer_config::RetentionCheck;

/// The most frames drawn after the marker before the check gives up with `kept=unknown`. A driver
/// that hands the images out in turn returns the marker's image on the frame whose number is the
/// image count, so the bound holds for at most 8 images, and is twice the image count for at most
/// 4. Whether 8 is enough on the Poco is not known: the Poco's `minImageCount` is not recorded,
/// and the swapchain has `max(minImageCount, 2)` images; the `images=` reading of the final
/// phone round decides it.
pub(in crate::vulkan) const MAX_RETENTION_FRAMES: u32 = 8;

/// The marker's colour, straight sRGB: magenta. Each channel is 0 or 255, which the sRGB
/// encoding writes exactly, and red equals blue, so an `R8G8B8A8` and a `B8G8R8A8` swapchain
/// give the same bytes for it.
pub(super) const MARKER_RGB: [u8; 3] = [255, 0, 255];

/// The marker's colour when the app's own background is [`MARKER_RGB`]: green, which has the
/// same two properties.
const ALTERNATE_RGB: [u8; 3] = [0, 255, 0];

/// The marker's clear colour for an app whose frames clear to `app_clear`: [`MARKER_RGB`], or
/// [`ALTERNATE_RGB`] when the app's background is that colour already, so the marker always
/// differs from an empty frame of the app's (the app's first frame is drawn before the check).
/// Opaque.
pub(super) fn marker_clear(app_clear: Rgba) -> Rgba {
    pure_colour(first_other([MARKER_RGB, ALTERNATE_RGB], rgb_of(app_clear)))
}

/// The filler frames' colour for a check whose marker is `marker`: blue, or yellow when the marker
/// is blue, so a filler frame never has the marker's colour. Blue and yellow are neither of the
/// marker's two colours, and each channel is 0 or 255, as theirs are. Opaque.
pub(super) fn filler_clear(marker: Rgba) -> Rgba {
    pure_colour(first_other(
        [FILLER_RGB, FILLER_ALTERNATE_RGB],
        rgb_of(marker),
    ))
}

/// The filler's colour: blue.
const FILLER_RGB: [u8; 3] = [0, 0, 255];

/// The filler's colour when the marker is [`FILLER_RGB`]: yellow.
const FILLER_ALTERNATE_RGB: [u8; 3] = [255, 255, 0];

fn rgb_of(colour: Rgba) -> [u8; 3] {
    [colour.0, colour.1, colour.2]
}

/// The first of `candidates` that is not `avoid`.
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

/// What one frame of the check does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::vulkan) enum FrameKind {
    /// The app's frame, as it is drawn without the check.
    Ordinary,
    /// The marker in place of the app's scene: an empty scene cleared to the marker's colour.
    Marker,
    /// A frame of the byte check between the marker and the copy: an empty scene cleared to the
    /// filler colour ([`filler_clear`]), never the app's scene.
    Filler,
    /// The copy frame: the copy of the acquired image to a host buffer, then the filler.
    CopyThenFiller,
    /// A frame that loads the image and draws nothing (the look check).
    Hold,
}

impl FrameKind {
    /// Whether the frame records draw calls: the look check's `Hold` frame draws nothing. (A
    /// marker or filler frame records them for an empty scene, which draws nothing either.)
    pub(in crate::vulkan) fn draws_scene(self) -> bool {
        self != FrameKind::Hold
    }

    /// Whether the frame records commands of its own into the acquired image before its render
    /// pass: the copy, or the look check's barrier to the load pass's layout.
    pub(in crate::vulkan) fn records_before_pass(self) -> bool {
        matches!(self, FrameKind::CopyThenFiller | FrameKind::Hold)
    }

    /// Whether the lab's replay and readback passes run for the frame: only for the app's own
    /// frames (`Ordinary`: those drawn outside the check, and the one after it), so their numbers
    /// never describe the marker, a filler, a copy or a held frame.
    pub(in crate::vulkan) fn runs_lab_passes(self) -> bool {
        self == FrameKind::Ordinary
    }
}

/// Why a check ended without an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    /// The surface does not allow `TRANSFER_SRC`, so the image cannot be copied.
    NoTransferUsage,
    /// The marker's image did not come back within `MAX_RETENTION_FRAMES` frames.
    BoundReached,
    /// A frame returned an error, or the order of the frames broke (a frame began before the
    /// marker's present went through), or there is no swapchain. A frame that was only skipped
    /// (its fence or image did not come in time) is drawn again, within `MAX_CHECK_DRAWS`.
    FrameFailed,
    /// The copy could not be set up (the buffer or a size bound), or its buffer could not be
    /// read.
    CopyFailed,
    /// The swapchain's image handle could not be had for the frame's commands.
    ImageUnavailable,
    /// An earlier check's copy buffer is still held by the GPU (a wait failed with the device
    /// not idle), so no further check is made.
    BufferStranded,
}

impl Why {
    /// A fixed word for the look check's unknown line.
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
    /// The marker's image came back and was copied; the copy is read after the frame's fence.
    Copied,
    /// The look check drew its frames; `frames` came after the marker.
    Looked { frames: u32 },
    /// No answer, and why.
    Unknown(Why),
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    /// The next frame of the check is the marker.
    Marker,
    /// The marker frame is submitted; its present has not gone through.
    MarkerPresenting {
        image: u32,
    },
    /// The byte check waits for the marker's image; `frames` have come since the marker.
    Waiting {
        image: u32,
        frames: u32,
    },
    /// The look check holds images; `frames` have come since the marker.
    Holding {
        frames: u32,
    },
    Done(Outcome),
}

/// The order of one swapchain's check. One value for each swapchain: a new swapchain replaces it.
pub(super) struct Sequence {
    mode: RetentionCheck,
    phase: Phase,
    /// The images drawn since the marker was; bit `i` is image `i`. An image never drawn is in
    /// `UNDEFINED`, which the look check's `LOAD` frame cannot start from.
    seen: u64,
}

impl Sequence {
    /// A check that starts with the marker.
    pub(super) fn new(mode: RetentionCheck) -> Self {
        Self {
            mode,
            phase: Phase::Marker,
            seen: 0,
        }
    }

    /// A check that ended before it began, for `why`.
    pub(super) fn refused(mode: RetentionCheck, why: Why) -> Self {
        Self {
            mode,
            phase: Phase::Done(Outcome::Unknown(why)),
            seen: 0,
        }
    }

    /// Whether the check still has frames to draw.
    pub(super) fn is_running(&self) -> bool {
        !matches!(self.phase, Phase::Done(_))
    }

    /// How the check ended; `None` while it runs.
    pub(super) fn outcome(&self) -> Option<Outcome> {
        match self.phase {
            Phase::Done(outcome) => Some(outcome),
            _ => None,
        }
    }

    /// Ends the check without an answer, for `why`. The first ending stands.
    pub(super) fn abandon(&mut self, why: Why) {
        if self.is_running() {
            self.phase = Phase::Done(Outcome::Unknown(why));
        }
    }

    /// The commands the frame just begun needs before its render pass could not be set up (the
    /// copy's buffer or the image handle): the frame is drawn as an ordinary one, and the check
    /// ends unknown for `why`, also when the frame had already ended it (`Copied` for the copy
    /// frame, `Looked` for the last held frame).
    pub(super) fn fail_setup(&mut self, why: Why) {
        let ended_by_this_frame = matches!(
            self.phase,
            Phase::Done(Outcome::Copied | Outcome::Looked { .. })
        );
        if ended_by_this_frame || self.is_running() {
            self.phase = Phase::Done(Outcome::Unknown(why));
        }
    }

    /// `image` was acquired for a frame of the check, which is about to be recorded: the kind of
    /// frame to make of it.
    pub(super) fn begin_frame(&mut self, image: u32) -> FrameKind {
        match self.phase {
            Phase::Marker => {
                self.mark_seen(image);
                self.phase = Phase::MarkerPresenting { image };
                FrameKind::Marker
            }
            // A frame began before the marker's present went through: the order is broken.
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

    /// The frame just begun was presented. After the marker's present, the check moves on to the
    /// frames that follow it.
    pub(super) fn frame_presented(&mut self) {
        if let Phase::MarkerPresenting { image } = self.phase {
            self.phase = match self.mode {
                RetentionCheck::Look => Phase::Holding { frames: 0 },
                RetentionCheck::Bytes => Phase::Waiting { image, frames: 0 },
            };
        }
    }

    /// The `frames`th frame after the marker, in the byte check: the copy when the marker's
    /// image is back, the end when the bound is reached, else a filler frame.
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

    /// The `frames`th frame after the marker, in the look check: an image already drawn is held,
    /// one never drawn gets the marker (nothing to load from yet). The check ends after the last.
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

/// What a check found, numbers only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reading {
    /// The returned image equals the marker: the content was kept.
    Kept,
    /// `differing` pixels of the returned image differ from the marker.
    NotKept { differing: u64 },
    /// No answer.
    Unknown,
    /// The look check ended after `frames` frames; nothing was captured.
    Looked { frames: u32 },
    /// The look check ended without drawing all its frames, for `Why`.
    LookUnknown(Why),
}

/// The pixels of `bytes` (4 bytes each, rows packed) that differ from the marker `rgb` in a
/// colour channel. Alpha is not compared: an opaque swapchain need not store it.
fn count_differing(bytes: &[u8], rgb: [u8; 3]) -> u64 {
    let differing = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[..3] != rgb);
    differing.count() as u64
}

/// How an image copied to `bytes` reads against the marker `rgb`. No whole pixel to compare
/// reads [`Reading::Unknown`], never kept.
pub(super) fn reading_of_bytes(bytes: &[u8], rgb: [u8; 3]) -> Reading {
    if bytes.len() < 4 {
        return Reading::Unknown;
    }
    match count_differing(bytes, rgb) {
        0 => Reading::Kept,
        differing => Reading::NotKept { differing },
    }
}

/// The log line of a finished check: fixed keys and numbers only, never a pixel (rule 7, design
/// 10.4). `images` is the swapchain's image count and `usage` the surface's
/// `supportedUsageFlags` as a number. `differing` is 0 when nothing was compared. The look check
/// has its own forms: `retention look images=<n> usage=<flags> frames=<n>`, and, when it did not
/// finish, `retention look images=<n> usage=<flags> frames=unknown reason=<word>`.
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
