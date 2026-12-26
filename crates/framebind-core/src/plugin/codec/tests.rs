use super::*;

const VECTORS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../plugins/codec-vectors.txt"
));

/// One op of a vector line (the file's header documents the format).
#[derive(Debug, Clone)]
enum Op {
    U8(u8),
    U32(u32),
    U64(u64),
    I64(i64),
    F64(f64),
    Bool(bool),
    Bytes(Vec<u8>),
    Str(String),
    List(u32),
    None,
    Some,
}

/// A read-only op of the invalid section.
#[derive(Debug, Clone, Copy)]
enum ReadOp {
    U8,
    U32,
    U64,
    I64,
    F64,
    Bool,
    Bytes,
    Str,
    Option,
    List(usize),
}

fn hex(s: &str) -> Vec<u8> {
    assert!(s.len().is_multiple_of(2), "odd hex {s:?}");
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex digit"))
        .collect()
}

fn parse_op(op: &str) -> Op {
    let (kind, value) = op.split_once('=').unwrap_or((op, ""));
    match kind {
        "u8" => Op::U8(value.parse().expect("u8")),
        "u32" => Op::U32(value.parse().expect("u32")),
        "u64" => Op::U64(value.parse().expect("u64")),
        "i64" => Op::I64(value.parse().expect("i64")),
        "f64" => Op::F64(value.parse().expect("f64")),
        "f64bits" => Op::F64(f64::from_bits(
            u64::from_str_radix(value, 16).expect("f64bits"),
        )),
        "bool" => match value {
            "0" => Op::Bool(false),
            "1" => Op::Bool(true),
            _ => panic!("bool {value:?}"),
        },
        "bytes" => Op::Bytes(hex(value)),
        "str" => Op::Str(value.to_owned()),
        "list" => Op::List(value.parse().expect("list")),
        "none" => Op::None,
        "some" => Op::Some,
        _ => panic!("unknown op {op:?}"),
    }
}

fn parse_read_op(op: &str) -> ReadOp {
    match op {
        "u8" => ReadOp::U8,
        "u32" => ReadOp::U32,
        "u64" => ReadOp::U64,
        "i64" => ReadOp::I64,
        "f64" => ReadOp::F64,
        "bool" => ReadOp::Bool,
        "bytes" => ReadOp::Bytes,
        "str" => ReadOp::Str,
        "option" => ReadOp::Option,
        _ => match op.strip_prefix("list_min=") {
            Some(n) => ReadOp::List(n.parse().expect("list min")),
            None => panic!("unknown read op {op:?}"),
        },
    }
}

fn parse_error(name: &str) -> DecodeError {
    match name {
        "Truncated" => DecodeError::Truncated,
        "BadBool" => DecodeError::BadBool,
        "BadTag" => DecodeError::BadTag,
        "BadUtf8" => DecodeError::BadUtf8,
        "TooLong" => DecodeError::TooLong,
        "Trailing" => DecodeError::Trailing,
        _ => panic!("unknown error {name:?}"),
    }
}

type Valid = Vec<(String, Vec<Op>, Vec<u8>)>;
type Invalid = Vec<(String, Vec<ReadOp>, Vec<u8>, DecodeError)>;

fn vectors() -> (Valid, Invalid) {
    let (mut valid, mut invalid) = (Vec::new(), Vec::new());
    let mut in_invalid = false;
    for line in VECTORS.lines() {
        if line == "# invalid" {
            in_invalid = true;
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split(" => ").collect();
        if in_invalid {
            let [ops, bytes, error] = parts[..] else {
                panic!("bad invalid line {line:?}");
            };
            let ops = ops.split(',').map(parse_read_op).collect();
            invalid.push((line.to_owned(), ops, hex(bytes), parse_error(error)));
        } else {
            let [ops, bytes] = parts[..] else {
                panic!("bad valid line {line:?}");
            };
            let ops = ops.split(',').map(parse_op).collect();
            valid.push((line.to_owned(), ops, hex(bytes)));
        }
    }
    (valid, invalid)
}

fn write(writer: &mut Writer, ops: &[Op]) {
    for op in ops {
        match op {
            Op::U8(v) => writer.u8(*v),
            Op::U32(v) => writer.u32(*v),
            Op::U64(v) => writer.u64(*v),
            Op::I64(v) => writer.i64(*v),
            Op::F64(v) => writer.f64(*v),
            Op::Bool(v) => writer.bool(*v),
            Op::Bytes(v) => writer.bytes(v),
            Op::Str(v) => writer.str(v),
            Op::List(n) => writer.list_len(*n),
            Op::None => writer.none(),
            Op::Some => writer.some(),
        };
    }
}

/// Reads `ops` back, checking each value; the first decode error is returned.
fn read_checked(reader: &mut Reader<'_>, ops: &[Op]) -> Result<(), DecodeError> {
    for op in ops {
        match op {
            Op::U8(v) => assert_eq!(reader.u8()?, *v),
            Op::U32(v) => assert_eq!(reader.u32()?, *v),
            Op::U64(v) => assert_eq!(reader.u64()?, *v),
            Op::I64(v) => assert_eq!(reader.i64()?, *v),
            Op::F64(v) => assert_eq!(reader.f64()?.to_bits(), v.to_bits()),
            Op::Bool(v) => assert_eq!(reader.bool()?, *v),
            Op::Bytes(v) => assert_eq!(reader.bytes()?, &v[..]),
            Op::Str(v) => assert_eq!(reader.str()?, v),
            Op::List(n) => assert_eq!(reader.list_len(1)?, *n),
            Op::None => assert!(!reader.option()?),
            Op::Some => assert!(reader.option()?),
        }
    }
    Ok(())
}

/// Reads `ops` without checking values, as hostile input would be read.
fn read_blind(reader: &mut Reader<'_>, ops: &[ReadOp]) -> Result<(), DecodeError> {
    for op in ops {
        match op {
            ReadOp::U8 => {
                reader.u8()?;
            }
            ReadOp::U32 => {
                reader.u32()?;
            }
            ReadOp::U64 => {
                reader.u64()?;
            }
            ReadOp::I64 => {
                reader.i64()?;
            }
            ReadOp::F64 => {
                reader.f64()?;
            }
            ReadOp::Bool => {
                reader.bool()?;
            }
            ReadOp::Bytes => {
                reader.bytes()?;
            }
            ReadOp::Str => {
                reader.str()?;
            }
            ReadOp::Option => {
                reader.option()?;
            }
            ReadOp::List(min) => {
                reader.list_len(*min)?;
            }
        }
    }
    Ok(())
}

fn as_read_ops(ops: &[Op]) -> Vec<ReadOp> {
    ops.iter()
        .map(|op| match op {
            Op::U8(_) => ReadOp::U8,
            Op::U32(_) => ReadOp::U32,
            Op::U64(_) => ReadOp::U64,
            Op::I64(_) => ReadOp::I64,
            Op::F64(_) => ReadOp::F64,
            Op::Bool(_) => ReadOp::Bool,
            Op::Bytes(_) => ReadOp::Bytes,
            Op::Str(_) => ReadOp::Str,
            Op::List(_) => ReadOp::List(1),
            Op::None | Op::Some => ReadOp::Option,
        })
        .collect()
}

#[test]
fn the_vectors_file_has_what_the_brief_asks_for() {
    let (valid, invalid) = vectors();
    assert!(valid.len() >= 16, "{} valid vectors", valid.len());
    let errors: Vec<DecodeError> = invalid.iter().map(|v| v.3).collect();
    for error in [
        DecodeError::Truncated,
        DecodeError::BadBool,
        DecodeError::BadTag,
        DecodeError::BadUtf8,
        DecodeError::TooLong,
        DecodeError::Trailing,
    ] {
        assert!(errors.contains(&error), "no invalid vector for {error:?}");
    }

    let has = |what: &str, found: &dyn Fn(&[Op]) -> bool| {
        assert!(
            valid.iter().any(|v| found(&v.1)),
            "no valid vector with {what}"
        );
    };
    let alone = |want: fn(&Op) -> bool| move |ops: &[Op]| ops.len() == 1 && want(&ops[0]);
    has(
        "an empty str",
        &alone(|op| matches!(op, Op::Str(s) if s.is_empty())),
    );
    has(
        "empty bytes",
        &alone(|op| matches!(op, Op::Bytes(b) if b.is_empty())),
    );
    has("a 4-byte UTF-8 character", &|ops: &[Op]| {
        ops.iter()
            .any(|op| matches!(op, Op::Str(s) if s.chars().any(|c| c.len_utf8() == 4)))
    });
    has("a str holding '='", &|ops: &[Op]| {
        ops.iter()
            .any(|op| matches!(op, Op::Str(s) if s.contains('=')))
    });
    has("some + list + items", &|ops: &[Op]| {
        ops.windows(3)
            .any(|w| matches!(w, [Op::Some, Op::List(n), _] if *n > 0))
    });
    has("u8 min", &alone(|op| matches!(op, Op::U8(0))));
    has("u8 max", &alone(|op| matches!(op, Op::U8(u8::MAX))));
    has("u32 min", &alone(|op| matches!(op, Op::U32(0))));
    has("u32 max", &alone(|op| matches!(op, Op::U32(u32::MAX))));
    has("u64 min", &alone(|op| matches!(op, Op::U64(0))));
    has("u64 max", &alone(|op| matches!(op, Op::U64(u64::MAX))));
    has("i64 min", &alone(|op| matches!(op, Op::I64(i64::MIN))));
    has("i64 max", &alone(|op| matches!(op, Op::I64(i64::MAX))));
    has(
        "f64 min",
        &alone(|op| matches!(op, Op::F64(v) if *v == f64::MIN)),
    );
    has(
        "f64 max",
        &alone(|op| matches!(op, Op::F64(v) if *v == f64::MAX)),
    );
    has("bool false", &alone(|op| matches!(op, Op::Bool(false))));
    has("bool true", &alone(|op| matches!(op, Op::Bool(true))));
    has("list min", &alone(|op| matches!(op, Op::List(0))));
    // The largest count cannot be a valid message: its items would not fit. It is refused.
    assert!(
        invalid.iter().any(|v| matches!(v.1[..], [ReadOp::List(1)])
            && v.2 == [0xff; 4]
            && v.3 == DecodeError::TooLong),
        "no invalid vector for the largest list count"
    );
    for (what, bits) in [
        ("a NaN payload", 0x7ff0_0000_0000_0001_u64),
        ("a sign bit", 0xfff0_0000_0000_0000),
    ] {
        has(what, &move |ops: &[Op]| {
            ops.iter()
                .any(|op| matches!(op, Op::F64(v) if v.to_bits() == bits))
        });
    }
}

#[test]
fn every_vector_encodes_to_its_hex_and_decodes_back() {
    let (valid, _) = vectors();
    for (line, ops, bytes) in &valid {
        for mut writer in [Writer::new(), Writer::sensitive()] {
            write(&mut writer, ops);
            assert_eq!(&writer.finish(), bytes, "encoding {line}");
        }
        let mut reader = Reader::new(bytes);
        assert_eq!(read_checked(&mut reader, ops), Ok(()), "decoding {line}");
        assert_eq!(reader.finish(), Ok(()), "trailing bytes in {line}");
    }
}

#[test]
fn every_invalid_vector_fails_with_its_error() {
    let (_, invalid) = vectors();
    for (line, ops, bytes, error) in &invalid {
        let mut reader = Reader::new(bytes);
        let got = read_blind(&mut reader, ops).and_then(|()| reader.finish());
        assert_eq!(got, Err(*error), "{line}");
    }
}

#[test]
fn no_prefix_of_a_valid_message_panics() {
    let (valid, _) = vectors();
    for (line, ops, bytes) in &valid {
        let read_ops = as_read_ops(ops);
        for cut in 0..bytes.len() {
            let mut reader = Reader::new(&bytes[..cut]);
            // A cut message is always short of something: it never decodes clean.
            let got = read_blind(&mut reader, &read_ops).and_then(|()| reader.finish());
            assert!(got.is_err(), "{line} cut at {cut} decoded");
        }
    }
}

#[test]
fn a_huge_length_does_not_allocate() {
    let mut r = Reader::new(&[0xff, 0xff, 0xff, 0xff, 1, 2, 3]);
    assert_eq!(r.bytes(), Err(DecodeError::Truncated));
    let mut r = Reader::new(&[0xff, 0xff, 0xff, 0xff]);
    assert_eq!(r.list_len(1), Err(DecodeError::TooLong));
    // `count * min_item_bytes` must not overflow into a small number.
    let mut r = Reader::new(&[0xff, 0xff, 0xff, 0xff, 0]);
    assert_eq!(r.list_len(usize::MAX), Err(DecodeError::TooLong));
    let mut r = Reader::new(&[2, 0, 0, 0, 0, 0]);
    assert_eq!(r.list_len(1), Ok(2), "exactly what is left fits");
}

#[test]
fn a_failed_read_does_not_move_the_reader() {
    let mut r = Reader::new(&[1, 2, 0]);
    assert_eq!(r.u32(), Err(DecodeError::Truncated));
    assert_eq!(r.u8(), Ok(1));
    let mut r = Reader::new(&[2, 1]);
    assert_eq!(r.bool(), Err(DecodeError::BadBool));
    assert_eq!(r.option(), Err(DecodeError::BadTag));
    assert_eq!(r.u8(), Ok(2));
}

#[test]
fn a_sensitive_writer_wipes_what_it_held() {
    let mut w = Writer::sensitive();
    w.bytes(&[7; 10]);
    // Growing past the first allocation moves the 14 bytes held: the old copy is wiped.
    assert_eq!(
        wiped_by(|| {
            w.bytes(&[9; 1000]);
        }),
        14
    );
    assert_eq!(wiped_by(|| drop(w)), 1018, "dropped unfinished");

    // A finished buffer belongs to the caller: nothing is wiped, nothing is lost.
    let mut w = Writer::sensitive();
    w.str("secret");
    let mut out = Vec::new();
    assert_eq!(wiped_by(|| out = w.finish()), 0);
    assert_eq!(out, b"\x06\0\0\0secret");

    // A plain writer wipes nothing.
    let mut w = Writer::new();
    w.bytes(&[7; 10]);
    assert_eq!(
        wiped_by(|| {
            w.bytes(&[9; 1000]);
        }),
        0
    );
    assert_eq!(wiped_by(|| drop(w)), 0);
}

#[test]
fn a_decode_error_reads_as_text() {
    assert_eq!(
        DecodeError::Truncated.to_string(),
        "plugin message ends early"
    );
}
