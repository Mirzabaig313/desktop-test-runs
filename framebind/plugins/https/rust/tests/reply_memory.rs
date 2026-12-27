//! How much of a response's body `ReplyWriter` holds at once, seen by an allocator of this test
//! binary's own.
//!
//! The allocator keeps a table of the thread's live blocks. At each free it counts the body's bytes
//! in all of them, the block about to be freed included, so bytes that lie in memory twice count
//! twice. Room that was reserved and never written counts as nothing, as it takes no page of the
//! system's.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::RefCell;

use framebind_plugin_https::platform::{ReplyError, ReplyWriter};

/// The room of one of the writer's pieces, `PIECE_BYTES` of `src/platform/pieces.rs`.
const PIECE: usize = 64 * 1024;
/// The byte every body here is made of; no other field of a reply holds it.
const BODY: u8 = 0xa7;
/// A reply's bytes before the body when no header is kept.
const PREFIX: usize = 13;
/// The blocks under this size are not watched: none holds a part of a body.
const WATCHED: usize = 1024;
const MAX_LIVE: usize = 128;

#[derive(Clone, Copy)]
struct Block {
    at: *mut u8,
    size: usize,
    /// How many blocks were made before it.
    number: usize,
}

struct Seen {
    is_on: bool,
    live: [Block; MAX_LIVE],
    live_count: usize,
    made: usize,
    /// The most bytes asked for and not freed.
    most_reserved: usize,
    /// The most bytes of the body in live blocks, at a free.
    most_held: usize,
    /// The number of each freed block of [`PIECE`] bytes, in the order of the frees.
    freed_pieces: [usize; MAX_LIVE],
    freed_count: usize,
    /// Set when a block was reallocated: no buffer of the writer is.
    reallocated: bool,
}

const NONE: Seen = Seen {
    is_on: false,
    live: [Block {
        at: std::ptr::null_mut(),
        size: 0,
        number: 0,
    }; MAX_LIVE],
    live_count: 0,
    made: 0,
    most_reserved: 0,
    most_held: 0,
    freed_pieces: [0; MAX_LIVE],
    freed_count: 0,
    reallocated: false,
};

thread_local! {
    /// Const-initialised and without a destructor, so the allocator reaches it without allocating.
    static SEEN: RefCell<Seen> = const { RefCell::new(NONE) };
}

/// Runs `f` on this thread's record while it is on. Never allocates.
fn record(f: impl FnOnce(&mut Seen)) {
    let _ = SEEN.try_with(|seen| {
        if let Ok(mut seen) = seen.try_borrow_mut()
            && seen.is_on
        {
            f(&mut seen);
        }
    });
}

impl Seen {
    fn made(&mut self, at: *mut u8, size: usize) {
        if at.is_null() || size < WATCHED {
            return;
        }
        // A full table is found by `watch`; an allocator does not panic.
        if self.live_count < MAX_LIVE {
            let number = self.made;
            self.live[self.live_count] = Block { at, size, number };
        }
        self.live_count += 1;
        self.made += 1;
        let live = self.live.iter().take(self.live_count);
        self.most_reserved = self.most_reserved.max(live.map(|block| block.size).sum());
    }

    fn freed(&mut self, at: *mut u8) {
        let live = &self.live[..self.live_count.min(MAX_LIVE)];
        let Some(index) = live.iter().position(|block| block.at == at) else {
            return;
        };
        let held = live.iter().map(body_bytes).sum();
        self.most_held = self.most_held.max(held);
        let block = self.live[index];
        if block.size == PIECE && self.freed_count < MAX_LIVE {
            self.freed_pieces[self.freed_count] = block.number;
            self.freed_count += 1;
        }
        self.live_count -= 1;
        self.live[index] = self.live[self.live_count.min(MAX_LIVE - 1)];
    }
}

/// How many bytes of `block` are the body's.
fn body_bytes(block: &Block) -> usize {
    // SAFETY: a live block of this size, which `Watching` made zeroed, so every byte of it is
    // initialised; nothing writes it while this slice lives.
    let bytes = unsafe { std::slice::from_raw_parts(block.at, block.size) };
    bytes.iter().filter(|&&byte| byte == BODY).count()
}

struct Watching;

#[global_allocator]
static WATCHING: Watching = Watching;

// SAFETY: every method hands the caller's arguments to the system allocator and gives its result,
// but for `alloc`, whose block is zeroed, which its contract allows. The record is a table of a
// const-initialised thread-local: it does not allocate, and its indexes are held to its length.
unsafe impl GlobalAlloc for Watching {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract is that of `alloc_zeroed`.
        unsafe { self.alloc_zeroed(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract, passed on.
        let at = unsafe { System.alloc_zeroed(layout) };
        record(|seen| seen.made(at, layout.size()));
        at
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record(|seen| seen.reallocated |= layout.size().max(size) >= WATCHED);
        // SAFETY: the caller's contract, passed on.
        unsafe { System.realloc(at, layout, size) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        record(|seen| seen.freed(at));
        // SAFETY: the caller's contract, passed on.
        unsafe { System.dealloc(at, layout) }
    }
}

/// What the allocator saw of `f` on this thread.
fn watch<R>(f: impl FnOnce() -> R) -> (R, Seen) {
    SEEN.with(|seen| {
        *seen.borrow_mut() = Seen {
            is_on: true,
            ..NONE
        };
    });
    let value = f();
    let seen = SEEN.with(|seen| seen.replace(NONE));
    assert!(seen.made > 0, "the allocator is this binary's");
    assert!(seen.live_count <= MAX_LIVE, "the table held every block");
    assert!(!seen.reallocated, "no buffer is reallocated");
    (value, seen)
}

/// Pushes a body of `len` bytes, in chunks no piece is a multiple of.
fn push(writer: &mut ReplyWriter, len: usize) -> Result<(), ReplyError> {
    let chunk = [BODY; 10_000];
    let mut left = len;
    while left > 0 {
        let now = left.min(chunk.len());
        writer.push_body(&chunk[..now])?;
        left -= now;
    }
    Ok(())
}

fn writer(hint: usize, cap: usize) -> ReplyWriter {
    let cap = u32::try_from(cap).expect("a cap of the wire");
    ReplyWriter::new(200, &[], hint, cap).expect("a valid reply")
}

/// The reply of a body of `len` bytes whose response names `hint`, and what its making took.
fn reply(hint: usize, len: usize) -> (Vec<u8>, Seen) {
    watch(|| {
        let mut writer = writer(hint, 32 * 1024 * 1024);
        push(&mut writer, len).expect("within the cap");
        writer.finish()
    })
}

#[test]
fn a_body_with_no_named_length_is_held_once() {
    let len = 20 * PIECE + 5;
    let (reply, seen) = reply(0, len);
    assert_eq!(reply.len(), PREFIX + len);
    assert_eq!(reply.capacity(), reply.len(), "exactly its length");
    // A piece is counted at its free, when its bytes are copied: wiped, they count once.
    assert!(
        (len..=len + PIECE).contains(&seen.most_held),
        "{} bytes of a body of {len}",
        seen.most_held
    );
}

#[test]
fn the_newest_piece_is_freed_first() {
    let count = 60;
    let (_reply, seen) = reply(0, count * PIECE);
    let freed = &seen.freed_pieces[..seen.freed_count];
    assert_eq!(freed.len(), count);
    assert!(freed.is_sorted_by(|one, next| one > next), "{freed:?}");
    assert_eq!(
        freed[0] - freed[count - 1],
        count - 1,
        "nothing between them"
    );
    // The list of the pieces, the pieces and the reply.
    assert_eq!(seen.made, count + 2);
}

#[test]
fn a_body_within_its_named_length_is_never_copied() {
    let len = 5 * PIECE;
    for named in [len, len + 1_000] {
        let (reply, seen) = reply(named, len);
        assert_eq!(reply.len(), PREFIX + len);
        assert_eq!(seen.made, 1, "the reply's own buffer alone");
        assert_eq!(seen.most_reserved, PREFIX + named);
    }
}

#[test]
fn the_body_past_a_short_length_goes_on_in_pieces() {
    let (named, len) = (PIECE + 7, 12 * PIECE);
    let (reply, seen) = reply(named, len);
    assert_eq!(reply.len(), PREFIX + len);
    assert!(reply[PREFIX..].iter().all(|&byte| byte == BODY));
    let most = len + named + PIECE;
    assert!(seen.most_held <= most, "{} over {most}", seen.most_held);
}

#[test]
fn a_length_that_lies_reserves_no_more_than_the_cap() {
    let cap = 3 * PIECE + 100;
    for hint in [0, 1, PIECE, cap - 1, cap, cap + 1, usize::MAX] {
        let ((), seen) = watch(|| {
            let mut writer = writer(hint, cap);
            push(&mut writer, cap).expect("a body of the cap");
            assert_eq!(writer.push_body(&[BODY]), Err(ReplyError::TooLarge));
        });
        // The list of the pieces is under `WATCHED` here.
        let most = PREFIX + cap;
        assert!(seen.most_reserved <= most, "{hint}: {}", seen.most_reserved);
    }
}
