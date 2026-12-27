//! The window's scale on the Wayland connection (`wayland::scale` decides it): the outputs and
//! their `wl_output.scale`, the outputs the `wl_surface` enters and leaves and its
//! `preferred_buffer_scale`, `wp_fractional_scale_v1`'s preferred scale, and the configure step
//! that hands the driver the buffer's size at the scale and the viewport its destination.
//!
//! A scale event comes outside a configure sequence: it runs the step again from the last
//! logical size, and the driver gets the new size and scale in one call, so the app lays out
//! once. The viewport's destination goes to the frame source, which sends it on the render
//! thread with the next present (`wayland::frames`).

use framebind_host::driver::{Configure, Guarded, guard_dispatch};
use framebind_render::geometry::Size;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_surface::{self, WlSurface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::{
    self, WpFractionalScaleManagerV1,
};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{
    self, WpFractionalScaleV1,
};
use wayland_protocols::wp::viewporter::client::wp_viewport::{self, WpViewport};
use wayland_protocols::wp::viewporter::client::wp_viewporter::{self, WpViewporter};

use crate::background::in_its_place;
use crate::wayland::client::{ProcessState, State, WindowState};
use crate::wayland::outputs::Outputs;
use crate::wayland::window::WindowId;

/// The interface name of an output in the registry.
const OUTPUT_INTERFACE: &str = "wl_output";

/// The highest `wl_output` version bound: 2 adds `scale`, 3 `release`, 4 the names, which are
/// not read.
const OUTPUT_VERSION: u32 = 4;

/// The first `wl_output` version with `release`.
const OUTPUT_RELEASE_VERSION: u32 = 3;

/// An output's global name, its proxy's user data.
pub(super) struct OutputName(u32);

/// The outputs and their proxies, one per output kept.
pub(super) struct OutputsClient {
    pub(super) outputs: Outputs,
    proxies: Vec<(u32, WlOutput)>,
}

impl OutputsClient {
    /// Binds the outputs the registry holds at the start.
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

    /// Binds the output `name` when the host keeps it (`Outputs::added`).
    fn bind(&mut self, registry: &WlRegistry, name: u32, version: u32, qh: &QueueHandle<State>) {
        // Version 1 has no scale: such an output stays at scale 1.
        if self.outputs.added(name) {
            let output = registry.bind(name, version.min(OUTPUT_VERSION), qh, OutputName(name));
            self.proxies.push((name, output));
        }
    }

    /// Forgets the output `name`; false when it was not kept.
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
    /// A configure sequence ended: the toplevel's last size, in logical units, at the scale
    /// that applies.
    pub(super) fn configured(&mut self, process: &ProcessState) {
        let step = self.scale.configure(self.pending, &process.outputs.outputs);
        self.scale_step(step.configure, step.destination, step.new_scale, process);
    }

    /// A scale event: the last size again at the scale that applies, when that changed.
    fn rescale(&mut self, process: &ProcessState) {
        if let Some(step) = self.scale.rescale(&process.outputs.outputs) {
            self.scale_step(step.configure, step.destination, step.new_scale, process);
        }
    }

    /// Hands the frame source the new `destination` with the buffer size of `asked`, logs a new
    /// scale (in 120ths), then hands the driver `asked`. Whether the app is in the background is no
    /// part of it: the driver keeps what it has, and [`WindowState::placed`] changes it.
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
    /// An output that comes or goes after the start: one that goes is left by the window.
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
    /// The output's integer scale; its geometry, mode and names are not read.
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
    /// The outputs the surface enters and leaves, and its preferred integer scale; its
    /// preferred transform is not used.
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
    /// The scale the compositor prefers for the surface, in 120ths.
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

impl Dispatch<WpFractionalScaleManagerV1, ()> for State {
    /// `wp_fractional_scale_manager_v1` has no events.
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleManagerV1,
        _: wp_fractional_scale_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |_| {});
    }
}

impl Dispatch<WpViewporter, ()> for State {
    /// `wp_viewporter` has no events.
    fn event(
        state: &mut Self,
        _: &WpViewporter,
        _: wp_viewporter::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |_| {});
    }
}

impl Dispatch<WpViewport, WindowId> for State {
    /// `wp_viewport` has no events.
    fn event(
        state: &mut Self,
        _: &WpViewport,
        _: wp_viewport::Event,
        _: &WindowId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |_| {});
    }
}
