//! The wipes of lists that held shaped or laid-out text, and their counts for the tests.

#[cfg(test)]
use super::{Wiped, count_wipe, wipes};

/// Overwrites `v` with `zero` up to its capacity and leaves it that long, so no element it held
/// and no slot of its room past the end keeps a value. Allocates nothing: the length never
/// passes the capacity. The list's capacity, and so the size of the block it frees, is left as
/// it was.
///
/// Every list of shaped or laid-out text is wiped here, not with `zeroize`'s own wipe for
/// `Vec`: one function counts every list for the tests, and it leaves the list at its full
/// capacity, so a test reads that the room past the old length is zero too.
pub(crate) fn wipe_vec<T: Copy>(v: &mut Vec<T>, zero: T) {
    // A list of a zero-sized type has a capacity of `usize::MAX`: refused when compiled.
    const { assert!(size_of::<T>() > 0, "wipe_vec of a zero-sized type") };
    v.clear();
    v.resize(v.capacity(), zero);
    // Keeps the writes from being removed as dead stores before the free that follows.
    zeroize::optimization_barrier(v.as_slice());
    #[cfg(test)]
    count_list_wipe(size_of_val(v.as_slice()));
}

/// The least room, in items, [`reserve_wiped`] gives a list: lists of glyph shapes start big
/// enough that most outlines never grow them.
const MIN_WIPED_ROOM: usize = 64;

/// Makes room in `v` for `more` more items. A list that is full moves to a block of its own and
/// the old block is wiped ([`wipe_vec`]) before it is freed, so growing leaves no block of glyph
/// shapes, which tell what text was drawn, to the allocator. `Vec`'s own growth would free the
/// old block as it is. The new room is at least double the old and [`MIN_WIPED_ROOM`] items.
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

/// Zeroes the room of `v` past its length: the slots a `retain` moved entries down from, or an
/// `append` moved them out of, still hold bitwise copies of entries that are alive elsewhere or
/// were dropped (and wiped) in place. The entries are not `Copy`, so [`wipe_vec`] cannot reach
/// them: each slot is overwritten with zero bytes (`MaybeUninit::zeroed`, no `unsafe`), and the
/// barrier keeps the writes from being removed as dead stores before the block is freed.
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

/// `v.retain(keep)`, then the room it leaves is zeroed when anything was removed
/// ([`wipe_spare`]).
pub(super) fn retain_wiping<T>(v: &mut Vec<T>, keep: impl FnMut(&T) -> bool) {
    let before = v.len();
    v.retain(keep);
    if v.len() < before {
        wipe_spare(v);
    }
}

/// Makes room in `v` for `more` more entries that are not `Copy`: when it has none the
/// entries move to a larger block and the room the old block keeps is zeroed ([`wipe_spare`])
/// before it is freed, where `Vec`'s growth would free it with the entries' bytes in it.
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
    /// The bytes [`wipe_vec`] overwrote on this thread, spare room included.
    static LIST_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts one list wiped (test builds only): `bytes` is its whole block.
#[cfg(test)]
fn count_list_wipe(bytes: usize) {
    count_wipe(Wiped::List);
    let _ = LIST_BYTES.try_with(|b| b.set(b.get() + bytes));
}

/// The lists [`wipe_vec`] wiped on this thread so far and the bytes of their blocks, for the
/// tests of the rasteriser's lists.
#[cfg(test)]
pub(crate) fn list_wipes() -> (usize, usize) {
    (
        wipes()[Wiped::List as usize],
        LIST_BYTES.with(std::cell::Cell::get),
    )
}
