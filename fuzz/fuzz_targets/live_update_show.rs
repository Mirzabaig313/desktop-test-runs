#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is a `SHOW` request's payload: the entry reads it the way a platform half written in
// Rust reads one, writes what decodes back as the same bytes, and holds what passes the rules to
// the limits. `seed-live-update-vectors.sh` writes the seeds from the `show` lines of
// `plugins/live-update/wire-vectors.txt`.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_live_update::fuzz_entry::live_update_show(data);
});
