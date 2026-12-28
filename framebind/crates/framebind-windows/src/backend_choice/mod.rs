//! The order in which the host tries the render backends.
//!
//! Direct3D 11 on the GPU comes first, then Vulkan, then WARP (Direct3D 11 on the CPU). An app can
//! put Vulkan first with [`BackendPreference::Vulkan`]. In a lab build the lab value can name a
//! single backend, which then has no fallback.
//!
//! Log lines name a refusal by a fixed word, never by the error's text.

use framebind_host::driver::BackendChoice;
use framebind_host::render_thread::error_kind;
use framebind_render::backend::{RenderBackend, RenderError};
use framebind_render::geometry::Size;
use framebind_render::renderer_config::{BackendPreference, RendererConfig};

use crate::surface::Win32Surface;

#[cfg(test)]
mod tests;

const DIRECT3D_FIRST: &[BackendChoice] = &[
    BackendChoice::Direct3D11,
    BackendChoice::Vulkan,
    BackendChoice::Warp,
];

/// The GPU still comes before the CPU.
const VULKAN_FIRST: &[BackendChoice] = &[
    BackendChoice::Vulkan,
    BackendChoice::Direct3D11,
    BackendChoice::Warp,
];

#[derive(Debug)]
pub(crate) enum Refusal {
    /// Direct3D 11 and WARP off Windows.
    #[cfg_attr(
        all(target_os = "windows", not(test)),
        expect(
            dead_code,
            reason = "a Windows build makes both Direct3D kinds; only its tests' fakes refuse so"
        )
    )]
    NotBuilt,
    NoneLeft,
    Render(RenderError),
}

impl Refusal {
    /// The word a log line uses.
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Refusal::NotBuilt => "NotBuilt",
            Refusal::NoneLeft => "NoneLeft",
            Refusal::Render(error) => error_kind(error),
        }
    }
}

pub(crate) struct Started<B> {
    pub(crate) backend: B,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "read by `fall_back` only, which waits for a first frame that can fail"
        )
    )]
    pub(crate) choice: BackendChoice,
}

/// The backends to try for one window.
#[derive(Clone, Debug)]
pub(crate) struct StartOrder {
    backends: &'static [BackendChoice],
    /// Index of the next one.
    next: usize,
}

impl StartOrder {
    /// `lab` is the backend the lab value names. It is `None` in a build without the lab and for an
    /// app that does not allow the override.
    pub(crate) fn new(preference: BackendPreference, lab: Option<BackendChoice>) -> StartOrder {
        let backends = match (lab, preference) {
            (Some(BackendChoice::Direct3D11), _) => &[BackendChoice::Direct3D11][..],
            (Some(BackendChoice::Vulkan), _) => &[BackendChoice::Vulkan][..],
            (Some(BackendChoice::Warp), _) => &[BackendChoice::Warp][..],
            (None, BackendPreference::Vulkan) => VULKAN_FIRST,
            // `BackendPreference` can grow. A new value starts with Direct3D.
            (None, _) => DIRECT3D_FIRST,
        };
        StartOrder { backends, next: 0 }
    }

    /// Tries the remaining backends in order until one starts. Logs `render_backend=` for that one
    /// and `render_fallback=` for each that another one follows. The last refusal is returned and
    /// not logged.
    pub(crate) fn start<B>(
        &mut self,
        mut make: impl FnMut(BackendChoice) -> Result<B, Refusal>,
        log: &dyn Fn(&str),
    ) -> Result<Started<B>, Refusal> {
        let mut refused = Refusal::NoneLeft;
        while let Some(&choice) = self.backends.get(self.next) {
            self.next += 1;
            match make(choice) {
                Ok(backend) => {
                    log(&format!("render_backend={}", name(choice)));
                    return Ok(Started { backend, choice });
                }
                Err(refusal) => refused = self.given_up(choice, refusal, log)?,
            }
        }
        Err(refused)
    }

    /// Gives up `started`, which failed after its start, and starts the next one as
    /// [`StartOrder::start`] does.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the window gives up no backend after its start: no first frame's failure reaches the order"
        )
    )]
    pub(crate) fn fall_back<B>(
        &mut self,
        started: Started<B>,
        refusal: Refusal,
        make: impl FnMut(BackendChoice) -> Result<B, Refusal>,
        log: &dyn Fn(&str),
    ) -> Result<Started<B>, Refusal> {
        let Started { backend, choice } = started;
        // First, because a window takes one swap chain at a time.
        drop(backend);
        self.given_up(choice, refusal, log)?;
        self.start(make, log)
    }

    /// Logs the fallback and returns the refusal as `Ok` when another backend follows, else returns
    /// it as the error.
    fn given_up(
        &self,
        choice: BackendChoice,
        refusal: Refusal,
        log: &dyn Fn(&str),
    ) -> Result<Refusal, Refusal> {
        if self.next >= self.backends.len() {
            return Err(refusal);
        }
        log(&format!(
            "render_fallback={} reason={}",
            name(choice),
            refusal.kind()
        ));
        Ok(refusal)
    }
}

const fn name(choice: BackendChoice) -> &'static str {
    match choice {
        BackendChoice::Direct3D11 => "Direct3D11",
        BackendChoice::Vulkan => "Vulkan",
        BackendChoice::Warp => "Warp",
    }
}

/// The line a window logs when its Direct3D device draws on the CPU: WARP, or a `Hardware` device on
/// the Basic Render Driver of a machine with no GPU driver. The `render_backend=` line alone cannot
/// tell the second from a GPU, so a report of a slow frame says where it was drawn.
#[cfg_attr(
    not(target_os = "windows"),
    expect(
        dead_code,
        reason = "only the Direct3D kinds log it, and they are not built off Windows"
    )
)]
pub(crate) const RENDER_CPU_LINE: &str = "render_cpu=1";

/// Makes one backend for the window, without a fallback, and logs [`RENDER_CPU_LINE`] on `log` for
/// a Direct3D device that draws on the CPU. Off Windows both Direct3D choices are
/// [`Refusal::NotBuilt`].
pub(crate) fn make_backend(
    choice: BackendChoice,
    surface: &Win32Surface,
    size: Size,
    config: &RendererConfig,
    #[cfg_attr(
        not(target_os = "windows"),
        expect(
            unused_variables,
            reason = "only the Direct3D kinds log, and they are not built off Windows"
        )
    )]
    log: &dyn Fn(&str),
) -> Result<Box<dyn RenderBackend>, Refusal> {
    let made: Result<Box<dyn RenderBackend>, RenderError> = match choice {
        BackendChoice::Vulkan => surface
            .vulkan_backend(size, config)
            .map(|backend| Box::new(backend) as Box<dyn RenderBackend>),
        #[cfg(target_os = "windows")]
        BackendChoice::Direct3D11 | BackendChoice::Warp => {
            let device = match choice {
                BackendChoice::Warp => framebind_render::d3d::D3dDevice::Warp,
                _ => framebind_render::d3d::D3dDevice::Hardware,
            };
            surface.d3d_backend(device, size, config).map(|backend| {
                if backend.is_software() {
                    log(RENDER_CPU_LINE);
                }
                Box::new(backend) as Box<dyn RenderBackend>
            })
        }
        #[cfg(not(target_os = "windows"))]
        BackendChoice::Direct3D11 | BackendChoice::Warp => return Err(Refusal::NotBuilt),
    };
    made.map_err(Refusal::Render)
}
