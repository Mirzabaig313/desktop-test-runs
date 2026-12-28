//! The Wayland side of the window's scale, which `wayland::scale` decides.
//!
//! A scale event comes outside a configure, so it repeats the last configure at the new scale. The
//! driver gets size and scale in one call and lays out once. The render thread sends the viewport's
//! destination with the next present.

use framebind_host::driver::{Configure, Guarded, guard_dispatch};
use framebind_render::geometry::Size;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_surface::{self, WlSurface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{
    self, WpFractionalScaleV1,
};

use crate::background::in_its_place;
use crate::wayland::client::{ProcessState, State, WindowState};
use crate::wayland::outputs::Outputs;
use crate::wayland::window::WindowId;

const OUTPUT_INTERFACE: &str = "wl_output";

/// Version 2 adds `scale`, 3 `release`.
const OUTPUT_VERSION: u32 = 4;

const OUTPUT_RELEASE_VERSION: u32 = 3;

/// The registry name of an output, as its proxy's user data.
pub(super) struct OutputName(u32);

/// The outputs and their proxies.
pub(super) struct OutputsClient {
    pub(super) outputs: Outputs,
    proxies: Vec<(u32, WlOutput)>,
}

impl OutputsClient {
    /// Binds the outputs that exist at the start.
    pub(super) fn new(globals: &GlobalList, qh: &QueueHandle<State>) -> OutputsClient {
        let mut client = OutputsClient {
            outputs: Outputs::default(),
            proxies: Vec::new(),
        };
        let registry = globals.registry();
        for global in globals.contents().clone_list() {
            if global.interface == OUTPUT_INTERFACE {
                client.bind(registry, global.name, global.version, qh);
            }
        }
        client
    }

    /// Binds the output `name` unless there are too many.
    fn bind(&mut self, registry: &WlRegistry, name: u32, version: u32, qh: &QueueHandle<State>) {
        // Version 1 has no scale. Such an output stays at 1.
        if self.outputs.added(name) {
            let output = registry.bind(name, version.min(OUTPUT_VERSION), qh, OutputName(name));
            self.proxies.push((name, output));
        }
    }

    /// False if the output was not kept.
    fn remove(&mut self, name: u32) -> bool {
        if !self.outputs.removed(name) {
            return false;
        }
        for (_, output) in self.proxies.extract_if(.., |(kept, _)| *kept == name) {
            if output.version() >= OUTPUT_RELEASE_VERSION {
                output.release();
            }
        }
        true
    }
}

impl WindowState {
    /// Ends a configure sequence with the toplevel's last size at the current scale.
    pub(super) fn configured(&mut self, process: &ProcessState) {
        let step = self.scale.configure(self.pending, &process.outputs.outputs);
        self.scale_step(step.configure, step.destination, step.new_scale, process);
    }

    /// Applies the last size again if the scale changed.
    fn rescale(&mut self, process: &ProcessState) {
        if let Some(step) = self.scale.rescale(&process.outputs.outputs) {
            self.scale_step(step.configure, step.destination, step.new_scale, process);
        }
    }

    /// Passes the buffer's size to the driver and `destination` to the frame source. Leaves the
    /// background state alone, which only [`WindowState::placed`] changes.
    fn scale_step(
        &mut self,
        asked: Configure,
        destination: Option<(i32, i32)>,
        new_scale: Option<u32>,
        process: &ProcessState,
    ) {
        let buffer = u32::try_from(asked.width)
            .ok()
            .zip(u32::try_from(asked.height).ok());
        if let (Some(logical), Some((w, h))) = (destination, buffer) {
            self.frames.set_destination(logical, Size { w, h });
        }
        if let Some(scale_120ths) = new_scale {
            (self.driver.errors())(&format!("scale_120ths={scale_120ths}"));
        }
        self.configure(in_its_place(asked, &self.driver), process);
    }
}

impl State {
    /// Follows outputs that come and go. The window leaves a removed one.
    pub(super) fn output_global(
        &mut self,
        registry: &WlRegistry,
        event: &wl_registry::Event,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == OUTPUT_INTERFACE => {
                self.process.outputs.bind(registry, *name, *version, qh);
            }
            wl_registry::Event::GlobalRemove { name } => {
                if !self.process.outputs.remove(*name) {
                    return;
                }
                let window = self.window.get_mut();
                if window.scale.left(*name) {
                    window.rescale(&self.process);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, OutputName> for State {
    fn event(
        state: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        name: &OutputName,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| {
            if let wl_output::Event::Scale { factor } = event
                && state.process.outputs.outputs.scale_sent(name.0, factor)
            {
                state.window.get_mut().rescale(&state.process);
            }
        });
    }
}

impl Dispatch<WlSurface, WindowId> for State {
    fn event(
        state: &mut Self,
        _: &WlSurface,
        event: wl_surface::Event,
        id: &WindowId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| {
            let Some(window) = state.window.find(*id) else {
                return;
            };
            let outputs = &state.process.outputs.outputs;
            let name = |output: &WlOutput| output.data::<OutputName>().map(|name| name.0);
            let changed = match event {
                wl_surface::Event::Enter { output } => {
                    name(&output).is_some_and(|name| window.scale.entered(name, outputs))
                }
                wl_surface::Event::Leave { output } => {
                    name(&output).is_some_and(|name| window.scale.left(name))
                }
                wl_surface::Event::PreferredBufferScale { factor } => {
                    window.scale.preferred_buffer_scale(factor)
                }
                _ => false,
            };
            if changed {
                window.rescale(&state.process);
            }
        });
    }
}

impl Dispatch<WpFractionalScaleV1, WindowId> for State {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        id: &WindowId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| {
            let Some(window) = state.window.find(*id) else {
                return;
            };
            if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event
                && window.scale.fractional_scale(scale)
            {
                window.rescale(&state.process);
            }
        });
    }
}
