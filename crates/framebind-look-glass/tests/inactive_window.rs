//! Controls of the Glass look in a window that is inactive or has lost the keyboard: they go grey
//! in one frame without a rebuild, and get their accent back.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    App, BuildCx, Density, Dimension, EditBuffer, ElementId, Key, KeyEvent, LayoutStyle, Modifiers,
    Rgba, View, Visual, signal, testing,
};
use framebind_look_glass::GLASS;
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{
    Accent, ButtonVariant, ColorRole, Look, LookInput, SOFT, SidebarPane, Theme, button, checkbox,
    chip, column, icons, progress_bar, set_look, sidebar, slider, switch, text, text_field,
    theme_override, theme_source,
};

/// A custom control in the theme's accent.
fn own_swatch(cx: &mut BuildCx) -> ElementId {
    let source = theme_source(cx);
    let root = cx.element();
    cx.bind_layout(root, || LayoutStyle {
        width: Dimension::Dp(40.0),
        height: Dimension::Dp(40.0),
        ..LayoutStyle::default()
    });
    cx.bind_visual(root, move || {
        let accent = source.get().colors.get(ColorRole::PrimaryFill);
        Visual::default().background(accent)
    });
    root
}

fn rounder(_: LookInput, base: Theme) -> Theme {
    let mut theme = base;
    theme.radius.m = 3.0;
    theme
}

/// A page with every control that draws the accent, and how often it was built.
fn page(look: Look, density: Density, dark: bool) -> (TestApp, Rc<Cell<u32>>) {
    let builds = Rc::new(Cell::new(0));
    let count = Rc::clone(&builds);
    let config = TestAppConfig {
        width_px: 1800,
        height_px: 2400,
        scale: 2.0,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        set_look(look);
        move |cx: &mut BuildCx| -> ElementId {
            count.set(count.get() + 1);
            let (typed, chosen) = (signal(EditBuffer::new("")), signal(0_usize));
            let pane = SidebarPane::new(cx, signal(true));
            let controls = column((
                button("Save").on_tap(|| {}),
                button("Delete")
                    .variant(ButtonVariant::Danger)
                    .on_tap(|| {}),
                button("More").variant(ButtonVariant::Plain).on_tap(|| {}),
                switch("Sync").toggled(|| true).on_change(|_| {}),
                checkbox("Remember me").toggled(|| true).on_change(|_| {}),
                slider("Volume").value(|| 0.5).on_change(|_| {}),
                progress_bar(|| Some(0.5)),
                chip("All").selected(|| true).on_tap(|| {}),
                text_field(typed),
                own_swatch,
                theme_override(rounder, button("Themed").on_tap(|| {})),
            ));
            sidebar("Vault", chosen, pane, "Sidebar", controls)
                .row("Home", |r| r.icon(icons::HOUSE))
                .row("Lab", |r| r.icon(icons::FLASK_CONICAL))
                .build(cx)
        }
    });
    app.app_mut().set_density(density);
    app.app_mut().set_system_dark(dark);
    app.settle();
    (app, builds)
}

/// The visible colours of quads, borders, glyphs and icons, linear and premultiplied.
fn colours(app: &TestApp) -> Vec<[f32; 4]> {
    let drawn = testing::instances(app.scene());
    let quads = drawn.quads.iter().flat_map(|q| [q.fill, q.border]);
    let glyphs = drawn.glyphs.iter().map(|g| g.color);
    quads.chain(glyphs).filter(|c| c[3] > 0.0).collect()
}

/// Whether `c` is further from a grey than the slight tint of Apple's greys (118, 118, 128).
fn is_coloured(c: &[f32; 4]) -> bool {
    let [r, g, b, a] = *c;
    (r.max(g).max(b) - r.min(g).min(b)) / a > 0.1
}

fn coloured(app: &TestApp) -> usize {
    colours(app).iter().filter(|c| is_coloured(c)).count()
}

/// As [`coloured`], without text and icons.
fn coloured_fills(app: &TestApp) -> usize {
    let quads = testing::instances(app.scene()).quads;
    let colours = quads.iter().flat_map(|q| [q.fill, q.border]);
    colours.filter(|c| c[3] > 0.0 && is_coloured(c)).count()
}

/// The two ways a window loses the accent.
const LEAVE: [fn(&mut App, bool); 2] = [App::set_window_active, App::set_window_focused];

fn looks() -> [Look; 2] {
    let green = Accent::new(Rgba(0, 120, 60, 255), Rgba(120, 240, 180, 255));
    [GLASS, GLASS.with_accent(green)]
}

#[test]
fn every_control_goes_grey_in_one_frame() {
    for (look, leave) in looks().into_iter().zip(LEAVE).chain([(GLASS, LEAVE[1])]) {
        for density in [Density::Touch, Density::Compact] {
            for dark in [false, true] {
                let what = format!("{look:?} {density:?} dark={dark}");
                let (mut app, builds) = page(look, density, dark);
                let active = colours(&app);
                assert!(coloured(&app) >= 10, "{what}: {}", coloured(&app));
                leave(app.app_mut(), false);
                assert!(app.frame(), "{what}: the change is drawn");
                assert_eq!(coloured_fills(&app), 0, "{what}: in the first frame");
                assert!(coloured(&app) > 0, "{what}: the plain button's label stays");
                assert!(!app.frame(), "{what}: and nothing after it");
                leave(app.app_mut(), false);
                assert!(!app.frame(), "{what}: the same again draws nothing");
                leave(app.app_mut(), true);
                assert!(app.frame(), "{what}: the way back");
                assert_eq!(colours(&app), active, "{what}: as before");
                assert!(!app.frame(), "{what}: at rest");
                assert_eq!(builds.get(), 1, "{what}: no rebuild");
            }
        }
    }
}

#[test]
fn soft_keeps_its_accent_in_an_inactive_window() {
    for density in [Density::Touch, Density::Compact] {
        for leave in LEAVE {
            let (mut app, _) = page(SOFT, density, false);
            let active = colours(&app);
            leave(app.app_mut(), false);
            assert!(!app.frame(), "{density:?}: an equal theme draws nothing");
            assert_eq!(colours(&app), active);
        }
    }
}

/// The focus rings: 3 dp lines with no fill.
fn rings(app: &TestApp) -> usize {
    let quads = testing::instances(app.scene()).quads;
    let is_ring = |border_width: f32, fill: [f32; 4]| border_width == 6.0 && fill[3] == 0.0;
    quads
        .iter()
        .filter(|q| is_ring(q.border_width, q.fill))
        .count()
}

/// The focused control. A sidebar draws the ring of its selected row in another colour than that of
/// other rows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Focused {
    Button,
    SelectedRow,
    OtherRow,
}

fn focused_app(on: Focused) -> TestApp {
    let config = TestAppConfig {
        width_px: 1800,
        height_px: 1200,
        scale: 2.0,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        set_look(GLASS);
        move |cx: &mut BuildCx| -> ElementId {
            if on == Focused::Button {
                return column((button("Save").on_tap(|| {}),))
                    .padding(20.0)
                    .build(cx);
            }
            let pane = SidebarPane::new(cx, signal(true));
            sidebar("Vault", signal(0_usize), pane, "Sidebar", text("Page"))
                .row("Home", |r| r)
                .row("Lab", |r| r)
                .build(cx)
        }
    });
    app.app_mut().set_density(Density::Compact);
    app.settle();
    for _ in 0..3 {
        if rings(&app) == 0 {
            let tab = KeyEvent::new(Key::Tab, Modifiers::default());
            app.app_mut().key_event(tab);
            app.settle();
        }
    }
    if on == Focused::OtherRow {
        let down = KeyEvent::new(Key::Down, Modifiers::default());
        app.app_mut().key_event(down);
        app.settle();
    }
    app
}

#[test]
fn no_focus_ring_in_an_inactive_window() {
    for on in [Focused::Button, Focused::SelectedRow, Focused::OtherRow] {
        let mut app = focused_app(on);
        for leave in LEAVE {
            assert_eq!(rings(&app), 1, "{on:?}: a ring while active");
            leave(app.app_mut(), false);
            app.settle();
            assert_eq!(rings(&app), 0, "{on:?}: none without the keyboard");
            leave(app.app_mut(), true);
            app.settle();
            assert_eq!(rings(&app), 1, "{on:?}: back with it");
        }
    }
}

#[test]
fn a_selection_stays_in_grey() {
    for dark in [false, true] {
        let made = Rc::new(Cell::new(None));
        let out = Rc::clone(&made);
        let mut app = TestApp::from_config(TestAppConfig::default(), move || {
            set_look(GLASS);
            move |cx: &mut BuildCx| -> ElementId {
                let typed = signal(EditBuffer::new("hello"));
                out.set(Some(typed));
                column((text_field(typed),)).padding(20.0).build(cx)
            }
        });
        app.app_mut().set_system_dark(dark);
        app.settle();
        let tab = KeyEvent::new(Key::Tab, Modifiers::default());
        app.app_mut().key_event(tab);
        let typed = made.get().expect("built");
        app.update(move || typed.update(|b| b.select(1, 4)));
        app.settle();
        // The selection is the only see-through fill on the page.
        let selection = |app: &TestApp| -> Vec<[f32; 4]> {
            let quads = testing::instances(app.scene()).quads;
            let fills = quads.iter().map(|q| q.fill);
            fills.filter(|f| f[3] > 0.0 && f[3] < 1.0).collect()
        };
        let active = selection(&app);
        assert_eq!(active.len(), 1, "dark {dark}: {active:?}");
        assert!(active[0][2] > active[0][0], "dark {dark}: blue");
        app.app_mut().set_window_active(false);
        app.settle();
        let calm = selection(&app);
        assert_eq!(calm.len(), 1, "dark {dark}: kept");
        let [r, g, b, a] = calm[0];
        assert!(r == g && g == b, "dark {dark}: grey, {calm:?}");
        assert_eq!(a, active[0][3], "dark {dark}: as strong");
    }
}
