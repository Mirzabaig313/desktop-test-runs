use super::{BLOCK, Blocks};

#[test]
fn every_index_finds_its_value_across_blocks() {
    let mut list = Blocks::default();
    assert_eq!(list.len(), 0);
    assert!(list.get(0).is_none());
    let count = 2 * BLOCK + 3;
    for i in 0..count {
        assert_eq!(list.len(), i);
        list.push(i);
    }
    assert_eq!(list.len(), count);
    for i in 0..count {
        assert_eq!(list.get(i), Some(&i));
        *list.get_mut(i).expect("pushed") += 1;
    }
    assert!(list.get(count).is_none() && list.get_mut(count).is_none());
    assert!(list.get(usize::MAX).is_none());
    assert!(list.iter().copied().eq(1..=count));
    list.iter_mut().for_each(|value| *value -= 1);
    assert!(list.iter().copied().eq(0..count));
}

#[test]
fn growing_moves_no_value() {
    let mut list = Blocks::default();
    list.push(0);
    let first: *const usize = list.get(0).expect("pushed");
    (1..10 * BLOCK).for_each(|i| list.push(i));
    assert!(std::ptr::eq(first, list.get(0).expect("pushed")));
}
