use crate::orientation::{MAX_EXIF_BYTES, Orientation};

/// One directory entry: tag, type, count and the four value bytes.
type Entry = (u16, u16, u32, [u8; 4]);

struct Block {
    big_endian: bool,
    bytes: Vec<u8>,
}

impl Block {
    fn u16(&mut self, number: u16) {
        self.bytes.extend(if self.big_endian {
            number.to_be_bytes()
        } else {
            number.to_le_bytes()
        });
    }

    fn u32(&mut self, number: u32) {
        self.bytes.extend(if self.big_endian {
            number.to_be_bytes()
        } else {
            number.to_le_bytes()
        });
    }
}

/// A TIFF block with one directory at `offset`, which names `next` as the one after it.
fn block(big_endian: bool, offset: u32, entries: &[Entry], next: u32) -> Vec<u8> {
    let mut block = Block {
        big_endian,
        bytes: if big_endian { b"MM" } else { b"II" }.to_vec(),
    };
    block.u16(42);
    block.u32(offset);
    block.bytes.resize(8.max(offset as usize), 0);
    block.u16(entries.len() as u16);
    for (tag, kind, count, value) in entries {
        block.u16(*tag);
        block.u16(*kind);
        block.u32(*count);
        block.bytes.extend(value);
    }
    block.u32(next);
    block.bytes
}

/// A little-endian block that says the picture is turned by `value`.
fn turned(value: u16) -> Vec<u8> {
    let [low, high] = value.to_le_bytes();
    block(false, 8, &[(0x0112, 3, 1, [low, high, 0, 0])], 0)
}

fn is_upright(exif: &[u8]) -> bool {
    Orientation::from_exif(exif) == Orientation::UPRIGHT
}

/// The rows of `stored` put upright by the orientation an EXIF block with `value` names.
fn upright(value: u16, stored: &[&str]) -> Vec<String> {
    let orientation = Orientation::from_exif(&turned(value));
    let sides = (stored[0].len() as u32, stored.len() as u32);
    let (width, height) = orientation.turned_sides(sides);
    assert_eq!(orientation.turned_sides((width, height)), sides);
    let mut picture = vec![vec![b'.'; width as usize]; height as usize];
    for (y, row) in (0..).zip(stored) {
        for (x, letter) in (0..).zip(row.bytes()) {
            let (column, line) = orientation.upright_position((x, y), sides);
            picture[line as usize][column as usize] = letter;
        }
    }
    picture
        .into_iter()
        .map(|row| String::from_utf8(row).expect("letters"))
        .collect()
}

#[test]
fn each_of_the_eight_turns_is_upright() {
    // The upright picture is ABC over DEF. The EXIF standard says where the first stored row and
    // the first stored column lie in it, and that gives what each file holds.
    let stored: [(u16, &[&str]); 8] = [
        (1, &["ABC", "DEF"]),     // row at the top, column at the left
        (2, &["CBA", "FED"]),     // top, right
        (3, &["FED", "CBA"]),     // bottom, right
        (4, &["DEF", "ABC"]),     // bottom, left
        (5, &["AD", "BE", "CF"]), // left, top
        (6, &["CF", "BE", "AD"]), // right, top
        (7, &["FC", "EB", "DA"]), // right, bottom
        (8, &["DA", "EB", "FC"]), // left, bottom
    ];
    for (value, rows) in stored {
        assert_eq!(upright(value, rows), ["ABC", "DEF"], "orientation {value}");
    }
}

#[test]
fn an_exif_block_in_both_byte_orders() {
    let orientation = Orientation::from_exif(&turned(6));
    assert_eq!(orientation.turned_sides((3, 2)), (2, 3));
    let big_endian = block(true, 8, &[(0x0112, 3, 1, [0, 6, 0, 0])], 0);
    assert_eq!(Orientation::from_exif(&big_endian), orientation);
    // As a JPEG segment and some WebP files hold it.
    let prefixed = [b"Exif\0\0".to_vec(), big_endian].concat();
    assert_eq!(Orientation::from_exif(&prefixed), orientation);
}

#[test]
fn the_tag_is_found_among_others() {
    let entries = [
        (0x010f, 2, 6, [90, 0, 0, 0]),
        (0x0112, 3, 1, [3, 0, 0, 0]),
        (0x8769, 4, 1, [0xff; 4]),
    ];
    let found = Orientation::from_exif(&block(false, 40, &entries, 0));
    assert_eq!(found, Orientation::from_exif(&turned(3)));
    assert!(found != Orientation::UPRIGHT);
}

#[test]
fn a_looping_exif_offset_ends() {
    // The next directory is this one, and an entry points at it as a directory of its own.
    let entries = [(0x8769, 4, 1, [8, 0, 0, 0])];
    assert!(is_upright(&block(false, 8, &entries, 8)));
    // The first directory is the header itself.
    let mut onto_itself = turned(6);
    onto_itself[4..8].copy_from_slice(&[0; 4]);
    assert!(is_upright(&onto_itself));
}

#[test]
fn an_unusable_tag_means_upright() {
    for value in [0, 9, 256, u16::MAX] {
        assert!(is_upright(&turned(value)), "value {value}");
    }
    // The wrong type, no value, and two values.
    for (kind, count) in [(4, 1), (1, 1), (3, 0), (3, 2), (3, u32::MAX)] {
        let entries = [(0x0112, kind, count, [6, 0, 0, 0])];
        assert!(is_upright(&block(false, 8, &entries, 0)));
    }
    assert!(is_upright(&block(false, 8, &[], 0)));
}

#[test]
fn a_cut_exif_block_means_upright() {
    let whole = turned(6);
    // The entry ends 4 bytes before the block does; what is behind it is not read.
    let entry_end = whole.len() - 4;
    for length in 0..entry_end {
        assert!(is_upright(&whole[..length]), "{length} bytes");
    }
    assert!(!is_upright(&whole[..entry_end]));
}

#[test]
fn a_lying_directory_ends_at_the_block() {
    let length = turned(6).len() as u32;
    for offset in [
        length - 1,
        length,
        0x7fff_ffff,
        0x8000_0000,
        u32::MAX - 1,
        u32::MAX,
    ] {
        let mut bytes = turned(6);
        bytes[4..8].copy_from_slice(&offset.to_le_bytes());
        assert!(is_upright(&bytes), "offset {offset}");
    }
    // More entries than there are, with no orientation among them.
    let mut bytes = block(false, 8, &[(0x010f, 2, 1, [0; 4])], 0);
    bytes[8..10].copy_from_slice(&u16::MAX.to_le_bytes());
    assert!(is_upright(&bytes));
    // None, with one there.
    let mut bytes = turned(6);
    bytes[8..10].copy_from_slice(&[0, 0]);
    assert!(is_upright(&bytes));
}

#[test]
fn a_block_that_is_no_tiff_means_upright() {
    for (offset, value) in [(0, b'M'), (1, b'M'), (2, 43), (3, 1)] {
        let mut bytes = turned(6);
        bytes[offset] = value;
        assert!(is_upright(&bytes), "byte {offset}");
    }
}

#[test]
fn an_exif_block_past_the_cap_means_upright() {
    let mut bytes = turned(6);
    bytes.resize(MAX_EXIF_BYTES, 0);
    assert!(!is_upright(&bytes));
    bytes.push(0);
    assert!(is_upright(&bytes));
}

#[test]
fn the_far_corner_of_the_largest_sides_turns() {
    // Turned by 6, the last stored column is the last upright row, the last stored row the first
    // upright column.
    let orientation = Orientation::from_exif(&turned(6));
    let stored = (u32::MAX, 32_768);
    let corner = orientation.upright_position((u32::MAX - 1, 32_767), stored);
    assert_eq!(corner, (0, u32::MAX - 1));
    // A picture with no pixels has no position to ask for; its sides still turn.
    assert_eq!(orientation.turned_sides((0, 5)), (5, 0));
}
