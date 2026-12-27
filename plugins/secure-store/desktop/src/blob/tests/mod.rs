//! The bytes of a secret's file: the fixed vector, each damage, and what a newer app wrote. The
//! stand-in encrypts here; Windows' own encryption is in `win32`'s tests.

use std::sync::Mutex;

use framebind_plugin_secure_store::platform::ErrorCode;
use framebind_plugin_secure_store::{MAX_SECRET_BYTES, Secret};
use framebind_test::free_spy::watch;
use framebind_test::wire_vectors::{hex_bytes, hex_field, hex_text};
use zeroize::Zeroizing;

use super::stand_in::StandIn;
use super::{Kind, MAX_BLOB_FILE_BYTES, Owner, Protector, basic, codes, open, seal};

/// The digest that the fixed vector is worked out with.
#[path = "../../../../../../crates/framebind-render/tests/d3d_shaders/sha256.rs"]
mod sha256;

pub(crate) const VECTORS: &str = include_str!("../../../blob-vectors.txt");

/// Whose secret the vectors hold.
pub(crate) const OWNER: Owner<'static> = Owner {
    app: "com.example.app",
    name: "token",
};

/// The secret in the vectors.
pub(crate) fn vector_secret() -> Vec<u8> {
    (0..16).collect()
}

/// The bytes of the fixed line `name`.
pub(crate) fn fixed(name: &str) -> Vec<u8> {
    let start = format!("{name} => ");
    let mut lines = VECTORS.lines().filter_map(|line| line.strip_prefix(&start));
    let hex = lines.next().expect("the line is there");
    assert_eq!(lines.next(), None, "one line of {name}");
    hex_bytes(hex).expect("hex")
}

/// The files of the vectors: the name, the bytes, and the error of a refused one.
fn files() -> Vec<(&'static str, Vec<u8>, Option<&'static str>)> {
    let (_, files) = VECTORS.split_once("\n# files\n").expect("the section");
    let lines = files
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    lines
        .map(|line| {
            let mut parts = line.split(" => ");
            let name = parts.next().expect("a name");
            let bytes = hex_field(parts.next().expect("hex")).expect("hex");
            (name, bytes, parts.next())
        })
        .collect()
}

fn secret(bytes: &[u8]) -> Secret {
    Secret::new(bytes.to_vec().into())
}

/// A file of `bytes` for [`OWNER`].
fn sealed(bytes: &[u8]) -> Vec<u8> {
    seal(&StandIn, OWNER, &secret(bytes)).expect("it is sealed")
}

fn opened(file: &[u8]) -> Result<Vec<u8>, ErrorCode> {
    open(&StandIn, OWNER, file).map(|secret| secret.expose().to_vec())
}

/// The stand-in with the real SHA-256, which notes the plain bytes and the entropy it is given.
#[derive(Default)]
struct Noting(Mutex<Vec<(Vec<u8>, Vec<u8>)>>);

impl Protector for Noting {
    fn protect(&self, plain: &[u8], entropy: &[u8]) -> Result<Vec<u8>, u32> {
        let mut noted = self.0.lock().expect("nothing panics under the lock");
        noted.push((plain.to_vec(), entropy.to_vec()));
        StandIn.protect(plain, entropy)
    }

    fn unprotect(&self, sealed: &[u8], entropy: &[u8]) -> Result<Zeroizing<Vec<u8>>, u32> {
        StandIn.unprotect(sealed, entropy)
    }

    fn sha256(&self, bytes: &[u8]) -> Result<Zeroizing<[u8; 32]>, u32> {
        let digest = hex_bytes(&sha256::sha256_hex(bytes)).expect("hex");
        let digest: [u8; 32] = digest.try_into().expect("32 bytes");
        Ok(Zeroizing::new(digest))
    }
}

#[test]
fn the_fixed_vector_is_written_and_read() {
    let bytes = vector_secret();
    let entropy = basic::entropy(OWNER).expect("short");
    assert_eq!(hex_text(&entropy), hex_text(&fixed("entropy")));
    let input = basic::digest_input(OWNER, &bytes).expect("short");
    assert_eq!(hex_text(&input), hex_text(&fixed("digest-input")));

    let protector = Noting::default();
    let digest = basic::digest(&protector, OWNER, &bytes).expect("a digest");
    assert_eq!(hex_text(digest.as_slice()), hex_text(&fixed("digest")));
    let file = seal(&protector, OWNER, &secret(&bytes)).expect("it is sealed");
    let given = protector.0.lock().expect("nothing panicked").clone();
    assert_eq!(given, [(fixed("plain"), fixed("entropy"))]);

    // The file from the words of the format: 01, 01, the length, and what the encryption gave.
    let body = StandIn
        .protect(&fixed("plain"), &fixed("entropy"))
        .expect("sealed");
    let len = u32::try_from(body.len()).expect("short").to_le_bytes();
    assert_eq!(file, [&[1, 1], len.as_slice(), &body].concat());
    let read = open(&protector, OWNER, &file).expect("it opens");
    assert_eq!(read.expose(), bytes);
}

#[test]
fn each_file_of_the_vectors_is_judged() {
    let mut counts = [0; 2];
    for (name, bytes, refusal) in files() {
        let read = opened(&bytes);
        let Some(refusal) = refusal else {
            let secret = read.expect(name);
            assert_eq!(sealed(&secret), bytes, "{name}");
            counts[0] += 1;
            continue;
        };
        let expected = match refusal {
            "Corrupt" => ErrorCode::Corrupt,
            "UnknownVersion" => ErrorCode::UnknownVersion,
            other => panic!("{name}: no error {other}"),
        };
        assert_eq!(read, Err(expected), "{name}");
        counts[1] += 1;
    }
    assert_eq!(counts, [2, 38], "every line is read");
}

#[test]
fn secrets_of_every_size_come_back() {
    let largest: Vec<u8> = (0..MAX_SECRET_BYTES).map(|at| at as u8).collect();
    for len in [1, 2, 255, 256, 257, MAX_SECRET_BYTES] {
        let bytes = &largest[..len];
        assert_eq!(opened(&sealed(bytes)).as_deref(), Ok(bytes), "{len} bytes");
    }
}

#[test]
fn a_flipped_byte_is_corrupt() {
    let whole = sealed(&vector_secret());
    for at in 0..whole.len() {
        for bit in 0..8 {
            let mut file = whole.clone();
            file[at] ^= 1 << bit;
            // The version and the kind: a larger one is a newer app's.
            let expected = match (at, file[at]) {
                (0 | 1, 0) => ErrorCode::Corrupt,
                (0 | 1, _) => ErrorCode::UnknownVersion,
                _ => ErrorCode::Corrupt,
            };
            assert_eq!(opened(&file), Err(expected), "byte {at}, bit {bit}");
        }
    }
}

#[test]
fn corrupted_output_that_opens_is_corrupt() {
    // Only the digest can see these: every length and the name stay as they are.
    let whole = sealed(&vector_secret());
    let secret_at = whole.len() - 16;
    let digest_at = 6 + 4;
    for at in (digest_at..digest_at + 32).chain(secret_at..whole.len()) {
        let mut file = whole.clone();
        file[at] ^= 0x10;
        assert_eq!(opened(&file), Err(ErrorCode::Corrupt), "byte {at}");
    }
}

/// As Windows' encryption: 16 bytes at the start of its block are in no check. It can also open a
/// changed block with a changed output, which the stand-in does by itself.
struct WithAFreeStart;

impl Protector for WithAFreeStart {
    fn protect(&self, plain: &[u8], entropy: &[u8]) -> Result<Vec<u8>, u32> {
        let sealed = StandIn.protect(plain, entropy)?;
        Ok([[7; 16].as_slice(), &sealed].concat())
    }

    fn unprotect(&self, sealed: &[u8], entropy: &[u8]) -> Result<Zeroizing<Vec<u8>>, u32> {
        let rest = sealed.get(16..).ok_or(codes::INVALID_DATA)?;
        StandIn.unprotect(rest, entropy)
    }

    fn sha256(&self, bytes: &[u8]) -> Result<Zeroizing<[u8; 32]>, u32> {
        StandIn.sha256(bytes)
    }
}

#[test]
fn what_opens_is_the_exact_secret() {
    let bytes = vector_secret();
    let whole = seal(&WithAFreeStart, OWNER, &secret(&bytes)).expect("it is sealed");
    let other = Owner {
        name: "other",
        ..OWNER
    };
    let mut opened = Vec::new();
    for at in 0..whole.len() {
        for bit in 0..8 {
            let mut file = whole.clone();
            file[at] ^= 1 << bit;
            if let Ok(found) = open(&WithAFreeStart, OWNER, &file) {
                assert_eq!(found.expose(), bytes, "byte {at}, bit {bit}");
                opened.push(at);
            }
            assert!(open(&WithAFreeStart, other, &file).is_err(), "byte {at}");
        }
    }
    opened.dedup();
    assert_eq!(opened, (6..22).collect::<Vec<_>>(), "the free bytes alone");
}

#[test]
fn a_cut_file_is_corrupt() {
    let whole = sealed(&vector_secret());
    for len in 0..whole.len() {
        assert_eq!(opened(&whole[..len]), Err(ErrorCode::Corrupt), "{len}");
    }
}

#[test]
fn trailing_bytes_are_corrupt() {
    for more in [1, 2, 4_096, MAX_BLOB_FILE_BYTES] {
        let mut file = sealed(&vector_secret());
        file.resize(file.len() + more, 0);
        assert_eq!(opened(&file), Err(ErrorCode::Corrupt), "{more} more");
    }
}

/// A file whose encrypted part is `plain`, with the lengths around it right.
fn holding(plain: &[u8]) -> Vec<u8> {
    let entropy = basic::entropy(OWNER).expect("short");
    let body = StandIn.protect(plain, &entropy).expect("sealed");
    let len = u32::try_from(body.len()).expect("short").to_le_bytes();
    [&[1, 1], len.as_slice(), &body].concat()
}

#[test]
fn an_inner_secret_past_the_cap_is_corrupt() {
    for (len, fits) in [(MAX_SECRET_BYTES, true), (MAX_SECRET_BYTES + 1, false)] {
        let bytes = vec![7; len];
        let digest = basic::digest(&StandIn, OWNER, &bytes).expect("a digest");
        let plain = basic::plain(&digest, OWNER, &bytes).expect("short");
        let expected = if fits {
            Ok(bytes)
        } else {
            Err(ErrorCode::Corrupt)
        };
        assert!(opened(&holding(&plain)) == expected, "{len} bytes");
    }
}

#[test]
fn an_inner_length_that_lies_is_corrupt() {
    let digest = basic::digest(&StandIn, OWNER, &[7; 9]).expect("a digest");
    let plain = basic::plain(&digest, OWNER, &[7; 9]).expect("short");
    let name_length = 32..34;
    let secret_length = 39..43;
    for at in name_length.chain(secret_length) {
        for wrong in (0..=255).filter(|byte| *byte != plain[at]) {
            let mut lying = plain.to_vec();
            lying[at] = wrong;
            let read = opened(&holding(&lying));
            assert_eq!(read, Err(ErrorCode::Corrupt), "byte {at} is {wrong}");
        }
    }
    for len in 0..plain.len() {
        let read = opened(&holding(&plain[..len]));
        assert_eq!(read, Err(ErrorCode::Corrupt), "{len} bytes inside");
    }
}

#[test]
fn an_unknown_version_or_kind_is_a_newer_apps() {
    for later in 2..=255 {
        for size in [0, 1, 4, 100, MAX_BLOB_FILE_BYTES] {
            let rest = vec![0; size];
            let of_version = [[later].as_slice(), &rest].concat();
            assert_eq!(opened(&of_version), Err(ErrorCode::UnknownVersion));
            let of_kind = [[1, later].as_slice(), &rest].concat();
            assert_eq!(opened(&of_kind), Err(ErrorCode::UnknownVersion));
        }
    }
}

#[test]
fn version_and_kind_zero_are_corrupt() {
    for start in [&[][..], &[0], &[0, 1], &[0, 2], &[0, 255], &[1], &[1, 0]] {
        assert_eq!(Kind::of(start), Err(ErrorCode::Corrupt), "{start:?}");
    }
    assert_eq!(Kind::of(&[1, 1]), Ok(Kind::Basic));
}

#[test]
fn a_file_for_another_owner_is_corrupt() {
    /// Opens whatever it is given, so the digest and the name inside are the only checks left.
    struct NoEntropy;

    impl Protector for NoEntropy {
        fn protect(&self, plain: &[u8], _: &[u8]) -> Result<Vec<u8>, u32> {
            StandIn.protect(plain, b"")
        }

        fn unprotect(&self, sealed: &[u8], _: &[u8]) -> Result<Zeroizing<Vec<u8>>, u32> {
            StandIn.unprotect(sealed, b"")
        }

        fn sha256(&self, bytes: &[u8]) -> Result<Zeroizing<[u8; 32]>, u32> {
            StandIn.sha256(bytes)
        }
    }

    let others = [
        Owner {
            name: "tokem",
            ..OWNER
        },
        Owner {
            app: "com.example.apq",
            ..OWNER
        },
    ];
    for other in others {
        for protector in [&StandIn as &dyn Protector, &NoEntropy] {
            let file = seal(protector, OWNER, &secret(b"mine")).expect("sealed");
            let read = open(protector, other, &file).err();
            assert_eq!(read, Some(ErrorCode::Corrupt));
        }
        assert_ne!(
            basic::entropy(other).ok(),
            basic::entropy(OWNER).ok(),
            "the entropy is another one"
        );
    }
}

#[test]
fn a_name_and_an_id_never_run_together() {
    let one = Owner {
        app: "a.b",
        name: "cd",
    };
    let other = Owner {
        app: "a.bc",
        name: "d",
    };
    assert_ne!(basic::entropy(one).ok(), basic::entropy(other).ok());
    let digest = |owner| basic::digest_input(owner, b"x").ok();
    assert_ne!(digest(one), digest(other));
}

#[test]
fn codes_13_and_87_are_corrupt() {
    for code in [13, 87] {
        assert_eq!(codes::while_opening(code), ErrorCode::Corrupt);
    }
}

#[test]
fn a_bad_key_state_is_key_lost() {
    assert_eq!(codes::while_opening(0x8009_000B), ErrorCode::KeyLost);
}

#[test]
fn every_other_code_is_unavailable() {
    let named = [
        0,
        2,
        5,
        8,
        1_312,
        0x8009_0345,
        0x8009_0005,
        0x8009_0016,
        0x8009_0020,
        0x8007_000D,
        0x8007_0057,
        u32::MAX,
    ];
    let small = (0..=0xFFFF).filter(|code| ![13, 87].contains(code));
    let of_the_keys = (0x8009_0000..=0x8009_FFFF).filter(|code| *code != 0x8009_000B);
    for code in named.into_iter().chain(small).chain(of_the_keys) {
        assert_eq!(
            codes::while_opening(code),
            ErrorCode::Unavailable,
            "{code:#x}"
        );
    }
    for code in [13, 87, 0x8009_000B, 0x8009_0345] {
        let sealing = codes::while_sealing(code);
        assert_eq!(sealing, ErrorCode::Unavailable, "a put, {code:#x}");
    }
}

#[test]
fn a_code_comes_back_as_windows_gave_it() {
    for (hresult, code) in [
        (0x8007_000D_u32, 13),
        (0x8007_0057, 87),
        (0x8007_FFFF, 0xFFFF),
        (0x8009_000B, 0x8009_000B),
        (0x8009_0345, 0x8009_0345),
        (0, 0),
    ] {
        assert_eq!(codes::of_hresult(hresult.cast_signed()), code);
    }
}

/// Fails each of its three calls with a code of its own.
struct Failing(u32);

impl Protector for Failing {
    fn protect(&self, _: &[u8], _: &[u8]) -> Result<Vec<u8>, u32> {
        Err(self.0)
    }

    fn unprotect(&self, _: &[u8], _: &[u8]) -> Result<Zeroizing<Vec<u8>>, u32> {
        Err(self.0)
    }

    fn sha256(&self, bytes: &[u8]) -> Result<Zeroizing<[u8; 32]>, u32> {
        StandIn.sha256(bytes)
    }
}

/// The stand-in with no digest.
struct NoDigest;

impl Protector for NoDigest {
    fn protect(&self, plain: &[u8], entropy: &[u8]) -> Result<Vec<u8>, u32> {
        StandIn.protect(plain, entropy)
    }

    fn unprotect(&self, sealed: &[u8], entropy: &[u8]) -> Result<Zeroizing<Vec<u8>>, u32> {
        StandIn.unprotect(sealed, entropy)
    }

    fn sha256(&self, _: &[u8]) -> Result<Zeroizing<[u8; 32]>, u32> {
        Err(codes::INVALID_DATA)
    }
}

#[test]
fn a_digest_that_fails_is_unavailable() {
    let file = sealed(b"whole");
    let read = open(&NoDigest, OWNER, &file).err();
    assert_eq!(read, Some(ErrorCode::Unavailable), "not Corrupt");
    let written = seal(&NoDigest, OWNER, &secret(b"whole")).err();
    assert_eq!(written, Some(ErrorCode::Unavailable));
}

/// Adds so many bytes that no file can hold them.
struct Swelling(usize);

impl Protector for Swelling {
    fn protect(&self, plain: &[u8], _: &[u8]) -> Result<Vec<u8>, u32> {
        Ok(vec![0; plain.len() + self.0])
    }

    fn unprotect(&self, _: &[u8], _: &[u8]) -> Result<Zeroizing<Vec<u8>>, u32> {
        Err(codes::INVALID_DATA)
    }

    fn sha256(&self, bytes: &[u8]) -> Result<Zeroizing<[u8; 32]>, u32> {
        StandIn.sha256(bytes)
    }
}

#[test]
fn a_file_past_the_cap_is_not_made() {
    let inside = 32 + 2 + OWNER.name.len() + 4 + 1;
    let room = MAX_BLOB_FILE_BYTES - 6 - inside;
    let largest = seal(&Swelling(room), OWNER, &secret(b"x")).expect("it fits");
    assert_eq!(largest.len(), MAX_BLOB_FILE_BYTES);
    let past = seal(&Swelling(room + 1), OWNER, &secret(b"x")).err();
    assert_eq!(past, Some(ErrorCode::Unavailable));
}

const MARKER: &str = "a marker in the secret";

#[test]
fn every_plain_buffer_is_wiped() {
    let marked = secret(MARKER.as_bytes());
    let (file, unwiped) = watch(MARKER, || seal(&StandIn, OWNER, &marked));
    assert_eq!(unwiped, 0, "a put");
    let mut file = file.expect("it is sealed");
    let (_, unwiped) = watch(MARKER, || open(&StandIn, OWNER, &file).map(drop));
    assert_eq!(unwiped, 0, "a get");

    let (failed, unwiped) = watch(MARKER, || seal(&Failing(13), OWNER, &marked).is_err());
    assert_eq!((failed, unwiped), (true, 0), "a put that fails");
    let (failed, unwiped) = watch(MARKER, || seal(&NoDigest, OWNER, &marked).is_err());
    assert_eq!((failed, unwiped), (true, 0), "a put with no digest");
    let (failed, unwiped) = watch(MARKER, || open(&NoDigest, OWNER, &file).is_err());
    assert_eq!((failed, unwiped), (true, 0), "a get with no digest");
    // The digest is wrong, and the marker is whole.
    file[10] ^= 1;
    let (failed, unwiped) = watch(MARKER, || open(&StandIn, OWNER, &file).is_err());
    assert_eq!((failed, unwiped), (true, 0), "a damaged file");
}
