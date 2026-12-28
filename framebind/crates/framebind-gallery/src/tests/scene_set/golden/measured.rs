//! Draws every frame of the scene set and reduces it to the numbers in the golden file.

use framebind_core::Scene;
use framebind_render::cost::FrameCost;
use framebind_render::geometry::Size;
use framebind_render::testing::reference::{Image, fnv1a_64};

use super::super::weights::{MODELLED_STAGES, POCO_WEIGHTS, modelled_ns};
use super::super::{Shown, THEMES, each_scene_job, has_glass, theme_name};
use super::lines::{Kind, Line};
use crate::scene_set::{Config, Frame, SceneId};

pub(super) struct Measured {
    pub(super) scene: SceneId,
    pub(super) frame: &'static str,
    pub(super) config: Config,
    pub(super) dark: bool,
    pub(super) size: [u32; 2],
    pub(super) hash: u64,
    /// With the glass pass run, for a frame with a glass surface.
    pub(super) glass_hash: Option<u64>,
    pub(super) hidden_writes: u64,
    pub(super) cost: FrameCost,
    /// In the order of [`MODELLED_STAGES`].
    pub(super) staged: [FrameCost; MODELLED_STAGES.len()],
}

impl Measured {
    fn theme(&self) -> &'static str {
        theme_name(self.dark)
    }

    /// The frame's place in the file: by scene, frame, configuration and theme.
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

    /// The same in both themes.
    pub(super) fn cost_key(&self) -> [&str; 3] {
        [self.scene.name(), self.frame, self.config.name]
    }

    pub(super) fn image_key(&self) -> [&str; 4] {
        let [scene, frame, config] = self.cost_key();
        [scene, frame, config, self.theme()]
    }

    /// [`UNWEIGHTED`] for a frame with glass while there is no glass weight.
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

    pub(super) fn modelled_key<'a>(&'a self, stage: &'a str) -> [&'a str; 4] {
        let [scene, frame, config] = self.cost_key();
        [scene, frame, config, stage]
    }

    /// One line for each of [`MODELLED_STAGES`], in ns to one decimal.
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

/// No weight of the glass pass was measured, so each surface counts as its fallback quad.
const UNWEIGHTED: &str = "unweighted";

/// In px². The areas are f32 rectangles summed in f64, and the file keeps one decimal.
pub(super) const AREA_TOLERANCE_PX: f64 = 1.0;

/// Every number of a cost as `name=value`. A class or a glass number appears only when the frame
/// has it, so a new class changes only the lines of the frames that draw it.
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

/// Areas are compared within [`AREA_TOLERANCE_PX`].
pub(super) fn is_area(name: &str) -> bool {
    name.ends_with("area_px") || name.ends_with("surface_px")
}

/// Draws every frame of `id` and hands `each` the app, whose atlases hold the uploads, and the
/// scene.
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

/// Every frame of the set in the order of the file. A job that panics gives its message as the
/// error.
pub(super) fn measure_all() -> Result<Vec<Measured>, String> {
    let mut all: Vec<Measured> = each_scene_job(measure_scene)?
        .into_iter()
        .flatten()
        .collect();
    all.sort_by_key(Measured::order);
    Ok(all)
}

/// The images of the frames `names` of `first`'s scene, drawn again since only hashes are kept. A
/// frame with glass is drawn with the glass pass.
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
