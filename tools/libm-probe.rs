//! Prints the platform's powf and exp results that the reference renderer uses, so that two
//! machines' outputs can be compared: every sRGB step through powf(2.4), and block digests of
//! exp over the range a shadow's gaussian reaches. One line, sections joined by "%0A".

fn fnv(h: u64, bits: u32) -> u64 {
    (h ^ u64::from(bits)).wrapping_mul(0x100_0000_01b3)
}

fn main() {
    let srgb: Vec<String> = (0u32..256)
        .map(|v| {
            let c = v as f32 / 255.0;
            let l = if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
            format!("{:08x}", l.to_bits())
        })
        .collect();
    let mut blocks = Vec::new();
    let mut all = 0xcbf2_9ce4_8422_2325u64;
    for block in 0..40u32 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for i in 0..1024u32 {
            let x = -((block * 1024 + i) as f32) / 1024.0;
            let bits = x.exp().to_bits();
            h = fnv(h, bits);
            all = fnv(all, bits);
        }
        blocks.push(format!("{:016x}", h));
    }
    print!("srgb {}%0Aexp all {:016x}%0Aexp blocks {}", srgb.join(" "), all, blocks.join(" "));
}
