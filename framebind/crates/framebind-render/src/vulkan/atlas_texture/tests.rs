//! What an upload records, on a device whose commands are written down and go nowhere.

use std::cell::RefCell;
use std::ffi::{CStr, c_void};

use ash::vk::Handle;

use super::*;
use crate::backend::TextureUpload;
use crate::upload_plan::plan_uploads;

/// A command as it was recorded.
#[derive(Debug, PartialEq)]
enum Recorded {
    /// The accesses before and after it, and the layouts.
    Barrier(
        (vk::AccessFlags, vk::AccessFlags),
        (vk::ImageLayout, vk::ImageLayout),
    ),
    /// A clear to zero.
    Clear,
    /// The place and the size of each region.
    Copy(Vec<[u32; 4]>),
}

thread_local! {
    static RECORDED: RefCell<Vec<Recorded>> = const { RefCell::new(Vec::new()) };
}

fn note(command: Recorded) {
    RECORDED.with(|list| list.borrow_mut().push(command));
}

unsafe extern "system" fn pipeline_barrier(
    _: vk::CommandBuffer,
    _: vk::PipelineStageFlags,
    _: vk::PipelineStageFlags,
    _: vk::DependencyFlags,
    _: u32,
    _: *const vk::MemoryBarrier<'_>,
    _: u32,
    _: *const vk::BufferMemoryBarrier<'_>,
    count: u32,
    barriers: *const vk::ImageMemoryBarrier<'_>,
) {
    // SAFETY: ash passes the length and the start of one slice.
    for b in unsafe { std::slice::from_raw_parts(barriers, count as usize) } {
        note(Recorded::Barrier(
            (b.src_access_mask, b.dst_access_mask),
            (b.old_layout, b.new_layout),
        ));
    }
}

unsafe extern "system" fn clear_color_image(
    _: vk::CommandBuffer,
    _: vk::Image,
    _: vk::ImageLayout,
    color: *const vk::ClearColorValue,
    _: u32,
    _: *const vk::ImageSubresourceRange,
) {
    // SAFETY: ash passes a reference; every bit pattern is a valid `uint32` form.
    assert_eq!(unsafe { (*color).uint32 }, [0; 4]);
    note(Recorded::Clear);
}

unsafe extern "system" fn copy_buffer_to_image(
    _: vk::CommandBuffer,
    _: vk::Buffer,
    _: vk::Image,
    _: vk::ImageLayout,
    count: u32,
    regions: *const vk::BufferImageCopy,
) {
    // SAFETY: ash passes the length and the start of one slice.
    let regions = unsafe { std::slice::from_raw_parts(regions, count as usize) };
    let place = |r: &vk::BufferImageCopy| {
        let (at, size) = (r.image_offset, r.image_extent);
        [at.x as u32, at.y as u32, size.width, size.height]
    };
    note(Recorded::Copy(regions.iter().map(place).collect()));
}

/// A device with the three commands an upload records; any other panics.
fn recording_device() -> ash::Device {
    let command = |name: &CStr| -> *const c_void {
        match name.to_bytes() {
            b"vkCmdPipelineBarrier" => pipeline_barrier as vk::PFN_vkCmdPipelineBarrier as _,
            b"vkCmdClearColorImage" => clear_color_image as vk::PFN_vkCmdClearColorImage as _,
            b"vkCmdCopyBufferToImage" => {
                copy_buffer_to_image as vk::PFN_vkCmdCopyBufferToImage as _
            }
            _ => std::ptr::null(),
        }
    };
    // SAFETY: each pointer is a function of the type ash loads under that name, and the
    // functions read no handle.
    unsafe { ash::Device::load_with(command, vk::Device::null()) }
}

/// The commands `uploads` record into `texture`, a grey atlas of 8 texels a side.
fn recorded(texture: &mut AtlasTexture, uploads: &[TextureUpload]) -> Vec<Recorded> {
    let plan = plan_uploads(uploads, Atlas::Grey, Some(8), 4096, 0);
    let (cmd, staging) = (vk::CommandBuffer::null(), vk::Buffer::from_raw(1));
    // SAFETY: the device's functions write down what they get and touch no handle.
    unsafe { texture.record_uploads(&recording_device(), cmd, staging, &plan) };
    RECORDED.with(RefCell::take)
}

fn region([x, y, w, h]: [u32; 4]) -> TextureUpload {
    TextureUpload::region(Atlas::Grey, x, y, w, h, vec![7; (w * h) as usize])
}

const WRITE: vk::AccessFlags = vk::AccessFlags::TRANSFER_WRITE;
const TARGET: vk::ImageLayout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
const SAMPLED: vk::ImageLayout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;

/// Puts the writes after it behind those before it.
const BETWEEN_WRITES: Recorded = Recorded::Barrier((WRITE, WRITE), (TARGET, TARGET));

/// The barrier before the first write and the one after the last.
fn start_and_end(from: vk::ImageLayout) -> [Recorded; 2] {
    let none = vk::AccessFlags::empty();
    [
        Recorded::Barrier((none, WRITE), (from, TARGET)),
        Recorded::Barrier((WRITE, vk::AccessFlags::SHADER_READ), (TARGET, SAMPLED)),
    ]
}

/// A resize is followed by a region smaller than the texture, or by none: the texture is zeroed
/// before the first copy either way, and not again.
#[test]
fn a_new_texture_is_zeroed_before_its_first_copy() {
    let mut texture = AtlasTexture::unbacked(false);
    let uploads = [TextureUpload::Resize(8), region([0, 0, 4, 4])];
    let [start, end] = start_and_end(vk::ImageLayout::UNDEFINED);
    let copy = Recorded::Copy(vec![[0, 0, 4, 4]]);
    assert_eq!(
        recorded(&mut texture, &uploads),
        [start, Recorded::Clear, BETWEEN_WRITES, copy, end]
    );
    let [start, end] = start_and_end(SAMPLED);
    let copy = Recorded::Copy(vec![[4, 4, 2, 2]]);
    assert_eq!(
        recorded(&mut texture, &[region([4, 4, 2, 2])]),
        [start, copy, end]
    );
    let [start, end] = start_and_end(vk::ImageLayout::UNDEFINED);
    assert_eq!(
        recorded(
            &mut AtlasTexture::unbacked(false),
            &[TextureUpload::Resize(8)]
        ),
        [start, Recorded::Clear, BETWEEN_WRITES, end]
    );
}

/// A glyph in the free room of the old square goes in a copy of its own, after the square's.
#[test]
fn regions_that_overlap_are_copied_one_after_the_other() {
    let square = [0, 0, 4, 4];
    let (inside, beside) = ([2, 2, 2, 2], [4, 0, 2, 2]);
    let [start, end] = start_and_end(SAMPLED);
    assert_eq!(
        recorded(
            &mut AtlasTexture::unbacked(true),
            &[region(square), region(inside), region(beside)]
        ),
        [
            start,
            Recorded::Copy(vec![square]),
            BETWEEN_WRITES,
            Recorded::Copy(vec![inside, beside]),
            end
        ]
    );
}
