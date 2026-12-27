use super::*;
use crate::backend::wiped_by;
use crate::upload_plan::CopyRegion;
use crate::vulkan::device::HostBuffer;

/// A staging slot over `memory` that took an upload of `bytes` bytes of 0xC3.
///
/// # Safety
/// As [`HostBuffer::over`]: `memory` outlives the returned slot, and nothing reads or writes it
/// except through the slot while the slot lives.
unsafe fn staged_slot(memory: &mut [u8], bytes: usize) -> Staging<HostBuffer> {
    let pixels = vec![0xC3; bytes];
    let region = CopyRegion {
        x: 0,
        y: 0,
        w: bytes as u32,
        h: 1,
        data: &pixels,
        offset: 0,
    };
    let mut slot = Staging::default();
    // SAFETY: the caller's duty is `over`'s.
    let buffer = unsafe { HostBuffer::over(memory) };
    let mut buffer = Some(buffer);
    // SAFETY: no GPU here; the memory stands in for a mapping nothing else reads.
    unsafe {
        slot.stage(bytes as u64, [region].iter(), |b, _, _| {
            *b = buffer.take();
            Ok(())
        })
    }
    .expect("staged");
    slot
}

#[test]
fn the_ring_and_every_slots_last_upload_are_wiped() {
    let mut ring_memory = vec![0xA5_u8; 4096];
    let (mut first, mut second) = (vec![0x5A_u8; 64], vec![0x5A_u8; 64]);
    let wiped = {
        // SAFETY: each memory outlives its buffer or slot, which this block drops before any
        // memory is read.
        let (mut ring, mut slots) = unsafe {
            (
                HostBuffer::over(&mut ring_memory),
                [staged_slot(&mut first, 10), staged_slot(&mut second, 20)],
            )
        };
        wiped_by(|| {
            // SAFETY: no GPU here; the memory stands in for mappings nothing else reads.
            unsafe { wipe_ring_and_staging(&mut ring, slots.iter_mut()) };
        })
    };
    assert_eq!(wiped, 4096 + 10 + 20);
    assert!(ring_memory.iter().all(|&b| b == 0), "the whole ring");
    assert_eq!((&first[..10], &second[..20]), (&[0; 10][..], &[0; 20][..]));
    assert!(first[10..].iter().all(|&b| b == 0x5A), "past the upload");
}

#[test]
fn only_a_texture_an_upload_reached_is_worth_a_clear() {
    let (blank, written) = (AtlasTexture::unbacked(false), AtlasTexture::unbacked(true));
    assert!(!any_holds_pixels([].into_iter()));
    assert!(!any_holds_pixels([&blank].into_iter()));
    assert!(any_holds_pixels([&blank, &written].into_iter()));
}

#[cfg(target_os = "linux")]
mod device {
    use super::*;
    use crate::backend::{Backend, Purge};
    use crate::geometry::Size;
    use crate::glass_scenes::{PAGE, atlas_uploads, every_kind_scene};
    use crate::renderer_config::RendererConfig;
    use crate::vulkan::headless::Headless;

    /// The window shows nothing (`Purge::off_screen`), so the atlases' clear cannot go with a
    /// frame: their glyph pixels leave the GPU all the same, and nothing is presented.
    #[test]
    fn an_off_screen_purge_zeroes_the_atlases() {
        let Some(mut gpu) = Headless::new(Size { w: 64, h: 64 }, &RendererConfig::new()) else {
            return;
        };
        let clears = || vec![TextureUpload::Clear, TextureUpload::ColorClear];
        let shown = gpu.draw(every_kind_scene(), atlas_uploads(), PAGE);
        let before = gpu.backend().presented_frames();
        let purge = Purge {
            uploads: clears(),
            presents: 2,
            off_screen: true,
            ..Purge::default()
        };
        gpu.backend_mut().purge(purge).expect("the purge");
        assert_eq!(gpu.backend().presented_frames(), before);
        // Without the clears that wait, the next frame samples what the purge left.
        assert_eq!(gpu.backend().flow.pending.len(), 2);
        gpu.backend_mut().flow.pending.clear();
        let after = gpu.draw(every_kind_scene(), Vec::new(), PAGE);
        assert!(after.pixels != shown.pixels, "the glyphs are gone");
        let cleared = gpu.draw(every_kind_scene(), clears(), PAGE);
        assert!(after.pixels == cleared.pixels, "every texel is zero");
    }
}
