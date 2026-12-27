//! The UTF-8 copy the host makes of an autofill service's text leaves no freed block holding it:
//! when the field takes it, when it is refused at any step, and when the field's own filter panics.
//! The same for a paste whose filter panics.
//! It runs on the build machine only, as `tests/half_secrets.rs` does.

#![cfg(not(target_os = "android"))]

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;

use framebind_core::{AutofillHint, BuildCx, EditBuffer, PointerEvent, PointerPhase, View, signal};
use framebind_host::AppConfig;
use framebind_host::host::HostCore;
use framebind_host::testing::FakeBackend;
use framebind_render::geometry::Size;
use framebind_test::free_spy::{FreeSpy, watch};
use framebind_text::{Font, FontCollection};
use framebind_widgets::secret_field;

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

const FONT: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");
const MARKER: &str = "hunter-marker-word";
const SIZE: Size = Size { w: 800, h: 1600 };

/// A host with one password field on the screen, and the field's id. The field's `accept` panics on
/// its first character while `panics` says so.
fn host(panics: Rc<Cell<bool>>) -> (HostCore, i32) {
    let config = AppConfig::new(move || {
        let buffer = signal(EditBuffer::new_secret());
        move |cx: &mut BuildCx| {
            secret_field(buffer)
                .autofill(AutofillHint::Password)
                .accept(move |_| {
                    assert!(!panics.get(), "the filter's own panic");
                    true
                })
                .build(cx)
        }
    });
    let font = Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses");
    let fonts = FontCollection::single(font);
    let mut core = HostCore::new(fonts, Arc::new(|_: &str| {}), config);
    let (fake, _probe) = FakeBackend::new();
    core.attach(Box::new(fake), SIZE);
    core.app_mut().frame(0);
    let mut fields = Vec::new();
    core.app_mut().autofill_fields(&mut fields);
    assert_eq!(fields.len(), 1);
    (core, fields[0].id.get())
}

/// What the shell hands over; the shell's own array is not UTF-8, so the watch does not see it.
fn units() -> Vec<u16> {
    MARKER.encode_utf16().collect()
}

#[test]
fn a_taken_text_is_wiped() {
    let (mut core, id) = host(Rc::default());
    let units = units();
    let (filled, freed) = watch(MARKER, || core.autofill(id, &units));
    assert_eq!((filled, freed), (true, 0));
}

#[test]
fn a_refused_text_is_wiped() {
    let (mut core, id) = host(Rc::default());
    let units = units();
    // An id no field has, then the field in the background.
    let (filled, freed) = watch(MARKER, || core.autofill(id + 1_000, &units));
    assert_eq!((filled, freed), (false, 0));
    core.app_mut().set_foreground(false);
    let (filled, freed) = watch(MARKER, || core.autofill(id, &units));
    assert_eq!((filled, freed), (false, 0));
    // A text whose end is broken is refused before any copy is made.
    let mut broken = units;
    broken.push(0xD800);
    core.app_mut().set_foreground(true);
    let (filled, freed) = watch(MARKER, || core.autofill(id, &broken));
    assert_eq!((filled, freed), (false, 0));
    assert!(!core.autofill(0, &broken) && !core.autofill(-1, &broken));
}

#[test]
fn a_panic_wipes_the_text() {
    let panics = Rc::new(Cell::new(false));
    let (mut core, id) = host(Rc::clone(&panics));
    let units = units();
    panics.set(true);
    let (ran, freed) = watch(MARKER, || {
        catch_unwind(AssertUnwindSafe(|| core.autofill(id, &units)))
    });
    assert!(ran.is_err());
    assert_eq!(freed, 0);
}

#[test]
fn a_panic_wipes_a_pasted_text() {
    let panics = Rc::new(Cell::new(false));
    let (mut core, _) = host(Rc::clone(&panics));
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        core.app_mut()
            .pointer(PointerEvent::touch(phase, 0, 100.0, 24.0, 1_000_000));
    }
    let units = units();
    let (pasted, freed) = watch(MARKER, || core.paste(&units));
    assert_eq!((pasted, freed), (true, 0), "the field has the focus");
    panics.set(true);
    let (ran, freed) = watch(MARKER, || {
        catch_unwind(AssertUnwindSafe(|| core.paste(&units)))
    });
    assert!(ran.is_err());
    assert_eq!(freed, 0);
}
