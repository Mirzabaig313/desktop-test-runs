use std::hash::{BuildHasher, Hash};

use super::*;
use crate::atlas::GlyphKey;

fn hash(value: impl Hash) -> u64 {
    FxBuildHasher::default().hash_one(value)
}

#[test]
fn equal_keys_hash_equal_and_near_keys_apart() {
    let key = |glyph| GlyphKey {
        font_id: 1,
        glyph,
        px_q: 64,
        subpx_x: 2,
        weight: 400,
    };
    assert_eq!(hash(key(7)), hash(key(7)));
    // Neighbouring glyphs, as a line of text has, land in different low bits (the bits a
    // table indexes by) and different top 7 bits (the bits hashbrown tags slots with).
    let hashes: Vec<u64> = (0..256).map(|g| hash(key(g))).collect();
    let low: HashSet<u64> = hashes.iter().map(|h| h & 0xff).collect();
    let top: HashSet<u64> = hashes.iter().map(|h| h >> 57).collect();
    assert!(low.len() > 128, "{} distinct low bytes of 256", low.len());
    assert!(top.len() > 64, "{} distinct tags of 256", top.len());
}

#[test]
fn byte_strings_hash_by_content_and_split() {
    let bytes = |parts: &[&[u8]]| {
        let mut h = FxHasher::default();
        for p in parts {
            h.write(p);
        }
        h.finish()
    };
    assert_eq!(bytes(&[b"0123456789"]), bytes(&[b"0123456789"]));
    assert_ne!(bytes(&[b"0123456789"]), bytes(&[b"0123456788"]));
    assert_ne!(bytes(&[b"ab", b"c"]), bytes(&[b"a", b"bc"]));
    assert_ne!(bytes(&[b""]), bytes(&[b"\0"]));
}

#[test]
fn maps_work_as_std_maps() {
    let mut map: FxHashMap<u32, u32> = FxHashMap::default();
    for i in 0..10_000 {
        map.insert(i, i * 2);
    }
    assert_eq!(map.len(), 10_000);
    assert!((0..10_000).all(|i| map[&i] == i * 2));
    let set: FxHashSet<u64> = (0..100).collect();
    assert!(set.contains(&99) && !set.contains(&100));
}
