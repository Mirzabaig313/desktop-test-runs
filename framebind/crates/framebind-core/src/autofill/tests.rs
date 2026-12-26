//! Autofill: which hinted fields are listed, what a fill does and what refuses it. Each case that
//! takes a field out of the list also refuses a fill for it: the rule runs again at the fill.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::atomic::Ordering;

use framebind_layout::LayoutStyle;
use framebind_render::color::Rgba;
use framebind_text::{EditBuffer, Font, TextPainter, TextStyle};

use super::{Numbers, START_LIMIT, random};
use crate::{
    App, AutofillField, AutofillHint, AutofillId, Axis, BuildCx, Capitalize, Dimension, EditColors,
    EditFilter, ElementId, EnterAction, ImeEdit, ImeText, InputConfig, InputKind, Memo,
    PlatformRequest, Scope, Semantics, Signal, TextInputConfig, Visual, create_scope, effect,
    signal,
};

const FONT: &[u8] = include_bytes!("../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");
const INK: Rgba = Rgba(20, 20, 20, 255);
const SCALE: f32 = 2.0;
const WINDOW: (u32, u32) = (800, 1600);
const FIELD: (f32, f32) = (300.0, 40.0);

const HIDDEN: InputKind = InputKind::Secret { revealed: false };
const REVEALED: InputKind = InputKind::Secret { revealed: true };

/// What the tests change about the form while it is up.
#[derive(Clone, Copy)]
struct Knobs {
    /// The password's kind and hint, and whether it is read-only.
    kind: Signal<InputKind>,
    hint: Signal<Option<AutofillHint>>,
    read_only: Signal<bool>,
    /// The box around the two fields.
    hidden: Signal<bool>,
    opacity: Signal<f32>,
    /// The box's top and height in dp (as tall as its content when `None`), and its clip.
    top: Signal<f32>,
    height: Signal<Option<f32>>,
    clip: Signal<bool>,
    /// The password's own size, its semantics and its enabled value.
    size: Signal<(f32, f32)>,
    disabled: Signal<bool>,
    enabled: Signal<bool>,
    /// The dialog over the form, which holds a hinted field of its own, is shown.
    dialog: Signal<bool>,
}

struct Form {
    app: App,
    knobs: Knobs,
    /// The box around the fields, the user name, the password and the dialog's field.
    around: ElementId,
    user: ElementId,
    password: ElementId,
    user_text: Signal<EditBuffer>,
    password_text: Signal<EditBuffer>,
    password_mark: Memo<bool>,
    /// Disposing it removes the password field.
    password_scope: Scope,
    focus: Signal<Option<ElementId>>,
    actions: Rc<Cell<u32>>,
}

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

fn config(kind: InputKind) -> InputConfig {
    InputConfig::new(kind, EnterAction::Done, false, Capitalize::None)
}

fn field(
    cx: &mut BuildCx,
    buffer: Signal<EditBuffer>,
    size: impl Fn() -> (f32, f32) + 'static,
    config: impl Fn() -> InputConfig + 'static,
    actions: &Rc<Cell<u32>>,
) -> ElementId {
    let text = cx.text(String::new, || (TextStyle::new(16.0), INK));
    cx.bind_layout(text, move || LayoutStyle {
        width: Dimension::Dp(size().0),
        height: Dimension::Dp(size().1),
        shrink: 0.0,
        ..LayoutStyle::default()
    });
    let editable = cx.editable(
        text,
        buffer,
        || false,
        || true,
        || EditColors::new(INK, INK, INK),
    );
    let actions = Rc::clone(actions);
    cx.text_input(
        text,
        TextInputConfig::new(editable, buffer, config)
            .with_on_action(move |_| actions.set(actions.get() + 1)),
    );
    text
}

/// A user name and a password, both hinted, over buffers holding `user` and `password`, in a box;
/// a hidden dialog with a hinted field above them. `scrolls` makes the box a scroller.
fn form_with(user: EditBuffer, password: EditBuffer, scrolls: bool) -> Form {
    let parts = Rc::new(Cell::new(None));
    let given = Rc::clone(&parts);
    let actions = Rc::new(Cell::new(0));
    let log = Rc::clone(&actions);
    let mut app = App::new(painter(), move || {
        let knobs = Knobs {
            kind: signal(HIDDEN),
            hint: signal(Some(AutofillHint::Password)),
            read_only: signal(false),
            hidden: signal(false),
            opacity: signal(1.0),
            top: signal(0.0),
            height: signal(None),
            clip: signal(false),
            size: signal(FIELD),
            disabled: signal(false),
            enabled: signal(true),
            dialog: signal(false),
        };
        let (user_text, password_text) = (signal(user), signal(password));
        let dialog_text = signal(EditBuffer::new(""));
        move |cx: &mut BuildCx| {
            let k = knobs;
            let root = cx.element();
            let around = cx.element();
            let user = field(
                cx,
                user_text,
                || FIELD,
                || config(InputKind::Email).with_autofill(AutofillHint::Username),
                &log,
            );
            let password_scope = create_scope(None);
            let (password, password_mark) = password_scope.run(|| {
                let e = field(
                    cx,
                    password_text,
                    move || k.size.get(),
                    move || {
                        let config = config(k.kind.get()).with_read_only(k.read_only.get());
                        match k.hint.get() {
                            Some(hint) => config.with_autofill(hint),
                            None => config,
                        }
                    },
                    &log,
                );
                cx.bind_semantics(e, move || Semantics {
                    disabled: k.disabled.get(),
                    ..Semantics::default()
                });
                cx.bind_enabled(e, k.enabled);
                (e, cx.autofilled(e, password_text))
            });
            cx.set_children(around, &[user, password]);
            cx.bind_layout(around, move || LayoutStyle {
                margin: framebind_layout::Edges {
                    top: k.top.get(),
                    ..framebind_layout::Edges::ZERO
                },
                height: k.height.get().map_or(Dimension::Auto, Dimension::Dp),
                shrink: 0.0,
                ..LayoutStyle::default()
            });
            cx.bind_visual(around, move || {
                Visual::default()
                    .opacity(k.opacity.get())
                    .clip(k.clip.get())
            });
            cx.bind_semantics(around, move || Semantics {
                hidden: k.hidden.get(),
                ..Semantics::default()
            });
            if scrolls {
                cx.on_pan(around, Axis::Vertical, |_| {});
                cx.on_reveal(around, |_, _| {});
            }
            let dialog = cx.element();
            let inner = field(
                cx,
                dialog_text,
                || FIELD,
                || config(InputKind::Text).with_autofill(AutofillHint::City),
                &log,
            );
            cx.set_children(dialog, &[inner]);
            cx.bind_semantics(dialog, move || Semantics {
                modal: true,
                hidden: !k.dialog.get(),
                ..Semantics::default()
            });
            cx.set_children(root, &[around, dialog]);
            let env = cx.env();
            given.set(Some((
                k,
                [around, user, password],
                (user_text, password_text),
                password_mark,
                password_scope,
                env.focus,
            )));
            root
        }
    });
    let (knobs, [around, user, password], texts, password_mark, password_scope, focus) =
        parts.take().expect("built");
    app.set_viewport(WINDOW.0, WINDOW.1, SCALE);
    app.frame(0).expect("first frame");
    app.take_requests();
    Form {
        app,
        knobs,
        around,
        user,
        password,
        user_text: texts.0,
        password_text: texts.1,
        password_mark,
        password_scope,
        focus,
        actions,
    }
}

/// [`form_with`] over an empty plain and an empty secret buffer.
fn form() -> Form {
    form_with(EditBuffer::new(""), EditBuffer::new_secret(), false)
}

impl Form {
    /// The list after what changed was laid out.
    fn fields(&mut self) -> Vec<AutofillField> {
        self.app.frame(0);
        let mut out = Vec::new();
        self.app.autofill_fields(&mut out);
        out
    }

    fn hints(&mut self) -> Vec<AutofillHint> {
        self.fields().iter().map(|f| f.hint).collect()
    }

    fn id(&mut self, hint: AutofillHint) -> AutofillId {
        let found = self.fields().into_iter().find(|f| f.hint == hint);
        found.expect("listed").id
    }

    fn set<T: 'static>(&mut self, knob: Signal<T>, value: T) {
        self.app.update(|| knob.set(value));
    }

    fn text(&mut self, buffer: Signal<EditBuffer>) -> String {
        self.app.update(|| buffer.with(|b| b.text().to_owned()))
    }

    /// Checks that `change` leaves `left` in the list and refuses a fill of the password, whose
    /// text stays, and that after `back` the same id is listed and fills.
    fn takes_the_password_out(
        &mut self,
        left: &[AutofillHint],
        change: impl FnOnce(&mut Form),
        back: impl FnOnce(&mut Form),
    ) {
        let id = self.id(AutofillHint::Password);
        change(self);
        assert_eq!(self.hints(), left, "the fields left");
        assert!(!self.app.autofill(id, "filled"), "a fill is refused");
        let text = self.password_text;
        assert_eq!(self.text(text), "", "the text stays");
        back(self);
        assert_eq!(self.id(AutofillHint::Password), id, "the id lives on");
        assert!(self.app.autofill(id, "filled"), "the control");
        assert_eq!(self.text(text), "filled");
    }
}

// ---- the list ----------------------------------------------------------------------------

#[test]
fn hinted_fields_are_listed_in_reading_order() {
    let mut f = form();
    let (focus, user) = (f.focus, f.user);
    f.set(focus, Some(user));
    let fields = f.fields();
    let [a, b] = fields[..] else {
        panic!("{} fields", fields.len());
    };
    assert_eq!(
        (a.hint, b.hint),
        (AutofillHint::Username, AutofillHint::Password)
    );
    assert_eq!((a.focused, b.focused), (true, false));
    assert_eq!((a.config.kind, b.config.kind), (InputKind::Email, HIDDEN));
    assert_eq!(a.bounds, [0.0, 0.0, 600.0, 80.0], "the field's box in px");
    assert!(a.id.get() > 0 && b.id.get() > 0 && a.id != b.id);
}

/// A box laid out to its text would show the text's length, so a secret's is the window's width.
#[test]
fn a_secret_gives_no_width_of_its_own() {
    let mut f = form();
    let size = f.knobs.size;
    for width in [120.0, 260.0] {
        f.set(size, (width, 40.0));
        let bounds = f.fields()[1].bounds;
        assert_eq!(bounds, [0.0, 80.0, WINDOW.0 as f32, 80.0]);
    }
}

#[test]
fn debug_prints_no_box() {
    let mut f = form();
    let printed = format!("{:?}", f.fields()[0]);
    assert!(printed.contains("Username"), "{printed}");
    assert!(!printed.contains("bounds"), "{printed}");
    assert!(!printed.contains("600"), "{printed}");
}

#[test]
fn a_field_without_a_hint_is_not_listed() {
    let mut f = form();
    let hint = f.knobs.hint;
    f.takes_the_password_out(
        &[AutofillHint::Username],
        |f| f.set(hint, None),
        |f| f.set(hint, Some(AutofillHint::Password)),
    );
}

#[test]
fn a_hidden_field_is_not_listed() {
    let hidden = |f: &Form| f.knobs.hidden;
    form().takes_the_password_out(&[], |f| f.set(hidden(f), true), |f| f.set(hidden(f), false));
}

#[test]
fn a_faded_field_is_not_listed() {
    let opacity = |f: &Form| f.knobs.opacity;
    form().takes_the_password_out(&[], |f| f.set(opacity(f), 0.0), |f| f.set(opacity(f), 0.5));
}

#[test]
fn a_field_of_no_size_is_not_listed() {
    let size = |f: &Form| f.knobs.size;
    form().takes_the_password_out(
        &[AutofillHint::Username],
        |f| f.set(size(f), (300.0, 0.0)),
        |f| f.set(size(f), FIELD),
    );
}

/// The box keeps the user name in sight and cuts the password, below it, off.
#[test]
fn a_folded_field_is_not_listed() {
    let (height, clip) = (|f: &Form| f.knobs.height, |f: &Form| f.knobs.clip);
    form().takes_the_password_out(
        &[AutofillHint::Username],
        |f| {
            f.set(clip(f), true);
            f.set(height(f), Some(40.0));
        },
        |f| f.set(height(f), None),
    );
}

#[test]
fn a_field_outside_the_window_is_not_listed() {
    let top = |f: &Form| f.knobs.top;
    form().takes_the_password_out(&[], |f| f.set(top(f), 900.0), |f| f.set(top(f), 10.0));
}

/// The same box as the folded one, but it scrolls: the password can be brought into view.
#[test]
fn a_scrolled_out_field_is_listed() {
    let mut f = form_with(EditBuffer::new(""), EditBuffer::new_secret(), true);
    let (height, clip) = (f.knobs.height, f.knobs.clip);
    f.set(clip, true);
    f.set(height, Some(40.0));
    let id = f.id(AutofillHint::Password);
    assert_eq!(f.fields()[1].bounds[1], 80.0, "below the scroller's box");
    assert!(f.app.autofill(id, "filled"));
    // The scroller itself has to be reachable.
    f.set(height, Some(0.0));
    assert_eq!(f.hints(), []);
    assert!(!f.app.autofill(id, "again"));
}

#[test]
fn a_field_behind_a_modal_is_not_listed() {
    let dialog = |f: &Form| f.knobs.dialog;
    form().takes_the_password_out(
        &[AutofillHint::City],
        |f| f.set(dialog(f), true),
        |f| f.set(dialog(f), false),
    );
}

/// A cover counts by its semantics, not by what it paints: an opaque one that is not modal leaves
/// the form behind it in reach, as it does for accessibility services. An app that draws its own
/// lock marks it modal.
#[test]
fn only_a_modal_cover_takes_fields_out() {
    let mut f = form();
    let (around, user, password) = (f.around, f.user, f.password);
    let modal = f.app.with_cx(|cx| {
        let modal = signal(false);
        let cover = cx.element();
        cx.set_on_top(cover, true);
        cx.bind_layout(cover, || LayoutStyle {
            width: Dimension::Dp(400.0),
            height: Dimension::Dp(800.0),
            ..LayoutStyle::default()
        });
        cx.bind_visual(cover, || Visual::default().background(INK));
        cx.bind_semantics(cover, move || Semantics {
            modal: modal.get(),
            ..Semantics::default()
        });
        cx.set_children(around, &[user, password, cover]);
        modal
    });
    assert_eq!(f.hints(), [AutofillHint::Username, AutofillHint::Password]);
    let id = f.id(AutofillHint::Password);
    assert!(f.app.autofill(id, "behind it"));
    f.set(modal, true);
    assert_eq!(f.hints(), []);
    assert!(!f.app.autofill(id, "again"));
}

#[test]
fn a_disabled_field_is_not_listed() {
    let disabled = |f: &Form| f.knobs.disabled;
    form().takes_the_password_out(
        &[AutofillHint::Username],
        |f| f.set(disabled(f), true),
        |f| f.set(disabled(f), false),
    );
}

#[test]
fn a_field_not_enabled_is_not_listed() {
    let enabled = |f: &Form| f.knobs.enabled;
    form().takes_the_password_out(
        &[AutofillHint::Username],
        |f| f.set(enabled(f), false),
        |f| f.set(enabled(f), true),
    );
}

#[test]
fn a_read_only_field_is_not_listed() {
    let read_only = |f: &Form| f.knobs.read_only;
    form().takes_the_password_out(
        &[AutofillHint::Username],
        |f| f.set(read_only(f), true),
        |f| f.set(read_only(f), false),
    );
}

/// The fill is refused, not kept: nothing arrives on the return.
#[test]
fn nothing_is_listed_or_filled_in_the_background() {
    form().takes_the_password_out(
        &[],
        |f| f.app.set_foreground(false),
        |f| {
            f.app.set_foreground(true);
            let text = f.password_text;
            assert_eq!(f.text(text), "");
        },
    );
}

#[test]
fn a_detached_field_is_not_listed() {
    let mut f = form();
    let id = f.id(AutofillHint::Password);
    let (around, user) = (f.around, f.user);
    f.app.with_cx(|cx| cx.set_children(around, &[user]));
    assert_eq!(f.hints(), [AutofillHint::Username]);
    assert!(!f.app.autofill(id, "x"));
}

// ---- hints that do not fit ----------------------------------------------------------------

const PLAIN_HINTS: [AutofillHint; 9] = [
    AutofillHint::Username,
    AutofillHint::Email,
    AutofillHint::Name,
    AutofillHint::GivenName,
    AutofillHint::FamilyName,
    AutofillHint::Phone,
    AutofillHint::City,
    AutofillHint::PostalCode,
    AutofillHint::Country,
];

#[test]
fn each_hint_fits_its_kinds_only() {
    use AutofillHint::{NewPassword, OneTimeCode, Password, StreetAddress};
    // A secret field, masked or shown, and a plain field over a secret buffer.
    for (kind, buffer) in [
        (HIDDEN, true),
        (REVEALED, false),
        (InputKind::Text, true),
        (InputKind::Multiline, true),
    ] {
        for hint in [Password, NewPassword, OneTimeCode] {
            assert!(hint.fits(kind, buffer), "{hint:?} on {kind:?}");
        }
        for hint in PLAIN_HINTS.into_iter().chain([StreetAddress]) {
            assert!(!hint.fits(kind, buffer), "{hint:?} on {kind:?}");
        }
    }
    for kind in [
        InputKind::Text,
        InputKind::Email,
        InputKind::Url,
        InputKind::Number,
    ] {
        for hint in PLAIN_HINTS.into_iter().chain([OneTimeCode, StreetAddress]) {
            assert!(hint.fits(kind, false), "{hint:?} on {kind:?}");
        }
        for hint in [Password, NewPassword] {
            assert!(!hint.fits(kind, false), "{hint:?} on {kind:?}");
        }
    }
    for hint in PLAIN_HINTS
        .into_iter()
        .chain([Password, NewPassword, OneTimeCode])
    {
        assert!(!hint.fits(InputKind::Multiline, false), "{hint:?}");
    }
    assert!(StreetAddress.fits(InputKind::Multiline, false));
}

/// A password hint on a plain field reaches neither the list nor the keyboard's config.
#[test]
fn a_plain_field_ignores_a_password_hint() {
    let mut f = form_with(EditBuffer::new(""), EditBuffer::new(""), false);
    let id = f.id(AutofillHint::Password);
    let kind = f.knobs.kind;
    f.set(kind, InputKind::Text);
    assert_eq!(f.hints(), [AutofillHint::Username]);
    assert!(!f.app.autofill(id, "x"));
    let (focus, password) = (f.focus, f.password);
    f.set(focus, Some(password));
    let requests = f.app.take_requests();
    let [PlatformRequest::StartInput { config, .. }] = &requests[..] else {
        panic!("{requests:?}");
    };
    assert_eq!(config.autofill, None);
}

#[test]
fn a_hint_reaches_the_keyboards_config() {
    let mut f = form();
    let (focus, password) = (f.focus, f.password);
    f.set(focus, Some(password));
    let requests = f.app.take_requests();
    let [PlatformRequest::StartInput { config, .. }] = &requests[..] else {
        panic!("{requests:?}");
    };
    assert_eq!(config.autofill, Some(AutofillHint::Password));
}

// ---- the fill -----------------------------------------------------------------------------

#[test]
fn a_fill_replaces_the_whole_text() {
    let mut f = form_with(EditBuffer::new("old name"), EditBuffer::new_secret(), false);
    let id = f.id(AutofillHint::Username);
    assert!(f.app.autofill(id, "ann"));
    let text = f.user_text;
    assert_eq!(f.text(text), "ann");
}

#[test]
fn unknown_ids_are_refused() {
    let mut f = form();
    let password = f.id(AutofillHint::Password);
    for raw in [i32::MAX, i32::MAX - 1] {
        let id = AutofillId::new(raw).expect("positive");
        assert!(!f.app.autofill(id, "x"), "{raw}");
    }
    for raw in [0, -1, i32::MIN] {
        assert_eq!(AutofillId::new(raw), None, "{raw}");
    }
    assert_eq!(AutofillId::new(password.get()), Some(password));
}

#[test]
fn a_removed_fields_id_is_refused() {
    let mut f = form();
    let id = f.id(AutofillHint::Password);
    let scope = f.password_scope;
    f.app.update(|| scope.dispose());
    assert!(!f.app.autofill(id, "x"));
    assert_eq!(f.hints(), [AutofillHint::Username]);
}

/// Two apps of one process (a recreated activity's) share no id, so a late fill for the first
/// finds nothing in the second.
#[test]
fn ids_are_never_given_twice() {
    let mut first = form();
    let old: Vec<_> = first.fields().iter().map(|f| f.id).collect();
    drop(first);
    let mut second = form();
    let new: Vec<_> = second.fields().iter().map(|f| f.id).collect();
    for id in old {
        assert!(!new.contains(&id), "{id:?} came back");
        assert!(!second.app.autofill(id, "x"));
    }
}

/// Two processes that drew other starts give other numbers, and each draws once.
#[test]
fn the_numbers_count_up_from_their_draw() {
    let id = |raw| AutofillId::new(raw);
    let (one, other) = (Numbers::new(), Numbers::new());
    assert_eq!(one.next(|| 41), id(42));
    assert_eq!(one.next(|| panic!("drawn twice")), id(43));
    assert_eq!(other.next(|| 7_000), id(7_001));
    // Whatever is drawn, at least half of the range is left.
    let highest = Numbers::new().next(|| u64::MAX).expect("in range").get();
    assert!(u64::from(highest.unsigned_abs()) <= START_LIMIT);
}

/// The process's own draw is random: two draws in a row differ (they are 64 bits wide).
#[test]
fn the_draw_is_no_constant() {
    assert_ne!(random(), random());
}

#[test]
fn the_end_of_the_range_gives_none() {
    let numbers = Numbers::new();
    assert_eq!(numbers.next(|| 0), AutofillId::new(1));
    let last = u64::from(i32::MAX.unsigned_abs());
    numbers.given.store(last - 1, Ordering::Relaxed);
    assert_eq!(numbers.next(|| 0), AutofillId::new(i32::MAX));
    for _ in 0..3 {
        assert_eq!(numbers.next(|| 0), None, "none comes round again");
    }
}

#[test]
fn an_id_outlives_a_reveal_and_a_mask() {
    let mut f = form();
    let id = f.id(AutofillHint::Password);
    let kind = f.knobs.kind;
    for shown in [REVEALED, HIDDEN] {
        f.set(kind, shown);
        assert_eq!(f.id(AutofillHint::Password), id);
    }
    // The background masks and wipes what was shown.
    f.app.set_foreground(false);
    f.app.wipe_sensitive();
    f.app.set_foreground(true);
    assert_eq!(f.id(AutofillHint::Password), id);
}

/// A second text input on the element is another field.
#[test]
fn a_replaced_input_gets_a_new_id() {
    let mut f = form();
    let id = f.id(AutofillHint::Username);
    let user = f.user;
    let second = f.app.with_cx(|cx| {
        let second = signal(EditBuffer::new(""));
        let colors = || EditColors::new(INK, INK, INK);
        let editable = cx.editable(user, second, || false, || true, colors);
        let hinted = || config(InputKind::Email).with_autofill(AutofillHint::Username);
        cx.text_input(user, TextInputConfig::new(editable, second, hinted));
        second
    });
    assert!(!f.app.autofill(id, "meant for the first"));
    assert_eq!(f.text(second), "");
    assert_ne!(f.id(AutofillHint::Username), id);
}

#[test]
fn an_empty_text_is_refused() {
    let mut f = form_with(EditBuffer::new("ann"), EditBuffer::new_secret(), false);
    let id = f.id(AutofillHint::Username);
    assert!(!f.app.autofill(id, ""));
    let text = f.user_text;
    assert_eq!(f.text(text), "ann");
}

#[test]
fn the_filter_runs_on_a_fill() {
    let mut f = form_with(EditBuffer::new("12"), EditBuffer::new_secret(), false);
    let id = f.id(AutofillHint::Username);
    let digits = || {
        EditFilter::new()
            .with_accept(|c| c.is_ascii_digit())
            .with_max_chars(4)
    };
    let user = f.user;
    f.app.with_cx(|cx| cx.set_edit_filter(user, digits()));
    assert!(f.app.autofill(id, "3a45678"));
    let text = f.user_text;
    // The limit is for the whole text: what the fill replaces makes room.
    assert_eq!(f.text(text), "3456");
    assert!(!f.app.autofill(id, "letters"), "nothing of it was taken");
    assert_eq!(f.text(text), "3456", "a fill never clears a field");
}

#[test]
fn a_filters_panic_leaves_the_text() {
    let mut f = form_with(EditBuffer::new("ann"), EditBuffer::new_secret(), false);
    let id = f.id(AutofillHint::Username);
    let user = f.user;
    let filter = EditFilter::new().with_accept(|_| panic!("the filter's"));
    f.app.with_cx(|cx| cx.set_edit_filter(user, filter));
    let ran = catch_unwind(AssertUnwindSafe(|| f.app.autofill(id, "x")));
    assert!(ran.is_err(), "the panic goes on to the caller");
    let text = f.user_text;
    assert_eq!(f.text(text), "ann");
    f.app
        .with_cx(|cx| cx.set_edit_filter(user, EditFilter::new()));
    assert!(f.app.autofill(id, "bob"), "the app goes on");
}

/// An app that made the password's buffer plain: every effect the fill wakes finds it secret.
#[test]
fn a_fill_makes_a_secret_fields_buffer_secret() {
    let mut f = form_with(EditBuffer::new(""), EditBuffer::new(""), false);
    let id = f.id(AutofillHint::Password);
    let buffer = f.password_text;
    let seen: Rc<RefCell<Vec<bool>>> = Rc::default();
    let log = Rc::clone(&seen);
    f.app.update(move || {
        effect(move || log.borrow_mut().push(buffer.with(EditBuffer::is_secret)));
    });
    seen.borrow_mut().clear();
    assert!(f.app.autofill(id, "hunter2"));
    assert!(!seen.borrow().is_empty());
    assert!(seen.borrow().iter().all(|&secret| secret));
    assert_eq!(f.text(buffer), "hunter2");
}

#[test]
fn a_fill_leaves_the_focus_and_presses_nothing() {
    let mut f = form();
    let (focus, user) = (f.focus, f.user);
    f.set(focus, Some(user));
    f.app.take_requests();
    let id = f.id(AutofillHint::Password);
    assert!(f.app.autofill(id, "hunter2\n"));
    assert_eq!(f.app.focused_element(), Some(user));
    assert_eq!(f.actions.get(), 0, "no Enter action ran");
    assert_eq!(
        f.app.take_requests(),
        [],
        "the user name's keyboard goes on"
    );
}

/// The masked field answers the keyboard bullets after the fill, as before it.
#[test]
fn a_fill_reveals_nothing() {
    let mut f = form();
    let (focus, password) = (f.focus, f.password);
    f.set(focus, Some(password));
    let id = f.id(AutofillHint::Password);
    assert!(f.app.autofill(id, "abc"));
    assert_eq!(f.app.input_config().expect("focused").kind, HIDDEN);
    assert_eq!(f.app.ime_text(ImeText::Before(9)).as_deref(), Some("•••"));
}

#[test]
fn the_focused_fields_keyboard_restarts() {
    let mut f = form();
    let (focus, user) = (f.focus, f.user);
    f.set(focus, Some(user));
    assert!(f.app.ime_edit(ImeEdit::Compose {
        text: "an".into(),
        cursor: 1,
    }));
    f.app.take_requests();
    let id = f.id(AutofillHint::Username);
    assert!(f.app.autofill(id, "ann"));
    assert!(matches!(
        f.app.take_requests()[..],
        [PlatformRequest::StartInput {
            focus_moved: false,
            len_utf16: 3,
            ..
        }]
    ));
}

// ---- the mark -----------------------------------------------------------------------------

#[test]
fn a_field_is_marked_until_its_next_edit() {
    let mut f = form();
    let (mark, buffer) = (f.password_mark, f.password_text);
    let marked = move |f: &mut Form| f.app.update(|| mark.get_untracked());
    assert!(!marked(&mut f));
    let id = f.id(AutofillHint::Password);
    assert!(f.app.autofill(id, "hunter2"));
    assert!(marked(&mut f));
    // The caret is no edit.
    f.app.update(|| buffer.update(|b| b.select(1, 1)));
    assert!(marked(&mut f));
    f.app.update(|| buffer.update(|b| b.insert("x")));
    assert!(!marked(&mut f));
    f.app.update(|| buffer.update(EditBuffer::backspace));
    assert!(!marked(&mut f), "the same text typed is not a fill");
}

/// An effect of the field's own that tidies the filled text up (line breaks to spaces) is part of
/// the fill.
#[test]
fn a_mark_outlives_the_fields_own_tidying() {
    let mut f = form();
    let (mark, buffer) = (f.password_mark, f.password_text);
    f.app.update(|| {
        effect(move || {
            if buffer.with(|b| b.text().contains('\n')) {
                buffer.update(EditBuffer::collapse_line_breaks);
            }
        });
    });
    let id = f.id(AutofillHint::Password);
    assert!(f.app.autofill(id, "a\nb"));
    assert_eq!(f.text(buffer), "a b");
    assert!(f.app.update(|| mark.get_untracked()));
}
