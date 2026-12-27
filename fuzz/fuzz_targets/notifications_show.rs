#![no_main]

use libfuzzer_sys::fuzz_target;

// An input is the payload of a `SHOW`, a `SCHEDULE` or a `REMOVE` request: the entry reads it as
// each, the way a platform half written in Rust does, writes what decodes back as the same bytes,
// and holds what passes the rules to the limits. `seed-notifications-vectors.sh` writes the seeds
// from the lines of those three in `plugins/notifications/wire-vectors.txt`.
fuzz_target!(|data: &[u8]| {
    framebind_plugin_notifications::fuzz_entry::notifications_show(data);
});
