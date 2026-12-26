//! Every frame of the scene set, drawn through `App` and the reference renderer, reduced to
//! the numbers the golden file keeps.

use framebind_core::Scene;
use framebind_render::cost::FrameCost;
use framebind_render::geometry::Size;
use framebind_render::testing::reference::{Image, fnv1a_64};

use super::super::weights::{MODELLED_STAGES, POCO_WEIGHTS, modelled_ns};
use super::super::{Shown, THEMES, each_scene_job, has_glass, theme_name};
use super::lines::{Kind, Line};
use crate::scene_set::{Config, Frame, SceneId};

/// What one frame of one scene at one configuration in one theme came to.
pub(super) struct Measured {
    pub(super) scene: SceneId,
    pub(super) frame: &'static str,
    pub(super) config: Config,
    pub(super) dark: bool,
    pub(super) size: [u32; 2],
    pub(super) hash: u64,
    /// The hash of the image with the glass pass run, for a frame with a glass surface.
    pub(super) glass_hash: Option<u64>,
    pub(super) hidden_writes: u64,
    pub(super) cost: FrameCost,
    /// The cost under each of [`MODELLED_STAGES`], in their order.
    pub(super) staged: [FrameCost; MODELLED_STAGES.len()],
}

impl Measured {
    fn theme(&self) -> &'static str {
        theme_name(self.dark)
    }

    /// Where the file lists the frame: by scene, then frame, then configuration, then theme.
    fn order(&self) -> [usize; 4] {
        let scene = SceneId::ALL.iter().position(|s| *s == self.scene);
        let frame = self
            .scene
            .frames()
            .iter()
            .position(|f| f.name == self.frame);
        let config = Config::ALL.iter().position(|c| *c == self.config);
        let theme = THEMES.iter().position(|(dark, _)| *dark == self.dark);
        [scene, frame, config, theme].map(|i| i.expect("a listed scene, frame, config and theme"))
    }

    /// The key of the frame's `cost` line: the same in both themes.
    pub(super) fn cost_key(&self) -> [&str; 3] {
        [self.scene.name(), self.frame, self.config.name]
    }

    /// The key of the frame's `image` line.
    pub(super) fn image_key(&self) -> [&str; 4] {
        let [scene, frame, config] = self.cost_key();
        [scene, frame, config, self.theme()]
    }

    /// What the frame's `modelled` lines say of its glass: [`UNWEIGHTED`] for a frame with glass while the
    /// Poco has no glass weight.
    pub(super) fn glass_mark(&self) -> Option<&'static str> {
        (self.glass_hash.is_some() && POCO_WEIGHTS.glass.is_none()).then_some(UNWEIGHTED)
    }

    pub(super) fn image_line(&self, triple: &str) -> Line {
        let mut fields = vec![
            (
                "size".to_owned(),
                format!("{}x{}", self.size[0], self.size[1]),
            ),
            ("hash".to_owned(), format!("{:016x}", self.hash)),
            ("hidden_writes".to_owned(), self.hidden_writes.to_string()),
        ];
        if let Some(hash) = self.glass_hash {
            fields.push(("glass_hash".to_owned(), format!("{hash:016x}")));
        }
        Line::new(Kind::Image, triple, &self.image_key(), fields)
    }

    pub(super) fn cost_line(&self, triple: &str) -> Line {
        Line::new(
            Kind::Cost,
            triple,
            &self.cost_key(),
            cost_fields(&self.cost),
        )
    }

    /// The key of the frame's `modelled` line for the stage called `stage`.
    pub(super) fn modelled_key<'a>(&'a self, stage: &'a str) -> [&'a str; 4] {
        let [scene, frame, config] = self.cost_key();
        [scene, frame, config, stage]
    }

    /// The frame's `modelled` lines, one for each of [`MODELLED_STAGES`]: its cost in ns with
    /// the Poco's weights, to one decimal.
    pub(super) fn modelled_lines(&self, triple: &str) -> Vec<Line> {
        let stages = MODELLED_STAGES.iter().zip(&self.staged);
        let line = |((stage, _), cost): (&(&str, _), &FrameCost)| {
            let ns = format!("{:.1}", modelled_ns(cost));
            let mut fields = vec![("ns".to_owned(), ns)];
            if let Some(mark) = self.glass_mark() {
                fields.push(("glass".to_owned(), mark.to_owned()));
            }
            Line::new(Kind::Modelled, triple, &self.modelled_key(stage), fields)
        };
        stages.map(line).collect()
    }
}

/// What the field `glass` of a `modelled` line says: no weight of the glass pass was measured, so
/// the line's time holds each surface as its fallback quad.
const UNWEIGHTED: &str = "unweighted";

/// The tolerance of an area in the golden file, in px²: the areas are f32 rectangles summed
/// in f64, and the file keeps one decimal.
pub(super) const AREA_TOLERANCE_PX: f64 = 1.0;

/// Every number of a cost as `name=value`: counts as integers, areas with one decimal. A name
/// that ends in `area_px` or `surface_px` is an area. A class prints only when the frame has
/// instances of it, so a new class changes only the lines of the frames that draw it; so do the
/// glass pass's numbers, for the surfaces that run it. The classes hold each glass surface as its
/// fallback quad.
pub(super) fn cost_fields(cost: &FrameCost) -> Vec<(String, String)> {
    let classes = [
        ("opaque_flat", cost.opaque_flat),
        ("blended_plain", cost.blended_plain),
        ("rounded", cost.rounded),
        ("shadow", cost.shadow),
        ("glyph", cost.glyph),
        ("color_glyph", cost.color_glyph),
        ("line", cost.line),
        ("picture", cost.picture),
        ("outside_clip", cost.outside_clip),
    ];
    let mut fields = vec![
        ("instances".to_owned(), cost.instances.to_string()),
        ("batches".to_owned(), cost.batches.to_string()),
        ("draws".to_owned(), cost.draws.to_string()),
        ("clip_runs".to_owned(), cost.clip_runs.to_string()),
        ("instance_bytes".to_owned(), cost.instance_bytes.to_string()),
        ("surface_px".to_owned(), format!("{:.1}", cost.surface_px)),
    ];
    for (name, class) in classes.into_iter().filter(|(_, c)| c.instances > 0) {
        fields.push((format!("{name}.instances"), class.instances.to_string()));
        fields.push((format!("{name}.area_px"), format!("{:.1}", class.area_px)));
    }
    let glass = cost.glass;
    if glass.surfaces > 0 {
        fields.push(("glass.surfaces".to_owned(), glass.surfaces.to_string()));
        let instances = glass.backdrop_instances.to_string();
        fields.push(("glass.backdrop_instances".to_owned(), instances));
        for (name, area_px) in [
            ("backdrop", glass.backdrop_area_px),
            ("blur", glass.blur_area_px),
            ("composite", glass.composite_area_px),
        ] {
            fields.push((format!("glass.{name}_area_px"), format!("{area_px:.1}")));
        }
    }
    fields
}

/// Whether the field `name` of a cost is an area, compared within [`AREA_TOLERANCE_PX`].
pub(super) fn is_area(name: &str) -> bool {
    name.ends_with("area_px") || name.ends_with("surface_px")
}

/// Draws every frame of `id` at `config` in the light or dark theme and hands each to `each`
/// with the app that drew it, whose atlases hold the frame's uploads, and the scene it drew.
pub(in super::super) fn render_scene(
    id: SceneId,
    config: Config,
    dark: bool,
    mut each: impl FnMut(&Frame, &mut Shown, &Scene),
) {
    let mut shown = Shown::new(id, config, dark);
    for frame in id.frames() {
        let scene = shown.draw(frame);
        each(frame, &mut shown, &scene);
    }
}

/// Every frame of `id` at `config` in one theme, measured.
fn measure_scene(id: SceneId, config: Config, dark: bool) -> Vec<Measured> {
    let size = Size {
        w: config.width_px,
        h: config.height_px,
    };
    let mut frames = Vec::new();
    render_scene(id, config, dark, |frame, shown, scene| {
        let rendered = shown.render(scene);
        let glass = has_glass(scene).then(|| shown.render_glass(scene));
        frames.push(Measured {
            scene: id,
            frame: frame.name,
            config,
            dark,
            size: [rendered.image.width, rendered.image.height],
            hash: fnv1a_64(&rendered.image.pixels),
            glass_hash: glass.map(|image| fnv1a_64(&image.pixels)),
            hidden_writes: rendered.hidden_writes,
            cost: scene.cost(size),
            staged: MODELLED_STAGES.map(|(_, config)| scene.cost_for(size, &config)),
        });
    });
    frames
}

/// Every frame of every scene at both configurations in both themes, in the order the file
/// lists them (`each_scene_job` draws them, one thread per scene job). A job that panics gives
/// its panic message as the error, so the tests that share the result fail with it once.
pub(super) fn measure_all() -> Result<Vec<Measured>, String> {
    let mut all: Vec<Measured> = each_scene_job(measure_scene)?
        .into_iter()
        .flatten()
        .collect();
    all.sort_by_key(Measured::order);
    Ok(all)
}

/// The images of the frames of `first`'s scene, configuration and theme called `names`, drawn
/// again in one run of the scene (the set keeps hashes, not images), in the order of `names`. A
/// frame with glass is drawn with the glass pass, which shows more than its fallbacks do.
pub(super) fn images_of(first: &Measured, names: &[&str]) -> Vec<Image> {
    let mut images: Vec<Option<Image>> = names.iter().map(|_| None).collect();
    render_scene(
        first.scene,
        first.config,
        first.dark,
        |frame, shown, scene| {
            if let Some(i) = names.iter().position(|n| *n == frame.name) {
                images[i] = Some(shown.render_glass(scene));
            }
        },
    );
    let found = images
        .into_iter()
        .map(|i| i.expect("the frame is in its scene"));
    found.collect()
}
