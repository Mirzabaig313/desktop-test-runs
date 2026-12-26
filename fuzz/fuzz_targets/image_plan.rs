#![no_main]

use libfuzzer_sys::fuzz_target;

// A random 32-bit side is almost always past the source's cap, so by default the sides keep
// their high bits only: the source's reach four times its cap of 32,768 px, the ask's and the
// sampled ones' twice theirs of 4,096 px, the signed ones on both sides of 0. With `full` set
// they keep every bit, so `i32::MIN` and `i32::MAX` are tried too. The stride is 64-bit, so a
// stride times the height can pass `usize::MAX` and reach the rows' overflow refusal.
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
