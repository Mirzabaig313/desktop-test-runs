//! The warnings channel: `warn` and `App::take_warnings`.

use super::one_child;
use crate::{Warning, warn};

#[test]
fn warnings_are_drained_by_kind_with_their_counts() {
    let (mut app, _) = one_child(10.0);
    assert_eq!(app.take_warnings(), []);
    app.update(|| {
        warn("ListRowsCut", 2);
        warn("Other", 1);
        warn("ListRowsCut", 3);
    });
    assert_eq!(
        app.take_warnings(),
        [
            Warning {
                kind: "ListRowsCut",
                count: 5
            },
            Warning {
                kind: "Other",
                count: 1
            }
        ]
    );
    assert_eq!(app.take_warnings(), [], "drained");
}
