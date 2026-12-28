//! A layer the shell attaches gets its newest picture drawn again (`HostCore::draw_again_on_new_surfaces`):
//! iPhones and Macs can lose the last of a new layer's first frames. When and how often is tested in
//! `framebind-host` (`host/tests/new_surface.rs`); a layer in no window soon gives no drawable.

use super::*;

/// Draws until the app wants no frame, from `now` on, and returns the time of the last one handed over.
fn drawn_until_rest(host: i64, mut now: i64) -> i64 {
    let mut newest = now;
    for _ in 0..600 {
        let before = framebind_host_submitted_frames(host);
        let wanted = framebind_host_frame(host, now);
        if framebind_host_submitted_frames(host) > before {
            newest = now;
        }
        if !wanted {
            return newest;
        }
        now += 16_000_000;
    }
    panic!("the page comes to rest");
}

#[test]
fn the_shell_is_woken_again_for_each_new_layer() {
    let host = new_host();
    framebind_host_config(host, 2.0, 1.0, 0, false);
    for start in [16_000_000, 60_000_000_000] {
        let Some(_layer) = attached(host, 64) else {
            framebind_host_destroy(host);
            return;
        };
        let newest = drawn_until_rest(host, start);
        assert_eq!(framebind_host_next_deadline_ns(host), newest + 100_000_000);
        framebind_host_detach_layer(host);
        assert_eq!(framebind_host_next_deadline_ns(host), -1);
    }
    framebind_host_destroy(host);
}
