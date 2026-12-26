//! The reply writer and the capped read: the vectors, the name and type rules, the cap, the size
//! hint, the read's ends, and that no copy of the bytes is left unwiped.

use std::io::{self, Read};
use std::sync::Arc;

use framebind_core::plugin::PluginError;
use framebind_test::free_spy::watch;
use zeroize::{Zeroize, Zeroizing};

use super::{answered, call_by_hand};
use crate::limits::MAX_FILE_NAME_BYTES;
use crate::platform::reply::{ReplyWriter, closed_reply};
use crate::platform::{ErrorCode, ItemReader, PickCancel, PickReply, READ_CHUNK_BYTES};
use crate::tests::vectors::{bytes, reply_of, vectors};
use crate::{MAX_MESSAGE_BYTES, MAX_PICKED_FILE_BYTES, wire};

/// A marker no other text of a test holds.
const MARKER: &str = "marked-file-content";

/// Reads all of `source` as the file of a pick with this cancel, whose call's flag is clear.
fn read_unless(
    cancel: &PickCancel,
    name: &str,
    mime_type: Option<&str>,
    size_hint: Option<u64>,
    source: &mut dyn Read,
) -> Result<PickReply, PluginError> {
    let (call, _answer) = call_by_hand(1, &Arc::default());
    ItemReader::new(cancel, &call).read(name, mime_type, size_hint, source)
}

/// Reads all of `source` as a file named `name`, as a pick that is not cancelled does.
fn read(
    name: &str,
    mime_type: Option<&str>,
    size_hint: Option<u64>,
    source: &mut dyn Read,
) -> Result<Vec<u8>, PluginError> {
    read_unless(&PickCancel::new(), name, mime_type, size_hint, source)
        .map(|reply| reply.into_vec())
}

/// The name, the type and the bytes of a written reply, read back by the Rust half's decoder.
fn decoded(reply: Vec<u8>) -> (String, String, Vec<u8>) {
    let file = wire::decode_bytes(Zeroizing::new(reply), MAX_PICKED_FILE_BYTES)
        .expect("the reply decodes")
        .expect("a file");
    (
        file.name().to_owned(),
        file.mime_type().to_owned(),
        file.bytes().to_vec(),
    )
}

/// Bytes whose period divides no chunk, so a byte out of its place shows.
fn sample(len: usize) -> Vec<u8> {
    (0_u8..251).cycle().take(len).collect()
}

fn hint(len: usize) -> Option<u64> {
    Some(u64::try_from(len).expect("a usize fits a u64"))
}

#[test]
fn every_reply_line_is_written() {
    let (valid, _) = vectors();
    let replies: Vec<_> = valid.iter().filter(|v| v.name == "pick-reply").collect();
    assert_eq!(replies.len(), 7, "every reply line is read");
    for v in replies {
        let written = match reply_of(v.fields) {
            None => closed_reply().into_vec(),
            Some((name, mime_type, data)) => {
                read(&name, Some(&mime_type), hint(data.len()), &mut &data[..])
                    .expect("within the cap")
            }
        };
        // No `assert_eq`: a failure would print 32 MiB.
        assert!(written == bytes(v.hex), "{}", v.line);
    }
}

#[test]
fn a_long_name_is_cut_at_a_character() {
    let cases = [
        ("a".repeat(MAX_FILE_NAME_BYTES), MAX_FILE_NAME_BYTES),
        ("a".repeat(MAX_FILE_NAME_BYTES + 1), MAX_FILE_NAME_BYTES),
        // One byte, then two-byte or four-byte characters: the last one crosses the limit.
        (format!("a{}", "é".repeat(600)), MAX_FILE_NAME_BYTES - 1),
        (
            format!("a{}", "\u{1f600}".repeat(300)),
            MAX_FILE_NAME_BYTES - 3,
        ),
    ];
    for (name, kept) in cases {
        let reply = read(&name, None, None, &mut io::empty()).expect("a reply");
        assert_eq!(decoded(reply).0, name[..kept]);
    }
}

#[test]
fn a_type_is_lower_cased_or_replaced() {
    let longest = format!("a/{}", "B".repeat(125));
    let too_long = format!("a/{}", "b".repeat(126));
    let kept = [
        ("IMAGE/PNG", "image/png"),
        ("text/x-c++src", "text/x-c++src"),
        (longest.as_str(), &longest.to_ascii_lowercase()),
    ];
    for (given, sent) in kept {
        let reply = read("", Some(given), None, &mut io::empty()).expect("a reply");
        assert_eq!(decoded(reply).1, sent, "{given}");
    }
    let replaced = [
        None,
        Some(""),
        Some("binary"),
        Some("image/*"),
        Some("*/*"),
        Some("text/plain;charset=utf-8"),
        Some("text/pla\u{130}n"),
        Some(too_long.as_str()),
    ];
    for given in replaced {
        let reply = read("", given, None, &mut io::empty()).expect("a reply");
        assert_eq!(decoded(reply).1, "application/octet-stream", "{given:?}");
    }
}

#[test]
fn the_hint_never_changes_the_reply() {
    // Nothing, a byte, a whole chunk, a chunk and a bit, and enough for several growths.
    for len in [0, 1, READ_CHUNK_BYTES, READ_CHUNK_BYTES + 7, 900_000] {
        let data = sample(len);
        // Absent, right, too small twice, too large, and the cap.
        let hints = [
            None,
            hint(len),
            Some(0),
            hint(len / 2),
            hint(len * 3),
            hint(MAX_PICKED_FILE_BYTES),
        ];
        for size_hint in hints {
            let reply = read("a", Some("a/b"), size_hint, &mut &data[..]).expect("within the cap");
            let (name, mime_type, read_back) = decoded(reply);
            assert_eq!((name.as_str(), mime_type.as_str()), ("a", "a/b"));
            assert!(read_back == data, "{len} bytes, hint {size_hint:?}");
        }
    }
}

#[test]
fn a_file_is_read_up_to_the_cap() {
    let size = u64::try_from(MAX_PICKED_FILE_BYTES).expect("fits");
    // One byte short of the cap too: a file that grew after its size was taken.
    for size_hint in [None, Some(size), Some(size - 1)] {
        let mut at_cap = io::repeat(b'x').take(size);
        let reply = read("", None, size_hint, &mut at_cap).expect("the largest file");
        assert!(reply.len() <= MAX_MESSAGE_BYTES);
        assert_eq!(decoded(reply).2.len(), MAX_PICKED_FILE_BYTES);
        let mut over_cap = io::repeat(b'x').take(size + 1);
        let result = read("", None, size_hint, &mut over_cap).map(|reply| reply.len());
        assert_eq!(result, Err(answered(ErrorCode::TooLarge)), "{size_hint:?}");
    }
}

#[test]
fn a_reported_size_over_the_cap_is_refused() {
    let size = u64::try_from(MAX_PICKED_FILE_BYTES).expect("fits");
    // The last is 0 in its low 32 bits.
    for over in [size + 1, u64::MAX, 1 << 32] {
        let mut reads = 0;
        let mut unread = Script::then(|| Ok(0));
        let mut counted = Counted(&mut unread, &mut reads);
        let result = read("", None, Some(over), &mut counted);
        assert_eq!(result, Err(answered(ErrorCode::TooLarge)), "{over}");
        assert_eq!(reads, 0, "refused before any read");
    }
}

/// Counts the reads that reach another reader.
struct Counted<'a, R>(&'a mut R, &'a mut usize);

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        *self.1 += 1;
        self.0.read(buf)
    }
}

#[test]
fn an_endless_file_stops_past_the_cap() {
    /// Counts the bytes it gave.
    struct Endless(usize);
    impl Read for Endless {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0 += buf.len();
            Ok(buf.len())
        }
    }
    let mut endless = Endless(0);
    let result = read("", None, None, &mut endless).map(|reply| reply.len());
    assert_eq!(result, Err(answered(ErrorCode::TooLarge)));
    assert_eq!(
        endless.0,
        MAX_PICKED_FILE_BYTES + 1,
        "one byte past the cap"
    );
}

#[test]
fn the_hint_sets_the_first_capacity() {
    // The room for the bytes of a reply with no name.
    let room = |size_hint, cap| {
        let writer = ReplyWriter::new("", None, size_hint, cap);
        writer.capacity() - writer.data_start()
    };
    // One byte more than the file, for the read that finds its end.
    assert_eq!(room(Some(0), 1 << 20), 1);
    assert_eq!(room(Some(1_000), 1 << 20), 1_001);
    assert_eq!(room(Some(1 << 20), 1 << 20), (1 << 20) + 1);
    assert_eq!(room(Some(u64::MAX), 1 << 20), (1 << 20) + 1);
    assert_eq!(room(None, 1 << 20), READ_CHUNK_BYTES);
    assert_eq!(room(None, 16), 17);
}

#[test]
fn a_right_hint_reads_into_one_buffer() {
    /// Records where each read was asked to write, and its room.
    struct Places<'a> {
        left: &'a [u8],
        reads: Vec<(usize, usize)>,
    }
    impl Read for Places<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.reads.push((buf.as_ptr().addr(), buf.len()));
            self.left.read(buf)
        }
    }
    let data = sample(3 * READ_CHUNK_BYTES + 100);
    let mut source = Places {
        left: &data,
        reads: Vec::new(),
    };
    let reply = read("a", None, hint(data.len()), &mut source).expect("within the cap");
    let start = reply.as_ptr().addr() + reply.len() - data.len();
    let expected = [
        (start, READ_CHUNK_BYTES),
        (start + READ_CHUNK_BYTES, READ_CHUNK_BYTES),
        (start + 2 * READ_CHUNK_BYTES, READ_CHUNK_BYTES),
        // The rest of the file and the byte of room that finds its end.
        (start + 3 * READ_CHUNK_BYTES, 101),
        (start + data.len(), 1),
    ];
    assert_eq!(source.reads, expected, "each read lands in the reply");
}

/// Gives the marker in one read, then what `last` says.
struct Script<F> {
    gave_marker: bool,
    last: F,
}

impl<F: FnMut() -> io::Result<usize>> Script<F> {
    fn then(last: F) -> Script<F> {
        Script {
            gave_marker: false,
            last,
        }
    }
}

impl<F: FnMut() -> io::Result<usize>> Read for Script<F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if std::mem::replace(&mut self.gave_marker, true) {
            return (self.last)();
        }
        buf[..MARKER.len()].copy_from_slice(MARKER.as_bytes());
        Ok(MARKER.len())
    }
}

#[test]
fn a_failed_read_is_code_two() {
    let mut fails = Script::then(|| Err(io::Error::other("a source's own text")));
    let result = read("", None, None, &mut fails);
    assert_eq!(result, Err(answered(ErrorCode::Unreadable)));
}

#[test]
fn an_interrupted_read_is_tried_again() {
    let mut interrupts = 3;
    let mut source = Script::then(|| {
        if interrupts == 0 {
            return Ok(0);
        }
        interrupts -= 1;
        Err(io::ErrorKind::Interrupted.into())
    });
    let reply = read("", None, None, &mut source).expect("the read goes on");
    assert_eq!(decoded(reply).2, MARKER.as_bytes());
}

#[test]
fn a_count_past_the_room_is_refused() {
    for count in [READ_CHUNK_BYTES + 1, usize::MAX] {
        let result = read("", None, None, &mut Script::then(|| Ok(count)));
        assert_eq!(result, Err(answered(ErrorCode::Unreadable)), "{count}");
    }
}

#[test]
fn a_cancel_stops_the_next_chunk() {
    let cancel = PickCancel::new();
    let mut reads = 0;
    let mut source = Script::then(|| {
        reads += 1;
        if reads == 2 {
            cancel.cancel();
        }
        Ok(1)
    });
    let result = read_unless(&cancel, "", None, None, &mut source);
    let result = result.map(|reply| reply.into_vec());
    assert_eq!(result, Err(answered(ErrorCode::Cancelled)));
    assert_eq!(reads, 2, "no read after the cancel");
}

#[test]
fn an_unfinished_read_is_wiped() {
    let ((), freed) = watch(MARKER, || {
        let mut fails = Script::then(|| Err(io::ErrorKind::Other.into()));
        assert!(read(MARKER, None, None, &mut fails).is_err());
        let mut lies = Script::then(|| Ok(usize::MAX));
        assert!(read(MARKER, None, None, &mut lies).is_err());
        let mut panics = Script::then(|| panic!("a source's fault"));
        let read = std::panic::AssertUnwindSafe(|| read(MARKER, None, None, &mut panics));
        assert!(std::panic::catch_unwind(read).is_err());
    });
    assert_eq!(freed, 0, "no block is freed holding the name or the bytes");
}

#[test]
fn an_outgrown_buffer_is_wiped() {
    for size_hint in [None, Some(0), hint(MARKER.len())] {
        let (reply, freed) = watch(MARKER, || {
            let mut source = MARKER.as_bytes().chain(io::repeat(b'x').take(500_000));
            read("", None, size_hint, &mut source)
        });
        assert_eq!(freed, 0, "{size_hint:?}: every outgrown block is wiped");
        let mut reply = reply.expect("within the cap");
        assert_eq!(decoded(reply.clone()).2.len(), MARKER.len() + 500_000);
        reply.zeroize();
    }
}

#[test]
fn a_dropped_reply_is_wiped() {
    let cancel = PickCancel::new();
    let reply = read_unless(&cancel, MARKER, None, None, &mut MARKER.as_bytes()).expect("a reply");
    let ((), freed) = watch(MARKER, || drop(reply));
    assert_eq!(freed, 0);
}

#[test]
fn a_types_copy_is_wiped() {
    let (reply, freed) = watch("marked-type", || {
        read("", Some("MARKED/marked-type"), None, &mut io::empty())
    });
    assert_eq!(freed, 0);
    assert_eq!(decoded(reply.expect("a reply")).1, "marked/marked-type");
}

#[test]
fn bytes_past_the_count_are_not_kept() {
    /// Writes the marker into its room past the one byte it says it gave.
    struct Scribbles(bool);
    impl Read for Scribbles {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if std::mem::replace(&mut self.0, true) {
                return Ok(0);
            }
            buf[1..=MARKER.len()].copy_from_slice(MARKER.as_bytes());
            Ok(1)
        }
    }
    let reply = read("", None, None, &mut Scribbles(false)).expect("a reply");
    // A plain `Vec`, which wipes nothing.
    let ((), freed) = watch(MARKER, || drop(reply));
    assert_eq!(freed, 0, "the reply's spare room holds none of them");
}

#[test]
fn a_replys_debug_shows_a_length() {
    let cancel = PickCancel::new();
    let reply = read_unless(
        &cancel,
        "a.txt",
        Some("text/plain"),
        None,
        &mut &b"secret"[..],
    )
    .expect("a reply");
    // Two bytes, a name of 5, a type of 10, their lengths, the two sizes, and 6 bytes.
    assert_eq!(format!("{reply:?}"), "PickReply { len: 39 }");
}
