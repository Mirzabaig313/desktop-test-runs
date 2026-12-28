//! Looks: a [`Look`] makes a [`Theme`] from what the app and the device ask for, [`set_look`]
//! installs one, and widgets read the theme through a [`ThemeSource`].

use std::cell::Cell;
use std::fmt;

use framebind_core::{
    BuildCx, Density, Env, GlassLevel, GlassMaterial, Memo, Rgba, Signal, SystemAccent, app_local,
    create_root_scope, memo, signal,
};

use crate::hover::to_light;
use crate::material::{MaterialRole, Surface};
use crate::soft::soft_theme;
use crate::theme::Theme;
use crate::theme_override::nearest_override;

/// An app's brand colour, for [`Look::with_accent`]. The look derives its accent roles from it, and
/// labels on the accent through [`on_accent`]. Check yourself that the accent is legible as text on
/// the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Accent {
    /// In the light theme.
    pub light: Rgba,
    /// In the dark theme.
    pub dark: Rgba,
}

impl Accent {
    /// An accent for the light and for the dark theme.
    pub const fn new(light: Rgba, dark: Rgba) -> Self {
        Self { light, dark }
    }
}

/// Makes a look follow the platform's accent
/// ([`Env::system_accent`](framebind_core::Env::system_accent)): `look.with_accent(accent.into())`.
impl From<SystemAccent> for Accent {
    fn from(accent: SystemAccent) -> Accent {
        Accent::new(accent.light, accent.dark)
    }
}

/// WCAG's bar for body text.
const MIN_LABEL_CONTRAST: f32 = 4.5;

/// The label colour for a fill: white if it has a contrast of 4.5:1 or more on `fill`, and
/// otherwise black, which then has. The alpha of `fill` is ignored.
pub fn on_accent(fill: Rgba) -> Rgba {
    if contrast_ratio(fill, Rgba(255, 255, 255, 255)) >= MIN_LABEL_CONTRAST {
        Rgba(255, 255, 255, 255)
    } else {
        Rgba(0, 0, 0, 255)
    }
}

/// About the step from indigo 600 to indigo 800, the default look's own pressed fill.
const PRESSED_ACCENT_SHARE: f32 = 0.25;

/// The pressed colour of an accent fill: a quarter of the way toward black under a white label, and
/// toward white under a black one. The label's contrast ([`on_accent`]) never gets lower.
pub fn pressed_accent(fill: Rgba) -> Rgba {
    let target = if on_accent(fill) == Rgba(255, 255, 255, 255) {
        0.0
    } else {
        255.0
    };
    let step = |value: u8| {
        let value = f32::from(value);
        (value + (target - value) * PRESSED_ACCENT_SHARE).round() as u8
    };
    Rgba(step(fill.0), step(fill.1), step(fill.2), fill.3)
}

/// WCAG's relative luminance, from 0 (black) to 1 (white).
pub(crate) fn relative_luminance(color: Rgba) -> f32 {
    let linear = |value: u8| to_light(f32::from(value) / 255.0);
    0.2126 * linear(color.0) + 0.7152 * linear(color.1) + 0.0722 * linear(color.2)
}

/// The WCAG 2 contrast ratio of two colours in any order, from 1 to 21. Alpha is ignored: blend a
/// see-through colour over its background first.
pub fn contrast_ratio(a: Rgba, b: Rgba) -> f32 {
    ratio_of_luminances(relative_luminance(a), relative_luminance(b))
}

/// [`contrast_ratio`] for colours in linear light, 0 to 1. Alpha is ignored: blend a see-through,
/// premultiplied colour over its background first (`top + background * (1 - top alpha)`).
pub fn contrast_ratio_linear(a: [f32; 4], b: [f32; 4]) -> f32 {
    let luminance = |[r, g, b, _]: [f32; 4]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    ratio_of_luminances(luminance(a), luminance(b))
}

/// WCAG's contrast ratio of two relative luminances.
pub(crate) fn ratio_of_luminances(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// What a [`Look`] makes a [`Theme`] from. A [`ThemeSource`] reads it from the app's
/// [`Env`](framebind_core::Env).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct LookInput {
    /// Whether the theme is dark.
    pub dark: bool,
    /// The density that the platform chose.
    pub density: Density,
    /// Whether the user asked for solid surfaces in place of see-through ones.
    pub reduce_transparency: bool,
    /// Whether the user asked for stronger contrast.
    pub increase_contrast: bool,
    /// Whether the device asks the app to use less power.
    pub power_saving: bool,
    /// Whether the app's window is the active one.
    pub window_active: bool,
    /// Whether the app's window has the keyboard. False behind a sheet or a panel, where the window
    /// is still active.
    pub window_focused: bool,
    /// Whether the platform can blur what lies behind a surface. Where it cannot, a look draws
    /// opaque surfaces.
    pub backdrop_blur_available: bool,
    /// The glass that the app chose. Widgets apply the glass level themselves
    /// ([`GlassTokens::at`](crate::GlassTokens::at)).
    pub glass_material: GlassMaterial,
    /// The app's accent, or `None` for the look's own.
    pub accent: Option<Accent>,
}

impl LookInput {
    /// An input for an active window on a platform that blurs, with no accent and no user setting.
    ///
    /// For a theme on the screen use [`theme_source`], which follows the user's settings. An input
    /// made here shows glass to a user who asked for none.
    pub const fn new(dark: bool, density: Density) -> Self {
        Self {
            dark,
            density,
            reduce_transparency: false,
            increase_contrast: false,
            power_saving: false,
            window_active: true,
            window_focused: true,
            backdrop_blur_available: true,
            glass_material: GlassMaterial::Regular,
            accent: None,
        }
    }

    /// This input with [`LookInput::reduce_transparency`] set.
    #[must_use]
    pub const fn with_reduce_transparency(mut self, reduce: bool) -> Self {
        self.reduce_transparency = reduce;
        self
    }

    /// This input with [`LookInput::increase_contrast`] set.
    #[must_use]
    pub const fn with_increase_contrast(mut self, increase: bool) -> Self {
        self.increase_contrast = increase;
        self
    }

    /// This input with [`LookInput::power_saving`] set.
    #[must_use]
    pub const fn with_power_saving(mut self, saving: bool) -> Self {
        self.power_saving = saving;
        self
    }

    /// This input with [`LookInput::window_active`] set.
    #[must_use]
    pub const fn with_window_active(mut self, active: bool) -> Self {
        self.window_active = active;
        self
    }

    /// This input with [`LookInput::window_focused`] set.
    #[must_use]
    pub const fn with_window_focused(mut self, focused: bool) -> Self {
        self.window_focused = focused;
        self
    }

    /// Whether the window is active and has the keyboard. Some systems draw the controls of other
    /// windows without the accent.
    pub const fn has_keyboard(&self) -> bool {
        self.window_active && self.window_focused
    }

    /// This input with [`LookInput::backdrop_blur_available`] set.
    #[must_use]
    pub const fn with_backdrop_blur_available(mut self, available: bool) -> Self {
        self.backdrop_blur_available = available;
        self
    }

    /// This input with [`LookInput::glass_material`] set.
    #[must_use]
    pub const fn with_glass_material(mut self, material: GlassMaterial) -> Self {
        self.glass_material = material;
        self
    }
}

/// A look: a function from a [`LookInput`] to a [`Theme`], with an optional accent and an optional
/// adjustment. [`DEFAULT_LOOK`] is installed at the start, and [`set_look`] installs another.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct Look {
    theme: fn(LookInput) -> Theme,
    accent: Option<Accent>,
    adjust: Option<fn(LookInput, Theme) -> Theme>,
}

impl Look {
    /// A look whose themes `theme` makes. The function should read [`LookInput::accent`] for its
    /// accent roles.
    pub const fn new(theme: fn(LookInput) -> Theme) -> Look {
        Look {
            theme,
            accent: None,
            adjust: None,
        }
    }

    /// This look with `accent`, which its function gets in [`LookInput::accent`].
    #[must_use]
    pub const fn with_accent(mut self, accent: Accent) -> Look {
        self.accent = Some(accent);
        self
    }

    /// This look with `adjust` run on every theme it makes, for tokens that the accent does not
    /// cover. `adjust` gets the input and the look's own theme.
    #[must_use]
    pub const fn with_adjust(mut self, adjust: fn(LookInput, Theme) -> Theme) -> Look {
        self.adjust = Some(adjust);
        self
    }

    /// The theme for `input`. The look's accent, if it has one, replaces the input's.
    pub fn theme(&self, input: LookInput) -> Theme {
        let input = self.input_for(input);
        let base = (self.theme)(input);
        match self.adjust {
            Some(adjust) => adjust(input, base),
            None => base,
        }
    }

    /// `input` with the look's accent, if it has one.
    fn input_for(&self, input: LookInput) -> LookInput {
        LookInput {
            accent: self.accent.or(input.accent),
            ..input
        }
    }
}

impl fmt::Debug for Look {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Look")
            .field("accent", &self.accent)
            .field("adjusted", &self.adjust.is_some())
            .finish_non_exhaustive()
    }
}

/// The look of an app that installs none: neutral greys, an indigo accent, thin lines and solid
/// surfaces.
pub const DEFAULT_LOOK: Look = Look::new(soft_theme);

/// The default look by its own name, for an app that keeps it even if the default changes.
pub const SOFT: Look = DEFAULT_LOOK;

struct InstalledLook {
    look: Signal<Look>,
    /// Made by the first [`theme_source`], which has the `Env` it reads.
    theme: Cell<Option<Memo<Theme>>>,
}

impl Default for InstalledLook {
    /// Runs without an owner, so the signal lives as long as the app.
    fn default() -> Self {
        InstalledLook {
            look: signal(DEFAULT_LOOK),
            theme: Cell::new(None),
        }
    }
}

pub(crate) fn look_signal() -> Signal<Look> {
    app_local::<InstalledLook>().look
}

/// Installs `look` for the current app. Widgets repaint with it and are not rebuilt. It can be
/// called from a handler.
///
/// ```
/// use framebind_core::{Rgba, View};
/// use framebind_widgets::{Accent, DEFAULT_LOOK, button, set_look};
///
/// /// The default look with the app's own accent.
/// fn app() -> impl View {
///     let accent = Accent::new(Rgba(0, 110, 90, 255), Rgba(80, 210, 180, 255));
///     set_look(DEFAULT_LOOK.with_accent(accent));
///     button("Save")
/// }
/// # framebind_test::TestApp::new(app);
/// ```
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as
/// [`app_local`](framebind_core::app_local) does.
pub fn set_look(look: Look) {
    look_signal().set(look);
}

/// Reads the current [`Theme`]. Get one from [`theme_source`] while building, and call
/// [`ThemeSource::get`] inside a binding.
#[derive(Clone, Copy, Debug)]
pub struct ThemeSource {
    theme: Memo<Theme>,
    glass_level: Signal<GlassLevel>,
}

impl ThemeSource {
    /// The current theme, with every [`theme_override`](crate::theme_override) around the view
    /// applied. A binding that calls it runs again when the theme changes.
    pub fn get(&self) -> Theme {
        self.theme.get()
    }

    /// What `theme` draws a surface of `role` with. For glass the running binding also follows the
    /// glass level.
    pub(crate) fn surface(&self, theme: &Theme, role: MaterialRole) -> Surface {
        let level = self.glass_level;
        theme
            .materials
            .get(role)
            .surface(&theme.colors, || level.get())
    }
}

/// The [`ThemeSource`] for the view being built: the nearest
/// [`theme_override`](crate::theme_override)'s, or else the app's.
///
/// ```
/// use framebind_core::{BuildCx, Dimension, ElementId, LayoutStyle, View, Visual};
/// use framebind_widgets::theme_source;
///
/// /// A box that follows the look and dark mode.
/// fn app() -> impl View {
///     |cx: &mut BuildCx| -> ElementId {
///         let theme = theme_source(cx);
///         let tile = cx.element();
///         cx.bind_layout(tile, || LayoutStyle {
///             height: Dimension::Dp(40.0),
///             ..LayoutStyle::default()
///         });
///         cx.bind_visual(tile, move || {
///             let theme = theme.get();
///             Visual::default()
///                 .background(theme.colors.surface)
///                 .radii([theme.radius.m; 4])
///         });
///         tile
///     }
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn theme_source(cx: &BuildCx) -> ThemeSource {
    ThemeSource {
        theme: theme_memo(cx),
        glass_level: cx.env().glass_level,
    }
}

pub(crate) fn theme_memo(cx: &BuildCx) -> Memo<Theme> {
    nearest_override().unwrap_or_else(|| app_theme_memo(cx))
}

/// Made by the first call, in a root scope, so it outlives the view that made it.
pub(crate) fn app_theme_memo(cx: &BuildCx) -> Memo<Theme> {
    let installed = app_local::<InstalledLook>();
    match installed.theme.get() {
        Some(theme) => theme,
        None => {
            let theme = make_theme_memo(cx, installed.look);
            installed.theme.set(Some(theme));
            theme
        }
    }
}

/// The least `Controls::min_target` at `Density::Touch`, in dp.
const MIN_TARGET_FLOOR_TOUCH_DP: f32 = 44.0;
/// The least `Controls::min_target` at `Density::Compact`, in dp.
const MIN_TARGET_FLOOR_COMPACT_DP: f32 = 24.0;

/// Raises a smallest target below the density's floor, whatever the look set.
fn with_target_floor(theme: Theme, density: Density) -> Theme {
    let floor = match density {
        Density::Compact => MIN_TARGET_FLOOR_COMPACT_DP,
        _ => MIN_TARGET_FLOOR_TOUCH_DP,
    };
    let target = theme.controls.min_target;
    if target.is_finite() && target >= floor {
        return theme;
    }
    let mut controls = theme.controls;
    controls.min_target = floor;
    theme.with_controls(controls)
}

fn make_theme_memo(cx: &BuildCx, look: Signal<Look>) -> Memo<Theme> {
    let env = cx.env();
    create_root_scope().run(|| {
        memo(move || {
            let input = app_input(env);
            with_target_floor(look.get().theme(input), input.density)
        })
    })
}

/// Tracked.
fn app_input(env: Env) -> LookInput {
    LookInput::new(env.dark.get(), env.density.get())
        .with_reduce_transparency(env.reduce_transparency.get())
        .with_increase_contrast(env.increase_contrast.get())
        .with_power_saving(env.power_saving.get())
        .with_window_active(env.window_active.get())
        .with_window_focused(env.window_focused.get())
        .with_backdrop_blur_available(env.backdrop_blur_available.get())
        .with_glass_material(env.glass_material.get())
}

/// `above`'s theme through `adjust`, for a [`theme_override`](crate::theme_override). Made in the
/// current scope.
pub(crate) fn adjusted_theme_memo(
    cx: &BuildCx,
    above: Memo<Theme>,
    adjust: fn(LookInput, Theme) -> Theme,
) -> Memo<Theme> {
    let env = cx.env();
    let look = look_signal();
    memo(move || {
        let input = look.get().input_for(app_input(env));
        with_target_floor(adjust(input, above.get()), input.density)
    })
}
