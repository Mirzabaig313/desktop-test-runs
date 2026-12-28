//! How much of its own shadow a dialog's card hides, by the cost model and by the reference. The
//! card and its shadow are drawn alone on a surface that holds the whole shadow.

use framebind_core::{Rgba, Scene, testing};
use framebind_render::geometry::{Rect, Size};
use framebind_render::instances::{QuadInstance, ShadowInstance};
use framebind_render::scene::{Quad, Shadow, shadow_spread};
use framebind_render::testing::reference::{OpaqueOrdering, render_ordered};
use framebind_widgets::{Material, default_theme};

use super::super::Shown;
use super::OPAQUE;
use crate::scene_set::Config;

pub(super) struct DialogShadow {
    /// By the model: the hidden area over the shadow's extent.
    pub(super) share: f64,
    /// By the reference: the fragments under the card's interior over all of the shadow's.
    pub(super) reference_share: f64,
}

#[derive(Default)]
pub(super) struct DialogShadows {
    /// The cards that have a shadow.
    pub(super) priced: Vec<DialogShadow>,
    /// The cards drawn without one.
    pub(super) without_shadow: usize,
}

/// A dialog's fill, corner radius and shadow in one theme.
struct DialogLook {
    fill: Rgba,
    radius_dp: f32,
    drop_dp: f32,
    shadow_color: Rgba,
}

fn dialog_look(dark: bool) -> DialogLook {
    let t = default_theme(dark);
    let fill = match t.materials.sheet {
        Material::Solid(role) => t.colors.get(role),
        _ => t.colors.surface,
    };
    let shadow = t.levels.overlay.shadow.expect("a dialog casts a shadow");
    DialogLook {
        fill,
        radius_dp: t.levels.overlay.radius,
        drop_dp: shadow.dy,
        shadow_color: shadow.color,
    }
}

pub(super) fn dialog_shadows(
    scene: &Scene,
    shown: &Shown,
    config: Config,
    dark: bool,
) -> DialogShadows {
    let look = dialog_look(dark);
    let instances = testing::instances(scene);
    let fill = framebind_render::color::to_linear_premul(look.fill);
    let radius = look.radius_dp * config.scale;
    let dy = look.drop_dp * config.scale;
    let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01);
    let mut found = DialogShadows::default();
    let cards = instances
        .quads
        .iter()
        .filter(|q| q.fill == fill && q.radii == [radius; 4]);
    for card in cards {
        // A card's shadow is its own box, moved down by the offset.
        let moved = [
            card.bounds[0],
            card.bounds[1] + dy,
            card.bounds[2],
            card.bounds[3],
        ];
        match instances.shadows.iter().find(|s| near(s.bounds, moved)) {
            Some(shadow) => {
                let alone = Alone {
                    shadow: *shadow,
                    card: *card,
                    fill: look.fill,
                    shadow_color: look.shadow_color,
                };
                found.priced.push(alone.price(shown));
            }
            None => found.without_shadow += 1,
        }
    }
    found
}

/// A card and its shadow on a surface that is just large enough.
struct Alone {
    shadow: ShadowInstance,
    card: QuadInstance,
    fill: Rgba,
    shadow_color: Rgba,
}

impl Alone {
    /// The room around the card for the blur.
    fn margin(&self) -> f32 {
        shadow_spread(self.shadow.blur) + 4.0
    }

    /// `b`, `[x, y, w, h]` in the real frame, on this surface.
    fn on_surface(&self, b: [f32; 4]) -> Rect {
        Rect {
            x: b[0] - self.card.bounds[0] + self.margin(),
            y: b[1] - self.card.bounds[1] + self.margin(),
            w: b[2],
            h: b[3],
        }
    }

    fn surface(&self) -> Rect {
        let drop = self.shadow.bounds[1] - self.card.bounds[1];
        Rect {
            x: 0.0,
            y: 0.0,
            w: self.card.bounds[2] + 2.0 * self.margin(),
            h: self.card.bounds[3] + drop + 2.0 * self.margin(),
        }
    }

    fn size(&self) -> Size {
        let surface = self.surface();
        Size {
            w: surface.w.ceil() as u32,
            h: surface.h.ceil() as u32,
        }
    }

    fn scene(&self, with_card: bool) -> Scene {
        assert_eq!(self.fill.3, 255, "the card's fill is opaque");
        let mut scene = Scene::default();
        scene.push_clip(self.surface());
        scene.push_shadow(Shadow {
            bounds: self.on_surface(self.shadow.bounds),
            radius: self.shadow.radius,
            blur: self.shadow.blur,
            color: self.shadow_color,
        });
        if with_card {
            scene.push_quad(Quad {
                bounds: self.on_surface(self.card.bounds),
                radii: self.card.radii,
                fill: self.fill,
                border_width: self.card.border_width,
                border: Rgba(0, 0, 0, (self.card.border[3] * 255.0).round() as u8),
            });
        }
        scene
    }

    fn price(&self, shown: &Shown) -> DialogShadow {
        let size = self.size();
        let cost = self.scene(true).cost_for(size, &OPAQUE);
        let reference = |with_card| {
            let scene = self.scene(with_card);
            render_ordered(
                &scene,
                shown.clear,
                size,
                &shown.atlases,
                OpaqueOrdering::Depth,
            )
        };
        // Alone, the shadow is hidden by nothing.
        let fragments = reference(false).pass_b_passed;
        let hidden = reference(true).hidden_under_interiors;
        DialogShadow {
            share: cost.hidden.area_px / (cost.shadow.area_px + cost.hidden.area_px),
            reference_share: hidden as f64 / fragments as f64,
        }
    }
}
