//! `provide` and `inherited` through views: what finds the value (a child, a handler, a timer,
//! children bound later, a canvas, results from other threads), what does not (a sibling, the
//! view around it), and when the value drops.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use crate::testing::AppCounts;

use super::{painter, placed, sized, slot, take, tap_at};
use crate::{
    App, BuildCx, ElementId, Signal, View, after, create_scope, inherited, on_cleanup, provide,
    signal, spawn, ui_channel,
};

const MS: i64 = 1_000_000;

pub(crate) struct Level(pub(crate) u32);

/// The nearest [`Level`], as its number.
pub(crate) fn level() -> Option<u32> {
    inherited::<Level>().map(|found| found.0)
}

/// What each reader found, in the order they read.
type Found = Rc<RefCell<Vec<Option<u32>>>>;

/// A view that notes the nearest [`Level`] as it builds.
fn reader(found: &Found) -> impl View + use<> {
    let found = Rc::clone(found);
    move |cx: &mut BuildCx| {
        found.borrow_mut().push(level());
        cx.element()
    }
}

/// `parts` under one element, each built in the scope this view builds in.
fn group(parts: Vec<Box<dyn View>>) -> impl View {
    move |cx: &mut BuildCx| {
        let root = cx.element();
        let parts: Vec<ElementId> = parts.into_iter().map(|part| part.build(cx)).collect();
        cx.set_children(root, &parts);
        root
    }
}

/// An app over the view `root` returns, with a first frame drawn.
fn app<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> App {
    let mut app = App::new(painter(), root);
    app.set_viewport(400, 800, 1.0);
    app.frame(0);
    app
}

#[test]
fn a_child_view_reads_the_nearest_value() {
    let found = Found::default();
    let f = Rc::clone(&found);
    let _app = app(move || {
        provide(Level(1), move || {
            let inner = Rc::clone(&f);
            group(vec![
                Box::new(reader(&f)),
                Box::new(provide(Level(2), move || reader(&inner))),
                // After the nested one: the outer value is as it was.
                Box::new(reader(&f)),
            ])
        })
    });
    assert_eq!(*found.borrow(), [Some(1), Some(2), Some(1)]);
}

#[test]
fn a_sibling_sees_nothing() {
    let found = Found::default();
    let (f, inner) = (Rc::clone(&found), Rc::clone(&found));
    let _app = app(move || {
        group(vec![
            Box::new(provide(Level(1), move || reader(&inner))),
            Box::new(reader(&f)),
        ])
    });
    assert_eq!(*found.borrow(), [Some(1), None]);
}

#[test]
fn the_view_around_it_keeps_its_own_value() {
    let found = Found::default();
    let (f, inner) = (Rc::clone(&found), Rc::clone(&found));
    let mut app = app(move || {
        provide(Level(1), move || {
            move |cx: &mut BuildCx| {
                let root = cx.element();
                let late = Rc::clone(&f);
                cx.on_tap(root, move || late.borrow_mut().push(level()));
                let child = provide(Level(2), move || reader(&inner)).build(cx);
                f.borrow_mut().push(level());
                cx.set_children(root, &[child]);
                root
            }
        })
    });
    tap_at(&mut app, 5.0, 5.0);
    assert_eq!(*found.borrow(), [Some(2), Some(1), Some(1)]);
}

#[test]
fn a_view_functions_body_finds_the_value() {
    /// Looks in its body, before the view it returns is built.
    fn in_body(found: &Found) -> impl View + use<> {
        found.borrow_mut().push(level());
        |cx: &mut BuildCx| cx.element()
    }
    let found = Found::default();
    let (f, g) = (Rc::clone(&found), Rc::clone(&found));
    let _app = app(move || {
        // Made here, so its body has run before the value is there.
        let early = in_body(&f);
        group(vec![
            Box::new(provide(Level(1), move || in_body(&g))),
            Box::new(provide(Level(1), move || early)),
        ])
    });
    assert_eq!(*found.borrow(), [None, Some(1)]);
}

#[test]
fn a_handler_reads_the_value_of_its_view() {
    let found = Found::default();
    let f = Rc::clone(&found);
    let mut app = app(move || {
        provide(Level(1), move || {
            move |cx: &mut BuildCx| {
                let root = cx.element();
                cx.on_tap(root, move || f.borrow_mut().push(level()));
                root
            }
        })
    });
    tap_at(&mut app, 5.0, 5.0);
    tap_at(&mut app, 5.0, 5.0);
    assert_eq!(*found.borrow(), [Some(1), Some(1)]);
}

#[test]
fn timers_read_the_value_of_their_view() {
    let found = Found::default();
    let f = Rc::clone(&found);
    let mut app = app(move || {
        provide(Level(1), move || {
            move |cx: &mut BuildCx| {
                let root = cx.element();
                let made = Rc::clone(&f);
                after(10.0, move || made.borrow_mut().push(level()));
                cx.on_tap(root, move || {
                    let f = Rc::clone(&f);
                    after(10.0, move || f.borrow_mut().push(level()));
                });
                root
            }
        })
    });
    tap_at(&mut app, 5.0, 5.0);
    for ms in [8, 16, 24] {
        app.frame(ms * MS);
    }
    assert_eq!(*found.borrow(), [Some(1), Some(1)], "made and from a tap");
}

#[test]
fn a_channels_receiver_finds_the_value() {
    let found = Found::default();
    let f = Rc::clone(&found);
    let mut app = app(move || {
        provide(Level(1), move || {
            move |cx: &mut BuildCx| {
                let sender = ui_channel(move |()| f.borrow_mut().push(level()));
                sender.send(()).expect("the receiver is there");
                cx.element()
            }
        })
    });
    app.deliver_plugin();
    assert_eq!(*found.borrow(), [Some(1)]);
}

#[test]
fn a_spawns_done_finds_the_value() {
    let found = Found::default();
    let f = Rc::clone(&found);
    let mut app = app(move || {
        provide(Level(1), move || {
            move |cx: &mut BuildCx| {
                let root = cx.element();
                cx.on_tap(root, move || {
                    let f = Rc::clone(&f);
                    assert!(spawn(|| (), move |()| f.borrow_mut().push(level())));
                });
                root
            }
        })
    });
    let (tx, woke) = mpsc::channel();
    app.set_wake(std::sync::Arc::new(move || {
        tx.send(()).ok();
    }));
    tap_at(&mut app, 5.0, 5.0);
    woke.recv_timeout(Duration::from_secs(10))
        .expect("a result wakes the host");
    app.deliver_plugin();
    assert_eq!(*found.borrow(), [Some(1)]);
}

#[test]
fn children_bound_later_see_the_value() {
    let found = Found::default();
    let f = Rc::clone(&found);
    let made = slot::<Signal<bool>>();
    let m = Rc::clone(&made);
    let mut app = app(move || {
        let shown = signal(false);
        m.set(Some(shown));
        provide(Level(1), move || {
            move |cx: &mut BuildCx| {
                let root = cx.element();
                cx.bind_children(root, move |cx| {
                    if shown.get() {
                        vec![reader(&f).build(cx)]
                    } else {
                        Vec::new()
                    }
                });
                root
            }
        })
    });
    assert!(found.borrow().is_empty());
    let shown = take(&made);
    app.update(|| shown.set(true));
    assert_eq!(*found.borrow(), [Some(1)]);
}

/// What is bound to an element runs below the scope that made the element, whichever scope
/// bound it.
#[test]
fn bindings_look_from_their_elements_scope() {
    let found = Found::default();
    let f = Rc::clone(&found);
    let _app = app(move || {
        provide(Level(1), move || {
            move |cx: &mut BuildCx| {
                let root = cx.element();
                provide(Level(2), move || {
                    move |cx: &mut BuildCx| {
                        let children = Rc::clone(&f);
                        cx.bind_children(root, move |cx| vec![reader(&children).build(cx)]);
                        cx.bind_pass_through(root, move || {
                            f.borrow_mut().push(level());
                            true
                        });
                        root
                    }
                })
                .build(cx)
            }
        })
    });
    assert_eq!(*found.borrow(), [Some(1), Some(1)]);
}

#[test]
fn a_paint_callback_reads_the_value() {
    let found = Rc::new(Cell::new(None));
    let f = Rc::clone(&found);
    let _app = app(move || {
        provide(Level(1), move || {
            move |cx: &mut BuildCx| cx.canvas(sized(10.0, 10.0), move |_| f.set(level()))
        })
    });
    assert_eq!(found.get(), Some(1));
}

#[test]
fn a_gone_row_drops_its_value() {
    let value = Rc::new(());
    let v = Rc::clone(&value);
    let made = slot::<Signal<u32>>();
    let m = Rc::clone(&made);
    let mut app = app(move || {
        move |cx: &mut BuildCx| {
            let rows = signal(0_u32);
            m.set(Some(rows));
            let root = cx.element();
            cx.bind_keyed_children(
                root,
                move || (0..rows.get()).collect(),
                move |cx, _| {
                    let row = || |cx: &mut BuildCx| cx.element();
                    provide(Rc::clone(&v), row).build(cx)
                },
            );
            root
        }
    });
    let rows = take(&made);
    let before = AppCounts::of(&app).live_reactive_nodes;
    app.update(|| rows.set(3));
    assert_eq!(Rc::strong_count(&value), 5, "the two here and one a row");
    app.update(|| rows.set(0));
    assert_eq!(Rc::strong_count(&value), 2);
    assert_eq!(AppCounts::of(&app).live_reactive_nodes, before);
}

#[test]
fn an_unbuilt_provider_drops_its_value() {
    let value = Rc::new(());
    let ran = Cell::new(false);
    let view = provide(Rc::clone(&value), || {
        ran.set(true);
        |cx: &mut BuildCx| cx.element()
    });
    assert_eq!(Rc::strong_count(&value), 2);
    drop(view);
    assert_eq!(Rc::strong_count(&value), 1);
    assert!(!ran.get());
}

#[test]
fn a_provider_adds_one_scope_only() {
    let plain = || |cx: &mut BuildCx| cx.element();
    let without = AppCounts::of(&app(plain));
    let with = AppCounts::of(&app(move || provide(Level(1), plain)));
    assert_eq!(with.live_reactive_nodes, without.live_reactive_nodes + 1);
    assert_eq!(with.live_elements, without.live_elements);
}

#[test]
#[should_panic(expected = "provide called with no current scope")]
fn provide_without_an_owner_panics_with_its_message() {
    app(|| |cx: &mut BuildCx| cx.element()).with_cx(|cx| {
        provide(Level(1), || |cx: &mut BuildCx| cx.element()).build(cx);
    });
}

/// A value whose `Drop` reads a signal of the app and notes what it saw.
struct ReadsOnDrop(Signal<u32>, Rc<RefCell<Vec<&'static str>>>);

impl Drop for ReadsOnDrop {
    fn drop(&mut self) {
        let alive = self.0.try_get().is_some();
        let seen = if alive { "value, alive" } else { "value, dead" };
        self.1.borrow_mut().push(seen);
    }
}

#[test]
fn a_values_drop_may_read_the_app() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = Rc::clone(&seen);
    let made = slot::<Signal<bool>>();
    let m = Rc::clone(&made);
    let mut app = app(move || {
        let (shown, count) = (signal(true), signal(0));
        m.set(Some(shown));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_children(root, move |cx| {
                if !shown.get() {
                    return Vec::new();
                }
                let cleanup = Rc::clone(&s);
                let child = move || {
                    move |cx: &mut BuildCx| {
                        on_cleanup(move || cleanup.borrow_mut().push("cleanup"));
                        cx.element()
                    }
                };
                vec![provide(ReadsOnDrop(count, Rc::clone(&s)), child).build(cx)]
            });
            root
        }
    });
    let shown = take(&made);
    app.update(|| shown.set(false));
    assert_eq!(*seen.borrow(), ["cleanup", "value, alive"], "its view went");
    app.update(|| shown.set(true));
    seen.borrow_mut().clear();
    drop(app);
    assert_eq!(*seen.borrow(), ["value, dead"], "the app's drop");
}

#[test]
fn two_providers_handlers_each_find_their_own() {
    let found = Found::default();
    let f = Rc::clone(&found);
    let mut app = app(move || {
        let tile = |x: f32, number: u32| -> Box<dyn View> {
            let f = Rc::clone(&f);
            Box::new(provide(Level(number), move || {
                move |cx: &mut BuildCx| {
                    let tile = cx.element();
                    cx.bind_layout(tile, move || placed(x, 0.0, 10.0, 10.0));
                    cx.on_tap(tile, move || f.borrow_mut().push(level()));
                    tile
                }
            }))
        };
        group(vec![tile(0.0, 1), tile(50.0, 2)])
    });
    tap_at(&mut app, 5.0, 5.0);
    tap_at(&mut app, 55.0, 5.0);
    assert_eq!(*found.borrow(), [Some(1), Some(2)]);
}

#[test]
fn a_disposed_scopes_provider_drops_its_value() {
    let value = Rc::new(());
    let v = Rc::clone(&value);
    let found = Found::default();
    let f = Rc::clone(&found);
    let mut app = app(|| |cx: &mut BuildCx| cx.element());
    app.with_cx(|cx| {
        let scope = create_scope(None);
        scope.run(|| {
            scope.dispose();
            provide(v, move || reader(&f)).build(cx);
        });
    });
    assert_eq!(*found.borrow(), [None]);
    assert_eq!(Rc::strong_count(&value), 1);
}
