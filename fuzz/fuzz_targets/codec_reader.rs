#![no_main]

use framebind_core::plugin::codec::{DecodeError, Reader, Writer};
use libfuzzer_sys::fuzz_target;

/// The most reads one input scripts.
const MAX_OPS: usize = 32;

// An input is `[count][op; count][message]`: the first byte is the number of reads, then one
// byte per read (modulo 11, in the order of `read_one`), then the message the reads run on.
// `seed-codec-vectors.sh` writes the seeds from `plugins/codec-vectors.txt`.
fuzz_target!(|data: &[u8]| {
    let Some((&count, rest)) = data.split_first() else {
        return;
    };
    let count = usize::from(count) % MAX_OPS;
    if rest.len() < count {
        return;
    }
    let (ops, message) = rest.split_at(count);
    run(ops, message);
});

/// Reads `message` with the scripted `ops`. Every read that succeeds is written back; when all
/// of them succeed, the writer's bytes are the bytes the reader consumed. A read that fails
/// ends the script, and it must have left the reader where it was (`Reader`'s `Debug` is its
/// position and length), so what it did read still matches.
fn run(ops: &[u8], message: &[u8]) {
    let mut reader = Reader::new(message);
    let mut writer = Writer::new();
    let mut consumed = 0;
    for &op in ops {
        let before = format!("{reader:?}");
        match read_one(&mut reader, &mut writer, op % 11, message.len() - consumed) {
            Ok(size) => consumed += size,
            Err(_) => {
                assert_eq!(
                    before,
                    format!("{reader:?}"),
                    "a failed read moved the reader"
                );
                return;
            }
        }
    }
    let written = writer.finish();
    assert_eq!(written.as_slice(), &message[..written.len()]);
    assert_eq!(written.len(), consumed);
    // `finish` agrees with how much was consumed.
    assert_eq!(reader.finish().is_ok(), written.len() == message.len());
}

/// One scripted read, written back; the size in bytes it consumed. `left` is how many bytes
/// the message had left before it.
fn read_one(
    reader: &mut Reader<'_>,
    writer: &mut Writer,
    op: u8,
    left: usize,
) -> Result<usize, DecodeError> {
    Ok(match op {
        0 => {
            writer.u8(reader.u8()?);
            1
        }
        1 => {
            writer.u32(reader.u32()?);
            4
        }
        2 => {
            writer.u64(reader.u64()?);
            8
        }
        3 => {
            writer.i64(reader.i64()?);
            8
        }
        4 => {
            writer.f64(reader.f64()?);
            8
        }
        5 => {
            writer.bool(reader.bool()?);
            1
        }
        6 => {
            let bytes = reader.bytes()?;
            writer.bytes(bytes);
            4 + bytes.len()
        }
        7 => {
            let text = reader.str()?;
            writer.str(text);
            4 + text.len()
        }
        8 => list(reader, writer, left, 1)?,
        9 => list(reader, writer, left, 4)?,
        _ => {
            if reader.option()? {
                writer.some();
            } else {
                writer.none();
            }
            1
        }
    })
}

/// A list count read with `min_item_bytes`. `list_len`'s rule, which keeps a forged count from
/// making a caller allocate: an accepted count's items, at their smallest size, fit in what is
/// left after the count.
fn list(
    reader: &mut Reader<'_>,
    writer: &mut Writer,
    left: usize,
    min_item_bytes: usize,
) -> Result<usize, DecodeError> {
    let count = reader.list_len(min_item_bytes)?;
    // The count's own four bytes were read, so `left >= 4` here.
    let after = (left - 4) as u64;
    assert!(
        u64::from(count) * min_item_bytes as u64 <= after,
        "list_len accepted {count} items of at least {min_item_bytes} bytes with {after} bytes left"
    );
    writer.list_len(count);
    Ok(4)
}
