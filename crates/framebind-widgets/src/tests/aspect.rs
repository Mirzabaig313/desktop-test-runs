//! A box sized by its aspect ratio ([`Flex::aspect_ratio`](crate::Flex::aspect_ratio)), and a
//! layout that picks its form by the window's width class.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::testing::AppCounts;
use framebind_core::{BuildCx, ElementId, View, WidthClass, memo};

use super::{FRAME, Slot, app_at, counted, frame_of, probe};
use crate::{column, row, text};

/// An empty row two dp wide for each dp of height, in a column that stretches it across.
fn wide_box(slot: &Slot) -> impl View + 'static + use<> {
    let empty: Vec<Box<dyn View>> = Vec::new();
    column((probe(row(empty).aspect_ratio(2.0), slot),))
}

#[test]
fn aspect_box_relayouts_on_resize_only() {
    let slot: Slot = Rc::default();
    let s = Rc::clone(&slot);
    let mut app = app_at(320, 1.0, move || wide_box(&s));
    let frame = frame_of(&app, &slot);
    assert_eq!((frame.w, frame.h), (320.0, 160.0));

    let passes = AppCounts::of(&app).layout_passes;
    assert!(app.frame(FRAME).is_none(), "no frame at rest");
    assert_eq!(
        AppCounts::of(&app).layout_passes,
        passes,
        "no layout at rest"
    );

    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(2 * FRAME).is_some());
    let frame = frame_of(&app, &slot);
    assert_eq!(
        (frame.w, frame.h),
        (400.0, 200.0),
        "the height follows the width"
    );
    let resized = AppCounts::of(&app).layout_passes;
    assert!(resized > passes, "a resize lays out again");
    assert!(app.frame(3 * FRAME).is_none());
    assert_eq!(AppCounts::of(&app).layout_passes, resized);
}

/// The recipe of the guide: a memo of the width class, read by `bind_children`, so the
/// children are built again only when the class changes. Counts each build in `builds` and
/// records the class it was built for in `seen`.
fn by_class(builds: Rc<Cell<u32>>, seen: Rc<Cell<WidthClass>>) -> impl View + 'static {
    move |cx: &mut BuildCx| {
        let size = cx.env().window_size;
        let class = memo(move || size.get().width_class());
        let root = cx.element();
        cx.bind_children(root, move |cx| {
            builds.set(builds.get() + 1);
            let class = class.get();
            seen.set(class);
            let child: ElementId = if class >= WidthClass::Medium {
                row((text("One"), text("Two"))).build(cx)
            } else {
                column((text("One"), text("Two"))).build(cx)
            };
            vec![child]
        });
        root
    }
}

#[test]
fn the_layout_rebuilds_only_on_class_change() {
    let (builds, seen) = (
        Rc::new(Cell::new(0)),
        Rc::new(Cell::new(WidthClass::Compact)),
    );
    let roots = Rc::new(Cell::new(0));
    let (b, s) = (Rc::clone(&builds), Rc::clone(&seen));
    let mut app = app_at(
        320,
        1.0,
        counted(&roots, move || by_class(Rc::clone(&b), Rc::clone(&s))),
    );
    assert_eq!((builds.get(), seen.get()), (1, WidthClass::Compact));

    let mut ns = FRAME;
    let mut resize = |app: &mut framebind_core::App, width: u32| {
        app.set_viewport(width, 800, 1.0);
        app.frame(ns);
        ns += FRAME;
    };
    resize(&mut app, 500);
    assert_eq!(builds.get(), 1, "a resize within compact rebuilds nothing");
    resize(&mut app, 700);
    assert_eq!((builds.get(), seen.get()), (2, WidthClass::Medium));
    resize(&mut app, 800);
    assert_eq!(builds.get(), 2, "a resize within medium rebuilds nothing");
    resize(&mut app, 1300);
    assert_eq!((builds.get(), seen.get()), (3, WidthClass::Large));
    assert_eq!(roots.get(), 1, "the root is built once");
    assert!(app.frame(ns).is_none(), "no frame at rest");
}
