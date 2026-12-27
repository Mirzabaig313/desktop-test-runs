//! Test helpers shared by the crate's test modules (rule 94: one definition per crate).

use crate::backend::{PictureUpload, TextureSlot, TextureUpload};
use crate::color::Rgba;
use crate::geometry::{Rect, Size};
use crate::scene::{Glass, GlassLens, GlassRim, Line, Picture, Quad, Scene, Shadow};
use crate::testing::reference::Image;

/// `common.wgsl`, which every shader is prepended with.
pub(crate) const COMMON_WGSL: &str = include_str!("../shaders/common.wgsl");

/// `line.wgsl`, which the line tests read.
pub(crate) const LINE_WGSL: &str = include_str!("../shaders/line.wgsl");

/// `line_clamped.wgsl`, the line shader without the clip test.
pub(crate) const LINE_CLAMPED_WGSL: &str = include_str!("../shaders/line_clamped.wgsl");

/// A colour whose four channels all differ, for tests where the colour does not matter.
pub(crate) const DISTINCT_CHANNELS: Rgba = Rgba(1, 2, 3, 4);

/// A rectangle from its origin and size.
pub(crate) const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

/// An image of `size` whose pixel `(x, y)` holds the bytes `paint(x, y)`.
pub(crate) fn painted(size: Size, paint: impl Fn(u32, u32) -> [u8; 4]) -> Image {
    let mut image = Image::filled(size, [0; 4]);
    for y in 0..size.h {
        for x in 0..size.w {
            image.pixel_mut(x, y).copy_from_slice(&paint(x, y));
        }
    }
    image
}

/// The same map as the paint walk applies to a scaled subtree, not its arithmetic: a point `q`
/// is drawn at `pivot + k * (q - pivot)`, and every length (a size, a radius, a border or a
/// blur) is multiplied by `k`. At exactly 1 nothing changes, as in the walk.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Zoom {
    pub(crate) k: f32,
    pub(crate) pivot: [f32; 2],
}

impl Zoom {
    /// The scale of 1.
    pub(crate) const NONE: Self = Self {
        k: 1.0,
        pivot: [0.0; 2],
    };

    /// A scale of `k` about `pivot`.
    pub(crate) const fn about(k: f32, pivot: [f32; 2]) -> Self {
        Self { k, pivot }
    }

    /// `point` as drawn.
    pub(crate) fn point(self, point: [f32; 2]) -> [f32; 2] {
        if self.k == 1.0 {
            return point;
        }
        let [px, py] = self.pivot;
        [px + self.k * (point[0] - px), py + self.k * (point[1] - py)]
    }

    /// A length as drawn.
    pub(crate) fn length(self, length: f32) -> f32 {
        if self.k == 1.0 {
            length
        } else {
            length * self.k
        }
    }

    /// `r` as drawn.
    pub(crate) fn rect(self, r: Rect) -> Rect {
        let [x, y] = self.point([r.x, r.y]);
        rect(x, y, self.length(r.w), self.length(r.h))
    }

    /// Four corner radii as drawn.
    pub(crate) fn radii(self, radii: [f32; 4]) -> [f32; 4] {
        radii.map(|radius| self.length(radius))
    }
}

/// A line of `width` from `from` to `to`, in [`DISTINCT_CHANNELS`].
pub(crate) fn line(from: [f32; 2], to: [f32; 2], width: f32) -> Line {
    Line {
        from,
        to,
        width,
        color: DISTINCT_CHANNELS,
    }
}

/// A lens of a curve of `px` and a band of twice that, which bends both reads.
pub(crate) const fn lens_of(px: f32) -> GlassLens {
    GlassLens {
        band_px: 2.0 * px,
        curve_px: px,
        blur_share: 1.0,
    }
}

/// A create of a picture of `width` by `height` texels in slot `slot`, each as `texel` gives it.
pub(crate) fn create_picture(
    slot: u32,
    [width, height]: [u32; 2],
    opaque: bool,
    texel: impl Fn(u32, u32) -> [u8; 4],
) -> TextureUpload {
    let texels = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    TextureUpload::Picture(PictureUpload::Create {
        slot: TextureSlot::new(slot),
        width,
        height,
        opaque,
        pixels: texels.flat_map(|(x, y)| texel(x, y)).collect(),
    })
}

/// A create of one colour.
pub(crate) fn flat_picture(slot: u32, color: Rgba) -> TextureUpload {
    create_picture(slot, [2, 2], true, |_, _| [color.0, color.1, color.2, 255])
}

pub(crate) fn release_picture(slot: u32) -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Release {
        slot: TextureSlot::new(slot),
    })
}

/// Slot 0's picture, all 2 x 2 texels of it, over `bounds`.
pub(crate) fn picture_at(bounds: Rect) -> Picture {
    Picture {
        bounds,
        uv: rect(0.0, 0.0, 2.0, 2.0),
        radii: [0.0; 4],
        opacity: 255,
        texture: TextureSlot::new(0),
        generation: 1,
        opaque: true,
        secret: false,
    }
}

/// A bar like the Glass look's: a blur of 24 px (between rungs 3 and 4 of the ladder, reaching 60 px),
/// a sharp read of 4 px (between rungs 0 and 1), a lens of 6 px (a band of 12), and a tone, a mix and a
/// rim near dark Regular's.
pub(crate) fn glass_at(bounds: Rect) -> Glass {
    Glass {
        bounds,
        radii: [8.0; 4],
        fallback: Rgba(240, 240, 240, 255),
        border_width: 1.0,
        border: Rgba(255, 255, 255, 90),
        blur_px: 24.0,
        sharp_px: 4.0,
        tone: [0.120, 0.923, -0.560, 0.95],
        mix: [0.25, 0.40],
        lens: lens_of(6.0),
        rim: GlassRim {
            line: [55.1, 20.4],
            glow: [0.0, 12.5],
            line_px: 1.0,
            glow_px: 6.0,
            side_power: 8.0,
            floor: 0.1,
        },
        fallback_only: false,
        opacity: 1.0,
    }
}

/// The quad `g` is drawn as where no glass pass runs: its fallback fill and its border.
pub(crate) fn fallback_quad(g: &Glass) -> Quad {
    Quad {
        bounds: g.bounds,
        radii: g.radii,
        fill: g.fallback,
        border_width: g.border_width,
        border: g.border,
    }
}

/// Pushes `g`, or with `as_glass` false its fallback quad in its place.
pub(crate) fn push_glass_or_quad(scene: &mut Scene, g: Glass, as_glass: bool) {
    if as_glass {
        scene.push_glass(g);
    } else {
        scene.push_quad(fallback_quad(&g));
    }
}

/// Four glass surfaces between other primitives on a 96 by 96 px surface, or with `as_glass`
/// false the same scene with each one's fallback quad pushed in its place: an opaque bar over the
/// page, half under a shadow and a card that has an interior; a translucent one under a clip and
/// a darken with a surface over it in the same batch; and a fallback-only one under a scrim.
pub(crate) fn glass_page(as_glass: bool) -> Scene {
    let plain = |bounds, fill| Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    };
    let bar = |bounds, fallback| Glass {
        fallback,
        ..glass_at(bounds)
    };
    let mut s = Scene::default();
    s.push_quad(plain(rect(0.0, 0.0, 96.0, 96.0), Rgba(230, 230, 236, 255)));
    let blue = Rgba(60, 120, 200, 255);
    push_glass_or_quad(&mut s, bar(rect(4.5, 4.25, 72.0, 28.0), blue), as_glass);
    s.push_shadow(Shadow {
        bounds: rect(40.0, 14.0, 44.0, 34.0),
        radius: 6.0,
        blur: 4.0,
        color: Rgba(0, 0, 0, 120),
    });
    s.push_quad(Quad {
        radii: [6.0; 4],
        ..plain(rect(40.0, 12.0, 44.0, 34.0), Rgba(250, 200, 60, 255))
    });
    s.push_line(line([8.0, 20.0], [80.0, 24.0], 2.0));
    s.push_clip(rect(10.5, 50.0, 60.0, 26.0));
    s.set_darken(0.25);
    let green = Rgba(40, 180, 90, 150);
    push_glass_or_quad(&mut s, bar(rect(6.0, 44.0, 50.0, 30.0), green), as_glass);
    let pink = Rgba(220, 90, 160, 255);
    push_glass_or_quad(&mut s, bar(rect(36.0, 56.0, 50.0, 30.0), pink), as_glass);
    s.set_darken(0.0);
    s.pop_clip();
    let mut only = bar(rect(8.0, 78.0, 30.0, 14.0), Rgba(90, 60, 30, 255));
    only.fallback_only = true;
    push_glass_or_quad(&mut s, only, as_glass);
    s.push_quad(plain(rect(0.0, 60.0, 96.0, 36.0), Rgba(0, 0, 0, 60)));
    s
}

/// Five lines in one batch under one clip, on a 64 by 64 surface: inside, crossing, inside,
/// inside, crossing.
pub(crate) fn mixed_batch() -> Scene {
    let mut s = Scene::default();
    s.push_clip(rect(10.0, 10.0, 40.0, 40.0));
    s.push_line(line([20.0, 20.0], [30.0, 20.0], 2.0));
    s.push_line(line([0.0, 30.0], [60.0, 30.0], 2.0));
    s.push_line(line([20.0, 40.0], [40.0, 40.0], 2.0));
    s.push_line(line([20.0, 25.0], [40.0, 45.0], 2.0));
    s.push_line(line([30.0, 0.0], [30.0, 60.0], 2.0));
    s
}

/// The text of WGSL function `name` in `source`, from its attribute line (`@vertex`,
/// `@fragment`), if it has one, to its closing brace at the start of a line, with `//`
/// comments removed and whitespace collapsed.
pub(crate) fn wgsl_function(source: &str, name: &str) -> String {
    let fn_start = source
        .find(&format!("\nfn {name}("))
        .unwrap_or_else(|| panic!("no fn {name}"))
        + 1;
    // The line before `fn`, when it is an attribute such as `@vertex`.
    let line_start = source[..fn_start - 1].rfind('\n').map_or(0, |i| i + 1);
    let start = if source[line_start..fn_start].trim_start().starts_with('@') {
        line_start
    } else {
        fn_start
    };
    let len = source[start..]
        .find("\n}")
        .unwrap_or_else(|| panic!("fn {name} is not closed"));
    normalise(&source[start..start + len + 2])
}

/// `text` with `//` comments removed and whitespace collapsed to single spaces.
pub(crate) fn normalise(text: &str) -> String {
    let code: Vec<&str> = text
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect();
    code.join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
