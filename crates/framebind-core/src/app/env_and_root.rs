//! The env signals and the root view.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_layout::Edges;

use super::{follow_reduce_motion, follow_theme};
use crate::Density;
use crate::element::{ElementId, Tree};
use crate::fling::{FlingConfig, host_flings};
use crate::glass_level::{GlassLevel, follow_glass_level};
use crate::glass_material::GlassMaterial;
use crate::host_values::{start_capture_hiding, start_locale, start_system_accent};
use crate::lifecycle::Lifecycle;
use crate::locale::Locale;
use crate::reactive::{Scope, create_root_scope, create_scope, effect, signal};
use crate::text_input::outbox;
use crate::view::{BuildCx, Env, View};
use crate::window_request::{WindowFrame, window_queue};
use crate::window_size::WindowSize;

/// Makes the scope that owns the env signals and builds `root()`'s view in a scope below it. Runs
/// inside the runtime.
pub(super) fn build_env_and_root<V: View>(
    tree: &Rc<RefCell<Tree>>,
    root: impl FnOnce() -> V,
) -> (Scope, Env, ElementId) {
    let env_scope = create_root_scope();
    let env = env_scope.run(|| {
        let env = Env {
            dark: signal(false),
            system_dark: signal(false),
            dark_override: signal(None),
            safe_area: signal(Edges::ZERO),
            keyboard_inset: signal(0.0),
            color_emoji: signal(None),
            power_saving: signal(false),
            reduce_motion: signal(false),
            system_reduce_motion: signal(false),
            reduce_motion_override: signal(None),
            glass_level: signal(GlassLevel::DEFAULT),
            glass_level_override: signal(None),
            glass_material: signal(GlassMaterial::default()),
            reduce_transparency: signal(false),
            increase_contrast: signal(false),
            window_active: signal(true),
            window_frame: signal(WindowFrame::default()),
            window_focused: signal(true),
            backdrop_blur_available: signal(true),
            secret_copies: signal(true),
            screen_captured: signal(false),
            secrets_hidden: signal(false),
            hide_in_capture: signal(start_capture_hiding()),
            caret_handle: signal(true),
            density: signal(Density::default()),
            fling: signal(FlingConfig::default()),
            frame_stats: signal(String::new()),
            frame_report: signal(None),
            show_frame_stats: signal(false),
            scale: signal(1.0),
            window_size: signal(WindowSize::default()),
            font_scale: signal(1.0),
            focus: signal(None),
            foreground: signal(true),
            lifecycle: signal(Lifecycle::Active),
            locale: signal(start_locale().unwrap_or(Locale::UNDETERMINED)),
            system_accent: signal(start_system_accent()),
            press: signal(None),
            touch_input: signal(true),
        };
        // Made now, so the host's first pull of the window requests does not allocate.
        drop(window_queue());
        follow_theme(env);
        follow_reduce_motion(env);
        follow_glass_level(env);
        // Both before the view is built: its build may start a host fling or ask for a host action.
        host_flings().set_env(env.fling, env.foreground);
        outbox().set_foreground(env.foreground);
        // The accessibility tree carries the focus, which changes no box. Urgent, since a screen
        // reader follows it.
        let tree = Rc::downgrade(tree);
        effect(move || {
            env.focus.with(|_| ());
            if let Some(tree) = tree.upgrade() {
                let mut tree = tree.borrow_mut();
                tree.a11y_dirty = true;
                tree.a11y_urgent = true;
            }
        });
        env
    });
    let view_scope = create_scope(Some(env_scope));
    let root_id = view_scope.run(|| {
        let view = root();
        let mut cx = BuildCx { tree, env };
        view.build(&mut cx)
    });
    (env_scope, env, root_id)
}
