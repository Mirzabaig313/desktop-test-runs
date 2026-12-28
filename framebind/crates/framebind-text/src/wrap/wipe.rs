//! Wipes lists that held shaped or laid-out text.

#[cfg(test)]
use super::{Wiped, count_wipe, wipes};

/// Overwrites `v` with `zero` up to its capacity and leaves it at that length. Allocates nothing.
/// The size of the block it later frees still shows how long the list was.
///
/// Used instead of `zeroize`'s wipe for `Vec` so that tests can count the wipes and read the zeros
/// in the spare room.
pub(crate) fn wipe_vec<T: Copy>(v: &mut Vec<T>, zero: T) {
    // A zero-sized type has a capacity of `usize::MAX`.
    const { assert!(size_of::<T>() > 0, "wipe_vec of a zero-sized type") };
    v.clear();
    v.resize(v.capacity(), zero);
    // Keeps the writes from being removed as dead stores before the free that follows.
    zeroize::optimization_barrier(v.as_slice());
    #[cfg(test)]
    count_list_wipe(size_of_val(v.as_slice()));
}

/// The least room, in items, that [`reserve_wiped`] gives a list. Most outlines never outgrow it.
const MIN_WIPED_ROOM: usize = 64;

/// Makes room in `v` for `more` more items. `Vec`'s own growth would free the old block with glyph
/// shapes in it, so this copies to a new block and wipes the old one.
pub(crate) fn reserve_wiped<T: Copy>(v: &mut Vec<T>, more: usize, zero: T) {
    if v.capacity() - v.len() >= more {
        return;
    }
    let doubled = v.capacity().saturating_mul(2);
    let room = v
        .len()
        .saturating_add(more)
        .max(doubled)
        .max(MIN_WIPED_ROOM);
    let mut bigger = Vec::with_capacity(room);
    bigger.extend_from_slice(v);
    if v.capacity() > 0 {
        wipe_vec(v, zero);
    }
    *v = bigger;
}

/// Zeroes the room of `v` past its length. After a `retain` or an `append` those slots still hold
/// bitwise copies of entries. The entries are not `Copy`, so [`wipe_vec`] cannot be used.
fn wipe_spare<T>(v: &mut Vec<T>) {
    let spare = v.spare_capacity_mut();
    if spare.is_empty() {
        return;
    }
    for slot in spare.iter_mut() {
        *slot = std::mem::MaybeUninit::zeroed();
    }
    zeroize::optimization_barrier(&*spare);
    #[cfg(test)]
    count_list_wipe(std::mem::size_of_val(&*spare));
}

/// `v.retain(keep)`, then zeroes the room it leaves.
pub(super) fn retain_wiping<T>(v: &mut Vec<T>, keep: impl FnMut(&T) -> bool) {
    let before = v.len();
    v.retain(keep);
    if v.len() < before {
        wipe_spare(v);
    }
}

/// Makes room in `v` for `more` more entries. As [`reserve_wiped`], for entries that are not
/// `Copy`.
pub(super) fn reserve_entries<T>(v: &mut Vec<T>, more: usize) {
    if v.capacity() - v.len() >= more {
        return;
    }
    let room = v
        .len()
        .saturating_add(more)
        .max(v.capacity().saturating_mul(2))
        .max(4);
    let mut bigger = Vec::with_capacity(room);
    bigger.append(v);
    wipe_spare(v);
    *v = bigger;
}

#[cfg(test)]
thread_local! {
    /// The bytes that list wipes overwrote on this thread, spare room included.
    static LIST_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `bytes` is the size of the whole block.
#[cfg(test)]
fn count_list_wipe(bytes: usize) {
    count_wipe(Wiped::List);
    let _ = LIST_BYTES.try_with(|b| b.set(b.get() + bytes));
}

/// The lists wiped on this thread so far and the bytes of their blocks.
#[cfg(test)]
pub(crate) fn list_wipes() -> (usize, usize) {
    (
        wipes()[Wiped::List as usize],
        LIST_BYTES.with(std::cell::Cell::get),
    )
}
