//! What a message leaves behind on a connection that is kept.

use framebind_test::free_spy::watch;
use futures_lite::FutureExt;

use crate::notification::tests::fixture::{PortalService, TestBus, bounded};
use crate::{PORTAL_PATH, connect, drive, end_connection, portal_object};

const MARKER: &str = "a text that came over the bus";

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_message_that_is_dropped_leaves_no_copy() {
    let bus = TestBus::start();
    let _portal = PortalService::serve(&bus.address, async |connection, message| {
        let _ = connection.reply(&message.header(), &MARKER).await;
    });
    let connection = bounded(connect(&bus.bus())).expect("the bus takes it");
    let ask = async {
        let object = portal_object(&connection, PORTAL_PATH, "org.example.Interface").await?;
        object.call_method("Method", &()).await.ok()
    };
    let answer = bounded(ask.or(drive(&connection))).expect("the portal answers");
    let ((), freed) = watch(MARKER, || {
        assert_eq!(answer.body().deserialize::<&str>().ok(), Some(MARKER));
        drop(answer);
    });
    assert_eq!(freed, 1, "the message's own block");
    let ((), freed) = watch(MARKER, || bounded(end_connection(connection)));
    assert_eq!(freed, 0, "the connection had kept a copy");
}
