//! Counts the heap operations of a pick. A binary of its own, as the crate's unit tests install
//! another allocator.

use std::io::{self, Read};
use std::sync::Arc;

use framebind_core::plugin::{HalfCall, HalfReply, PlatformHalf, PluginError};
use framebind_plugin_file_picker::platform::{
    FilePickerEngine, ItemReader, PICK, PickCancel, PickReply, PickedItem, PickerSource, Shown,
};
use framebind_test::heap::{CountingAllocator, count};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

#[derive(Clone, Copy)]
struct Picks {
    len: u64,
    hint: Option<u64>,
}

impl PickerSource for Picks {
    fn show(&self, _: &[&str], _: &PickCancel) -> Result<Shown, PluginError> {
        Ok(Shown::Picked(Box::new(*self)))
    }
}

impl PickedItem for Picks {
    fn read(self: Box<Self>, reader: &ItemReader<'_>) -> Result<PickReply, PluginError> {
        let mut bytes = io::repeat(b'x').take(self.len);
        reader.read("a.bin", None, self.hint, &mut bytes)
    }
}

fn pick_ops(len: u64, hint: Option<u64>) -> u64 {
    let engine = FilePickerEngine::new(Picks { len, hint });
    let reply = HalfReply::new(
        1,
        true,
        Arc::default(),
        Arc::new(move |_, result| {
            let bytes = result.expect("a file");
            assert!(u64::try_from(bytes.len()).expect("fits") > len);
        }),
    );
    let call = HalfCall::new(1, PICK, true, vec![1, 0, 0, 0, 0], reply);
    count(|| engine.call(call)).1
}

#[test]
fn a_right_hint_makes_one_buffer() {
    const FILE_BYTES: u64 = 1 << 20;
    // Lets a thread local or a lock made on first use be made.
    pick_ops(1, Some(1));
    let one_byte = pick_ops(1, Some(1));
    assert_eq!(pick_ops(FILE_BYTES, Some(FILE_BYTES)), one_byte);
    // 64 KiB of room, doubled four times to 1 MiB. Each growth makes one block and frees one. The
    // bytes before the file's double too, which leaves room for the read that finds the end.
    assert_eq!(pick_ops(FILE_BYTES, None), one_byte + 2 * 4);
}
