#![no_main]

use framebind_core::plugin::codec::{DecodeError, Reader, Writer};
use libfuzzer_sys::fuzz_target;

/// The most reads in one input.
const MAX_OPS: usize = 32;

// An input is `[count][op; count][message]`: the number of reads, a byte for each read (see
// `read_one`), and the message to read.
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

/// Reads `message` with `ops` and writes back what was read, which must give the same bytes. A read
/// that fails ends the run and must not move the reader, which its `Debug` output shows.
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
    assert_eq!(reader.finish().is_ok(), written.len() == message.len());
}

/// Makes one read, writes the value back, and returns the bytes it took. `left` is what the message
/// had before it.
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

/// Reads a list count. An accepted count must fit in the rest of the message, so that a forged one
/// cannot make a caller allocate.
fn list(
    reader: &mut Reader<'_>,
    writer: &mut Writer,
    left: usize,
    min_item_bytes: usize,
) -> Result<usize, DecodeError> {
    let count = reader.list_len(min_item_bytes)?;
    // The count itself took four bytes.
    let after = (left - 4) as u64;
    assert!(
        u64::from(count) * min_item_bytes as u64 <= after,
        "list_len accepted {count} items of at least {min_item_bytes} bytes with {after} bytes left"
    );
    writer.list_len(count);
    Ok(4)
}
