//! [`Env::system_accent`]: the host's start value, [`App::set_system_accent`], and the refusal
//! of an accent that is not opaque.

use super::{painter, slot, take};
use crate::{App, BuildCx, Env, HostValues, Rgba, SystemAccent};

const LIGHT: Rgba = Rgba(0, 90, 200, 255);
const DARK: Rgba = Rgba(150, 200, 255, 255);
const SEE_THROUGH: Rgba = Rgba(150, 200, 255, 254);

/// An app made with `values`, its env, and what its root's build read.
fn made_with(values: HostValues) -> (App, Env, Option<SystemAccent>) {
    let made = slot::<Env>();
    let first = slot::<Option<SystemAccent>>();
    let (m, f) = (made.clone(), first.clone());
    let app = App::with_host_values(painter(), values, move || {
        move |cx: &mut BuildCx| {
            let env = cx.env();
            f.set(Some(env.system_accent.get_untracked()));
            m.set(Some(env));
            cx.element()
        }
    });
    (app, take(&made), take(&first))
}

fn accent(app: &mut App, env: Env) -> Option<SystemAccent> {
    app.update(|| env.system_accent.get_untracked())
}

#[test]
fn the_root_build_reads_the_host_accent() {
    let given = SystemAccent::new(LIGHT, DARK);
    let (mut app, env, first) = made_with(HostValues::new().with_system_accent(given));
    assert_eq!(first, Some(given));
    assert_eq!(accent(&mut app, env), Some(given));
    let (_, _, first) = made_with(HostValues::new());
    assert_eq!(first, None, "no host value: none");
}

#[test]
fn a_translucent_accent_is_refused() {
    let opaque = SystemAccent::new(LIGHT, DARK);
    let (mut app, env, _) = made_with(HostValues::new());
    app.set_system_accent(Some(opaque));
    assert_eq!(accent(&mut app, env), Some(opaque));
    for refused in [
        SystemAccent::new(SEE_THROUGH, DARK),
        SystemAccent::new(LIGHT, SEE_THROUGH),
    ] {
        app.set_system_accent(Some(opaque));
        app.set_system_accent(Some(refused));
        assert_eq!(accent(&mut app, env), None, "{refused:?}");
    }
    app.set_system_accent(Some(opaque));
    app.set_system_accent(None);
    assert_eq!(accent(&mut app, env), None);

    // The host's start value is checked the same way.
    let refused = SystemAccent::new(LIGHT, SEE_THROUGH);
    let (_, _, first) = made_with(HostValues::new().with_system_accent(refused));
    assert_eq!(first, None, "a translucent host accent is left out");
}
