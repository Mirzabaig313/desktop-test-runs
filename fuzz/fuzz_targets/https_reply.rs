#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is `[kept count][body cap, u32 LE][reply]`: the entry decodes the reply as the answer
// to a request with that many kept names and that body cap, the way `Https::send` reads a
// platform half's reply. `seed-https-vectors.sh` writes the seeds from the `reply-` lines of
// `plugins/https/wire-vectors.txt`.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_https::fuzz_entry::https_reply(data);
});
