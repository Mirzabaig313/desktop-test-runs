//! Records the crate's public API, so that a change to it is a deliberate one.

#[path = "../../../../crates/framebind-core/tests/surface/mod.rs"]
mod surface;

#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_plugin_https::platform::{
        Accepted, AllowedHosts, DEFAULT_CONCURRENCY, ErrorCode, MAX_CONCURRENCY, ReplyError,
        ReplyWriter, RequestBody, RunningCall, RunningCalls, SEND, TaskSpec, WireRequest,
        WireRequestError, accept, check_concurrency, decode_request,
    };
    use framebind_plugin_https::{
        CHANNEL, ConfigError, DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_DEADLINE_MS, Https, HttpsConfig,
        HttpsError, MAX_ALLOWED_HOSTS, MAX_BODY_BYTES, MAX_CONNECT_TIMEOUT_MS, MAX_DEADLINE_MS,
        MAX_HEADER_BYTES, MAX_HEADERS, MAX_KEPT_HEADERS, MAX_KEPT_VALUE_BYTES, MAX_MESSAGE_BYTES,
        MAX_URL_BYTES, Method, Request, RequestError, Response, image_loader,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-plugin-https");
}
