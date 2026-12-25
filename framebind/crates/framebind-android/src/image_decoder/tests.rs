//! The decode's steps against a scripted platform: which calls are made, in which order, and
//! what each refusal answers.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_core::image::{
    DecodeAsk, DecodedImage, ImageError, ImageHeader, MAX_DECODED_IMAGE_BYTES, MAX_SOURCE_SIDE_PX,
};
use framebind_core::plugin::CancelToken;

use super::plan::{
    ALPHA_OPAQUE, BAD_PARAMETER, ERROR, FINISHED, INCOMPLETE, INTERNAL_ERROR, INVALID_CONVERSION,
    INVALID_INPUT, INVALID_SCALE, INVALID_STATE, Plan, SEEK_ERROR, SUCCESS, UNSUPPORTED_FORMAT,
    read_header,
};
use super::{DecoderCalls, decode_picture, picture_header};
use crate::test_support::heap;

/// One call the decode made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    Create,
    Sides,
    Alpha,
    Format,
    ColorSpace,
    Sampled(i32),
    Target(i32, i32),
    Stride,
    Decode { stride: usize, len: usize },
    Delete,
}

/// A platform decoder that answers what the test set, and records every call. Recording
/// allocates nothing, so a test can count the decode's own heap operations.
struct Script {
    create: i32,
    sides: (i32, i32),
    alpha: i32,
    format: i32,
    color_space: i32,
    sampled: Result<(i32, i32), i32>,
    /// The answers of the first and the second `set_target_size`.
    targets: [i32; 2],
    /// The smallest row stride; `None` answers 4 bytes a pixel of the set width.
    stride: Option<usize>,
    decode: i32,
    /// Cancels the token during this call.
    cancel_during: Option<Call>,
    panic_in_decode: bool,
    cancel: CancelToken,
    width: Cell<i32>,
    calls: RefCell<Vec<Call>>,
}

impl Script {
    /// A source of `width` by `height` px every call succeeds on; no sampled size is close.
    fn new(width: i32, height: i32) -> Script {
        Script {
            create: SUCCESS,
            sides: (width, height),
            alpha: 0,
            format: SUCCESS,
            color_space: SUCCESS,
            sampled: Ok((1, 1)),
            targets: [SUCCESS; 2],
            stride: None,
            decode: SUCCESS,
            cancel_during: None,
            panic_in_decode: false,
            cancel: CancelToken::new(),
            width: Cell::new(width),
            calls: RefCell::new(Vec::with_capacity(16)),
        }
    }

    fn record(&self, call: Call) {
        self.calls.borrow_mut().push(call);
        if self.cancel_during == Some(call) {
            self.cancel.cancel();
        }
    }

    fn targets_set(&self) -> Vec<(i32, i32)> {
        let calls = self.calls.borrow();
        calls
            .iter()
            .filter_map(|call| match call {
                Call::Target(width, height) => Some((*width, *height)),
                _ => None,
            })
            .collect()
    }

    fn deletes(&self) -> usize {
        let calls = self.calls.borrow();
        calls.iter().filter(|&&call| call == Call::Delete).count()
    }
}

impl DecoderCalls for Script {
    type Handle<'a> = ();

    fn create<'a>(&self, _encoded: &'a [u8]) -> Result<Self::Handle<'a>, i32> {
        self.record(Call::Create);
        match self.create {
            SUCCESS => Ok(()),
            code => Err(code),
        }
    }

    fn delete(&self, (): Self::Handle<'_>) {
        self.record(Call::Delete);
    }

    fn sides(&self, (): &Self::Handle<'_>) -> (i32, i32) {
        self.record(Call::Sides);
        self.sides
    }

    fn alpha_flags(&self, (): &Self::Handle<'_>) -> i32 {
        self.record(Call::Alpha);
        self.alpha
    }

    fn set_rgba_8888(&self, (): &mut Self::Handle<'_>) -> i32 {
        self.record(Call::Format);
        self.format
    }

    fn set_srgb(&self, (): &mut Self::Handle<'_>) -> i32 {
        self.record(Call::ColorSpace);
        self.color_space
    }

    fn sampled_size(&self, (): &Self::Handle<'_>, sample: i32) -> Result<(i32, i32), i32> {
        self.record(Call::Sampled(sample));
        self.sampled
    }

    fn set_target_size(&self, (): &mut Self::Handle<'_>, width: i32, height: i32) -> i32 {
        let earlier = self.targets_set().len();
        self.record(Call::Target(width, height));
        self.width.set(width);
        self.targets[earlier]
    }

    fn minimum_stride(&self, (): &mut Self::Handle<'_>) -> usize {
        self.record(Call::Stride);
        self.stride
            .unwrap_or(usize::try_from(self.width.get()).expect("a set width is positive") * 4)
    }

    fn decode(&self, (): &mut Self::Handle<'_>, pixels: &mut [u8], stride: usize) -> i32 {
        self.record(Call::Decode {
            stride,
            len: pixels.len(),
        });
        assert!(!self.panic_in_decode, "scripted panic");
        pixels.fill(0x5A);
        self.decode
    }
}

const FILE: &[u8] = b"any bytes";

fn decode(script: &Script, ask_px: u32) -> Result<DecodedImage, ImageError> {
    let ask = DecodeAsk::new(ask_px, ask_px);
    decode_picture(script, FILE, ask, &script.cancel)
}

fn header(script: &Script) -> Result<ImageHeader, ImageError> {
    picture_header(script, FILE, &script.cancel)
}

/// The heap operations of one decode. The token's lock is taken once before the count: the
/// standard library may allocate it at its first use.
fn decode_ops(script: &Script) -> (Result<(), ImageError>, u64) {
    assert!(!script.cancel.is_cancelled());
    let mut result = Ok(());
    let ops = heap::ops_here(|| result = decode(script, 64).map(drop));
    (result, ops)
}

fn sides(image: &DecodedImage) -> (u32, u32) {
    (image.width_px(), image.height_px())
}

/// The target `Plan` makes for a source and an ask, each `(width, height)`.
fn target(source: (i32, i32), ask: (u32, u32)) -> (u32, u32) {
    let source = read_header(source).expect("the source is within the caps");
    let target = Plan::new(source, DecodeAsk::new(ask.0, ask.1)).target();
    (target.width_px(), target.height_px())
}

#[test]
fn a_picture_decodes_in_order() {
    let script = Script::new(40, 30);
    let image = decode(&script, 64).expect("every call succeeds");
    assert_eq!(sides(&image), (40, 30));
    assert!(image.pixels().iter().all(|&byte| byte == 0x5A));
    assert_eq!(
        *script.calls.borrow(),
        [
            Call::Create,
            Call::Sides,
            Call::Alpha,
            Call::Format,
            Call::ColorSpace,
            Call::Stride,
            Call::Decode {
                stride: 160,
                len: 4800
            },
            Call::Delete,
        ]
    );
}

#[test]
fn the_header_reads_the_sides_alone() {
    let script = Script::new(4000, 3000);
    let header = header(&script).expect("the sides are within the caps");
    assert_eq!((header.width_px(), header.height_px()), (4000, 3000));
    assert_eq!(
        *script.calls.borrow(),
        [Call::Create, Call::Sides, Call::Delete]
    );
}

#[test]
fn a_header_side_past_the_cap_is_refused() {
    let past = i32::try_from(MAX_SOURCE_SIDE_PX).expect("the cap fits") + 1;
    let refusals = [
        ((past, 1), ImageError::TooManyPixels),
        ((1, past), ImageError::TooManyPixels),
        ((i32::MAX, i32::MAX), ImageError::TooManyPixels),
        ((0, 10), ImageError::Malformed),
        ((10, 0), ImageError::Malformed),
        ((-1, 10), ImageError::Malformed),
        ((10, i32::MIN), ImageError::Malformed),
    ];
    for ((width, height), refusal) in refusals {
        let script = Script::new(width, height);
        assert_eq!(header(&script), Err(refusal), "{width} by {height}");
        script.calls.borrow_mut().clear();
        assert_eq!(decode(&script, 64).err(), Some(refusal));
        assert_eq!(
            *script.calls.borrow(),
            [Call::Create, Call::Sides, Call::Delete]
        );
    }
}

#[test]
fn the_pixel_count_cap_is_checked_before_allocating() {
    // Each side is within its own cap; together they pass 108,000,000 px.
    let script = Script::new(32_768, 32_768);
    let (refused, ops) = decode_ops(&script);
    assert_eq!(refused, Err(ImageError::TooManyPixels));
    assert_eq!(ops, 0, "a refused header makes no buffer");
    // The cap itself passes.
    assert!(read_header((12_000, 9_000)).is_ok());
    assert!(read_header((12_000, 9_001)).is_err());
}

#[test]
fn a_decode_makes_one_buffer() {
    let (decoded, ops) = decode_ops(&Script::new(40, 30));
    assert_eq!(decoded, Ok(()));
    assert_eq!(ops, 2, "the pixel buffer, made and freed");
}

#[test]
fn the_target_never_scales_up() {
    assert_eq!(target((50, 40), (4096, 4096)), (50, 40));
    let script = Script::new(50, 40);
    assert!(decode(&script, 4096).is_ok());
    assert_eq!(script.targets_set(), []);
}

#[test]
fn the_target_fits_the_ask() {
    assert_eq!(target((4000, 3000), (1024, 1024)), (1024, 768));
    assert_eq!(target((3000, 4000), (1024, 1024)), (768, 1024));
    assert_eq!(target((4000, 3000), (1024, 300)), (400, 300));
    // A side never rounds to nothing.
    assert_eq!(target((32_768, 1), (64, 64)), (64, 1));
    assert_eq!(target((1, 32_768), (64, 64)), (1, 64));
}

#[test]
fn a_target_past_the_byte_cap_shrinks() {
    let (width, height) = target((8000, 6000), (4096, 4096));
    assert_eq!((width, height), (2364, 1773));
    assert!(width as usize * height as usize * 4 <= MAX_DECODED_IMAGE_BYTES);
    assert_eq!(target((8000, 8000), (4096, 4096)), (2048, 2048));
    let script = Script::new(8000, 6000);
    let image = decode(&script, 4096).expect("the shrunk target fits");
    assert_eq!(sides(&image), (2364, 1773));
}

#[test]
fn a_close_sampled_size_is_used() {
    // A quarter of the source is 24 px short of the 1024 by 768 target.
    let script = Script {
        sampled: Ok((1000, 750)),
        ..Script::new(4000, 3000)
    };
    let image = decode(&script, 1024).expect("the sampled size fits");
    assert_eq!(sides(&image), (1000, 750));
    assert!(script.calls.borrow().contains(&Call::Sampled(4)));
    assert_eq!(script.targets_set(), [(1000, 750)]);
}

#[test]
fn the_sampled_size_is_checked_again() {
    // For the 1024 by 768 target: past the ask, no size at all, and a step or more short.
    for answer in [
        (1025, 750),
        (1000, 1025),
        (0, 750),
        (1000, -750),
        (i32::MIN, i32::MAX),
        (960, 768),
        (1024, 704),
    ] {
        let script = Script {
            sampled: Ok(answer),
            ..Script::new(4000, 3000)
        };
        let image = decode(&script, 1024).expect("the target itself fits");
        assert_eq!(sides(&image), (1024, 768), "{answer:?}");
        assert_eq!(script.targets_set(), [(1024, 768)], "{answer:?}");
    }
    // Within the ask and past the byte cap.
    let script = Script {
        sampled: Ok((2400, 1800)),
        ..Script::new(8000, 6000)
    };
    assert!(decode(&script, 4096).is_ok());
    assert_eq!(script.targets_set(), [(2364, 1773)]);
    // Past the source, though within the ask.
    let script = Script {
        sampled: Ok((1010, 1020)),
        ..Script::new(1000, 1030)
    };
    assert!(decode(&script, 1024).is_ok());
    assert_eq!(script.targets_set(), [(994, 1024)]);
}

#[test]
fn a_small_target_is_not_halved() {
    // 50 px is within a step of 64 px, and more than an eighth short of it.
    let script = Script {
        sampled: Ok((50, 50)),
        ..Script::new(100, 100)
    };
    let image = decode(&script, 64).expect("the target fits");
    assert_eq!(sides(&image), (64, 64));
}

#[test]
fn the_stride_is_checked_against_the_minimum() {
    for (stride, refusal) in [
        (160 - 4, ImageError::Platform),
        (160 + 4, ImageError::Platform),
        (0, ImageError::Platform),
        (MAX_DECODED_IMAGE_BYTES, ImageError::TooManyPixels),
        (usize::MAX, ImageError::TooManyPixels),
    ] {
        let script = Script {
            stride: Some(stride),
            ..Script::new(40, 30)
        };
        let (refused, ops) = decode_ops(&script);
        assert_eq!(refused, Err(refusal), "a stride of {stride}");
        assert_eq!(ops, 0, "no buffer is made for a stride of {stride}");
        assert_eq!(script.calls.borrow().last(), Some(&Call::Delete));
    }
}

/// Every failure code, and codes the header does not name, with the error each gives.
const FAILURES: [(i32, ImageError); 14] = [
    (INCOMPLETE, ImageError::Malformed),
    (ERROR, ImageError::Malformed),
    (INVALID_CONVERSION, ImageError::Malformed),
    (INVALID_SCALE, ImageError::Malformed),
    (BAD_PARAMETER, ImageError::Malformed),
    (INVALID_INPUT, ImageError::Malformed),
    (SEEK_ERROR, ImageError::Malformed),
    (INTERNAL_ERROR, ImageError::Platform),
    (UNSUPPORTED_FORMAT, ImageError::Unsupported),
    (FINISHED, ImageError::Malformed),
    (INVALID_STATE, ImageError::Malformed),
    (1, ImageError::Malformed),
    (i32::MIN, ImageError::Malformed),
    (i32::MAX, ImageError::Malformed),
];

#[test]
fn every_result_code_maps_to_an_image_error() {
    for (code, error) in FAILURES {
        let script = Script {
            create: code,
            ..Script::new(40, 30)
        };
        assert_eq!(decode(&script, 64).err(), Some(error), "create: {code}");
        let script = Script {
            decode: code,
            ..Script::new(40, 30)
        };
        assert_eq!(decode(&script, 64).err(), Some(error), "decode: {code}");
    }
}

#[test]
fn an_incomplete_result_is_refused() {
    let script = Script {
        decode: INCOMPLETE,
        ..Script::new(40, 30)
    };
    assert_eq!(decode(&script, 64).err(), Some(ImageError::Malformed));
    assert_eq!(script.deletes(), 1);
}

#[test]
fn a_setter_failure_maps_to_platform() {
    let failing = [
        Script {
            format: INVALID_CONVERSION,
            ..Script::new(400, 300)
        },
        Script {
            color_space: BAD_PARAMETER,
            ..Script::new(400, 300)
        },
        Script {
            sampled: Err(BAD_PARAMETER),
            ..Script::new(400, 300)
        },
        Script {
            targets: [BAD_PARAMETER, SUCCESS],
            ..Script::new(400, 300)
        },
        Script {
            targets: [INVALID_SCALE, BAD_PARAMETER],
            ..Script::new(400, 300)
        },
    ];
    for script in failing {
        assert_eq!(decode(&script, 64).err(), Some(ImageError::Platform));
        let calls = script.calls.borrow();
        assert!(!calls.contains(&Call::Stride), "{calls:?}");
        assert_eq!(calls.last(), Some(&Call::Delete));
    }
}

#[test]
fn an_invalid_scale_retries_once() {
    let refused_once = |sampled, second| Script {
        sampled: Ok(sampled),
        targets: [INVALID_SCALE, second],
        ..Script::new(100, 100)
    };
    // The sampled size, far from the target, is taken only after the refusal.
    let script = refused_once((50, 50), SUCCESS);
    let image = decode(&script, 64).expect("the second size is taken");
    assert_eq!(sides(&image), (50, 50));
    assert_eq!(script.targets_set(), [(64, 64), (50, 50)]);

    let script = refused_once((50, 50), INVALID_SCALE);
    assert_eq!(decode(&script, 64).err(), Some(ImageError::Unsupported));
    assert_eq!(script.targets_set(), [(64, 64), (50, 50)]);

    // A sampled size past the ask is never set.
    let script = refused_once((65, 65), SUCCESS);
    assert_eq!(decode(&script, 64).err(), Some(ImageError::Unsupported));
    assert_eq!(script.targets_set(), [(64, 64)]);

    // The sampled size was the first one set: there is no other to try.
    let script = refused_once((60, 60), SUCCESS);
    assert_eq!(decode(&script, 64).err(), Some(ImageError::Unsupported));
    assert_eq!(script.targets_set(), [(60, 60)]);
}

#[test]
fn an_opaque_header_marks_the_decode() {
    for (alpha, opaque) in [(ALPHA_OPAQUE, true), (0, false), (2, false), (-1, false)] {
        let script = Script {
            alpha,
            ..Script::new(40, 30)
        };
        let image = decode(&script, 64).expect("every call succeeds");
        assert_eq!(image.is_opaque(), opaque, "flags {alpha}");
    }
}

#[test]
fn a_failed_create_needs_no_delete() {
    let script = Script {
        create: INVALID_INPUT,
        ..Script::new(40, 30)
    };
    assert!(decode(&script, 64).is_err());
    assert_eq!(*script.calls.borrow(), [Call::Create]);
}

#[test]
fn a_panic_still_deletes_the_decoder() {
    let script = Script {
        panic_in_decode: true,
        ..Script::new(40, 30)
    };
    assert!(catch_unwind(AssertUnwindSafe(|| decode(&script, 64))).is_err());
    assert_eq!(script.deletes(), 1);
}

#[test]
fn an_empty_file_is_refused() {
    let script = Script::new(40, 30);
    let ask = DecodeAsk::new(64, 64);
    let refused = decode_picture(&script, &[], ask, &script.cancel).err();
    assert_eq!(refused, Some(ImageError::Malformed));
    let refused = picture_header(&script, &[], &script.cancel);
    assert_eq!(refused, Err(ImageError::Malformed));
    assert_eq!(*script.calls.borrow(), []);
}

#[test]
fn a_cancelled_token_stops_the_decode() {
    let script = Script::new(40, 30);
    script.cancel.cancel();
    assert_eq!(decode(&script, 64).err(), Some(ImageError::Cancelled));
    assert_eq!(header(&script), Err(ImageError::Cancelled));
    assert_eq!(*script.calls.borrow(), []);

    // Cancelled during a call: that call ends, and no later step runs.
    let decoding = Call::Decode {
        stride: 160,
        len: 4800,
    };
    for call in [Call::Create, Call::Sides, Call::Stride, decoding] {
        let script = Script {
            cancel_during: Some(call),
            ..Script::new(40, 30)
        };
        assert_eq!(decode(&script, 64).err(), Some(ImageError::Cancelled));
        let calls = script.calls.borrow();
        assert_eq!(calls[calls.len() - 2..], [call, Call::Delete]);
    }
}
