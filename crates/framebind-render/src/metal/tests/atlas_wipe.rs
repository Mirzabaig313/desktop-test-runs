//! The glyph atlases when no frame carries their clear, as with a hidden window or a refused draw.
//! The CPU zeroes them, in the purge or in the drop.

use std::time::Instant;

use objc2::rc::Retained;
use objc2_quartz_core::CAMetalLayer;

use super::super::METAL_WAIT_TIMED_OUT;
use super::super::backend::MetalBackend;
use super::super::flow::{BufferState, NOT_PERMITTED};
use super::super::owed::{self, Texture};
use super::layer::backend_over;
use super::slots::stall_core_slot;
use super::{
    CLEAR, atlas_uploads, holds_pixels, surface, texels_of, with_short_waits, with_told_state,
};
use crate::backend::{
    Atlas, Backend, FramePacket, Purge, RenderBackend, RenderError, TextureUpload,
};
use crate::geometry::Size;
use crate::renderer_config::RendererConfig;
use crate::scene::Scene;

/// A backend whose one frame filled both atlases and is done, and their textures.
fn filled() -> Option<(Retained<CAMetalLayer>, MetalBackend, [Texture; 2])> {
    let size = surface(64);
    let (layer, mut backend) = backend_over(size, size, &RendererConfig::new())?;
    let frame = FramePacket::new(Scene::default(), atlas_uploads(), CLEAR);
    backend.draw(frame).expect("the frame draws");
    backend.core().wait_all_slots().expect("the frame ends");
    let atlases = [Atlas::Grey, Atlas::Color]
        .map(|atlas| backend.core().atlases.texture(atlas).expect("a texture"));
    Some((layer, backend, atlases))
}

/// What the host sends at a lock.
fn lock_purge() -> Purge {
    Purge {
        uploads: vec![TextureUpload::Clear, TextureUpload::ColorClear],
        presents: 2,
        keep_last: true,
        off_screen: false,
    }
}

const NO_AREA: Size = Size { w: 0, h: 0 };

/// Keeps the next frame from the screen and returns the purge to run then.
type Hide = fn(&mut MetalBackend) -> Purge;

#[test]
fn a_purge_without_a_frame_zeroes_the_atlases() {
    let cases: [(&str, Hide); 4] = [
        ("a size without area", |backend| {
            backend.resize(NO_AREA).expect("resized");
            lock_purge()
        }),
        ("no scene to present", |backend| {
            backend.purge(Purge::default()).expect("the scene goes");
            lock_purge()
        }),
        ("no drawable in time", |backend| {
            let deadline = backend.deadline().expect("Metal has a deadline");
            deadline.end_by(Instant::now());
            lock_purge()
        }),
        ("an off-screen purge", |_| Purge {
            off_screen: true,
            ..lock_purge()
        }),
    ];
    for (name, hide) in cases {
        let Some((_layer, mut backend, atlases)) = filled() else {
            return;
        };
        let purge = hide(&mut backend);
        assert!(atlases.iter().all(|a| holds_pixels(a)), "{name}: before");
        backend.purge(purge).expect(name);
        assert_eq!(backend.presented_frames(), 1, "{name}: none more");
        assert!(!atlases.iter().any(|a| holds_pixels(a)), "{name}: after");
    }
}

#[test]
fn a_purge_zeroes_only_what_is_cleared() {
    let Some((_layer, mut backend, [grey, color])) = filled() else {
        return;
    };
    backend.resize(NO_AREA).expect("resized");
    for (uploads, grey_stays) in [(Vec::new(), true), (vec![TextureUpload::Clear], false)] {
        let purge = Purge {
            uploads,
            keep_last: true,
            ..Purge::default()
        };
        backend.purge(purge).expect("the purge runs");
        assert_eq!(holds_pixels(&grey), grey_stays);
        assert!(holds_pixels(&color), "its glyphs are still in use");
    }
}

/// The clear stays queued, so the next frame writes its glyphs into an empty atlas.
#[test]
fn the_next_frame_writes_its_glyphs() {
    let Some((_layer, mut backend, [grey, _])) = filled() else {
        return;
    };
    backend.resize(NO_AREA).expect("resized");
    backend.purge(lock_purge()).expect("the purge runs");
    backend.resize(surface(64)).expect("resized");
    let glyph = TextureUpload::region(Atlas::Grey, 1, 1, 2, 2, vec![0xff; 4]);
    let frame = FramePacket::new(Scene::default(), vec![glyph], CLEAR);
    backend.draw(frame).expect("the frame draws");
    assert_eq!(backend.presented_frames(), 2);
    backend.core().wait_all_slots().expect("the frame ends");
    let mut drawn = texels_of(&grey);
    drawn.retain(|texel| *texel != 0);
    assert_eq!(drawn, [0xff; 4], "the new glyph and no old one");
}

#[test]
fn a_late_frame_keeps_the_atlases_owed() {
    let Some((_layer, mut backend, atlases)) = filled() else {
        return;
    };
    stall_core_slot(backend.core(), 1);
    let purged = with_short_waits(|| backend.purge(lock_purge()));
    assert!(matches!(
        purged,
        Err(RenderError::Device(METAL_WAIT_TIMED_OUT))
    ));
    assert!(atlases.iter().all(|a| holds_pixels(a)), "it may read them");
    let queued = backend.core().flow.pending_mut().len();
    assert_eq!(queued, 2, "both clears still wait");
    with_short_waits(|| drop(backend));
    let kept = "two atlas textures and two instance buffers";
    assert_eq!(owed::waiting(), (2, 2), "{kept}");
}

/// The host drops the backend after a refused frame.
#[test]
fn the_drop_after_a_refusal_zeroes_the_atlases() {
    let Some((_layer, mut backend, atlases)) = filled() else {
        return;
    };
    let refused = BufferState::Failed(NOT_PERMITTED);
    let purged = with_told_state(refused, || {
        let purged = backend.purge(lock_purge());
        drop(backend);
        purged
    });
    assert!(matches!(purged, Err(RenderError::SurfaceLost)));
    assert!(!atlases.iter().any(|a| holds_pixels(a)));
    assert_eq!(owed::waiting(), (0, 0));
}
