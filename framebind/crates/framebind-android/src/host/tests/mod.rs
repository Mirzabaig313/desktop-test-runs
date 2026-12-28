//! What the host's tests share. Each subject has a file of its own.

use super::*;
use crate::test_support::{
    Drawn, FakeBackend, Probe, WAIT, font, lines, queued_events, recording_log,
};
use accesskit::{Action, ActionHandler, ActionRequest, Node, NodeId, Role, TreeId, TreeUpdate};
use framebind_core::plugin::{Channel, Writer};
use framebind_core::{
    BuildCx, Capitalize, EditBuffer, ElementId, EnterAction, ImeSelection, InputConfig, InputKind,
    PlatformRequest, PointerEvent, PointerPhase, Signal, View, signal,
};
use framebind_host::host::init::init_guarded;
use framebind_host::host::*;
use framebind_render::backend::TextureUpload;
use framebind_render::color::to_linear_premul;
use framebind_text::TextPainter;
use framebind_widgets::{button, column, default_theme, secret_field, text_field};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

mod accent;
mod accessibility;
mod app_local;
mod autofill;
mod back;
mod caret_blink;
mod fling;
mod fonts;
mod frames;
mod host_actions;
mod host_values;
mod keys;
mod lifecycle;
mod pan_moves;
mod plugins;
mod purge;
mod secret_field;
mod swipe_background;
mod text_input;
mod touch;
mod ui_channel;
mod vsync;

const SIZE: Size = Size { w: 1080, h: 2400 };
const DENSITY: f32 = 2.75;
const FRAME_NS: i64 = 16_666_667;

fn gallery() -> AppConfig {
    AppConfig::new(framebind_gallery::gallery)
}

fn host() -> (Host, Arc<Mutex<Vec<String>>>) {
    host_with(gallery())
}

fn host_with(config: AppConfig) -> (Host, Arc<Mutex<Vec<String>>>) {
    let (log_lines, log) = recording_log();
    let mut host = Host::new(FontCollection::single(font()), Arc::new(log), config);
    // On by default only in a debug build.
    host.set_frame_stats_logged(true);
    (host, log_lines)
}

/// Set up as `HostActivity` does: configured, then given a surface.
fn attached() -> (Host, Probe, Arc<Mutex<Vec<String>>>) {
    attached_with(gallery())
}

/// [`attached`] with `config`'s app instead of the gallery.
fn attached_with(config: AppConfig) -> (Host, Probe, Arc<Mutex<Vec<String>>>) {
    let (mut host, log_lines) = host_with(config);
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (fake, probe) = FakeBackend::new();
    host.attach(Box::new(fake), SIZE);
    (host, probe, log_lines)
}

/// [`attached_with`] a renderer that gives each scene back, as Vulkan's does.
fn recycling_with(config: AppConfig) -> (Host, Probe, Arc<Mutex<Vec<String>>>) {
    let (mut host, log_lines) = host_with(config);
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    host.attach(Box::new(fake), SIZE);
    (host, probe, log_lines)
}

/// Frames after which the statistics window is full and scenes come back from the renderer.
const WARM_UP_FRAMES: i64 = framebind_host::statistics::WINDOW as i64 + 3;

/// Frame `n` and what was drawn. It waits for the draw, as a newer packet replaces one that is
/// still pending.
fn draw(host: &mut Host, probe: &Probe, n: i64) -> (bool, Drawn) {
    let wanted = host.frame(n * FRAME_NS);
    (wanted, probe.drawn.recv_timeout(WAIT).expect("frame drawn"))
}

/// The bounds of the quads filled with `c`, in paint order.
fn filled(d: &Drawn, c: framebind_core::Rgba) -> Vec<[f32; 4]> {
    let fill = to_linear_premul(c);
    d.quads
        .iter()
        .filter(|(_, f)| *f == fill)
        .map(|(b, _)| *b)
        .collect()
}

/// A card and a Tonal button share a fill in the light theme. A card is at least twice as high as
/// the shortest quad.
fn is_card(height: f32, quads: &[[f32; 4]]) -> bool {
    let shortest = quads.iter().map(|b| b[3]).fold(f32::MAX, f32::min);
    height >= 2.0 * shortest
}

/// Opens the gallery's Lab page, the one that shows the statistics line. Its row is below the fold,
/// so this scrolls first. Returns the last frame's number and what it drew.
fn open_lab_page(host: &mut Host, probe: &Probe, from: i64) -> (i64, Drawn) {
    draw(host, probe, from);
    let tree = host.core.app.accessibility_tree();
    let scrolled = host
        .core
        .app
        .accessibility_action(request(Action::ScrollDown, scroller(&tree)));
    assert!(scrolled, "the home screen scrolls to the Lab row");
    let mut n = from + 1;
    while draw(host, probe, n).0 {
        n += 1;
        assert!(n < from + 120, "the scroll settles within 2 s");
    }
    let tree = host.core.app.accessibility_tree();
    let lab = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::ListItem && node.label() == Some("Lab"))
        .and_then(|(_, node)| node.bounds())
        .expect("the Lab row is in the tree");
    let (x, y) = (
        ((lab.x0 + lab.x1) / 2.0) as f32 * DENSITY,
        ((lab.y0 + lab.y1) / 2.0) as f32 * DENSITY,
    );
    touch(host, ACTION_DOWN, 0, x, y);
    touch(host, ACTION_UP, 0, x, y);
    let from = n;
    loop {
        n += 1;
        assert!(n < from + 120, "the Lab page settles within 2 s");
        let (wanted, d) = draw(host, probe, n);
        if !wanted {
            return (n, d);
        }
    }
}

fn touch(host: &mut Host, action: i32, id: i32, x: f32, y: f32) -> bool {
    host.touch(PointerSample::new(action, id, TOOL_TYPE_FINGER, x, y, 1))
}

/// Runs until stopped, so every frame wants the next.
fn animate(host: &mut Host) -> framebind_core::Ticker {
    host.core.app.update(|| {
        let t = framebind_core::ticker(|_| true);
        t.start();
        t
    })
}

/// `[x, y, w, h]`.
fn first_card(d: &Drawn, dark: bool) -> [f32; 4] {
    let on_surface = filled(d, default_theme(dark).colors.surface);
    on_surface
        .iter()
        .copied()
        .find(|b| is_card(b[3], &on_surface))
        .expect("a card is drawn")
}

/// As Kotlin hands it over: UTF-16.
fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

type Made = Rc<Cell<Option<(Signal<EditBuffer>, ElementId, Signal<Option<ElementId>>)>>>;

/// The gallery with one focused field below it, and the field's buffer.
fn focused_field(secret: bool) -> (Host, Probe, Signal<EditBuffer>) {
    let (mut host, probe, _) = attached();
    let made: Made = Rc::default();
    let m = Rc::clone(&made);
    let painter = TextPainter::with_collection(FontCollection::single(font()));
    host.core.app = App::new(painter, || {
        let view = framebind_gallery::gallery();
        move |cx: &mut BuildCx| {
            let focus = cx.env().focus;
            let field = move |cx: &mut BuildCx| {
                let buffer = signal(if secret {
                    EditBuffer::new_secret()
                } else {
                    EditBuffer::new("")
                });
                let field = if secret {
                    secret_field(buffer)
                } else {
                    text_field(buffer)
                };
                let id = field.build(cx);
                m.set(Some((buffer, id, focus)));
                id
            };
            column((view, field)).build(cx)
        }
    });
    host.core.apply_viewport();
    host.core.apply_insets();
    let (buffer, id, focus) = made.get().expect("the field was built");
    host.core.app.update(|| focus.set(Some(id)));
    (host, probe, buffer)
}

fn text_of(host: &mut Host, buffer: Signal<EditBuffer>) -> String {
    host.core
        .app
        .update(|| buffer.with(|b| b.text().to_owned()))
}

/// Every queued request, oldest first.
fn drain(host: &mut Host) -> Vec<ime::Request> {
    std::iter::from_fn(|| host.take_request()).collect()
}

fn request_of(kind: i32, args: [i64; 4], text: Option<String>) -> ime::Request {
    ime::Request { kind, args, text }
}

const KEYCODE_E: i32 = 33;
const KEYCODE_EQUALS: i32 = 70;

/// A German layout's dead ´ key.
fn press_acute(host: &mut Host) -> KeyOutcome {
    host.key(
        KEYCODE_EQUALS,
        0,
        ime::COMBINING_ACCENT | 0xB4,
        false,
        false,
    )
}

/// The focused field's composing range and selection.
fn composing(host: &Host) -> (Option<(usize, usize)>, (usize, usize)) {
    let (s, _) = host.core.app.ime_selection().expect("a focused field");
    (s.composing, (s.start, s.end))
}

const DONE: KeyOutcome = KeyOutcome {
    handled: true,
    wanted: true,
};

fn node_labelled(update: &TreeUpdate, label: &str) -> NodeId {
    update
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(label))
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("a node labelled {label:?}"))
}

fn scroller(update: &TreeUpdate) -> NodeId {
    update
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::ScrollView && n.scroll_y_max().is_some())
        .map(|(id, _)| *id)
        .expect("the home screen scrolls")
}

fn request(action: Action, node: NodeId) -> ActionRequest {
    ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: node,
        data: None,
    }
}

/// TalkBack's action on `node`, as the adapter passes it on. Returns Java's answer.
fn act(host: &mut Host, action: Action, node: NodeId) -> bool {
    host.a11y_act(0, false, |_, handler, _| {
        handler.do_action(request(action, node));
        Some(queued_events())
    })
}

/// Starts the adapter as TalkBack's first hover does.
fn start_a11y(host: &mut Host) {
    assert!(host.a11y_hover(crate::accessibility::ACTION_HOVER_ENTER, 540.0, 1200.0));
    assert_eq!(host.a11y_events().len(), 1);
}

/// Draws until the app is idle, then the frame at the deadline of a held accessibility change.
fn settle(host: &mut Host, from: i64) {
    for n in from..from + 600 {
        if !host.frame(n * FRAME_NS) {
            if let Some(at) = host.a11y.deadline_ns(&host.core.app) {
                assert!(!host.frame(at.max(n * FRAME_NS)), "idle");
                assert_eq!(host.a11y.deadline_ns(&host.core.app), None, "sent");
            }
            return;
        }
    }
    panic!("the app never settled");
}
