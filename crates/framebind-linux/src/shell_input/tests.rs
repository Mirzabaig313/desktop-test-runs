//! What the shell's one pass over the app's requests lets go of.

use framebind_core::PlatformRequest;
use framebind_host::driver::drop_request;
use framebind_test::free_spy;

/// A copy can be a revealed password, and a link or a share can carry a token: each text is wiped
/// before its memory is given back, also in an app whose allocator zeroes nothing.
#[test]
fn a_request_let_go_leaves_no_text() {
    const MARKER: &str = "token-of-a-request-nobody-takes";
    let text = || MARKER.to_owned();
    let requests = [
        PlatformRequest::Copy {
            text: text(),
            sensitive: true,
            serial: 1,
        },
        PlatformRequest::OpenUrl { url: text() },
        PlatformRequest::ShareText { text: text() },
    ];
    for request in requests {
        let ((), freed) = free_spy::watch(MARKER, || drop_request(request));
        assert_eq!(freed, 0, "a block was freed with the text");
    }
}
