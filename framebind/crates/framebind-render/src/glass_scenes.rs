//! The scenes the backends' tests of the glass pass draw and compare with the CPU reference.

use crate::backend::{PictureUpload, TextureSlot, TextureUpload};
use crate::color::Rgba;
use crate::geometry::Rect;
use crate::scene::{ColorGlyph, Glass, GlassRim, Glyph, Line, Quad, Scene, Shadow};
use crate::test_support::{glass_at, lens_of, picture_at, rect};

/// The side of the surface [`Page`] fills.
pub(crate) const SIDE: u32 = 400;
pub(crate) const PAGE: Rgba = Rgba(236, 238, 244, 255);
pub(crate) const RED: Rgba = Rgba(210, 40, 30, 255);
pub(crate) const BLUE: Rgba = Rgba(30, 60, 210, 255);

/// A rim that draws nothing.
pub(crate) const NO_RIM: GlassRim = GlassRim {
    line: [0.0; 2],
    glow: [0.0; 2],
    line_px: 0.0,
    glow_px: 0.0,
    side_power: 0.0,
    floor: 0.0,
};

/// A quad with no radius and no border.
pub(crate) fn plain(bounds: Rect, fill: Rgba) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    }
}

/// Two bars of glass over a striped page, a card of `card` under the upper one, a label of `label` on
/// it, and a square of `far` outside both reaches.
#[derive(Clone, Copy)]
pub(crate) struct Page {
    pub(crate) card: Rgba,
    pub(crate) label: Rgba,
    pub(crate) far: Rgba,
    pub(crate) upper: Glass,
    pub(crate) lower: Option<Glass>,
}

impl Page {
    pub(crate) fn new() -> Page {
        Page {
            card: RED,
            label: Rgba(0, 0, 0, 255),
            far: RED,
            upper: glass_at(rect(20.0, 10.0, 300.0, 44.0)),
            lower: Some(glass_at(rect(60.5, 340.25, 250.0, 40.0))),
        }
    }

    pub(crate) fn scene(&self) -> Scene {
        let mut scene = Scene::default();
        for i in 0..20u8 {
            let shade = Rgba(40 + 10 * i, 90, 230 - 10 * i, 255);
            scene.push_quad(plain(rect(0.0, 20.0 * f32::from(i), 400.0, 9.0), shade));
        }
        scene.push_quad(plain(rect(40.0, 30.0, 120.0, 60.0), self.card));
        scene.push_quad(plain(rect(380.0, 195.0, 10.0, 10.0), self.far));
        scene.push_glass(self.upper);
        if let Some(lower) = self.lower {
            scene.push_glass(lower);
        }
        scene.push_quad(plain(rect(150.0, 24.0, 60.0, 12.0), self.label));
        scene
    }
}

/// [`Page`] with bars that read the light blur and no wide one: the upper one mixes the half-size
/// backdrop with a blur between rungs 1 and 2, the lower one reads both of its lengths under rung 1.
pub(crate) fn light_page() -> Page {
    let upper = Glass {
        sharp_px: 1.0,
        blur_px: 8.0,
        mix: [0.6, 0.7],
        ..glass_at(rect(20.0, 10.0, 300.0, 44.0))
    };
    let lower = Glass {
        blur_px: 5.0,
        sharp_px: 3.0,
        mix: [0.5, 0.65],
        ..glass_at(rect(60.5, 340.25, 250.0, 40.0))
    };
    Page {
        upper,
        lower: Some(lower),
        ..Page::new()
    }
}

/// [`Page`] with bars that read rungs 0, 3 and 4: no light blur.
pub(crate) fn wide_page() -> Page {
    let wide = |glass: Glass| Glass {
        sharp_px: 1.0,
        ..glass
    };
    let page = Page::new();
    Page {
        upper: wide(page.upper),
        lower: page.lower.map(wide),
        ..page
    }
}

/// [`Page`] with each upper bar that has a case of its own in the shader, by name.
pub(crate) fn upper_bars() -> Vec<(&'static str, Page)> {
    let bar = Page::new().upper;
    [
        (
            "no blur",
            Glass {
                blur_px: 0.5,
                lens: lens_of(11.0),
                tone: [0.0, 1.0, 0.0, 1.0],
                ..bar
            },
        ),
        (
            "no lens or light",
            Glass {
                lens: lens_of(0.0),
                rim: NO_RIM,
                ..bar
            },
        ),
        (
            "the widest blur",
            Glass {
                blur_px: 90.0,
                ..bar
            },
        ),
        (
            "half faded",
            Glass {
                opacity: 0.5,
                ..bar
            },
        ),
        (
            "round ends",
            Glass {
                radii: [22.0; 4],
                lens: lens_of(30.0),
                ..bar
            },
        ),
        (
            "thinner than its blur",
            Glass {
                bounds: rect(100.3, 150.7, 9.0, 120.0),
                ..bar
            },
        ),
        (
            "past the edge",
            Glass {
                bounds: rect(-30.0, 180.0, 200.0, 60.0),
                ..bar
            },
        ),
    ]
    .map(|(name, upper)| {
        let page = Page {
            upper,
            ..Page::new()
        };
        (name, page)
    })
    .into()
}

/// A card under the upper bar, then a wide one that only the lower bar's blur reaches. In the target the
/// lower bar's place is to the right of the upper one's, and the wide card begins far to the left of what
/// that bar shows: drawn past its place, it would cover the first card.
pub(crate) fn two_places() -> Scene {
    let mut scene = Scene::default();
    scene.push_quad(plain(rect(0.0, 0.0, 300.0, 60.0), RED));
    scene.push_quad(plain(rect(0.0, 150.0, 400.0, 250.0), BLUE));
    for bounds in [
        rect(20.0, 10.0, 300.0, 44.0),
        rect(250.5, 340.25, 140.0, 40.0),
    ] {
        scene.push_glass(glass_at(bounds));
    }
    scene
}

/// The glass of [`crossing_reach`]: it shows its half-size backdrop, blurred by 4 px, as it is.
pub(crate) fn bare_glass() -> Glass {
    Glass {
        radii: [0.0; 4],
        border_width: 0.0,
        blur_px: 4.0,
        mix: [0.0; 2],
        tone: [0.0, 1.0, 0.0, 1.0],
        lens: lens_of(0.0),
        rim: NO_RIM,
        ..glass_at(rect(150.0, 150.0, 41.0, 41.0))
    }
}

/// [`bare_glass`] over a black quad that covers its reach, with content of `outside` past it. The reach
/// ends on an odd pixel, so the page holds one more on each axis, which the first quad draws: were the
/// shrink to read it, the glass would show a white one (by 4 levels, on the reference).
pub(crate) fn crossing_reach(outside: Rgba) -> Scene {
    let glass = bare_glass();
    let reach = Scene::default().glass_reach(&glass).expect("it shows");
    assert_eq!(reach, rect(140.0, 140.0, 61.0, 61.0), "10 px past it");
    let mut scene = Scene::default();
    scene.push_quad(plain(rect(0.0, 0.0, 400.0, 400.0), outside));
    scene.push_quad(plain(reach, Rgba(0, 0, 0, 255)));
    scene.push_glass(glass);
    scene
}

/// The side of the surface of [`cut_scene`].
pub(crate) const CUT_SIDE: u32 = 1200;

/// Rows of many colours over a surface of [`CUT_SIDE`] px a side, a card across the cuts of its pages, and
/// glass over each of `glasses`.
pub(crate) fn cut_scene(glasses: &[Rect]) -> Scene {
    let mut scene = Scene::default();
    for i in 0..60u8 {
        let shade = Rgba(4 * i, 120, 250 - 4 * i, 255);
        scene.push_quad(plain(rect(0.0, 20.0 * f32::from(i), 1200.0, 11.0), shade));
    }
    scene.push_quad(plain(rect(30.0, 300.5, 90.0, 700.25), RED));
    glasses
        .iter()
        .for_each(|&bounds| scene.push_glass(glass_at(bounds)));
    scene
}

/// A toolbar with a sidebar of 1,060 rows with its reach, in three strips beside each other on the page of
/// the toolbar.
pub(crate) const TOOLBAR_AND_SIDEBAR: [Rect; 2] = [
    rect(0.0, 0.0, 1200.0, 60.0),
    rect(0.0, 200.0, 200.0, 1000.0),
];

/// A sheet as large as the surface, in two passes over the page.
pub(crate) const FULL_SHEET: [Rect; 1] = [rect(0.0, 0.0, 1200.0, 1200.0)];

/// A scene of one glass surface of `w` by `h` over a red column, on a 1,000-pixel surface.
pub(crate) fn column_scene(w: f32, h: f32) -> Scene {
    let mut scene = Scene::default();
    scene.push_quad(plain(rect(0.0, 0.0, 90.0, 900.0), RED));
    scene.push_glass(glass_at(rect(0.0, 0.0, w, h)));
    scene
}

/// A scene with every kind the position shaders draw on a 64 by 64 surface: a quad, a shadow, a
/// line, a nearest glyph (bounds and source the same size), a scaled glyph (bounds twice the
/// source) and a colour glyph; and a glass surface, drawn as its fallback quad.
pub(crate) fn every_kind_scene() -> Scene {
    let source = rect(0.0, 0.0, 8.0, 8.0);
    let mut scene = Scene::default();
    scene.push_quad(Quad {
        bounds: rect(2.0, 2.0, 20.0, 20.0),
        radii: [4.0; 4],
        fill: Rgba(200, 40, 40, 255),
        border_width: 1.0,
        border: Rgba(255, 255, 255, 255),
    });
    scene.push_shadow(Shadow {
        bounds: rect(30.0, 4.0, 16.0, 16.0),
        radius: 3.0,
        blur: 4.0,
        color: Rgba(0, 0, 0, 160),
    });
    scene.push_line(Line {
        from: [4.0, 30.0],
        to: [58.0, 36.0],
        width: 3.0,
        color: Rgba(40, 200, 40, 255),
    });
    scene.push_glyph(Glyph {
        bounds: rect(4.0, 44.0, 8.0, 8.0),
        uv: source,
        color: Rgba(255, 255, 255, 255),
    });
    scene.push_glyph(Glyph {
        bounds: rect(16.0, 40.0, 16.0, 16.0),
        uv: source,
        color: Rgba(255, 255, 0, 255),
    });
    scene.push_color_glyph(ColorGlyph {
        bounds: rect(40.0, 40.0, 16.0, 16.0),
        uv: source,
        opacity: 255,
    });
    scene.push_glass(glass_at(rect(44.0, 4.0, 16.0, 12.0)));
    scene
}

/// [`every_kind_scene`] under a glass surface that shows it as it is.
pub(crate) fn every_kind_under_glass() -> Scene {
    let mut scene = every_kind_scene();
    scene.push_glass(Glass {
        blur_px: 0.0,
        tone: [0.05, 0.95, 0.0, 1.0],
        ..glass_at(rect(0.0, 0.0, 64.0, 64.0))
    });
    scene
}

/// The one colour of the photo in slot 0.
pub(crate) const PHOTO: [u8; 4] = [0, 200, 0, 255];

pub(crate) fn photo_upload() -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Create {
        slot: TextureSlot::new(0),
        width: 2,
        height: 2,
        opaque: true,
        pixels: PHOTO.repeat(4),
    })
}

/// `under` over the page, a photo at `photo`, and a glass surface in the middle.
pub(crate) fn glass_over(under: Rgba, photo: Option<Rect>) -> Scene {
    let mut scene = Scene::default();
    scene.push_quad(plain(rect(0.0, 0.0, 400.0, 400.0), under));
    if let Some(bounds) = photo {
        scene.push_picture(picture_at(bounds));
    }
    scene.push_glass(glass_at(rect(120.0, 120.0, 160.0, 160.0)));
    scene
}

/// Both atlases a texture of 8 texels a side and a full region of known bytes.
pub(crate) fn atlas_uploads() -> Vec<TextureUpload> {
    let grey = (0..64u8).map(|i| i * 4 + 3).collect();
    let color = (0..=255u8).map(|i| i ^ 0x5A).collect();
    vec![
        TextureUpload::Resize(8),
        TextureUpload::Region {
            x: 0,
            y: 0,
            w: 8,
            h: 8,
            data: grey,
        },
        TextureUpload::ColorResize(8),
        TextureUpload::ColorRegion {
            x: 0,
            y: 0,
            w: 8,
            h: 8,
            data: color,
        },
    ]
}
