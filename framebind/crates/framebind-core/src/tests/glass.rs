//! `Visual::glass`, seen through `App::frame`: what the walk pushes for a glass element, and the
//! rule that a secret painted before a glass surface is never shown through it.

use super::{CARD, EDGE, INK, PAGE, ROOT_BG, SHADE, filled, painter, placed};
use crate::testing::{self, InstanceData};
use crate::{App, BuildCx, ElementId, GlassStyle, ShadowStyle, Visual};
use framebind_render::color::Rgba;

const TINT: Rgba = Rgba(255, 255, 255, 60);
const SOLID: Rgba = Rgba(240, 240, 242, 255);

/// A bar's glass: it blurs by 6 dp, so it reaches past its box, and bends by 12 dp, inward.
const GLASS: GlassStyle = GlassStyle::new(TINT, SOLID)
    .with_border(0.5, EDGE)
    .with_blur_dp(6.0)
    .with_lens_dp(12.0);

/// Where the glass of these tests is: x, y, w, h in dp.
const BAR: (f32, f32, f32, f32) = (250.0, 300.0, 100.0, 40.0);

type Place = (f32, f32, f32, f32);

fn glass() -> Visual {
    Visual::default().radii([8.0; 4]).glass(GLASS)
}

/// A 400 x 800 dp window at `scale` whose root, in the clear colour, holds `children(cx)`.
fn app_at(scale: f32, children: impl Fn(&mut BuildCx) -> Vec<ElementId> + 'static) -> App {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_visual(root, || filled(ROOT_BG));
            let kids = children(cx);
            cx.set_children(root, &kids);
            root
        }
    });
    app.set_viewport((400.0 * scale) as u32, (800.0 * scale) as u32, scale);
    app
}

/// A box at `at` with `visual`.
fn boxed(cx: &mut BuildCx, at: Place, visual: Visual) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, move || placed(at.0, at.1, at.2, at.3));
    cx.bind_visual(e, move || visual);
    e
}

fn drawn(app: &mut App) -> InstanceData {
    testing::instances(&app.frame(0).expect("a frame").scene)
}

/// The fallback of each glass surface, then the fill of each quad: what a build with the glass
/// pass and one without it draw the fallback as.
fn fills(i: &InstanceData) -> Vec<[f32; 4]> {
    let glass = i.glass.iter().map(|g| g.fallback);
    glass.chain(i.quads.iter().map(|q| q.fill)).collect()
}

#[cfg(not(feature = "glass"))]
#[test]
fn without_feature_glass_is_one_quad() {
    // What a look's material draws today: the fallback and the border in one quad, over the
    // shadow, under the children.
    let quads = |visual: Visual| {
        let i = drawn(&mut app_at(2.0, move |cx| {
            let bar = boxed(cx, BAR, visual);
            let label = boxed(cx, (4.0, 4.0, 20.0, 20.0), filled(INK));
            cx.set_children(bar, &[label]);
            vec![bar]
        }));
        assert!(i.glass.is_empty());
        (format!("{:?}", i.quads), format!("{:?}", i.shadows))
    };
    let shadow = ShadowStyle::new(3.0, 4.0, SHADE);
    let solid = Visual::default().radii([8.0; 4]).shadow(shadow);
    let twin = solid.background(SOLID).border((0.5, EDGE));
    assert_eq!(quads(solid.glass(GLASS)), quads(twin));
    assert_eq!(
        quads(solid.glass(GLASS).opacity(0.5).darken(0.3)),
        quads(twin.opacity(0.5).darken(0.3))
    );
    // It stands in for a background and border set beside it.
    let both = solid.glass(GLASS).background(PAGE).border((4.0, CARD));
    assert_eq!(quads(both), quads(twin));
}

#[test]
fn faded_out_glass_draws_nothing() {
    let i = drawn(&mut app_at(1.0, |cx| {
        vec![boxed(cx, BAR, glass().opacity(0.0))]
    }));
    assert!(i.glass.is_empty() && i.quads.is_empty());
}

#[test]
fn element_keeps_its_glass_apart() {
    // Every element pays for what is inline in it, and few have glass.
    use crate::element::Element;
    use crate::style::PlainVisual;
    let sizes = (size_of::<PlainVisual>(), size_of::<Visual>());
    assert_eq!(sizes.0, 76);
    assert!(
        sizes.1 > 2 * sizes.0,
        "the glass is the larger part: {sizes:?}"
    );
    // 1,720, and 8 for the pointer to a text field's menu keys, from AR7 (committed in a1368f85,
    // 2026-12-22).
    assert!(size_of::<Element>() <= 1_728, "{}", size_of::<Element>());
}

#[test]
fn a_secret_box_of_nan_size_counts() {
    // `PixelEdges::meets` takes a NaN box as meeting everything, so the paint walk notes it.
    use crate::paint::may_show;
    assert!(may_show((0.0, 0.0, f32::NAN, 10.0)));
    assert!(may_show((0.0, 0.0, 10.0, f32::NAN)));
    assert!(may_show((0.0, 0.0, 1.0, 1.0)));
    assert!(!may_show((0.0, 0.0, 0.0, 10.0)));
    assert!(!may_show((0.0, 0.0, 10.0, -1.0)));
}

#[test]
fn see_through_fallback_is_drawn_opaque() {
    // A fallback hides what is under it, a secret among them, whatever colour it was given.
    let thin = GlassStyle::new(TINT, Rgba(SOLID.0, SOLID.1, SOLID.2, 40));
    let i = drawn(&mut app_at(1.0, move |cx| {
        vec![boxed(cx, BAR, Visual::default().glass(thin))]
    }));
    assert_eq!(fills(&i), [super::lin(SOLID)]);
}

#[test]
fn changed_glass_style_repaints() {
    // The glass alone changes, and no other part of the visual.
    let slot = super::slot();
    let out = slot.clone();
    let mut app = app_at(1.0, move |cx| {
        let fallback = crate::signal(SOLID);
        out.set(Some(fallback));
        let bar = boxed(cx, BAR, Visual::default());
        cx.bind_visual(bar, move || {
            Visual::default().glass(GlassStyle::new(TINT, fallback.get()))
        });
        vec![bar]
    });
    assert_eq!(fills(&drawn(&mut app)), [super::lin(SOLID)]);
    app.update(|| super::take(&slot).set(CARD));
    assert_eq!(fills(&drawn(&mut app)), [super::lin(CARD)]);
}

#[cfg(feature = "glass")]
mod pass {
    use super::super::{body, lin, slot, take};
    use super::*;
    use crate::glass_secrets::SecretRects;
    use crate::{
        Capitalize, EditBuffer, EditColors, EnterAction, GlassStop, InputConfig, InputKind,
        MAX_GLASS_SECRETS, Scene, Signal, TextInputConfig, TextStyle, Transform, signal,
    };
    use framebind_render::geometry::Rect;
    use framebind_render::scene::Kind;

    const SECRET: InputKind = InputKind::Secret { revealed: false };

    /// Whether each glass surface of the frame draws its fallback only, in paint order.
    fn fallbacks(i: &InstanceData) -> Vec<bool> {
        let only = |g| {
            let text = format!("{g:?}");
            assert!(text.contains("flags: "), "the flag is printed: {text}");
            text.contains("flags: 1")
        };
        i.glass.iter().map(only).collect()
    }

    /// How far past its box the glass of `style` shows what is under it, in px at `px_per_dp`,
    /// rounded up to a whole px: as the renderer says.
    fn reach_of(style: &GlassStyle, px_per_dp: f32) -> f32 {
        let at = Rect {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 40.0,
        };
        let glass = style.in_px(at, [0.0; 4], px_per_dp, 1.0);
        let reach = Scene::default().glass_reach(&glass).expect("it shows");
        (-reach.x).ceil()
    }

    /// Text in a sensitive style in a box at `at`.
    fn secret_text(cx: &mut BuildCx, at: Place) -> ElementId {
        let style = || (TextStyle::new(16.0).with_sensitive(true), INK);
        let e = cx.text(|| "pin".to_owned(), style);
        cx.bind_layout(e, move || placed(at.0, at.1, at.2, at.3));
        e
    }

    /// A 60 x 20 dp box whose right edge is `gap` dp left of the bar's left one.
    fn left_of_bar(gap: f32) -> Place {
        (BAR.0 - gap - 60.0, BAR.1 + 10.0, 60.0, 20.0)
    }

    /// Whether the bar draws its fallback when `before(cx)` is painted first.
    fn falls_back(before: impl Fn(&mut BuildCx) -> ElementId + 'static) -> bool {
        let i = drawn(&mut app_at(1.0, move |cx| {
            let e = before(cx);
            vec![e, boxed(cx, BAR, glass())]
        }));
        let [only] = fallbacks(&i)[..] else {
            panic!("one glass surface: {:?}", i.glass);
        };
        only
    }

    /// A field at `at` over `buffer` whose text input, on a box of its own, is of `kind`. The
    /// editor, in a `sensitive` style or not, is a 10 x 10 dp element in the box's corner away
    /// from the bar.
    fn input_box(
        cx: &mut BuildCx,
        at: Place,
        kind: impl Fn() -> InputKind + Copy + 'static,
        (buffer, sensitive): (Signal<EditBuffer>, bool),
    ) -> ElementId {
        let field = boxed(cx, at, filled(CARD));
        let style = move || (TextStyle::new(8.0).with_sensitive(sensitive), INK);
        let editor = cx.text(String::new, style);
        cx.bind_layout(editor, || placed(0.0, 0.0, 10.0, 10.0));
        let editable = cx.editable(
            editor,
            buffer,
            move || kind() == SECRET,
            || false,
            || EditColors::new(INK, INK, INK),
        );
        cx.set_children(field, &[editor]);
        let input_config =
            Box::new(move || InputConfig::new(kind(), EnterAction::Done, false, Capitalize::None));
        cx.text_input(
            field,
            TextInputConfig {
                editable,
                buffer,
                input_config,
                on_action: None,
                on_menu: None,
            },
        );
        field
    }

    #[test]
    fn glass_visual_pushes_one_glass() {
        let i = drawn(&mut app_at(2.0, |cx| {
            let shadow = ShadowStyle::new(3.0, 4.0, SHADE);
            let style = GLASS.with_saturation(1.6).with_lift(0.9, 1.06);
            let visual = glass()
                .shadow(shadow)
                .glass(style)
                .background(PAGE)
                .border((4.0, CARD));
            let bar = boxed(cx, BAR, visual);
            let label = boxed(cx, (4.0, 4.0, 20.0, 20.0), filled(INK));
            cx.set_children(bar, &[label]);
            vec![bar]
        }));
        assert_eq!((i.glass.len(), i.shadows.len()), (1, 1));
        let g = &i.glass[0];
        assert_eq!(g.bounds, [500.0, 600.0, 200.0, 80.0]);
        assert_eq!(g.radii, [16.0; 4]);
        assert_eq!((g.tint, g.fallback), (lin(TINT), lin(SOLID)));
        assert_eq!((g.border_width, g.border), (1.0, lin(EDGE)));
        // The lens is held to a quarter of the 80 px side.
        assert_eq!(g.filter, [1.6, 0.9, 1.06, 20.0]);
        assert_eq!(fallbacks(&i), [false]);
        // Its background and border are the glass's: the one quad is the child.
        assert_eq!(i.quads.len(), 1);
        assert_eq!(i.quads[0].fill, lin(INK));
    }

    #[test]
    fn glass_respects_opacity_and_darken() {
        let i = drawn(&mut app_at(1.0, |cx| {
            let page = boxed(
                cx,
                (0.0, 0.0, 400.0, 800.0),
                Visual::default().opacity(0.5).darken(0.3),
            );
            let bar = boxed(cx, BAR, glass());
            cx.set_children(page, &[bar]);
            vec![page]
        }));
        // 0.3 is 77 steps of 1/255.
        let k = 1.0 - 77.0 / 255.0;
        let dark = |c: Rgba| {
            let [r, g, b, a] = lin(c);
            [r * k, g * k, b * k, a]
        };
        let g = &i.glass[0];
        assert_eq!(g.opacity, 0.5, "the whole surface, its blur too");
        assert_eq!(g.tint, dark(TINT));
        assert_eq!(g.fallback, dark(SOLID));
        assert_eq!(g.border, dark(EDGE));
    }

    #[test]
    fn nan_glass_values_never_reach_scene() {
        // Each bad value is drawn as none of it, so the surface stays: a NaN in the scene would
        // drop it, and the bar with it.
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, 1e30] {
            let style = GLASS
                .with_border(bad, EDGE)
                .with_blur_dp(bad)
                .with_lens_dp(bad)
                .with_saturation(bad)
                .with_lift(bad, bad)
                .with_highlight(
                    bad,
                    [GlassStop {
                        position: bad,
                        alpha: bad,
                    }; 5],
                )
                .with_specular(bad, bad)
                .with_glow(bad, bad);
            let i = drawn(&mut app_at(1.0, move |cx| {
                vec![boxed(cx, BAR, glass().glass(style).radii([bad; 4]))]
            }));
            let [g] = &i.glass[..] else {
                panic!("{bad}: the surface is drawn");
            };
            let values = [g.radii, g.filter, g.bands].concat();
            let finite = values
                .iter()
                .chain([&g.border_width])
                .all(|v| v.is_finite());
            assert!(finite, "{bad}: {g:?}");
        }
    }

    #[test]
    fn secret_under_reach_draws_fallback() {
        // Over the glass, one px outside it, and at the last px of its reach: a test of the bounds
        // misses the last one. The lens reads inside the box, so it adds nothing to the reach of a
        // whole surface.
        let reach = reach_of(&GLASS, 1.0);
        assert_eq!(reach, reach_of(&GLASS.with_lens_dp(0.0), 1.0));
        assert!(reach > 2.0, "{reach}");
        for gap in [-20.0, 1.0, reach - 1.0, reach] {
            let at = left_of_bar(gap);
            assert!(falls_back(move |cx| secret_text(cx, at)), "{gap} dp away");
        }
    }

    #[test]
    fn secret_under_hidden_glass_counts() {
        // A clip keeps the bar's last 6 px. Their lens reads up to 20 px further in (it is held to
        // a quarter of the bar's 40 px), under the part the clip hides, and the blur past that.
        let blur = reach_of(&GLASS, 1.0);
        let shown = BAR.0 + BAR.2 - 6.0;
        let falls_back_at = |right: f32, style: GlassStyle| {
            let i = drawn(&mut app_at(1.0, move |cx| {
                let secret = secret_text(cx, (right - 60.0, BAR.1 + 10.0, 60.0, 20.0));
                let window = boxed(cx, (shown, 0.0, 6.0, 800.0), Visual::default().clip(true));
                let visual = Visual::default().radii([8.0; 4]).glass(style);
                let bar = boxed(cx, (0.0, BAR.1, BAR.2, BAR.3), visual);
                cx.bind_transform(window, || Transform::translate(6.0 - BAR.2, 0.0));
                cx.set_children(window, &[bar]);
                vec![secret, window]
            }));
            fallbacks(&i) == [true]
        };
        let end = shown - 20.0 - blur;
        assert!(falls_back_at(shown - 10.0, GLASS), "what the rim mirrors");
        assert!(falls_back_at(end, GLASS), "the last px of the reach");
        assert!(!falls_back_at(end - 1.0, GLASS), "one px past it");
        let flat = GLASS.with_lens_dp(0.0);
        assert!(!falls_back_at(shown - blur - 1.0, flat), "no lens");
    }

    #[test]
    fn secret_outside_reach_keeps_glass() {
        let at = left_of_bar(reach_of(&GLASS, 1.0) + 1.0);
        assert!(!falls_back(move |cx| secret_text(cx, at)));
        // Plain text under the glass is what glass is for.
        let plain = |cx: &mut BuildCx| {
            let e = cx.text(|| "Title".to_owned(), body);
            cx.bind_layout(e, || placed(BAR.0, BAR.1, 60.0, 20.0));
            e
        };
        assert!(!falls_back(plain));
    }

    #[test]
    fn every_kind_of_secret_counts() {
        // The box of the input is in the reach, its editor is not.
        let at = left_of_bar(reach_of(&GLASS, 1.0));
        let plain = || (signal(EditBuffer::new("")), false);
        let secret = || (signal(EditBuffer::new_secret()), false);
        assert!(falls_back(move |cx| input_box(cx, at, || SECRET, plain())));
        let revealed = || InputKind::Secret { revealed: true };
        assert!(falls_back(move |cx| input_box(cx, at, revealed, plain())));
        // A plain kind over a secret buffer is a secret too.
        let text = || InputKind::Text;
        assert!(falls_back(move |cx| input_box(cx, at, text, secret())));
        assert!(!falls_back(move |cx| input_box(cx, at, text, plain())));
        // A canvas is one when it draws text in a sensitive style.
        let canvas = move |sensitive: bool| {
            falls_back(move |cx| {
                cx.canvas(placed(at.0, at.1, at.2, at.3), move |p| {
                    let style = TextStyle::new(12.0).with_sensitive(sensitive);
                    p.text("pin", (0.0, 0.0), &style, INK);
                })
            })
        };
        assert!(canvas(true));
        assert!(!canvas(false));
    }

    #[test]
    fn secret_after_glass_keeps_it() {
        // A password field on a glass sheet: it is drawn after the sheet, in no backdrop of it.
        let scene = app_at(1.0, |cx| {
            let sheet = boxed(cx, BAR, glass());
            let field = secret_text(cx, (10.0, 10.0, 60.0, 20.0));
            cx.set_children(sheet, &[field]);
            vec![sheet, secret_text(cx, left_of_bar(1.0))]
        })
        .frame(0)
        .expect("a frame")
        .scene;
        assert_eq!(fallbacks(&testing::instances(&scene)), [false]);
        let kinds: Vec<Kind> = scene.batches().iter().map(|b| b.kind).collect();
        assert_eq!(kinds, [Kind::Glass, Kind::Glyph], "both texts over it");
        // The next surface over them is after them.
        let i = drawn(&mut app_at(1.0, |cx| {
            let first = boxed(cx, BAR, glass());
            let field = secret_text(cx, left_of_bar(1.0));
            vec![first, field, boxed(cx, BAR, glass())]
        }));
        assert_eq!(fallbacks(&i), [false, true]);
    }

    #[test]
    fn clipped_secret_counts_where_it_shows() {
        // A list whose right edge is out of the glass's reach: a secret row of it that runs on
        // under the bar is cut off before it.
        let reach = reach_of(&GLASS, 1.0);
        let row_under = |clip: bool, gap: f32| {
            falls_back(move |cx| {
                let width = BAR.0 - gap;
                let list = boxed(cx, (0.0, 0.0, width, 800.0), Visual::default().clip(clip));
                let row = secret_text(cx, (0.0, BAR.1, 390.0, 20.0));
                cx.set_children(list, &[row]);
                list
            })
        };
        assert!(!row_under(true, reach + 1.0), "cut before the reach");
        assert!(row_under(true, reach), "a part of it is in the reach");
        assert!(row_under(false, reach + 1.0), "no clip");
    }

    #[test]
    fn secret_scrolled_under_glass_counts() {
        // The same frame that moves it draws the fallback, and the frame that moves it away the
        // glass.
        let offset = slot();
        let out = offset.clone();
        let mut app = app_at(1.0, move |cx| {
            let moved = signal(0.0_f32);
            out.set(Some(moved));
            let list = boxed(cx, (0.0, 0.0, 400.0, 800.0), Visual::default().clip(true));
            cx.set_scrollable(list, true);
            cx.bind_transform(list, move || Transform::translate(0.0, -moved.get()));
            let row = secret_text(cx, (BAR.0, 500.0, 60.0, 20.0));
            cx.set_children(list, &[row]);
            vec![list, boxed(cx, BAR, glass())]
        });
        assert_eq!(fallbacks(&drawn(&mut app)), [false]);
        let moved: Signal<f32> = take(&offset);
        for (to, fallback) in [(200.0, true), (0.0, false), (190.0, true), (600.0, false)] {
            app.update(|| moved.set(to));
            assert_eq!(fallbacks(&drawn(&mut app)), [fallback], "scrolled by {to}");
        }
    }

    #[test]
    fn secret_that_appears_counts_at_once() {
        let shown = slot();
        let out = shown.clone();
        let mut app = app_at(1.0, move |cx| {
            let on = signal(false);
            out.set(Some(on));
            let holder = boxed(cx, (0.0, 0.0, 200.0, 800.0), Visual::default());
            cx.bind_children(holder, move |cx| {
                if on.get() {
                    vec![secret_text(cx, left_of_bar(1.0))]
                } else {
                    Vec::new()
                }
            });
            vec![holder, boxed(cx, BAR, glass())]
        });
        assert_eq!(fallbacks(&drawn(&mut app)), [false]);
        let on: Signal<bool> = take(&shown);
        for now in [true, false, true] {
            app.update(|| on.set(now));
            assert_eq!(fallbacks(&drawn(&mut app)), [now]);
        }
    }

    #[test]
    fn plain_again_text_gives_glass_back() {
        let sensitive = slot();
        let out = sensitive.clone();
        let mut app = app_at(1.0, move |cx| {
            let on = signal(true);
            out.set(Some(on));
            let style = move || (TextStyle::new(16.0).with_sensitive(on.get()), INK);
            let e = cx.text(|| "pin".to_owned(), style);
            let at = left_of_bar(1.0);
            cx.bind_layout(e, move || placed(at.0, at.1, at.2, at.3));
            vec![e, boxed(cx, BAR, glass())]
        });
        assert_eq!(fallbacks(&drawn(&mut app)), [true]);
        let on: Signal<bool> = take(&sensitive);
        app.update(|| on.set(false));
        // `drawn` needs a wanted frame: the glass comes back by itself.
        assert_eq!(fallbacks(&drawn(&mut app)), [false]);
    }

    #[test]
    fn once_secret_input_stays_one() {
        // A field whose kind turns plain keeps its mark, as its text keeps being wiped: what it
        // holds was typed as a secret. One that turns secret counts in the next frame, though
        // nothing else of it changes.
        let kind = slot();
        let out = kind.clone();
        let mut app = app_at(1.0, move |cx| {
            let k = signal(InputKind::Text);
            out.set(Some(k));
            // The editor's text is a secret from the start, out of the reach: only the box's
            // mark changes.
            let text = (signal(EditBuffer::new("")), true);
            let at = left_of_bar(reach_of(&GLASS, 1.0));
            let field = input_box(cx, at, move || k.get(), text);
            vec![field, boxed(cx, BAR, glass())]
        });
        assert_eq!(fallbacks(&drawn(&mut app)), [false]);
        assert!(app.frame(0).is_none(), "at rest");
        let k: Signal<InputKind> = take(&kind);
        app.update(|| k.set(InputKind::Secret { revealed: true }));
        assert_eq!(fallbacks(&drawn(&mut app)), [true]);
        app.update(|| k.set(InputKind::Text));
        app.repaint_all();
        assert_eq!(fallbacks(&drawn(&mut app)), [true]);
    }

    #[test]
    fn text_past_its_box_counts() {
        // A box 10 dp high, above the reach, whose lines run on down under the bar.
        let above = BAR.1 - reach_of(&GLASS, 1.0) - 40.0;
        let lines = move |n: usize| {
            falls_back(move |cx| {
                let style = || (TextStyle::new(16.0).with_sensitive(true), INK);
                let e = cx.text(move || vec!["pin"; n].join("\n"), style);
                cx.bind_layout(e, move || placed(BAR.0, above, 60.0, 10.0));
                e
            })
        };
        assert!(lines(8));
        assert!(!lines(1));
    }

    /// Whether a secret text of `style`, one line in a 10 dp high box whose top is `up` dp above
    /// the edge of the bar's reach, turns the bar solid.
    fn line_above(up: f32, style: TextStyle) -> bool {
        let top = BAR.1 - reach_of(&GLASS, 1.0) - up;
        falls_back(move |cx| {
            let e = cx.text(
                || "pin".to_owned(),
                move || (style.with_sensitive(true), INK),
            );
            cx.bind_layout(e, move || placed(BAR.0, top, 60.0, 10.0));
            e
        })
    }

    #[test]
    fn text_counts_half_a_line_around() {
        // A line of 32 px: its box ends 32 px down, and its ink may pass that by half as much.
        let tall = TextStyle::new(16.0).with_line_height(2.0);
        assert!(line_above(40.0, tall));
        assert!(!line_above(50.0, tall));
    }

    #[test]
    fn tight_lines_count_by_font_size() {
        // A line of 8 px for a font of 16: the ink passes the line by more than half the line.
        let tight = TextStyle::new(16.0).with_line_height(0.5);
        assert!(line_above(15.0, tight));
        assert!(!line_above(18.0, tight));
    }

    #[test]
    fn trailing_spaces_count() {
        // They are not in the layout's width, but the caret and a selection lie on them.
        let at = left_of_bar(reach_of(&GLASS, 1.0) + 60.0);
        let field = move |typed: &'static str| {
            falls_back(move |cx| {
                let style = || (TextStyle::new(16.0).with_sensitive(true), INK);
                let e = cx.text(move || typed.to_owned(), style);
                cx.bind_layout(e, move || placed(at.0, at.1, 60.0, 20.0));
                e
            })
        };
        assert!(!field("a"));
        assert!(field(
            "a                                                            "
        ));
    }

    #[test]
    fn faded_out_secret_counts() {
        let at = left_of_bar(1.0);
        assert!(falls_back(move |cx| {
            let page = boxed(cx, (0.0, 0.0, 200.0, 800.0), Visual::default().opacity(0.0));
            let field = secret_text(cx, at);
            cx.set_children(page, &[field]);
            page
        }));
    }

    #[test]
    fn later_canvas_text_counts() {
        let at = left_of_bar(1.0);
        assert!(falls_back(move |cx| {
            cx.canvas(placed(at.0, at.1, at.2, at.3), |p| {
                let plain = TextStyle::new(8.0);
                p.text("Code", (0.0, 0.0), &plain, INK);
                p.text("pin", (30.0, 0.0), &plain.with_sensitive(true), INK);
            })
        }));
    }

    #[test]
    fn box_that_is_no_number_meets_all() {
        let nan = Rect {
            x: f32::NAN,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        };
        let far = Rect { x: 900.0, ..nan };
        let mut secrets = SecretRects::default();
        assert!(!secrets.show_through(far), "nothing noted");
        secrets.note(nan);
        assert!(secrets.show_through(far));
        let mut secrets = SecretRects::default();
        secrets.note(far);
        assert!(secrets.show_through(nan));
    }

    #[test]
    fn fading_fallback_covers_as_a_plain_box() {
        // Over a secret the surface is its fallback, which fades: it must hide the secret as well
        // as the same element with a background would. The renderer fades by the byte, as here.
        for opacity in [0.003, 0.1, 0.33, 0.5, 0.77, 0.998, 1.0] {
            let over = |visual: Visual| {
                drawn(&mut app_at(1.0, move |cx| {
                    let secret = secret_text(cx, left_of_bar(1.0));
                    vec![secret, boxed(cx, BAR, visual.opacity(opacity))]
                }))
            };
            let glass = over(glass());
            assert_eq!(fallbacks(&glass), [true]);
            let g = &glass.glass[0];
            let covered = (g.fallback[3] * 255.0 * g.opacity).round();
            let plain = over(filled(SOLID));
            assert_eq!(
                covered,
                (plain.quads[0].fill[3] * 255.0).round(),
                "{opacity}"
            );
        }
    }

    /// A one-time-code input far from the bar whose one cell, made by `cell` and placed `gap` dp
    /// left of the bar, runs past it. The bar is on top when the cell is.
    fn code_input(gap: f32, kind: InputKind, on_top: bool, cell: Cell) -> Vec<bool> {
        let i = drawn(&mut app_at(1.0, move |cx| {
            let text = (signal(EditBuffer::new("")), false);
            let field = input_box(cx, (0.0, BAR.1, 40.0, 20.0), move || kind, text);
            let row = boxed(cx, (0.0, 0.0, 40.0, 20.0), Visual::default());
            let cell = cell(cx, (BAR.0 - gap - 60.0, 0.0, 60.0, 20.0));
            cx.set_on_top(cell, on_top);
            cx.set_children(row, &[cell]);
            cx.set_children(field, &[row]);
            let bar = boxed(cx, BAR, glass());
            cx.set_on_top(bar, on_top);
            vec![field, bar]
        }));
        fallbacks(&i)
    }

    type Cell = fn(&mut BuildCx, Place) -> ElementId;

    fn text_cell(cx: &mut BuildCx, at: Place) -> ElementId {
        let e = cx.text(|| "7".to_owned(), body);
        cx.bind_layout(e, move || placed(at.0, at.1, at.2, at.3));
        e
    }

    fn dot_cell(cx: &mut BuildCx, at: Place) -> ElementId {
        cx.canvas(placed(at.0, at.1, at.2, at.3), |p| {
            p.fill_rect(crate::PaintRect::new(0.0, 0.0, 8.0, 8.0), [4.0; 4], INK);
        })
    }

    fn filled_cell(cx: &mut BuildCx, at: Place) -> ElementId {
        boxed(cx, at, filled(INK))
    }

    fn empty_cell(cx: &mut BuildCx, at: Place) -> ElementId {
        boxed(cx, at, Visual::default())
    }

    #[test]
    fn cells_past_a_secret_field_count() {
        let reach = reach_of(&GLASS, 1.0);
        for cell in [text_cell as Cell, dot_cell, filled_cell] {
            for on_top in [false, true] {
                assert_eq!(code_input(reach, SECRET, on_top, cell), [true]);
                assert_eq!(code_input(reach + 1.0, SECRET, on_top, cell), [false]);
                // The same field with no secret in it.
                assert_eq!(code_input(reach, InputKind::Text, on_top, cell), [false]);
            }
        }
        // A box that draws nothing shows nothing.
        assert_eq!(code_input(reach, SECRET, false, empty_cell), [false]);
    }

    #[test]
    fn marked_element_counts() {
        // What the framework cannot tell is a secret: a code drawn as shapes, a plain copy.
        let at = left_of_bar(1.0);
        for cell in [dot_cell as Cell, text_cell, empty_cell] {
            let marked = move |mark: bool| {
                falls_back(move |cx| {
                    let e = cell(cx, at);
                    if mark {
                        cx.mark_secret(e);
                    }
                    e
                })
            };
            assert!(marked(true));
            assert!(!marked(false));
        }
        // What is drawn below a marked element counts past its box.
        assert!(falls_back(move |cx| {
            let holder = boxed(cx, (0.0, at.1, 10.0, 10.0), Visual::default());
            let copy = text_cell(cx, (at.0, 0.0, at.2, at.3));
            cx.set_children(holder, &[copy]);
            cx.mark_secret(holder);
            holder
        }));
    }

    #[test]
    fn box_inside_another_takes_no_place() {
        // As many cards as the walk keeps, each with a secret text in it.
        let mut app = app_at(1.0, |cx| {
            let mut kids: Vec<ElementId> = (0..MAX_GLASS_SECRETS)
                .map(|n| {
                    let card = boxed(cx, (0.0, 45.0 * n as f32, 90.0, 44.0), filled(CARD));
                    cx.mark_secret(card);
                    let code = secret_text(cx, (12.0, 12.0, 40.0, 20.0));
                    cx.set_children(card, &[code]);
                    card
                })
                .collect();
            kids.push(boxed(cx, BAR, glass()));
            kids
        });
        assert_eq!(fallbacks(&drawn(&mut app)), [false]);
        assert_eq!(app.take_warnings(), []);
    }

    #[test]
    fn on_top_layers_keep_the_order() {
        // An on-top glass menu is painted after the page, whatever its place in the tree.
        let menu = |secret_on_top: bool, glass_on_top: bool| {
            let i = drawn(&mut app_at(1.0, move |cx| {
                let bar = boxed(cx, BAR, glass());
                cx.set_on_top(bar, glass_on_top);
                let field = secret_text(cx, left_of_bar(1.0));
                cx.set_on_top(field, secret_on_top);
                vec![bar, field]
            }));
            fallbacks(&i)
        };
        assert_eq!(menu(false, true), [true], "the page's field is under it");
        assert_eq!(menu(false, false), [false]);
        assert_eq!(menu(true, false), [false], "over the page's bar");
    }

    #[test]
    fn zoomed_glass_reaches_as_drawn() {
        // At twice the size the bar's blur and lens are twice as wide, and so is its reach.
        let reach = reach_of(&GLASS, 2.0);
        assert!(reach > reach_of(&GLASS, 1.0) + 12.0);
        let bar_under = |gap: f32| {
            let i = drawn(&mut app_at(1.0, move |cx| {
                let field = secret_text(cx, (BAR.0 - gap - 60.0, BAR.1, 60.0, 20.0));
                let zoomed = boxed(cx, (BAR.0, BAR.1, 100.0, 40.0), Visual::default());
                cx.bind_transform(zoomed, || Transform::scale_about(2.0, (0.0, 0.0)));
                let bar = boxed(cx, (0.0, 0.0, 50.0, 20.0), glass());
                cx.set_children(zoomed, &[bar]);
                vec![field, zoomed]
            }));
            fallbacks(&i)
        };
        assert_eq!(bar_under(reach), [true]);
        assert_eq!(bar_under(reach + 1.0), [false]);
    }

    #[test]
    fn fractional_scale_rounds_outward() {
        // At 2.625 px per dp no edge is on a whole px: the test rounds toward the fallback.
        let scale = 2.625;
        let reach_dp = reach_of(&GLASS, scale) / scale;
        let bar_under = |gap: f32| {
            let i = drawn(&mut app_at(scale, move |cx| {
                vec![secret_text(cx, left_of_bar(gap)), boxed(cx, BAR, glass())]
            }));
            fallbacks(&i)
        };
        assert_eq!(bar_under(reach_dp + 0.1), [true], "less than a px past it");
        assert_eq!(
            bar_under(reach_dp + 1.0),
            [false],
            "more than two px past it"
        );
    }

    /// `secrets` sensitive texts apart from each other and far from the bar, then the bar.
    fn crowded(secrets: usize) -> App {
        app_at(1.0, move |cx| {
            let mut kids: Vec<ElementId> = (0..secrets)
                .map(|n| secret_text(cx, (0.0, 40.0 * n as f32, 40.0, 10.0)))
                .collect();
            kids.push(boxed(cx, BAR, glass()));
            kids
        })
    }

    #[test]
    fn secret_bound_overflow_falls_back() {
        let mut app = crowded(MAX_GLASS_SECRETS);
        assert_eq!(fallbacks(&drawn(&mut app)), [false], "all of them are far");
        assert_eq!(app.take_warnings(), []);
        let mut app = crowded(MAX_GLASS_SECRETS + 1);
        assert_eq!(fallbacks(&drawn(&mut app)), [true], "one is not known");
        let warned = app.take_warnings();
        assert_eq!(warned.len(), 1);
        assert_eq!((warned[0].kind, warned[0].count), ("GlassSecretsFull", 1));
        // Once for the app, whatever it draws later and whatever memory pressure takes back.
        app.repaint_all();
        assert_eq!(fallbacks(&drawn(&mut app)), [true]);
        app.clear_text_caches();
        assert_eq!(fallbacks(&drawn(&mut app)), [true]);
        assert_eq!(app.take_warnings(), []);
        // One for each app, not for the thread.
        let mut other = crowded(MAX_GLASS_SECRETS + 1);
        drawn(&mut other);
        assert_eq!(other.take_warnings().len(), 1);
    }

    #[test]
    fn secrets_with_no_glass_warn_nothing() {
        let mut app = app_at(1.0, |cx| {
            (0..40)
                .map(|n| secret_text(cx, (0.0, 20.0 * n as f32, 40.0, 10.0)))
                .collect()
        });
        drawn(&mut app);
        assert_eq!(app.take_warnings(), []);
    }
}
