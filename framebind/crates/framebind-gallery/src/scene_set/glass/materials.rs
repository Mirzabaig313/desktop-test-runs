//! S12, the glass materials: each in turn on three bars, over a picture, a paragraph and stripes, so
//! that the blur, the tint, the bent rim and whether the text under a bar can be read all show.

use framebind_core::{
    BuildCx, ElementId, LayoutStyle, Offsets, PaintRect, Painter, Position, Rgba, View,
};
use framebind_widgets::{Theme, TypeRole, default_theme, text};

use super::super::Controls;
use super::material::{Material, Tier};
use super::{Pane, capsule, whole_window};

/// A bar's height, its room to the sides, and where the three sit, in dp: across the picture's end
/// and the first line of text, in the paragraph, and in the stripes.
const BAR_DP: f32 = 62.0;
const BAR_SIDE_DP: f32 = 24.0;
const BAR_TOPS_DP: [f32; 3] = [262.0, 440.0, 662.0];

/// Where the picture, the paragraph and the stripes start, the picture's height and the stripes', in
/// dp.
const PICTURE_TOP_DP: f32 = 56.0;
const PICTURE_DP: f32 = 240.0;
const TEXT_TOP_DP: f32 = 308.0;
const STRIPES_TOP_DP: f32 = 632.0;
const STRIPES_DP: f32 = 120.0;
const MARGIN_DP: f32 = 8.0;
const STRIPE_DP: f32 = 12.0;
/// How many strips of one colour the picture's sky is drawn in.
const SKY_STRIPS: u8 = 60;

/// Fixed fixture text: a paragraph, line by line.
const LINES: [&str; 11] = [
    "The bars float over this paragraph while it",
    "stands still. Through the clear glass its words",
    "can be read; through the regular glass only",
    "their weight is left, as a soft grey band; and",
    "with the blur alone no edge is bent. Numbers",
    "such as 1234567890 and longer words such as",
    "configuration and measurement are here so that",
    "the shapes under a bar differ from line to line.",
    "A bar that shows this line twice near its rim",
    "bends what is under it, as a lens does, and the",
    "copy at the rim is mirrored.",
];

/// The background, and the three bars of `c.material` with its name on them.
pub(crate) fn page(c: Controls) -> impl View {
    whole_window((
        background(),
        bar(c, BAR_TOPS_DP[0]),
        bar(c, BAR_TOPS_DP[1]),
        bar(c, BAR_TOPS_DP[2]),
    ))
}

fn bar(c: Controls, top: f32) -> impl View {
    let (layout, radii) = capsule(
        BAR_DP,
        Offsets {
            top: Some(top),
            start: Some(BAR_SIDE_DP),
            end: Some(BAR_SIDE_DP),
            ..Offsets::default()
        },
    );
    let material = c.material;
    let name = move || {
        let name = match material.get() {
            Material::Regular => "Regular",
            Material::Clear => "Clear",
            Material::Blur => "Blur",
            Material::ReducedTransparency => "Reduce Transparency",
        };
        name.to_owned()
    };
    Pane {
        layout,
        behind_status_bar: false,
        radii,
        tier: Tier::Bar,
        material,
        solid: c.solid_glass,
    }
    .holding(text(name).style(TypeRole::Headline))
}

/// The picture, the paragraph and the stripes, on one canvas over the whole window.
fn background() -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let dark = cx.env().dark;
        let whole = LayoutStyle {
            position: Position::Absolute,
            inset: Offsets {
                top: Some(0.0),
                end: Some(0.0),
                bottom: Some(0.0),
                start: Some(0.0),
            },
            ..LayoutStyle::default()
        };
        cx.canvas(whole, move |p| {
            let t = default_theme(dark.get());
            let width = p.size().0 - 2.0 * MARGIN_DP;
            p.with_clip(
                PaintRect::new(MARGIN_DP, PICTURE_TOP_DP, width, PICTURE_DP),
                |p| picture(p, width),
            );
            paragraph(p, &t);
            stripes(p, width);
        })
    }
}

/// An evening over hills: a sky that runs from blue to orange, a sun and three hills.
fn picture(p: &mut Painter<'_>, width: f32) {
    let strip = PICTURE_DP / f32::from(SKY_STRIPS);
    for i in 0..SKY_STRIPS {
        let t = f32::from(i) / f32::from(SKY_STRIPS - 1);
        let mix = |from: f32, to: f32| (from + (to - from) * t).round() as u8;
        let colour = Rgba(mix(40.0, 255.0), mix(90.0, 170.0), mix(200.0, 80.0), 255);
        let y = PICTURE_TOP_DP + strip * f32::from(i);
        p.fill_rect(PaintRect::new(MARGIN_DP, y, width, strip), [0.0; 4], colour);
    }
    let mut disc = |x: f32, y: f32, radius: f32, colour: Rgba| {
        let side = 2.0 * radius;
        let rect = PaintRect::new(
            MARGIN_DP + x - radius,
            PICTURE_TOP_DP + y - radius,
            side,
            side,
        );
        p.fill_rect(rect, [radius; 4], colour);
    };
    disc(width * 0.7, 120.0, 34.0, Rgba(255, 244, 200, 255));
    disc(width * 0.15, 330.0, 170.0, Rgba(60, 110, 90, 255));
    disc(width * 0.9, 350.0, 180.0, Rgba(40, 80, 70, 255));
    disc(width * 0.5, 400.0, 200.0, Rgba(24, 52, 48, 255));
}

fn paragraph(p: &mut Painter<'_>, t: &Theme) {
    let body = t.type_scale.get(TypeRole::Body);
    let style = body.text_style();
    for (i, line) in LINES.iter().enumerate() {
        let y = TEXT_TOP_DP + body.size * body.line_height * i as f32;
        p.text(line, (2.0 * MARGIN_DP, y), &style, t.colors.on_surface);
    }
}

/// Upright stripes of five strong colours with white between them.
fn stripes(p: &mut Painter<'_>, width: f32) {
    const COLOURS: [Rgba; 5] = [
        Rgba(255, 69, 58, 255),
        Rgba(255, 159, 10, 255),
        Rgba(48, 209, 88, 255),
        Rgba(10, 132, 255, 255),
        Rgba(191, 90, 242, 255),
    ];
    let count = (width / STRIPE_DP) as usize;
    for i in 0..count {
        let colour = if i % 2 == 0 {
            COLOURS[(i / 2) % COLOURS.len()]
        } else {
            Rgba(255, 255, 255, 255)
        };
        let x = MARGIN_DP + STRIPE_DP * i as f32;
        let stripe = PaintRect::new(x, STRIPES_TOP_DP, STRIPE_DP, STRIPES_DP);
        p.fill_rect(stripe, [0.0; 4], colour);
    }
}
