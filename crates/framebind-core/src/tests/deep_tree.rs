//! A ten thousand deep tree builds, draws and drops on a small stack.

use framebind_layout::{Edges, LayoutStyle};

use super::{body, painter};
use crate::{App, BuildCx, Warning, create_scope};

#[test]
fn a_ten_thousand_deep_tree_draws_on_a_small_stack() {
    const DEPTH: usize = 10_000;
    let run = || {
        let mut app = App::new(painter(), move || {
            move |cx: &mut BuildCx| {
                // Each level in a scope of its own, inside the one above, as nested
                // components make them.
                let mut scope = None;
                let mut ids = Vec::with_capacity(DEPTH);
                for _ in 0..DEPTH {
                    let s = create_scope(scope);
                    ids.push(s.run(|| {
                        let e = cx.element();
                        cx.bind_layout(e, || LayoutStyle {
                            padding: Edges::all(0.01),
                            ..LayoutStyle::default()
                        });
                        e
                    }));
                    scope = Some(s);
                }
                let leaf = cx.text(|| "deep".to_owned(), body);
                cx.on_tap(leaf, || {});
                ids.push(leaf);
                // From the bottom up, so each `set_children` walks a short ancestor chain.
                for pair in ids.windows(2).rev() {
                    cx.set_children(pair[0], &[pair[1]]);
                }
                ids[0]
            }
        });
        app.set_viewport(400, 800, 1.0);
        let f = app.frame(0).expect("frame");
        assert!(f.scene.instance_counts().iter().sum::<usize>() < DEPTH);
        let tree = app.accessibility_tree();
        assert!(tree.nodes.len() > 1);
        // Layout left the levels past its cap out, and said so once, for the host's log.
        assert_eq!(
            app.take_warnings(),
            [Warning {
                kind: "LayoutTooDeep",
                count: 1
            }]
        );
        // Removing it all goes on the same small stack.
        drop(app);
    };
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(run)
        .expect("thread")
        .join()
        .expect("no stack overflow");
}
