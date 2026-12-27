//! The seeds of the fuzz target `image_decode`: a small file of each kind, whole and hostile, each
//! behind the byte that names its format and an ask.

use super::files::{
    ADOBE_PLAIN, Coefficients, GifFrame, Jpeg, RandomLossless, Scans, WebPKind, anmf, costly_lossy,
    exif, gif, ihdr, jpeg, lossless_with_groups, lossy_with_claim, noise, png, png_of,
    put_deep_code, riff, stored_zlib, unfiltered, vp8x, webp, webp_chunk, zeros_zlib,
};
use super::refusals::whole_files;
use super::{color, decode, whole};
use framebind_core::image::ImageError;

/// The formats in the order the target numbers them.
const FORMATS: [&str; 4] = ["png", "jpeg", "webp", "gif"];

fn small_pngs() -> Vec<(&'static str, Vec<u8>)> {
    let mut profile = b"P3\0\0".to_vec();
    profile.extend(stored_zlib(&color::display_p3()));
    let samples = noise(9 * 5 * 2);
    vec![
        ("png grey", png((9, 5), 1, &noise(45))),
        ("png grey alpha", png((9, 5), 2, &samples)),
        (
            "png palette",
            png_of(&[
                (b"IHDR", &ihdr((5, 2), 2, 3, true)),
                (b"PLTE", &[1, 2, 3, 200, 100, 0, 9, 9, 9]),
                (b"tRNS", &[255, 0]),
                (b"IDAT", &stored_zlib(&[0; 14])),
            ]),
        ),
        (
            "png 16 bits",
            png_of(&[
                (b"IHDR", &ihdr((5, 3), 16, 2, false)),
                (b"eXIf", &exif(5)),
                (b"iCCP", &profile),
                (b"IDAT", &stored_zlib(&unfiltered(&noise(90), 30))),
            ]),
        ),
        (
            "png zeros",
            png_of(&[
                (b"IHDR", &ihdr((900, 700), 8, 6, false)),
                (b"IDAT", &zeros_zlib(3_000_000)),
            ]),
        ),
    ]
}

fn small_jpegs() -> Vec<(&'static str, Vec<u8>)> {
    macro_rules! apple_picture {
        ($name:literal) => {
            include_bytes!(concat!(
                "../../../framebind-apple/src/image_decoder/fixtures/",
                $name
            ))
            .to_vec()
        };
    }
    let mut segments = b"Exif\0\0".to_vec();
    segments.extend(exif(7));
    let mut profile = b"ICC_PROFILE\0\x01\x01".to_vec();
    profile.extend(color::display_p3());
    let color = |x: usize, y: usize| [x as u8 * 70, y as u8 * 90, 30];
    let sampled = |components: &[(u8, u8)], scans| {
        Jpeg {
            sides: (37, 30),
            components,
            scans,
            segments: &[(0xe1, &segments), (0xe2, &profile)],
        }
        .file(|component, x, y| (component * 40 + x * 20 + y * 30) as u8)
    };
    vec![
        ("jpeg opaque", apple_picture!("opaque.jpg")),
        ("jpeg rotated", apple_picture!("rotated.jpg")),
        ("jpeg plain", jpeg((20, 12), Scans::Together, color)),
        (
            "jpeg halved",
            sampled(&[(2, 2), (1, 1), (1, 1)], Scans::Together),
        ),
        ("jpeg grey", sampled(&[(1, 1)], Scans::Progressive)),
        (
            "jpeg halved, progressive",
            sampled(&[(2, 1), (1, 1), (1, 1)], Scans::Progressive),
        ),
        ("jpeg odd", sampled(&[(1, 2), (4, 1), (2, 2)], Scans::Apart)),
        (
            "jpeg ink",
            Jpeg {
                sides: (17, 9),
                components: &[(1, 1); 4],
                scans: Scans::Progressive,
                segments: &[ADOBE_PLAIN],
            }
            .file(|component, x, _| (component * 60 + x) as u8),
        ),
    ]
}

fn small_webps() -> Vec<(&'static str, Vec<u8>)> {
    let rgba = noise(12 * 7 * 4);
    let flat = [9, 80, 200, 255].repeat(60 * 50);
    let lossless = webp((12, 7), WebPKind::Lossless, &rgba);
    let lossy = webp((12, 7), WebPKind::Lossy, &rgba);
    let frame = |kind, file: &[u8]| {
        let data = webp_chunk(file, kind);
        anmf((2, 2), (12, 7), &[(kind, &data)])
    };
    let groups = lossless_with_groups((700, 600), 3, |bits| put_deep_code(bits, 15));
    vec![
        ("webp lossless", lossless.clone()),
        ("webp flat", webp((60, 50), WebPKind::Lossless, &flat)),
        ("webp lossy", lossy.clone()),
        (
            "webp lossy, opaque",
            webp((12, 7), WebPKind::Lossy, &rgba[..252]),
        ),
        ("webp groups", riff(&[(b"VP8L", &groups)])),
        ("webp ones", costly_lossy((50, 40), Coefficients::One)),
        (
            "webp costly",
            costly_lossy((300, 200), Coefficients::Largest),
        ),
        (
            "webp claim",
            riff(&[(b"VP8 ", &lossy_with_claim(0xff_ffff))]),
        ),
        (
            "webp animated",
            riff(&[
                (b"VP8X", &vp8x(0x02, (20, 20))),
                (b"ANMF", &frame(b"VP8L", &lossless)),
            ]),
        ),
        (
            "webp animated, lossy",
            riff(&[
                (b"VP8X", &vp8x(0x2a, (20, 20))),
                (b"ICCP", &color::display_p3()),
                (b"ANMF", &frame(b"VP8 ", &lossy)),
                (b"EXIF", &exif(8)),
            ]),
        ),
    ]
}

fn small_gifs() -> Vec<(&'static str, Vec<u8>)> {
    let numbers: Vec<u8> = noise(11 * 9).iter().map(|level| level % 5).collect();
    let frame = GifFrame {
        place: (2, 1),
        sides: (11, 9),
        numbers: &numbers,
        transparent: Some(3),
        interlaced: false,
    };
    let rows = GifFrame {
        interlaced: true,
        ..frame
    };
    let palette = noise(8 * 3);
    vec![
        ("gif small", gif((14, 9), &palette, &[frame, rows])),
        ("gif small, interlaced", gif((14, 12), &palette, &[rows])),
    ]
}

/// Each seed is answered as a file from outside is. With `IMAGE_DECODE_FUZZ_SEEDS` set, the seeds
/// are written into that folder, in a folder for each format.
#[test]
fn decode_fuzz_seeds_are_answered_and_written() {
    let folder = std::env::var_os("IMAGE_DECODE_FUZZ_SEEDS").map(std::path::PathBuf::from);
    let mut files = whole_files();
    files.extend(small_pngs());
    files.extend(small_jpegs());
    files.extend(small_webps());
    files.extend(small_gifs());
    let random: Vec<String> = (1..=8).map(|seed| format!("webp random {seed}")).collect();
    for (seed, name) in (1..).zip(&random) {
        let picture = RandomLossless::new(seed);
        files.push((name, riff(&[(b"VP8L", &picture.data)])));
    }
    for (name, file) in files {
        let answer = decode(&file, whole());
        assert!(
            matches!(answer, Ok(_) | Err(ImageError::Malformed)),
            "{name}: {answer:?}"
        );
        let format = FORMATS
            .iter()
            .position(|format| name.contains(format))
            .expect("a format");
        let Some(folder) = folder.as_ref().map(|folder| folder.join(FORMATS[format])) else {
            continue;
        };
        std::fs::create_dir_all(&folder).expect("make the folder");
        for ask in [0, 1] {
            let mut seed = vec![format as u8 | ask << 2];
            seed.extend(&file);
            let name = format!("{}-{ask}", name.replace([' ', ','], "-"));
            std::fs::write(folder.join(name), seed).expect("write a seed");
        }
    }
}
