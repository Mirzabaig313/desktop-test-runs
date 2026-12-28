//! What a sign-in form needs of the widgets.

use accesskit::Role;
use framebind_core::{App, Rgba};

use super::accessibility::{all, tree};
use super::{FRAME, MS, NONE, SHIFT, app_at, assert_steady, bounds, middle, tap};
use crate::button::DISABLED_OPACITY;

mod button_enabled;
mod field_captured;
mod field_copy;
mod field_enabled;
mod field_error;
mod field_focus;
mod field_read_only;
mod field_reveal;
mod field_reveal_label;
mod field_text_values;
mod icon_button_enabled;

/// The middle of the secret field's eye (the one toggle button in the tree), in dp.
fn eye_middle(app: &mut App) -> (f32, f32) {
    let u = tree(app);
    let eye = all(&u, Role::Button)
        .into_iter()
        .find(|(_, n)| n.toggled().is_some())
        .and_then(|(_, n)| n.bounds())
        .expect("the eye");
    middle(eye)
}

fn tap_eye(app: &mut App) {
    let (x, y) = eye_middle(app);
    tap(app, x, y);
    app.frame(FRAME);
}

/// `c` with its alpha scaled as the paint walk scales it for [`DISABLED_OPACITY`].
fn dimmed(c: Rgba) -> Rgba {
    let alpha = (f32::from(c.3) * DISABLED_OPACITY).round() as u8;
    Rgba(c.0, c.1, c.2, alpha)
}
