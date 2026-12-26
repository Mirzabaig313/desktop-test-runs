//! Looks: a [`Look`] turns what the app and the device ask for into a [`Theme`], the app installs
//! one with [`set_look`], and a widget reads the current theme through a [`ThemeSource`].

use std::cell::Cell;
use std::fmt;

use framebind_core::{
    BuildCx, Density, Env, GlassLevel, GlassMaterial, Memo, Rgba, Signal, SystemAccent, app_local,
    create_root_scope, memo, signal,
};

use crate::material::{MaterialRole, Surface};
use crate::soft::soft_theme;
use crate::theme::Theme;
use crate::theme_override::nearest_override;

/// An app's brand colour for each theme: the look derives its accent roles from it
/// ([`Look::with_accent`]), and the labels on it from [`on_accent`], white or black, whichever
/// reaches 4.5:1. The accent as text on the page is the app's to check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Accent {
    /// The accent in the light theme.
    pub light: Rgba,
    /// The accent in the dark theme.
    pub dark: Rgba,
}

impl Accent {
    /// An accent of `light` in the light theme and `dark` in the dark one.
    pub const fn new(light: Rgba, dark: Rgba) -> Self {
        Self { light, dark }
    }
}

/// The platform's accent ([`Env::system_accent`](framebind_core::Env::system_accent)) as the
/// app's, so a look follows it: `look.with_accent(accent.into())`. Both colours are opaque when
/// the accent came from `Env::system_accent`, whose host setter refuses a see-through one; an
/// accent the app makes with [`SystemAccent::new`] converts unchecked.
impl From<SystemAccent> for Accent {
    fn from(accent: SystemAccent) -> Accent {
        Accent::new(accent.light, accent.dark)
    }
}

/// The contrast WCAG asks of body text, and of a label on an accent fill ([`on_accent`]).
const MIN_LABEL_CONTRAST: f32 = 4.5;

/// The text and icon colour for a fill of an app's or the platform's accent: white where white on
/// `fill` reaches 4.5:1, WCAG's bar for body text, and black otherwise. One of the two always
/// reaches it: white falls short where the fill's luminance L is above 1.05 / 4.5 - 0.05, about
/// 0.183, and there black's ratio (L + 0.05) / 0.05 is above 4.67:1. A look that takes an
/// [`Accent`] sets its labels on the accent with it, so a light accent (a dynamic colour in the
/// dark theme) gets a dark label. The alpha is not read: the colour is checked as if opaque, and a
/// see-through accent's label over what shows through is the app's to check.
pub fn on_accent(fill: Rgba) -> Rgba {
    if contrast_ratio(fill, Rgba(255, 255, 255, 255)) >= MIN_LABEL_CONTRAST {
        Rgba(255, 255, 255, 255)
    } else {
        Rgba(0, 0, 0, 255)
    }
}

/// How far a pressed accent fill moves from the accent: a quarter of the way, about the step from
/// indigo 600 to indigo 800 of the default look's own pressed fill.
const PRESSED_ACCENT_SHARE: f32 = 0.25;

/// The pressed fill of an accent fill: `fill` moved a quarter of the way away from its label
/// ([`on_accent`]), toward black under a white label and toward white under a black one. The
/// press moves the fill away from the label, so the label's contrast on it is never lower than on
/// `fill`: 4.5:1 or more. A look that takes an [`Accent`] draws its pressed accent fill with it.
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

/// WCAG's relative luminance of `color`'s sRGB channels, 0 for black to 1 for white.
pub(crate) fn relative_luminance(color: Rgba) -> f32 {
    let linear = |value: u8| {
        let c = f32::from(value) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.0) + 0.7152 * linear(color.1) + 0.0722 * linear(color.2)
}

/// The WCAG 2 contrast ratio of two sRGB colours, from 1 (the same luminance) to 21 (black and
/// white); the order of the two does not matter. Alpha is not read: each colour is taken as
/// opaque, so the caller lays a see-through colour over what shows through it first.
pub fn contrast_ratio(a: Rgba, b: Rgba) -> f32 {
    ratio_of_luminances(relative_luminance(a), relative_luminance(b))
}

/// [`contrast_ratio`] of two colours whose red, green and blue are already in linear light, 0 to
/// 1, as the renderer's instances carry them. The fourth value, alpha, is not read. A
/// premultiplied colour is the same colour only when it is opaque: the caller lays a see-through
/// one over its opaque background first (`top + background * (1 - top alpha)`, channel by
/// channel) and passes the result.
pub fn contrast_ratio_linear(a: [f32; 4], b: [f32; 4]) -> f32 {
    let luminance = |[r, g, b, _]: [f32; 4]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    ratio_of_luminances(luminance(a), luminance(b))
}

/// WCAG's ratio of two relative luminances, the lighter over the darker, each plus 0.05.
pub(crate) fn ratio_of_luminances(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// What a [`Look`] resolves a [`Theme`] from: the theme, the density and the display settings.
/// A [`ThemeSource`] reads these from the app's [`Env`](framebind_core::Env). More fields may
/// come.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct LookInput {
    /// Whether the dark theme is shown.
    pub dark: bool,
    /// The density the host chose ([`Env::density`](framebind_core::Env::density)).
    pub density: Density,
    /// Whether the user asked for solid in place of see-through surfaces.
    pub reduce_transparency: bool,
    /// Whether the user asked for stronger contrast.
    pub increase_contrast: bool,
    /// Whether the device asks the app to use less power.
    pub power_saving: bool,
    /// Whether the app's window is the one the user works in
    /// ([`Env::window_active`](framebind_core::Env::window_active)).
    pub window_active: bool,
    /// Whether the app's window has the keyboard
    /// ([`Env::window_focused`](framebind_core::Env::window_focused)): false behind a sheet or a
    /// panel, where the window is still active. See [`LookInput::has_keyboard`].
    pub window_focused: bool,
    /// Whether the platform blurs what lies behind a surface
    /// ([`Env::backdrop_blur_available`](framebind_core::Env::backdrop_blur_available)); where it
    /// does not, a look draws opaque surfaces.
    pub backdrop_blur_available: bool,
    /// The glass the app chose ([`Env::glass_material`](framebind_core::Env::glass_material)). The
    /// level within it is not here: a widget mixes a glass's tokens by it
    /// ([`GlassTokens::at`](crate::GlassTokens::at)), so a change of it makes no new theme.
    pub glass_material: GlassMaterial,
    /// The app's accent, or `None` for the look's own.
    pub accent: Option<Accent>,
}

impl LookInput {
    /// An input of the theme and the density, in the active window of a platform that blurs, with
    /// [`GlassMaterial::Regular`], no accent, and none of the user's or the device's asks: no
    /// [`reduce_transparency`](LookInput::reduce_transparency), no
    /// [`increase_contrast`](LookInput::increase_contrast) and no
    /// [`power_saving`](LookInput::power_saving). The `with_` methods set them.
    ///
    /// For a theme on screen take what the user asked for from the running app, as
    /// [`theme_source`] does, and do not build one here: an input made with `new` alone shows glass
    /// to somebody who asked for none.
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

    /// Whether the window is the active one and has the keyboard. A look that follows a system which
    /// draws the controls of any other window without the accent asks this.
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

/// A look: a function from a [`LookInput`] to a [`Theme`], with an optional accent and an
/// optional adjust function of the app's. It is a small `Copy` value that holds function
/// pointers, so resolving a theme from it allocates nothing.
///
/// [`DEFAULT_LOOK`] is the look every app starts with; [`set_look`] installs another.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct Look {
    theme: fn(LookInput) -> Theme,
    accent: Option<Accent>,
    adjust: Option<fn(LookInput, Theme) -> Theme>,
}

impl Look {
    /// A look whose themes `theme` makes. The function reads the input's `accent` for its accent
    /// roles.
    pub const fn new(theme: fn(LookInput) -> Theme) -> Look {
        Look {
            theme,
            accent: None,
            adjust: None,
        }
    }

    /// This look with `accent` as its accent: the look's function gets it in
    /// [`LookInput::accent`] and derives its accent roles from it.
    #[must_use]
    pub const fn with_accent(mut self, accent: Accent) -> Look {
        self.accent = Some(accent);
        self
    }

    /// This look with `adjust` run on every theme it makes, for any token the accent does not
    /// cover. It receives the input, with the accent, and the look's own theme, and returns the
    /// theme to use. A plain function, not a closure, so the look stays `Copy`.
    #[must_use]
    pub const fn with_adjust(mut self, adjust: fn(LookInput, Theme) -> Theme) -> Look {
        self.adjust = Some(adjust);
        self
    }

    /// The theme for `input`: the look's function with the look's accent (the input's own when
    /// the look has none), then the adjust function on its result.
    pub fn theme(&self, input: LookInput) -> Theme {
        let input = self.input_for(input);
        let base = (self.theme)(input);
        match self.adjust {
            Some(adjust) => adjust(input, base),
            None => base,
        }
    }

    /// `input` with the look's accent, the input's own when the look has none: what the look's
    /// function and adjust function get, and a [`theme_override`](crate::theme_override)'s too.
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

/// The look an app has until it installs another: Soft. Zinc neutrals, one indigo accent, 1 dp
/// hairlines, solid materials, its own type scale, radii and controls at both densities, and
/// the app's accent from the input's accent: `Primary`, `PrimaryFill`, `Focus`, `ControlAccent`,
/// `SwitchOn` and the tints take it, `PrimaryPressed` is [`pressed_accent`] of it, `OnPrimary`
/// is [`on_accent`] of it, and the knob on the on track, the check and the dot are drawn in
/// `OnPrimary`; the knob on the off track stays `SwitchKnob`.
pub const DEFAULT_LOOK: Look = Look::new(soft_theme);

/// The Soft look, the default look under its own name: an app that installs it by name keeps
/// Soft if the default look changes.
pub const SOFT: Look = DEFAULT_LOOK;

/// The app's installed look and the theme made from it, one per app.
struct InstalledLook {
    look: Signal<Look>,
    /// Made by the first [`theme_source`] of the app, which has the `Env` it reads.
    theme: Cell<Option<Memo<Theme>>>,
}

impl Default for InstalledLook {
    /// Runs with no owner, so the signal lives as long as the app, also when a handler made it.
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

/// Installs `look` for the current app. Every widget that reads a [`ThemeSource`] repaints with
/// it, with no rebuild. It needs no [`BuildCx`], so a handler can call it: a look switch in a
/// settings screen does. A [`Look`] has no equality, so every call reruns what reads the theme,
/// whether or not the new look differs from the installed one; the rerun repaints nothing when
/// the theme it makes is equal.
///
/// ```
/// use framebind_core::{Rgba, View};
/// use framebind_widgets::{Accent, DEFAULT_LOOK, button, set_look};
///
/// /// The app's root: the default look with the app's own accent.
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

/// A handle that resolves the current [`Theme`]: one memo over the installed look and the values
/// a [`LookInput`] holds, or the memo of the nearest [`theme_override`](crate::theme_override)
/// around the view that got it. Get one with [`theme_source`] while building, and call
/// [`ThemeSource::get`] inside a binding.
#[derive(Clone, Copy, Debug)]
pub struct ThemeSource {
    theme: Memo<Theme>,
    glass_level: Signal<GlassLevel>,
}

impl ThemeSource {
    /// The theme for the installed look and the app's values now, through every override the
    /// source was found in. Inside a binding it reads one signal, a memo over the look, `dark`,
    /// `density`, `reduce_transparency`, `increase_contrast`, `power_saving`, `window_active`,
    /// `window_focused`, `backdrop_blur_available` and `glass_material`: a change of any of them that
    /// makes a different theme repaints the binding with no rebuild, and one that makes an equal
    /// theme reruns nothing. It allocates nothing.
    pub fn get(&self) -> Theme {
        self.theme.get()
    }

    /// What `theme`, read from this source, draws a surface of `role` with. Where that is glass
    /// the running binding follows the app's glass level too.
    pub(crate) fn surface(&self, theme: &Theme, role: MaterialRole) -> Surface {
        let level = self.glass_level;
        theme
            .materials
            .get(role)
            .surface(&theme.colors, || level.get())
    }
}

/// A [`ThemeSource`] for the view being built: the theme of the nearest
/// [`theme_override`](crate::theme_override) around it, else the app's.
///
/// The app's one memo is made by the first call, in a root scope that nothing owns, so it
/// outlives the subtree that happened to build first. The lookup walks the scopes up to the
/// nearest override, or to the root, and touches no heap.
///
/// ```
/// use framebind_core::{BuildCx, Dimension, ElementId, LayoutStyle, View, Visual};
/// use framebind_widgets::theme_source;
///
/// /// A box of the app's own in the theme's colour: it follows the look and dark mode.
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

/// The memo behind [`theme_source`]: the nearest override's, else the app's.
pub(crate) fn theme_memo(cx: &BuildCx) -> Memo<Theme> {
    nearest_override().unwrap_or_else(|| app_theme_memo(cx))
}

/// The app's memo, made by the first call of the app.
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

/// The smallest `Controls::min_target` at `Density::Touch`, in dp: the contract's floor
/// (component contract, rule 4).
const MIN_TARGET_FLOOR_TOUCH_DP: f32 = 44.0;
/// The smallest `Controls::min_target` at `Density::Compact`, in dp.
const MIN_TARGET_FLOOR_COMPACT_DP: f32 = 24.0;

/// `theme` with its smallest target held to the density's floor: a value under it, or one that
/// is not finite, becomes the floor, whatever the look or its adjust function set.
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

/// What the app's values ask of a look now, read from `env` so that a memo follows them.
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

/// The memo a [`theme_override`](crate::theme_override) gives its subtree: `above`'s theme
/// through `adjust`, held to the density's floor as the app's theme is. `adjust` gets the input
/// the installed look's own adjust function gets, the look's accent with it. Made in the
/// current scope, so it goes with the view that builds the override.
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
