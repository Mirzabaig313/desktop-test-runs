#![no_main]

use libfuzzer_sys::fuzz_target;

// A random 32-bit side is almost always over the caps, so the sides are shifted down to about their
// range. With `full` they keep every bit, up to `i32::MIN` and `i32::MAX`. The stride has 64 bits,
// so that stride times height can overflow.
type Input = (bool, (i32, i32), (u32, u32), (i32, i32), u64, i32);

fuzz_target!(|input: Input| {
    let (full, source, ask, sampled, stride, code) = input;
    let signed = |(width, height): (i32, i32), shift: u32| {
        let shift = if full { 0 } else { shift };
        (width >> shift, height >> shift)
    };
    let ask = if full {
        ask
    } else {
        (ask.0 >> 19, ask.1 >> 19)
    };
    framebind_android::fuzz_entry::image_plan(
        signed(source, 14),
        ask,
        signed(sampled, 18),
        usize::try_from(stride).unwrap_or(usize::MAX),
        code,
    );
});
