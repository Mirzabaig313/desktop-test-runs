//! The recorded public surface of `framebind-test`, as `framebind-core`'s `public_api` test
//! records that crate's: a later change to it is a conscious one.

#[path = "../../framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path the crate root and its public modules export. A removed or renamed item fails to
/// compile here; `surface` records the methods too.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_test::heap::{CountingAllocator, count, is_installed};
    use framebind_test::images::{FakeAssets, FakeDecoder, Gate};
    use framebind_test::plugin::half::{CallTicket, EventLog, HalfDriver, SentEvent};
    use framebind_test::plugin::{
        SentCall, assert_blocking_limit, assert_channel_contract, assert_channel_limit,
        assert_no_logging, delivered, sent_calls,
    };
    use framebind_test::wire_vectors::{
        Vector, VectorError, hex_bytes, hex_field, hex_text, pairs, sections, text_field,
    };
    use framebind_test::{
        FIXTURE_FONT, FRAME_NS, Finder, FoundNode, MAX_SETTLE_FRAMES, TestApp, TestAppConfig,
        TestNative, accesskit, painter,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-test");
}
