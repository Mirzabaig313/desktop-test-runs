//! The app API a host or widget crate uses, exercised from outside the crate, and the recorded
//! public surface (`surface`): a later change to it is a conscious one.

use framebind_core::testing;
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use framebind_core::{
    Align, App, Axis, AxisScroll, BuildCx, Dimension, Edges, LayoutFrame, LayoutStyle,
    MAX_TRANSFORM_SCALE, MIN_TRANSFORM_SCALE, PanEvent, PanPhase, PointerEvent, PointerPhase, Rgba,
    Scope, ScrollInput, ScrollInputPhase, ShadowStyle, Signal, TextPainter, TextStyle, Transform,
    Visual, create_scope, effect, signal,
};
use framebind_text::Font;

mod surface;

/// Every path the crate root and its public modules export. A removed or renamed item fails to
/// compile here; `surface` records the signatures.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_core::Adjust;
    use framebind_core::BackendPreference;
    use framebind_core::EXTRA_ACTION_CLASS;
    use framebind_core::FieldKeyRules;
    use framebind_core::GlassCost;
    use framebind_core::KeyCode;
    use framebind_core::MAX_PAINTER_IMAGES;
    use framebind_core::PointerButton;
    use framebind_core::RangeValue;
    use framebind_core::image::{
        AssetPath, AssetReader, DecodeAsk, DecodedImage, FilePath, FileReader, IMAGE_SIZE_STEP_PX,
        ImageDecoder, ImageError, ImageHeader, ImageStats, LARGE_DECODE_PIXELS,
        MAX_ASSET_PATH_BYTES, MAX_DECODED_IMAGE_BYTES, MAX_ENCODED_IMAGE_BYTES,
        MAX_FILE_PATH_BYTES, MAX_IMAGE_CACHE_BYTES, MAX_IMAGE_DECODE_THREADS, MAX_IMAGE_ENTRIES,
        MAX_IMAGE_KEY_BYTES, MAX_IMAGE_SIDE_PX, MAX_IMAGE_UPLOAD_BYTES, MAX_IMAGES,
        MAX_KEPT_ENCODED_BYTES, MAX_PENDING_IMAGES, MAX_SOURCE_PIXELS, MAX_SOURCE_SIDE_PX,
        Zeroizing,
    };
    use framebind_core::plugin::PermissionState;
    use framebind_core::plugin::codec::{DecodeError, Reader, Writer};
    use framebind_core::plugin::testing::TestNative;
    use framebind_core::plugin::{
        BlockingChannel, CallHandle, CancelToken, Channel, HALF_FAILED_CODE, HalfAnswer, HalfCall,
        HalfEmitter, HalfEvents, HalfReply, ListenHandle, MAX_HALF_THREADS, MAX_HELD_CALLS,
        MAX_PENDING_CALLS, MAX_PENDING_EVENTS, NativeSide, Outgoing, Payload, PlatformHalf,
        PluginBridge, PluginError, Zeroizing as PluginZeroizing,
    };
    use framebind_core::plugin::{
        LockScreen, OutsideTextError, check_outside_text, shows_something,
    };
    use framebind_core::reactive::{
        FlushReport, Memo, Runtime, Scope, Signal, app_local, create_root_scope, create_scope,
        effect, inherited, memo, on_cleanup, signal, untrack,
    };
    use framebind_core::testing::{AppCounts, InstanceData, instances};
    use framebind_core::{
        AccessibilityChange, Align, Animated, App, Axis, AxisScroll, BackEdge, BackEvent, BuildCx,
        Capitalize, CaretMotion, ClassCost, DEFAULT_MAX_LEN_BYTES, DOUBLE_TAP_NS, Dimension,
        Direction, Easing, Edges, EditBuffer, EditColors, EditFilter, EditGeometry, Editable,
        ElementId, EnabledValue, EnterAction, Env, FillRule, FlexWrap, FlingAxis, FlingConfig,
        FlingCurve, FlingId, FlingSample, FlingState, FocusHandle, FocusTo, FrameCost, FrameOutput,
        FrameReport, GlassLevel, GlassMaterial, HostFling, IconData, IconProblem, ImeEdit,
        ImeSelection, ImeText, InputConfig, InputKind, Justify, Key, KeyEvent, LONG_PRESS_MS,
        LayoutFrame, LayoutStyle, LiveRegion, LockedMemory, MAX_DP, MAX_HOST_FLINGS,
        MAX_INBOX_VALUES, MAX_PAINTER_TEXT_CHARS, MAX_PAINTER_TEXTS, MAX_PATH_POINTS,
        MAX_PATH_VERBS, MAX_POLYLINE_POINTS, MAX_TRANSFORM_SCALE, MIN_TRANSFORM_SCALE, MenuAction,
        Modifiers, Offsets, PaintRect, Painter, PanEvent, PanPhase, Path, PlatformRequest,
        PointerEvent, PointerKind, PointerPhase, Position, RendererConfig, RendererStage, Rgba,
        Role, SPAWN_QUEUE_CAPACITY, SPAWN_THREADS, Scene, ScrollInput, ScrollInputPhase,
        ScrollStep, Semantics, ShadowStyle, SpringConfig, StageChoice, TextInputConfig,
        TextPainter, TextStyle, Ticker, Timer, Transform, Tween, UI_CHANNEL_CAPACITY, UiSendError,
        UiSender, Urgency, View, Visual, Warning, WindowSize, after, announce, clipboard_copy,
        clipboard_cut, clipboard_paste, frame_time, host_fling, locked_memory, move_focus,
        move_focus_or_else, provide, reveal_focus_again, show_keyboard, spawn, spring, ticker,
        tween, ui_channel, warn, wipe_sensitive,
    };
    use framebind_core::{
        ActionError, Haptic, MAX_SHARE_TEXT_BYTES, MAX_URL_BYTES, URL_SCHEMES, haptic,
        open_app_settings, open_url, share_text,
    };
    use framebind_core::{
        AppFolders, AppVersion, DeviceInfo, HostValueError, HostValues, MAX_DEVICE_TEXT_BYTES,
        MAX_FOLDER_PATH_BYTES, app_folders, app_version, device_info,
    };
    use framebind_core::{AutofillField, AutofillHint, AutofillId};
    use framebind_core::{
        GLASS_LARGE_DP, GLASS_SMALL_DP, GlassModel, GlassOutline, GlassRim, GlassShadow,
        GlassStyle, MAX_GLASS_SECRETS,
    };
    use framebind_core::{Image, ImageFit, ImageState};
    use framebind_core::{Lifecycle, Locale, MAX_LOCALE_TAG_BYTES, SystemAccent};
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-core");
}

/// The folders of the workspace's packages, by the manifests in `crates`, `plugins` and `vendor`.
fn package_folders() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let inside = |folder: &Path| -> Vec<PathBuf> {
        let entries = fs::read_dir(folder).expect("read a workspace folder");
        entries.map(|e| e.expect("a folder entry").path()).collect()
    };
    let plugins = inside(&root.join("plugins"));
    let halves = plugins
        .iter()
        .filter(|p| p.is_dir())
        .flat_map(|p| inside(p));
    let mut folders = inside(&root.join("crates"));
    folders.extend(halves.chain(inside(&root.join("vendor"))));
    folders.retain(|folder| folder.join("Cargo.toml").is_file());
    folders
}

/// A crate with a library and no `publish` key goes to crates.io, so its API is recorded, by a
/// test its package leaves out.
#[test]
fn every_published_library_has_a_record() {
    let mut published = 0;
    for folder in package_folders() {
        let manifest = fs::read_to_string(folder.join("Cargo.toml")).expect("read a manifest");
        let kept_back = manifest.lines().any(|line| line.starts_with("publish"));
        if kept_back || !folder.join("src/lib.rs").is_file() {
            continue;
        }
        published += 1;
        let name = manifest
            .lines()
            .find_map(|line| line.strip_prefix("name = \""))
            .and_then(|rest| rest.strip_suffix('"'))
            .expect("a package has a name");
        let test = fs::read_to_string(folder.join("tests/public_api.rs")).unwrap_or_default();
        assert!(
            test.contains("surface::check(") && test.contains(&format!("\"{name}\"")),
            "{name} is published and has no tests/public_api.rs that records its API: copy \
             crates/framebind-layout/tests/public_api.rs and add the crate to AGENTS.md's command"
        );
        let exclude = manifest
            .lines()
            .find(|line| line.starts_with("exclude"))
            .unwrap_or_default();
        assert!(
            exclude.contains("\"tests/public_api.rs\"") || exclude.contains("\"tests/\""),
            "{name}'s package holds tests/public_api.rs, which reads files outside it: add it to \
             `exclude` in Cargo.toml"
        );
    }
    assert!(
        published >= 25,
        "only {published} published libraries found"
    );
}

const FONT: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

fn body() -> (TextStyle, Rgba) {
    (
        TextStyle::new(16.0).with_line_height(1.25),
        Rgba(0, 0, 0, 255),
    )
}

#[test]
fn update_pushes_values_from_the_host() {
    let footer = Rc::new(Cell::new(None::<Signal<String>>));
    let f = footer.clone();
    let mut app = App::new(painter(), move || {
        let text = signal(String::from("1"));
        f.set(Some(text));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let t = cx.text(move || text.get(), body);
            cx.set_children(root, &[t]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let before = testing::instances(&app.frame(0).expect("frame").scene)
        .glyphs
        .len();
    assert!(app.frame(0).is_none());

    let footer = footer.get().expect("set while building");
    let returned = app.update(|| {
        footer.set(String::from("frames=60 ui=0.3ms"));
        7
    });
    assert_eq!(returned, 7);
    let after = app.frame(0).expect("the update changed the text");
    assert!(testing::instances(&after.scene).glyphs.len() > before);
    // An update that changes nothing asks for no frame.
    app.update(|| footer.set(String::from("frames=60 ui=0.3ms")));
    assert!(app.frame(0).is_none());
}

#[test]
fn layout_of_gives_frame_relative_to_parent() {
    let built = Rc::new(Cell::new(None));
    let b = built.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let outer = cx.element();
            cx.bind_layout(outer, || LayoutStyle {
                margin: Edges {
                    start: 10.0,
                    top: 20.0,
                    ..Edges::ZERO
                },
                padding: Edges::all(5.0),
                align_self: Some(Align::Start),
                ..LayoutStyle::default()
            });
            let inner = cx.element();
            cx.bind_layout(inner, || LayoutStyle {
                width: Dimension::Dp(30.0),
                height: Dimension::Dp(40.0),
                ..LayoutStyle::default()
            });
            cx.set_children(outer, &[inner]);
            cx.set_children(root, &[outer]);
            let child_scope = create_scope(None);
            let gone = child_scope.run(|| cx.element());
            b.set(Some((outer, inner, gone, child_scope)));
            root
        }
    });
    app.set_viewport(400, 800, 2.0);
    app.frame(0).expect("frame");
    let (outer, inner, gone, child_scope): (_, _, _, Scope) = built.get().expect("built");
    let frame = |x, y, w, h| Some(LayoutFrame { x, y, w, h });
    // dp, not physical px, even at scale 2.
    assert_eq!(app.layout_of(outer), frame(10.0, 20.0, 40.0, 50.0));
    assert_eq!(app.layout_of(inner), frame(5.0, 5.0, 30.0, 40.0));
    app.update(|| child_scope.dispose());
    assert_eq!(app.layout_of(gone), None);
}

#[test]
fn frame_reports_capped_flushes_once() {
    let counter = Rc::new(Cell::new(None::<Signal<u32>>));
    let c = counter.clone();
    let mut app = App::new(painter(), move || {
        let n = signal(0_u32);
        c.set(Some(n));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            // Re-triggers itself on every run: each flush gives up after its round cap.
            effect(move || {
                let v = n.get();
                n.set(v.wrapping_add(1));
            });
            cx.bind_visual(root, move || {
                Visual::default().background(Rgba(0, 0, (n.get() % 255) as u8, 255))
            });
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    assert!(
        app.frame(0).expect("frame").effects_capped,
        "capped while building"
    );
    app.set_viewport(120, 100, 1.0);
    assert!(
        !app.frame(0).expect("frame").effects_capped,
        "reset once reported"
    );
    let n = counter.get().expect("set while building");
    app.update(|| n.set(0));
    assert!(
        app.frame(0).expect("frame").effects_capped,
        "capped in update"
    );
}

#[test]
fn dynamic_children_and_frame_signals_from_outside() {
    // A list sized to its own measured height: keyed rows below a header whose frame drives
    // how many rows there are (the shape a virtualised list takes).
    let keys = Rc::new(Cell::new(None::<Signal<Vec<String>>>));
    let k = keys.clone();
    let mut app = App::new(painter(), move || {
        let names = signal(vec![String::from("a"), String::from("b")]);
        k.set(Some(names));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let header = cx.element();
            cx.bind_layout(header, || LayoutStyle {
                height: Dimension::Dp(30.0),
                ..LayoutStyle::default()
            });
            let header_frame = cx.frame_signal(header);
            let list = cx.element();
            cx.bind_keyed_children(
                list,
                move || names.get(),
                |cx, name| {
                    let name = name.clone();
                    cx.text(move || name.clone(), body)
                },
            );
            let footer = cx.element();
            cx.bind_children(footer, move |cx| {
                // One spacer per 10 dp of header height.
                let n = (header_frame.get().h / 10.0) as usize;
                (0..n).map(|_| cx.element()).collect()
            });
            cx.set_children(root, &[header, list, footer]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let frame = app.frame(0).expect("frame");
    assert!(!frame.effects_capped);
    assert!(!testing::instances(&frame.scene).glyphs.is_empty());
    let names = keys.get().expect("set while building");
    app.update(|| names.set(vec![String::from("b")]));
    app.repaint_all();
    assert!(app.frame(0).is_some());
}

#[test]
fn a_scroll_container_pans_from_outside() {
    // A widget crate's scroll view: a scrollable root with a vertical pan, moved by a drag.
    let offset = Rc::new(Cell::new(None::<Signal<f32>>));
    let o = offset.clone();
    let mut app = App::new(painter(), move || {
        let dy = signal(0.0_f32);
        o.set(Some(dy));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Dp(400.0),
                height: Dimension::Dp(800.0),
                ..LayoutStyle::default()
            });
            cx.set_scrollable(root, true);
            cx.on_pan(root, Axis::Vertical, move |e: PanEvent| {
                if e.phase != PanPhase::Cancel {
                    dy.set(e.dy);
                }
            });
            cx.on_long_press(root, || {});
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some());
    let ms = 1_000_000;
    let ev = |phase, y: f32, t: i64| PointerEvent::touch(phase, 0, 200.0, y, t * ms);
    app.pointer(ev(PointerPhase::Down, 400.0, 0));
    app.pointer(ev(PointerPhase::Move, 380.0, 10));
    app.pointer(ev(PointerPhase::Up, 360.0, 20));
    let dy = offset.get().expect("set while building");
    assert_eq!(app.update(|| dy.get_untracked()), -40.0);
}

#[test]
fn a_scroll_container_scrolls_from_outside() {
    // A widget crate's scroll view: a vertical handler, moved by a wheel notch and a trackpad.
    let seen = Rc::new(Cell::new(0.0_f32));
    let s = seen.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Dp(400.0),
                height: Dimension::Dp(800.0),
                ..LayoutStyle::default()
            });
            let s = s.clone();
            cx.on_scroll_input(root, Axis::Vertical, move |scroll| match scroll {
                AxisScroll::Step { delta_dp } | AxisScroll::Update { delta_dp } => {
                    s.set(s.get() + delta_dp);
                    true
                }
                AxisScroll::Begin { .. } => true,
                _ => false,
            });
            root
        }
    });
    app.set_viewport(800, 1_600, 2.0);
    assert!(app.frame(0).is_some());
    let at = |dy_px, phase| ScrollInput::new(200.0, 200.0, 0.0, dy_px, 0, phase);
    app.scroll_input(at(20.0, ScrollInputPhase::Step));
    app.scroll_input(at(0.0, ScrollInputPhase::Begin));
    app.scroll_input(at(6.0, ScrollInputPhase::Update));
    assert_eq!(seen.get(), 13.0, "px become dp");
    assert!(
        !app.scroll_input(at(f32::NAN, ScrollInputPhase::Step)),
        "refused"
    );
    assert_eq!(seen.get(), 13.0);
}

#[test]
fn visual_and_transform_build_from_outside() {
    let shadow = ShadowStyle::new(2.0, 4.0, Rgba(0, 0, 0, 64));
    assert_eq!((shadow.dy, shadow.blur), (2.0, 4.0));
    let v = Visual::default()
        .background(Rgba(1, 2, 3, 255))
        .radii([8.0; 4])
        .border((1.0, Rgba(4, 5, 6, 255)))
        .shadow(shadow)
        .opacity(0.5)
        .clip(true);
    assert_eq!(v.background, Some(Rgba(1, 2, 3, 255)));
    assert_eq!(v.radii, [8.0; 4]);
    assert_eq!(v.border, Some((1.0, Rgba(4, 5, 6, 255))));
    assert_eq!(v.shadow, Some(shadow));
    assert_eq!((v.opacity, v.clip), (0.5, true));
    // `None` clears an optional property.
    assert_eq!(v.background(None).background, None);
    let plain = Visual::default();
    assert_eq!(
        (plain.background, plain.opacity, plain.clip),
        (None, 1.0, false)
    );

    let t = Transform::translate(3.0, -4.0);
    assert_eq!((t.dx, t.dy), (3.0, -4.0));
    assert_eq!(Transform::default(), Transform::translate(0.0, 0.0));

    // The scale: about the centre, or about a pivot in fractions of the box.
    let s = Transform::scale_about(0.9, (0.0, 1.0)).then_translate(1.0, 2.0);
    assert_eq!((s.scale, s.pivot, s.dx, s.dy), (0.9, (0.0, 1.0), 1.0, 2.0));
    assert_eq!(Transform::scale(0.5).pivot, (0.5, 0.5));
    assert_eq!(
        (MIN_TRANSFORM_SCALE, MAX_TRANSFORM_SCALE),
        (0.0, 8.0),
        "the limits an app reads"
    );
}

/// A widget crate reads `Env::fling`, which an app may write directly, through
/// `FlingConfig::checked`: limits it can clamp with, whatever was written.
#[test]
fn a_fling_config_is_checked_from_outside() {
    use framebind_core::{FlingConfig, FlingCurve};
    let bad = FlingConfig::new(FlingCurve::Host, f32::NAN, 10.0);
    let checked = bad.checked();
    assert_eq!(
        checked,
        FlingConfig::new(FlingCurve::Host, 20.0, 8_000.0),
        "the default limits, the curve kept"
    );
    let good = FlingConfig::new(FlingCurve::Spline, 50.0, 6_000.0);
    assert_eq!(good.checked(), good);
    // Usable with `f32::clamp`, which panics on NaN or reversed bounds.
    assert_eq!(
        9_000.0_f32.clamp(checked.min_speed, checked.max_speed),
        8_000.0
    );
}
