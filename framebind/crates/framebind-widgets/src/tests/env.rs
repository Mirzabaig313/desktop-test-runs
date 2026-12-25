//! The platform values of `Env` an app follows (the locale, the lifecycle and the system
//! accent): reading them in a binding allocates nothing, and the host's `set_locale` costs its
//! pinned count (rule 11).

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{BuildCx, ElementId, Env, Locale, Rgba, SystemAccent, effect};

use crate::{DEFAULT_LOOK, set_look, theme_source};
use framebind_test::{TestApp, heap};

/// A page whose one binding reads the locale and, with `all`, the lifecycle and the system
/// accent too; and its env.
fn page(all: bool) -> (TestApp, Env) {
    let made: Rc<Cell<Option<Env>>> = Rc::default();
    let given = Rc::clone(&made);
    let app = TestApp::new(move || {
        move |cx: &mut BuildCx| -> ElementId {
            let env = cx.env();
            effect(move || {
                env.locale.with(|_| ());
                if all {
                    env.lifecycle.with(|_| ());
                    env.system_accent.with(|_| ());
                }
            });
            given.set(Some(env));
            cx.element()
        }
    });
    (app, made.get().expect("built"))
}

fn locale(tag: &str) -> Locale {
    Locale::parse(tag).expect("a good tag")
}

/// The heap operations of `set_locale` with a change, warm, on a page with one binding that
/// reads the locale: none. The tag is held in the value, a signal's write keeps its storage,
/// and the binding's rerun reuses the runtime's lists.
const SET_LOCALE_OPS: u64 = 0;

/// The heap operations of `set_locale` with a change, after two warm-up changes.
fn set_locale_ops(app: &mut TestApp) -> u64 {
    for tag in ["en-GB", "zh-Hant-TW"] {
        app.app_mut().set_locale(locale(tag));
        app.settle();
    }
    let ((), ops) = heap::count(|| app.app_mut().set_locale(locale("sr-Latn-RS")));
    ops
}

#[test]
fn env_reads_in_a_binding_allocate_nothing() {
    let (mut one, _) = page(false);
    let (mut all, env) = page(true);
    let reads_one = set_locale_ops(&mut one);
    let reads_all = set_locale_ops(&mut all);
    assert_eq!(
        reads_all, reads_one,
        "two more reads in the rerun add nothing"
    );
    let ((), control) = heap::count(|| all.update(|| ()));
    let ((), reads) = heap::count(|| {
        all.update(|| {
            env.locale.with(|_| ());
            env.lifecycle.with(|_| ());
            env.system_accent.with(|_| ());
        })
    });
    assert_eq!(reads - control, 0, "the reads themselves");
    all.assert_steady();
}

#[test]
fn set_locale_costs_its_pinned_count() {
    let (mut app, env) = page(false);
    assert_eq!(set_locale_ops(&mut app), SET_LOCALE_OPS);
    assert_eq!(
        app.update(|| env.locale.get_untracked()),
        locale("sr-Latn-RS")
    );
    // An equal locale writes nothing.
    let ((), equal) = heap::count(|| app.app_mut().set_locale(locale("sr-Latn-RS")));
    assert_eq!(equal, 0, "an equal locale");
    app.assert_at_rest();
}

#[test]
fn lifecycle_and_accent_writes_allocate_nothing() {
    let mut app = TestApp::new(|| |cx: &mut BuildCx| -> ElementId { cx.element() });
    let accent = SystemAccent::new(Rgba(0, 90, 200, 255), Rgba(150, 200, 255, 255));
    // Warm: each value written once.
    app.app_mut().set_active(false);
    app.app_mut().set_system_accent(Some(accent));
    app.app_mut().set_active(true);
    app.app_mut().set_system_accent(None);
    app.settle();
    let ((), active) = heap::count(|| app.app_mut().set_active(false));
    assert_eq!(active, 0, "set_active");
    let ((), set) = heap::count(|| app.app_mut().set_system_accent(Some(accent)));
    assert_eq!(set, 0, "set_system_accent");
    app.assert_at_rest();
}

/// The building guide's recipe: an effect that installs the look with the platform's accent
/// while there is one, and the look's own without.
#[test]
fn an_effect_follows_the_system_accent() {
    let accent = SystemAccent::new(Rgba(0, 90, 200, 255), Rgba(150, 200, 255, 255));
    let made: Rc<Cell<Option<crate::ThemeSource>>> = Rc::default();
    let given = Rc::clone(&made);
    let mut app = TestApp::new(move || {
        move |cx: &mut BuildCx| -> ElementId {
            let env = cx.env();
            effect(move || match env.system_accent.get() {
                Some(accent) => set_look(DEFAULT_LOOK.with_accent(accent.into())),
                None => set_look(DEFAULT_LOOK),
            });
            given.set(Some(theme_source(cx)));
            cx.element()
        }
    });
    let source = made.get().expect("built");
    let own = app.update(|| source.get().colors.primary);
    app.app_mut().set_system_accent(Some(accent));
    assert_eq!(app.update(|| source.get().colors.primary), accent.light);
    app.app_mut().set_system_accent(None);
    assert_eq!(app.update(|| source.get().colors.primary), own);
}
