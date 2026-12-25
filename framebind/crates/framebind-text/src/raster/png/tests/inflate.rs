//! The zlib stream and its DEFLATE blocks: vectors made by zlib, and streams written by hand
//! that break one rule each.

use super::encode::{
    BitWriter, DIST_BASE, DIST_EXTRA, LENGTH_BASE, LENGTH_EXTRA, adler32, canonical,
};
use super::{chunks_of, decoded, grey_raw, grey_rgba, grey_with_stream, png_of};
use crate::raster::png::chunks::ImageData;
use crate::raster::png::inflate::{Output, inflate};
use crate::raster::png::{Checksums, MAX_STRIKE_DEFLATE_BLOCKS, PngError};
use crate::raster::work::Work;

/// The 64 x 32 grey image of the zlib vectors, as the rows zlib compressed: each row's filter
/// byte (0) and its pixels.
fn vector_raw() -> Vec<u8> {
    let mut out = Vec::new();
    for y in 0..32u32 {
        out.push(0);
        for x in 0..64u32 {
            out.push(if (x / 8 + y / 4) % 3 != 0 {
                ((x * x + 3 * y) / 7 % 251) as u8
            } else {
                (y * 37 % 256) as u8
            });
        }
    }
    out
}

/// RGBA of an 8-bit grey image whose rows (each with its filter byte 0) are `raw`.
fn rgba_of_grey_rows(raw: &[u8], w: usize) -> Vec<u8> {
    raw.chunks(w + 1)
        .flat_map(|row| row[1..].iter().flat_map(|&g| [g, g, g, 255]))
        .collect()
}

/// The zlib vectors, by name, as bytes (the `strike_png` fuzz target's seeds use them too).
pub(super) fn vectors() -> [(&'static str, Vec<u8>); 3] {
    [
        ("dynamic", hex(ZLIB_DYNAMIC)),
        ("fixed", hex(ZLIB_FIXED)),
        ("multi", hex(ZLIB_MULTI)),
    ]
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect()
}

/// `zlib.compress(raw, 9)`: one block with Huffman codes of its own.
const ZLIB_DYNAMIC: &str = concat!(
    "78da35d57b58cd771c07f0dfe9d4b975eee7d4a9e8a2d351a7fba19548444a3795299b10aa8d612677e5a1d4",
    "63e5d66d535191678aa1e9994b5b18aa51a31a1965aa4dc9fd3233fcb5cff77cbf9ff79fefe7f9bd9ee7fbfb",
    "7ebedf2fc7b188ade52aaddd681737a3eff8e0293362b02fd9ff5d43d3951b771fbce4c9ecc78e9f8a7d6bcf",
    "d05ba9a35f186760114be52a1b000c46df000062b12f390040cb8dbb4300388c1d1f867d6bcff05ba91300d1",
    "2c12a9426d633f7a8cc1d32f60e2948858ec4b0f1c69f8a9a5b377e8154feee01e10867debede1ff644efe61",
    "dc2a160a3852606a442cf600fc40010b33807d1b05a6713c9e05dfd24a2092c8941a5b00ca58e6a42c59b67a",
    "53eeceb22a005abbfab08f5fb07c734179dd99b6db0fdfc99d01b0b02080506c4d000727d7261600bec8dc4c",
    "80ba533f03807dc2c2150438fbeb1f04304d0780cfb7140020576a7400dc6799939206c0f69d65d500b475f5",
    "610f405641793d0023efe42e00f0f97405b0095add28673d9f25697edaf23559db777d535ddfd8dcd67d0ffb",
    "c4d495598515f5e7aede1979af7019170e8025ac4024f1c0789b8242a6cd8c4f9a9f0e40de2eac47feb1543a",
    "1a03c301c82eac387a0e7b8e7c0f2b90c4b178f88c0b9a3c2d2a3e7941fa8a35d979bbb11f7963a972f40c0a",
    "9f9dfa65f6cecaa34dd8739614b0ce643103d329b01600ec47de5851601105b0e7ccdf8bc4d6fb5860922700",
    "903077610600f97bb07f048093d78419006cd9b5ff5813f65c338b9c8e818100a1e1d109d8ef3b78ecc70b57",
    "6fde7ff4af404d00ecdb7b1f732ad780086e9045ae823120830867098044ecf71d02e0dacdfb8f0170f69a10",
    "817d7bef134ea50740c0a2805d8431180b934c0e6322f6e587be3f7df1daadfec76f851a67efe008ec3bfa9e",
    "f0d4fa8f22392f16851ac600002f729666c4ccc6bebc1680f65bfd4f0070f10e8ec4bea3ef294fed06804008",
    "bf50229529d53676a39c5ddd13583e5df4f9aaf55b771455d41e3ffd4b7bcf00f6494b566fdd5375bcb9e3de",
    "530b8d5b602427a4809c027af7752c04d840813304c03e298d02bf51602667fede5a6ade84d10054b2cc5bbc",
    "1480af8b2b0f03d0717b107b00b6edad3e01c033bed600804844009942450017378f8b2c007cb5711b014e9c",
    "bd0400f6c9e99904387ffd4f020445012026bf40f180c5c714181216193767dee26500141463ffec9dd8c6d5",
    "77521400397bab4f9ec79e138be90ac42c30c9709666d1fb24a7a004fb67ef25b6ae7e21517333d6e414d59c",
    "bc803d001258815ce98b216769e6ac24b84f00282cc1fa39007abf906800728b6a1a2e60cf91ef6105ca8f59",
    "cc47819c66b84f36e5169662fffc8344a7f79f1cfd49c6dadce2830d17b1e736b2686017c920d2b3149f843d",
    "b9d5af5cbff3f7f30fd66600fbcefe1756b6eec1315c158b7917e9248792d38c7dd511faaebc00c0cd141a83",
    "7567ff4b81ce0380cb2c5a3a065e0480c3988c3db9945b08c049ed08807dd7000126c6720f59b43a180300fc",
    "e12c013017fbaa3af22cc0cb0680c1141a8b7dd7c02b81ce0880542a95c9618c6c740e8e3047de5216f37d92",
    "07772ab9d5e15dc17eded2f579a5b5a72e750fbe12da1927c50120834d04c00e6e03004c2c0b3356921b0d2e",
    "65f22cf40e610f407e696d2300af85769e0480ef154ab5c61636618cc1c3279925f5b395ebb2f3777f5b53df",
    "489e8561ec53966ec82f3bdc78b9fbafd7227bcf90384e46012d058c3e592c04d842816602609fb28c02bf53",
    "60d6ffadb911f0",
);

/// `zlib.compressobj(9, DEFLATED, 15, 9, Z_FIXED)`: blocks in the fixed Huffman codes.
const ZLIB_FIXED: &str = concat!(
    "7801636080024e6e3e4111091905154d3d634b7b576f98f8a4d94bd7ef3c7ceee6930f8cbc926ac60e30f1a3",
    "579f7ee391d577645085024e1e3e4151a001aa9a7a2640037c60e293e6000d3872eee653a001526ac68e30f1",
    "a3579f7de391031ae005055c3cfc42a292328aaa5afa2656f66e3e30f1c97396addf75e4fcada71f19f9a4d4",
    "4d1c61e247af3dfbce2b67e0c8900f05100364210638b8f9c0c481066c8018c0043600267e0c628013032323",
    "13330b2b1b0717af80b018d080295010129d945958d9d43d652ed080a3176ec3c4fd63b3ab3a672cdf76ecda",
    "f31f7cf2400398984006b07372830c909253da09054003b28aaa40062cdfb81b68004c3c202e0764c0f6e3d7",
    "4106183a030d60666661031ac027202c0e34e01e14844427030d68ee9e320f68c0b10bb761e24003aa3b67ac",
    "001af0e2079f02d0006666880f809120222e2dafcc0c05a131c9d9c5d5cd3d53e7add8b4e7d8c53b30f1c0f8",
    "dceaae992b769cb8f1e227bf82910bd00016a00f38b8346040c7d0dcc6c9c33f34260568404b0f4cf8c56716",
    "01594d3317a001355d3357ee80893380f4037dc0e50b051aba46e6b64e9efe61b12939c5352dbd30f1175f58",
    "0465b5cc5d82e2f36aba67addc091367608118c05d040560039c210694000d8089bff8c20a31200162004c9c",
    "01ac9f83937b3a140053b205d08080f0b854a001ad7d30f1974003e4b42d5c8106d4f6cc5eb51326ceb0070a",
    "f820c9401564809d8b57004c7cfa82555bf69db87cefe5573621900130f153b75e31082a99b8313c84023e41",
    "6032002544605e021a1008139fbe1068c0c9cbf75e010d90d7b67083899fbaf59a41501968001b14f0036311",
    "980cd480291994190361e23316aedebaffe495fbafbeb10bcbeb58bac1c44fdf7ecd28a46ceacea00d05fc42",
    "c0640034401b94975cbd8360e23316010d3875e5fe6ba0010a3a96ee30f1d3b7df300aa9000d606307062117",
    "0faf8090a884b4bc927a00144426a4e797d5b74f98b968cdd603a7ae3e8089872615d6f7cd5db3e7f49d374c",
    "c22a66ee0cec1003f8200628ab974201c880728801db4006c0c4439321069c8118e0c100d6cfcd038e0419a0",
    "01b3a0202a31036840c7c4598b81069cbef610260e34a0a17fde5aa0016f99455481067070800ce0e5170419",
    "a0a0a2b11f0a8006145434800c58bbfd20d0009878584a11c880bd67ef820c30f7041ac0090a02fe2750a06b",
    "6866e3e8ee1b1295980934a073224cfced0f4e51253d6b4fa0018dfdf3d6ed8589337072427cc00905c0940c",
    "cc4b7e90f2a4b173124cfced4f2e31257d1bcff0d4e2c609f3d7ed8389030de002fa804f400f064079c9c32f",
    "14589e000de89a04137e07344059dfc60b6840d384f9ebf7c1c41940fa813e10088602705600e566607952d9",
    "d4351926feee1797b8b281ad57446a49d3c405ebf7c3c4192aa04018188ba08408c94bfea1307150a97ef8ec",
    "8dc7ef7e71830d80899fbfff9e554cddd29b612e148063119292ed40b919263e7719a45e790f3440c5d0ce1b",
    "267cfefe0736710da00187a04004920cb44106003363184c1c54281f0119c0c023013200267ee101c8002b1f",
    "86e75020220e4c0640030c8079096840384c7cee7250b500acd98006a81adaf9c0c42f3cf8c826ae09348087",
    "8787970f988c44c5a56481e94887070ac0e5490bb04c0595eac07a05261e9551d63279d1c683171f7e6497d0",
    "b4f6051ac00b8c44a00112c0d20068802114c4a5e6824a3460a10caa166e3d8589030d689dbc6813d0804fec",
    "125a200380faf9058484c58091a0a8aaa11b0605f169b9a535adbdd3e6afd804aa169ec1c4a333ca5ba72cde",
    "74e8e2a34f1c925a36be0cbc100344200668ea564301c8805a88017b4006c0c4a33321065c8218e00700adb9",
    "11f0",
);

/// the first 1,000 bytes, a `Z_FULL_FLUSH` (an empty stored block), then the rest: several blocks of two kinds.
const ZLIB_MULTI: &str = concat!(
    "78da34d3494c136118c6f1af0b852e4c690111a48b60112882d02a6054682955014321a00736237850502378",
    "11f0227860d103625a16891c94c5036a5ca8123d482b60821804050cc644b0948b4644bcf94ee77b9fe33f99",
    "5f32997708a1134b1945c8f648edaeb844437a46762ef68e9e7b23ce37d30bdf7ff202c3630c99d85d732b9b",
    "32559289e8e8c43246110a802e2ed108401ef68e5e00c6a717560088883198b0bbe65637656a0072e82432b9",
    "32343c72a72e3ec97820c39a87fd56effd9117e3ef17577ef19888dd461376d7fceadf40f55e13b948c7012a",
    "0ec8b4e66107e02107f07d0076370798098fc71708fd440192c0a0e06d0074d215959c3e7be9cab5b6ce3b00",
    "b86696b0e79755d7b738069eb9e77f6c311a00f87c16f0174b5920421de5a403e05c6d3d0b0c3c7a0900765b",
    "790d0b3c7ffb890592b300100884220098a0e0300096e98a4a2a01686aebec03c03db3841d808616c720009e",
    "2d460b8040c0bd017c8490b01d9a68015d716965755d4353fbedbec1c763ee0f5fb017549c6f68ed1a1c9df8",
    "ecf927d7a6580010c21b0448627109c9a907cd47f38b4bab00686ec7ecf92d0c52c5edb700d0d8da35348a9d",
    "b0cfc31b488ed3c5ee49493d643e967fa2acaaa6aeb1f90676cf8650a18a4fb514565c686ceb1e726227420e",
    "90d6d2f9802c0eb80c0076cf861f079ce200ecc4f77c80586aa7834b4e03c076b2fc0c00d76f625f0340ad4f",
    "cb06e06a7bcfb0133b19a363b833d0b1c0614b8e0dbbfdeef0935713b3cb6b7f444a16c03eb5e8258a28a395",
    "7ca363147006ec21c2bf044001767b3f0093b3cb5e0034fa342bf6a9c575a2880640442787af0867100397cc",
    "fe8c05d81dfd0f9ebe9efcf8d5bbe91fac4948b7627fb7b4ce5346ef3b42f47472259c01007af65fcace2dfc",
    "0f0000ffff35d26b4893511cc7f1a7227771d3e5749b96a573e6654e9d99b69c4617987785dc2c1796da4a25",
    "29cd2b195e504ac9bc6594b4199354c84b0a16e52dedf242b3cda8482dd4d27a91f71751beea7ff69cf37bf9",
    "85e703e739472aa577cff8b87f64fce3dcef3f0cbe8b8f4285b3746276799b9de4a08ab26230982c3687cbb3",
    "7310edde27f688c73b7deee2e5fc921b75f78d9dfd2fc73fcd93ae4ecd2eb9adef1c9cf8babc9d2f0952510c",
    "1ab0a101378f3c3c0414d0c0530490ae4ea3817734104e59beb706802f70dc0340335e524a3a0037eb9b5b01",
    "98f8bc403a00a5b5862e005676d8bb03c06422806bbb0b012e12cf113c00ae149622a0ebd92800a46bcee720",
    "6068f21b0282230060a15f60bb88279307298faa621292523200a8aa277de52fcb41ec1b12014059ada17b88",
    "748ac5a24fc0c29305042b8f85c726685333b28bcaaa1a485ff9c71688fd941189baab65752dddc3a403c086",
    "13d8f07cc902824301506b533301a86e20791500373f652400e5752d3dc3a453e87b3801ef249eef8143a1c7",
    "c3e3d467d232738acaab1b495fdd620bddfc43234fe972cbeb1ff68c904e15e2f1e116f78af77b5b80883835",
    "e90f1ef53c7f35f9e5c7ea96b50520dd34b7b653e0a188a2f478965b04c02f5011068086747d1b00efa717d7",
    "0090c8c3a24836cdad5b093d0118c3b3a79f8114012722e335a4ebdb9ebc788d008a234200e9e679041c8ea6",
    "7ee1d90be11900e01fa838024022e9fa76004cd38beb00b8cbc3a24937cf6f5809bd00e070385c1b78460e42",
    "276778473e1cbc64dda5dce28a5b4d86f6de8137a69925d293d2f32b1a8dbda3530b1b0c9157480c005cb844",
    "00444eceae00c8f192755900d434193a0030cf2c910e4065a3b10f804d86c81b01f0bd2dcf8e2f804b7075f7",
    "9469f0ce5ec8ca2baeacb9dbd2d137f0d63cfb93746d7a41e59dd6beb1a9ef9b4c476f650cc5a5017b1af092",
    "5dc343c0751a184400e9da0c1af84003b1ff01adb911f0",
);

#[test]
fn zlib_vectors_decode() {
    let raw = vector_raw();
    let want = rgba_of_grey_rows(&raw, 64);
    for (name, stream) in vectors() {
        let png = grey_with_stream(64, 32, &stream);
        assert_eq!(decoded(&png, 64, 32).as_deref(), Ok(&want[..]), "{name}");
    }
}

#[test]
fn a_truncated_stream_is_refused() {
    let stream = hex(ZLIB_DYNAMIC);
    // Cut in the header, in the block, and in the Adler-32.
    for cut in [
        1,
        2,
        10,
        stream.len() / 2,
        stream.len() - 3,
        stream.len() - 1,
    ] {
        let png = grey_with_stream(64, 32, &stream[..cut]);
        assert_eq!(
            decoded(&png, 64, 32),
            Err(PngError::Truncated),
            "cut at {cut}"
        );
    }
}

/// A zlib stream around the DEFLATE bits `deflate`, with the Adler-32 of `raw`.
fn zlib_of(deflate: &[u8], raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    out.extend(deflate);
    out.extend(adler32(raw).to_be_bytes());
    out
}

/// One final stored block of `raw`.
fn stored(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![1];
    let len = raw.len() as u16;
    out.extend(len.to_le_bytes());
    out.extend((!len).to_le_bytes());
    out.extend(raw);
    out
}

#[test]
fn a_stream_shorter_than_the_image_is_refused() {
    let raw = grey_raw(2, 2, 6);
    let png = grey_with_stream(2, 3, &zlib_of(&stored(&raw), &raw));
    assert_eq!(decoded(&png, 2, 3), Err(PngError::Short));
}

#[test]
fn a_stream_longer_than_the_image_is_refused() {
    let mut raw = grey_raw(2, 2, 6);
    raw.push(0);
    let png = grey_with_stream(2, 2, &zlib_of(&stored(&raw), &raw));
    assert_eq!(decoded(&png, 2, 2), Err(PngError::Long));
    // The same bytes as literals of a fixed block.
    let mut bits = BitWriter::default();
    bits.bits(1, 1);
    bits.bits(1, 2);
    for &byte in &raw {
        fixed_symbol(&mut bits, u32::from(byte));
    }
    fixed_symbol(&mut bits, 256);
    let png = grey_with_stream(2, 2, &zlib_of(&bits.finish(), &raw));
    assert_eq!(decoded(&png, 2, 2), Err(PngError::Long));
}

/// Literals past the image's end are refused where the inflater reads them two to a lookup and
/// up to three lookups at a time: 400 literals of one bit, enough that the stream holds more
/// than its fast loop's margin when the image is full.
#[test]
fn literals_past_the_image_are_refused() {
    let lit = three_literals();
    let mut bits = BitWriter::default();
    let symbols: Vec<(u8, u32, u32)> = lit.iter().chain(&[0u8]).map(|&l| (l, 0, 0)).collect();
    dynamic_header(&mut bits, lit.len() as u32, 1, &FLAT_CL, &symbols);
    let codes = canonical(&lit);
    for _ in 0..400 {
        bits.code(codes[0], u32::from(lit[0]));
    }
    bits.code(codes[256], u32::from(lit[256]));
    // 7 x 8 grey is 64 bytes of rows: not a whole number of the fast loop's 6 bytes a turn.
    let png = grey_with_stream(7, 8, &zlib_of(&bits.finish(), &[0; 64]));
    assert_eq!(decoded(&png, 7, 8), Err(PngError::Long));
}

/// Literals read two to a lookup decode the same when the image data is split into chunks of
/// one byte, so that pairs of codes cross a chunk's end.
#[test]
fn paired_literals_cross_chunk_ends() {
    let lit = three_literals();
    // 7 x 8 grey: each row's filter byte 0, then pixels 0 and 1 in turn.
    let row = [0, 0, 1, 0, 1, 0, 1, 0];
    let raw: Vec<u8> = row.iter().copied().cycle().take(64).collect();
    let mut bits = BitWriter::default();
    let symbols: Vec<(u8, u32, u32)> = lit.iter().chain(&[0u8]).map(|&l| (l, 0, 0)).collect();
    dynamic_header(&mut bits, lit.len() as u32, 1, &FLAT_CL, &symbols);
    let codes = canonical(&lit);
    for &byte in &raw {
        bits.code(codes[usize::from(byte)], u32::from(lit[usize::from(byte)]));
    }
    bits.code(codes[256], u32::from(lit[256]));
    let png = grey_with_stream(7, 8, &zlib_of(&bits.finish(), &raw));
    let expected = rgba_of_grey_rows(&raw, 7);
    assert_eq!(decoded(&png, 7, 8).as_deref(), Ok(&expected[..]));
    let mut split = Vec::new();
    for (kind, data) in chunks_of(&png) {
        if &kind == b"IDAT" {
            split.extend(data.into_iter().map(|byte| (kind, vec![byte])));
        } else {
            split.push((kind, data));
        }
    }
    assert_eq!(decoded(&png_of(&split), 7, 8).as_deref(), Ok(&expected[..]));
}

/// Short matches whose distance is under 8 but over 4 repeat bytes they write themselves, so
/// they are copied 4 bytes at a time: rows that repeat every 5, 6 and 7 bytes, written as
/// literals for the first period and then matches of 10 bytes that far back (fixed codes).
#[test]
fn short_matches_close_behind_decode() {
    // 4 rows of 209 pixels: 210 bytes a row, a whole number of each period.
    for distance in [5u32, 6, 7] {
        let raw: Vec<u8> = (0..840u32).map(|i| (i % distance * 40) as u8).collect();
        let mut bits = BitWriter::default();
        bits.bits(1, 1);
        bits.bits(1, 2);
        let mut at = 0;
        while at < raw.len() {
            if at < distance as usize || raw.len() - at < 10 {
                fixed_symbol(&mut bits, u32::from(raw[at]));
                at += 1;
                continue;
            }
            // Length 10 is symbol 264; distances 5 and 6 are code 4 (one extra bit), 7 code 5.
            fixed_symbol(&mut bits, 264);
            let (code, extra) = if distance == 7 {
                (5, 0)
            } else {
                (4, distance - 5)
            };
            bits.code(code, 5);
            bits.bits(extra, 1);
            at += 10;
        }
        fixed_symbol(&mut bits, 256);
        let png = grey_with_stream(209, 4, &zlib_of(&bits.finish(), &raw));
        let expected = rgba_of_grey_rows(&raw, 209);
        assert_eq!(
            decoded(&png, 209, 4).as_deref(),
            Ok(&expected[..]),
            "{distance}"
        );
    }
}

/// A match of every length at every distance up to 40 gives the bytes a copy of one byte at a
/// time gives, and so do those after it, which the wide pieces of the copy write over: also at the
/// image's end, where they do not fit.
#[test]
fn matches_of_every_length_and_distance_decode() {
    let lengths = [3..=12u32, 19..=34, 67..=82, 258..=258];
    for d in 1..=40u32 {
        let mut raw: Vec<u8> = (0..40u8).map(|i| i.wrapping_mul(83) >> 1).collect();
        let mut bits = BitWriter::default();
        bits.bits(1, 1);
        bits.bits(1, 2);
        for &byte in &raw {
            fixed_symbol(&mut bits, u32::from(byte));
        }
        for len in lengths.iter().cloned().flatten() {
            fixed_match(&mut bits, &mut raw, len, d);
            fixed_symbol(&mut bits, len % 100);
            raw.push((len % 100) as u8);
        }
        fixed_symbol(&mut bits, 256);
        assert_eq!(inflated(&bits.finish(), &raw), Ok(true), "distance {d}");
    }
}

/// A match that ends at each of the last places before the image's end: the wide copy may write
/// past the match, not past the image.
#[test]
fn matches_near_the_end_stay_inside() {
    for (d, len) in (1..=40u32).flat_map(|d| (3..=34).map(move |len| (d, len))) {
        for after in 0..=16u8 {
            let mut raw: Vec<u8> = (0..40u8).map(|i| i.wrapping_mul(83) >> 1).collect();
            let mut bits = BitWriter::default();
            bits.bits(1, 1);
            bits.bits(1, 2);
            for &byte in &raw {
                fixed_symbol(&mut bits, u32::from(byte));
            }
            fixed_match(&mut bits, &mut raw, len, d);
            for byte in 0..after {
                fixed_symbol(&mut bits, u32::from(byte));
                raw.push(byte);
            }
            fixed_symbol(&mut bits, 256);
            let result = inflated(&bits.finish(), &raw);
            assert_eq!(result, Ok(true), "{len} from {d} back, {after} after");
        }
    }
}

/// A stored block with bytes between two of codes, as an encoder writes where part of an image
/// does not compress: the bits the fast loop holds past those it counts are of the stored block,
/// and are not read as the block's after it.
#[test]
fn a_stored_block_between_codes_decodes() {
    for (first, stored) in (1..=24usize).flat_map(|f| [1, 7, 8, 30, 300].map(|s| (f, s))) {
        let mut raw = Vec::new();
        let mut bits = BitWriter::default();
        bits.bits(0, 1);
        bits.bits(1, 2);
        for i in 0..first {
            raw.push((i * 37 % 256) as u8);
            fixed_symbol(&mut bits, u32::from(raw[i]));
        }
        fixed_symbol(&mut bits, 256);
        bits.bits(0, 3);
        let mut deflate = bits.finish();
        let bytes: Vec<u8> = (0..stored).map(|i| (i * 151 % 251) as u8 | 1).collect();
        deflate.extend((stored as u16).to_le_bytes());
        deflate.extend((!(stored as u16)).to_le_bytes());
        deflate.extend(&bytes);
        raw.extend(&bytes);
        let mut bits = BitWriter::default();
        bits.bits(1, 1);
        bits.bits(1, 2);
        for i in 0..400usize {
            raw.push((i * 59 % 256) as u8);
            fixed_symbol(&mut bits, (i * 59 % 256) as u32);
        }
        fixed_symbol(&mut bits, 256);
        deflate.extend(bits.finish());
        let result = inflated(&deflate, &raw);
        assert_eq!(result, Ok(true), "{first} bytes, then {stored} stored");
    }
}

/// Whether the DEFLATE bits `deflate` give `raw`, in a buffer of its size.
fn inflated(deflate: &[u8], raw: &[u8]) -> Result<bool, PngError> {
    let png = grey_with_stream(1, 1, &zlib_of(deflate, raw));
    let mut rows = vec![0; raw.len()];
    let data = ImageData::new(&png, 8 + 12 + 13);
    inflate(
        data,
        &mut Output::new(&mut rows),
        3,
        Checksums::Verify,
        &Work::unbounded(),
    )?;
    Ok(rows == raw)
}

/// A match of `len` bytes from `distance` back in the fixed codes, and its bytes added to `raw`.
fn fixed_match(bits: &mut BitWriter, raw: &mut Vec<u8>, len: u32, distance: u32) {
    let at = |firsts: &[u16], value: u32| {
        let at = firsts.iter().rposition(|&first| u32::from(first) <= value);
        at.expect("the first is the least")
    };
    let symbol = at(&LENGTH_BASE, len);
    fixed_symbol(bits, 257 + symbol as u32);
    let extra = len - u32::from(LENGTH_BASE[symbol]);
    bits.bits(extra, u32::from(LENGTH_EXTRA[symbol]));
    let symbol = at(&DIST_BASE, distance);
    bits.code(symbol as u32, 5);
    let extra = distance - u32::from(DIST_BASE[symbol]);
    bits.bits(extra, u32::from(DIST_EXTRA[symbol]));
    for _ in 0..len {
        raw.push(raw[raw.len() - distance as usize]);
    }
}

/// Codes of 1 to 13 bits and of DEFLATE's most, 15: those of more bits than one lookup
/// reads decode too, in every place of a turn of the inflater's loop.
#[test]
fn codes_longer_than_a_lookup_decode() {
    // One literal for each length from 1 to 13; three, and the end of block, of 15 bits.
    let mut lit = vec![0u8; 257];
    for (symbol, len) in (1..=13).enumerate() {
        lit[symbol] = len;
    }
    lit[13] = 15;
    lit[14] = 15;
    lit[15] = 15;
    lit[256] = 15;
    let symbols: Vec<(u8, u32, u32)> = lit.iter().chain(&[0u8]).map(|&l| (l, 0, 0)).collect();
    let mut bits = BitWriter::default();
    dynamic_header(&mut bits, 257, 1, &FLAT_CL, &symbols);
    let codes = canonical(&lit);
    // Each symbol before and after each other one, and runs of the longest.
    let pairs = (0..16u8).flat_map(|a| (0..16u8).flat_map(move |b| [a, b]));
    let raw: Vec<u8> = pairs.chain([15; 48]).chain([0, 15].repeat(200)).collect();
    for &byte in &raw {
        bits.code(codes[usize::from(byte)], u32::from(lit[usize::from(byte)]));
    }
    bits.code(codes[256], 15);
    let png = grey_with_stream(1, 1, &zlib_of(&bits.finish(), &raw));
    let mut rows = vec![0; raw.len()];
    let data = ImageData::new(&png, 8 + 12 + 13);
    let mut out = Output::new(&mut rows);
    let result = inflate(data, &mut out, 1, Checksums::Verify, &Work::unbounded());
    assert_eq!(result, Ok(()));
    assert!(rows == raw);
}

/// The fixed code of a literal or length symbol.
fn fixed_symbol(bits: &mut BitWriter, sym: u32) {
    match sym {
        0..=143 => bits.code(0x30 + sym, 8),
        144..=255 => bits.code(0x190 + sym - 144, 9),
        256..=279 => bits.code(sym - 256, 7),
        _ => bits.code(0xC0 + sym - 280, 8),
    }
}

/// A fixed block that inflates to 10 MB: a zero, then 40,000 matches of 258 bytes one back.
/// The inflater stops at the image's size, so the stream's work is cut there.
#[test]
fn a_deflate_bomb_stops_at_the_image_size() {
    let mut bits = BitWriter::default();
    bits.bits(1, 1);
    bits.bits(1, 2);
    fixed_symbol(&mut bits, 0);
    for _ in 0..40_000 {
        fixed_symbol(&mut bits, 285);
        bits.code(0, 5);
    }
    fixed_symbol(&mut bits, 256);
    let stream = zlib_of(&bits.finish(), &[]);
    let png = grey_with_stream(16, 16, &stream);
    assert_eq!(decoded(&png, 16, 16), Err(PngError::Long));
}

#[test]
fn a_corrupt_adler_is_refused() {
    let raw = grey_raw(3, 1, 200);
    let mut stream = zlib_of(&stored(&raw), &raw);
    let png = grey_with_stream(3, 1, &stream);
    assert_eq!(decoded(&png, 3, 1), Ok(grey_rgba(3, 1, 200)));
    let last = stream.len() - 1;
    stream[last] ^= 4;
    let png = grey_with_stream(3, 1, &stream);
    assert_eq!(decoded(&png, 3, 1), Err(PngError::Adler));
}

/// The two header bytes with `cmf` and `flg`, `flg`'s check bits set so the pair is a multiple
/// of 31 unless `bad_check`.
fn header(cmf: u8, flg: u8, bad_check: bool) -> [u8; 2] {
    let flg = flg & 0xE0;
    let rest = (u16::from(cmf) * 256 + u16::from(flg)) % 31;
    let check = if rest == 0 { 0 } else { 31 - rest } as u8;
    [cmf, flg | if bad_check { (check + 1) % 31 } else { check }]
}

#[test]
fn bad_zlib_headers_are_refused() {
    let raw = grey_raw(1, 1, 1);
    let body = stored(&raw);
    let with = |head: [u8; 2]| {
        let mut stream = head.to_vec();
        stream.extend(&body);
        stream.extend(adler32(&raw).to_be_bytes());
        grey_with_stream(1, 1, &stream)
    };
    assert_eq!(
        decoded(&with(header(0x78, 0x80, false)), 1, 1),
        Ok(grey_rgba(1, 1, 1))
    );
    for (cmf, flg, bad_check) in [
        // Method 7, a window over 32 KiB, a preset dictionary, a check that fails.
        (0x77, 0x00, false),
        (0x88, 0x00, false),
        (0x78, 0x20, false),
        (0x78, 0x80, true),
    ] {
        let png = with(header(cmf, flg, bad_check));
        assert_eq!(
            decoded(&png, 1, 1),
            Err(PngError::Deflate),
            "{cmf:x} {flg:x}"
        );
    }
}

/// The bits `write` makes, as the DEFLATE data of a 1 x 1 grey image of 0 (its rows are two
/// zero bytes).
fn block_of(write: impl FnOnce(&mut BitWriter)) -> Vec<u8> {
    let mut bits = BitWriter::default();
    write(&mut bits);
    grey_with_stream(1, 1, &zlib_of(&bits.finish(), &[0, 0]))
}

#[test]
fn bad_blocks_are_refused() {
    // The reserved block type 3.
    let reserved = block_of(|b| b.bits(0b111, 3));
    // A stored block whose length and its complement disagree.
    let mut lengths = vec![1, 2, 0, 0xFD, 0xFF, 0, 0];
    lengths[3] = 0xFC;
    let mut stream = vec![0x78, 0x01];
    stream.extend(&lengths);
    stream.extend(adler32(&[0, 0]).to_be_bytes());
    let stored_mismatch = grey_with_stream(1, 1, &stream);
    // Fixed blocks: the length symbol 286, the distance symbol 30, a distance before the start.
    let fixed = |tail: &dyn Fn(&mut BitWriter)| {
        block_of(|b| {
            b.bits(1, 1);
            b.bits(1, 2);
            tail(b);
        })
    };
    let length_286 = fixed(&|b| fixed_symbol(b, 286));
    let distance_30 = fixed(&|b| {
        fixed_symbol(b, 0);
        fixed_symbol(b, 257);
        b.code(30, 5);
    });
    let too_far = fixed(&|b| {
        fixed_symbol(b, 0);
        fixed_symbol(b, 257);
        b.code(1, 5);
    });
    for (name, png) in [
        ("reserved", reserved),
        ("stored", stored_mismatch),
        ("length 286", length_286),
        ("distance 30", distance_30),
        ("too far", too_far),
    ] {
        assert_eq!(decoded(&png, 1, 1), Err(PngError::Deflate), "{name}");
    }
}

/// A code length code of 4 bits for each of the lengths 0 to 15 (complete: 16 / 16), and none
/// for the repeat symbols.
const FLAT_CL: [u8; 19] = [4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 0, 0, 0];

/// The order the code length code's lengths are sent in.
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// The header of a final dynamic block: `hlit` and `hdist` counts as sent (257 + 5 bits, 1 + 5
/// bits), the code length code `cl`, then `symbols`, each a code length symbol and its extra
/// bits (value, count).
fn dynamic_header(
    bits: &mut BitWriter,
    hlit: u32,
    hdist: u32,
    cl: &[u8; 19],
    symbols: &[(u8, u32, u32)],
) {
    bits.bits(1, 1);
    dynamic_header_body(bits, hlit, hdist, cl, symbols);
}

/// [`dynamic_header`] after its first bit (the last-block flag).
fn dynamic_header_body(
    bits: &mut BitWriter,
    hlit: u32,
    hdist: u32,
    cl: &[u8; 19],
    symbols: &[(u8, u32, u32)],
) {
    bits.bits(2, 2);
    bits.bits(hlit - 257, 5);
    bits.bits(hdist - 1, 5);
    bits.bits(15, 4);
    for &sym in &CL_ORDER {
        bits.bits(u32::from(cl[sym]), 3);
    }
    let codes = canonical(cl);
    for &(sym, extra, count) in symbols {
        bits.code(codes[usize::from(sym)], u32::from(cl[usize::from(sym)]));
        bits.bits(extra, count);
    }
}

/// Literal and length code lengths of 257 symbols: 0 and 1 of 1 and 2 bits, the end of block of
/// 2 bits, the rest none.
fn three_literals() -> Vec<u8> {
    let mut lit = vec![0u8; 257];
    lit[0] = 1;
    lit[1] = 2;
    lit[256] = 2;
    lit
}

/// A dynamic block of `lit` and `dist` lengths sent flat, then `body` written with their codes.
fn flat_dynamic(
    lit: &[u8],
    dist: &[u8],
    body: impl FnOnce(&mut BitWriter, &[u32], &[u32]),
) -> Vec<u8> {
    block_of(|b| {
        let symbols: Vec<(u8, u32, u32)> = lit.iter().chain(dist).map(|&l| (l, 0, 0)).collect();
        dynamic_header(b, lit.len() as u32, dist.len() as u32, &FLAT_CL, &symbols);
        body(b, &canonical(lit), &canonical(dist));
    })
}

/// Two zero pixels and the end of block, in the codes of [`three_literals`].
fn two_zeros(b: &mut BitWriter, lit: &[u32], lengths: &[u8]) {
    b.code(lit[0], u32::from(lengths[0]));
    b.code(lit[0], u32::from(lengths[0]));
    b.code(lit[256], u32::from(lengths[256]));
}

#[test]
fn dynamic_blocks_with_small_codes_decode() {
    let lit = three_literals();
    // No distance code at all, and one distance code of one bit (an incomplete code zlib takes).
    for dist in [vec![0u8], vec![1]] {
        let png = flat_dynamic(&lit, &dist, |b, codes, _| two_zeros(b, codes, &lit));
        assert_eq!(decoded(&png, 1, 1), Ok(grey_rgba(1, 1, 0)), "{dist:?}");
    }
}

#[test]
fn bad_dynamic_codes_are_refused() {
    let lit = three_literals();
    let mut cases = Vec::new();
    // An over-subscribed code: three literal codes of 1 bit.
    let mut over = lit.clone();
    over[256] = 1;
    cases.push((
        "over-subscribed",
        flat_dynamic(&over, &[0], |b, c, _| two_zeros(b, c, &over)),
    ));
    // An incomplete literal code: 0 and the end of block of 2 bits only.
    let mut incomplete = lit.clone();
    incomplete[1] = 0;
    cases.push((
        "incomplete",
        flat_dynamic(&incomplete, &[0], |b, c, _| two_zeros(b, c, &incomplete)),
    ));
    // No end of block code.
    let mut no_end = lit.clone();
    no_end[256] = 0;
    no_end[2] = 2;
    cases.push((
        "no end",
        flat_dynamic(&no_end, &[0], |b, c, _| b.code(c[0], 1)),
    ));
    // An incomplete distance code of two bits per code.
    cases.push((
        "distance",
        flat_dynamic(&lit, &[2, 2], |b, c, _| two_zeros(b, c, &lit)),
    ));
    // 287 literal and length codes, 31 distance codes.
    cases.push((
        "hlit",
        block_of(|b| dynamic_header(b, 287, 1, &FLAT_CL, &[])),
    ));
    cases.push((
        "hdist",
        block_of(|b| dynamic_header(b, 257, 31, &FLAT_CL, &[])),
    ));
    // The repeat symbol first, and zeros past the counts: a code length code of 4 bits for 0 to
    // 14 and 5 bits for 16 and 18.
    let mut rle = [4u8; 19];
    rle[15] = 0;
    rle[17] = 0;
    rle[16] = 5;
    rle[18] = 5;
    cases.push((
        "repeat first",
        block_of(|b| dynamic_header(b, 257, 1, &rle, &[(16, 0, 2)])),
    ));
    // Literal 0 and the end of block of 1 bit, zeros between (138 and 117), then a run of 11
    // zeros from the one distance code on: 10 past the 258 counts.
    let past: Vec<(u8, u32, u32)> =
        vec![(1, 0, 0), (18, 127, 7), (18, 106, 7), (1, 0, 0), (18, 0, 7)];
    cases.push((
        "zeros past",
        block_of(|b| dynamic_header(b, 257, 1, &rle, &past)),
    ));
    // An over-subscribed code length code.
    let mut cl_over = FLAT_CL;
    cl_over[16] = 1;
    cases.push((
        "code length code",
        block_of(|b| dynamic_header(b, 257, 1, &cl_over, &[])),
    ));
    for (name, png) in cases {
        assert_eq!(decoded(&png, 1, 1), Err(PngError::Deflate), "{name}");
    }
}

/// A stream of `empty` stored blocks of no bytes, then one final stored block of `raw`.
fn after_empty_blocks(empty: usize, raw: &[u8]) -> Vec<u8> {
    let mut deflate = Vec::new();
    for _ in 0..empty {
        deflate.extend([0, 0, 0, 0xFF, 0xFF]);
    }
    deflate.extend(stored(raw));
    zlib_of(&deflate, raw)
}

/// 64 blocks, and one more per KiB of rows: a 2 x 2 image (6 bytes of rows) may have 64, a
/// 64 x 64 one (4,160 bytes) 68.
#[test]
fn the_block_bound_holds() {
    use crate::raster::png::EXTRA_BLOCK_EVERY_BYTES;
    for (side, rows_len) in [(2u32, 6usize), (64, 64 * 65)] {
        let raw = grey_raw(side, side, 9);
        assert_eq!(raw.len(), rows_len);
        let bound = MAX_STRIKE_DEFLATE_BLOCKS + rows_len / EXTRA_BLOCK_EVERY_BYTES;
        let at_bound = after_empty_blocks(bound - 1, &raw);
        let png = grey_with_stream(side, side, &at_bound);
        assert_eq!(
            decoded(&png, side, side),
            Ok(grey_rgba(side, side, 9)),
            "{side}"
        );
        let past = after_empty_blocks(bound, &raw);
        let png = grey_with_stream(side, side, &past);
        assert_eq!(
            decoded(&png, side, side),
            Err(PngError::TooManyBlocks),
            "{side}"
        );
    }
}

/// Prints the time of the most work the bounds let one PNG ask for, in an image of the most
/// pixels the decode bound allows (grey, 512 by 409, so 268 blocks): a megabyte of empty fixed
/// blocks and dynamic blocks that each make their codes (both refused at the block bound), and
/// the image all in literals of fixed codes, filtered with Paeth. Run it with
/// `cargo test -p framebind-text --release --lib decode_time_at_the_bounds -- --ignored
/// --nocapture`.
#[test]
#[ignore = "a benchmark: run in release with --nocapture"]
fn decode_time_at_the_bounds() {
    use super::encode::{Deflate, Spec};
    let mut bits = BitWriter::default();
    for _ in 0..800_000 {
        bits.bits(0, 1);
        bits.bits(1, 2);
        fixed_symbol(&mut bits, 256);
    }
    let blocks = grey_with_stream(512, 409, &zlib_of(&bits.finish(), &[]));
    let lit = three_literals();
    let lengths: Vec<(u8, u32, u32)> = lit.iter().chain(&[1u8]).map(|&l| (l, 0, 0)).collect();
    let codes = canonical(&lit);
    let mut bits = BitWriter::default();
    for _ in 0..1_000 {
        bits.bits(0, 1);
        dynamic_header_body(&mut bits, 257, 1, &FLAT_CL, &lengths);
        bits.code(codes[256], u32::from(lit[256]));
    }
    let dynamic = grey_with_stream(512, 409, &zlib_of(&bits.finish(), &[]));
    let rows: Vec<u8> = (0..512u32 * 409)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    let image = super::encode::png(&Spec {
        filters: &[4],
        deflate: Deflate::Fixed,
        ..super::spec(512, 409, 0, 8, &rows)
    });
    let cases = [
        ("empty blocks", &blocks),
        ("dynamic blocks", &dynamic),
        ("largest image", &image),
    ];
    for (name, png) in cases {
        let start = std::time::Instant::now();
        let result = decoded(png, 512, 409).map(|rgba| rgba.len());
        println!(
            "{name}: {} bytes, {:?}, {:?}",
            png.len(),
            start.elapsed(),
            result
        );
    }
}

/// A match may reach no further back than the window the zlib header names (2^(CINFO + 8)
/// bytes), as zlib rules: 257 bytes back is refused in a window of 256 and read in one of 512.
#[test]
fn matches_stay_inside_the_window() {
    // Three rows of 100 pixels, each after its filter byte 0.
    let mut raw: Vec<u8> = (0..300u32).map(|i| (i * 7 % 251) as u8).collect();
    for row in [0, 101, 202] {
        raw[row] = 0;
    }
    for i in 0..3 {
        raw.push(raw[300 + i - 257]);
    }
    let mut bits = BitWriter::default();
    bits.bits(1, 1);
    bits.bits(1, 2);
    for &byte in &raw[..300] {
        fixed_symbol(&mut bits, u32::from(byte));
    }
    // Length 3 (symbol 257), distance 257 (symbol 16, 7 extra bits of 0).
    fixed_symbol(&mut bits, 257);
    bits.code(16, 5);
    bits.bits(0, 7);
    fixed_symbol(&mut bits, 256);
    let deflate = bits.finish();
    let with = |cinfo: u8| {
        let mut stream = header((cinfo << 4) | 8, 0x80, false).to_vec();
        stream.extend(&deflate);
        stream.extend(adler32(&raw).to_be_bytes());
        grey_with_stream(100, 3, &stream)
    };
    let want = rgba_of_grey_rows(&raw, 100);
    assert_eq!(decoded(&with(1), 100, 3).as_deref(), Ok(&want[..]));
    assert_eq!(decoded(&with(0), 100, 3), Err(PngError::Deflate));
}

/// The Adler-32 of 16 lanes equals the byte-by-byte sums of the test writer, across the
/// 5,552-byte blocks, with every byte 255 (the largest sums) and with any length's tail.
#[test]
fn adler32_matches_the_byte_by_byte_sums() {
    use crate::raster::png::inflate;
    let full = vec![255u8; 70_000];
    let mixed: Vec<u8> = (0..13_337u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    for len in (0..40).chain([5551, 5552, 5553, 11_104, 70_000]) {
        assert_eq!(
            inflate::adler32(&full[..len]),
            adler32(&full[..len]),
            "255 x {len}"
        );
    }
    assert_eq!(inflate::adler32(&mixed), adler32(&mixed));
}
