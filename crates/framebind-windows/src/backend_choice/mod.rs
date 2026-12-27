//! Which backend the window draws with: the order the host tries them in, and the lines it logs
//! on the way.
//!
//! The order is hardware Direct3D 11, then Vulkan, then WARP (Direct3D 11 on the CPU); no
//! measurement of the two backends has set it. An app's [`BackendPreference::Vulkan`]
//! puts Vulkan first. In a build with the lab, the lab override's `backend` key names the one backend a run draws with,
//! so a measuring run never reports another backend's numbers.
//!
//! Each backend given up logs `render_fallback=<backend> reason=<kind>` when another follows it,
//! and the one that starts logs `render_backend=<backend>`. The last refusal is no fallback: it
//! is handed back for the caller's `render_error=<kind>` line. A kind is a fixed word, never the
//! error's text or code.
//!
//! [`StartOrder`] keeps its place, so a backend whose first frame fails is given up with
//! [`StartOrder::fall_back`], which drops it before it makes the next one: a window takes one swap
//! chain at a time, and Direct3D's flip model refuses a second. A backend is made by
//! [`make_backend`]: on Windows the Direct3D 11 backend on the GPU's adapter or on WARP, each its own
//! entry of the order, and Vulkan. Off Windows, where nothing makes a window, both Direct3D kinds
//! answer [`Refusal::NotBuilt`].

use framebind_host::driver::BackendChoice;
use framebind_host::render_thread::error_kind;
use framebind_render::backend::{RenderBackend, RenderError};
use framebind_render::geometry::Size;
use framebind_render::renderer_config::{BackendPreference, RendererConfig};

use crate::surface::Win32Surface;

#[cfg(test)]
mod tests;

/// The platform's order, and the one an app that prefers Direct3D gets.
const DIRECT3D_FIRST: &[BackendChoice] = &[
    BackendChoice::Direct3D11,
    BackendChoice::Vulkan,
    BackendChoice::Warp,
];

/// The order of an app that prefers Vulkan: the GPU before the CPU still.
const VULKAN_FIRST: &[BackendChoice] = &[
    BackendChoice::Vulkan,
    BackendChoice::Direct3D11,
    BackendChoice::Warp,
];

/// Why a backend did not start.
#[derive(Debug)]
pub(crate) enum Refusal {
    /// The backend is not in this build: Direct3D 11 and WARP off Windows.
    #[cfg_attr(
        all(target_os = "windows", not(test)),
        expect(
            dead_code,
            reason = "a Windows build makes both Direct3D kinds; only its tests' fakes refuse so"
        )
    )]
    NotBuilt,
    /// Every backend of the order was tried already.
    NoneLeft,
    /// The backend's own error.
    Render(RenderError),
}

impl Refusal {
    /// The fixed word a line names the refusal by.
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Refusal::NotBuilt => "NotBuilt",
            Refusal::NoneLeft => "NoneLeft",
            // The one mapping both desktop hosts use for `render_error=` too.
            Refusal::Render(error) => error_kind(error),
        }
    }
}

/// A backend that started, and which one it is.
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

/// The backends to try for one window, and how far the host got.
#[derive(Clone, Debug)]
pub(crate) struct StartOrder {
    backends: &'static [BackendChoice],
    /// The index of the next backend to try.
    next: usize,
}

impl StartOrder {
    /// The order for an app's `preference`, or the `lab` key's one backend when it names one.
    /// `lab` is the `backend` of the host's one `lab_property::merge` of the lab value
    /// (`Merged::backend`), which is `None` when the app does not allow the lab override and in a
    /// build without the lab.
    pub(crate) fn new(preference: BackendPreference, lab: Option<BackendChoice>) -> StartOrder {
        let backends = match (lab, preference) {
            (Some(BackendChoice::Direct3D11), _) => &[BackendChoice::Direct3D11][..],
            (Some(BackendChoice::Vulkan), _) => &[BackendChoice::Vulkan][..],
            (Some(BackendChoice::Warp), _) => &[BackendChoice::Warp][..],
            (None, BackendPreference::Vulkan) => VULKAN_FIRST,
            // `Default`, `Direct3D` and any preference not named above start with Direct3D.
            (None, _) => DIRECT3D_FIRST,
        };
        StartOrder { backends, next: 0 }
    }

    /// Makes the backends left in order with `make` until one starts, logging each one given up
    /// on `log`. The last refusal comes back unlogged; [`Refusal::NoneLeft`] when nothing was
    /// left to try.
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

    /// Gives up `started`, which failed later with `refusal` (its first frame, say): drops it,
    /// then starts the backends after it as [`StartOrder::start`] does. With none after it,
    /// `refusal` comes back unlogged.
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
        // Before the next is made: the window takes one swap chain at a time.
        drop(backend);
        self.given_up(choice, refusal, log)?;
        self.start(make, log)
    }

    /// Logs the fallback from `choice` when another backend follows it and hands `refusal` back
    /// as `Ok`; with none left, hands it back as the error.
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

/// The fixed name a line gives a backend.
const fn name(choice: BackendChoice) -> &'static str {
    match choice {
        BackendChoice::Direct3D11 => "Direct3D11",
        BackendChoice::Vulkan => "Vulkan",
        BackendChoice::Warp => "Warp",
    }
}

/// The backend `choice` for the window of `surface`, at `size`, with what the app asked of the
/// renderer: `Direct3D11` is the Direct3D 11 backend on the GPU's adapter (`D3dDevice::Hardware`),
/// `Warp` the same backend on WARP (`D3dDevice::Warp`); neither falls back to the other. Off
/// Windows both are [`Refusal::NotBuilt`] and never touch the surface.
pub(crate) fn make_backend(
    choice: BackendChoice,
    surface: &Win32Surface,
    size: Size,
    config: &RendererConfig,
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
            surface
                .d3d_backend(device, size, config)
                .map(|backend| Box::new(backend) as Box<dyn RenderBackend>)
        }
        #[cfg(not(target_os = "windows"))]
        BackendChoice::Direct3D11 | BackendChoice::Warp => return Err(Refusal::NotBuilt),
    };
    made.map_err(Refusal::Render)
}
