#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is `[file cap, u32 LE][reply]`: the entry decodes the reply with that cap (held to
// `MAX_PICKED_FILE_BYTES`), the way `FilePicker::pick` reads a platform half's reply.
// `seed-file-picker-vectors.sh` writes the seeds from the `pick-reply` lines of
// `plugins/file-picker/wire-vectors.txt`.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_file_picker::fuzz_entry::file_picker_reply(data);
});
