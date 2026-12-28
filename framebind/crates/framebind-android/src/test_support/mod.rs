//! Test doubles for the host tests, and the counting allocator they run on.

use framebind_text::Font;

pub use framebind_host::testing::*;

mod memo_reads;

const FONT: &[u8] = include_bytes!("../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

pub fn font() -> Font {
    Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses")
}

/// Counts over the allocator that wipes on free. Doctests do not run on it.
#[global_allocator]
static COUNTING: heap::Counting<crate::ZeroOnFree> =
    heap::Counting::new(crate::ZeroOnFree::system());

/// A hover exit with nothing hovered queues an empty batch without asking for a tree.
pub fn queued_events() -> accesskit_android::QueuedEvents {
    struct NoTree;
    impl accesskit::ActivationHandler for NoTree {
        fn request_initial_tree(&mut self) -> Option<accesskit::TreeUpdate> {
            panic!("a hover exit asks for no tree")
        }
    }
    accesskit_android::Adapter::default()
        .on_hover_event(
            &mut NoTree,
            crate::accessibility::ACTION_HOVER_EXIT,
            0.0,
            0.0,
        )
        .expect("a hover is the adapter's to handle")
}
