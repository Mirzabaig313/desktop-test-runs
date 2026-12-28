//! Autofill: what Android's `AutofillManager` is told, the fields it gets, and the fills that come
//! back.
//!
//! Nothing runs before a hinted field gets the focus. A fill is another program's input: the core
//! checks the id and the text, and a refusal logs nothing.

use framebind_core::{App, AutofillField, AutofillHint, AutofillId, InputConfig, InputKind};

use super::Host;
use crate::ime::{
    self, REQUEST_AUTOFILL_CANCEL, REQUEST_AUTOFILL_ENTER, REQUEST_AUTOFILL_EXIT, Request,
};

/// The most fields one `nativeAutofillFields` call hands over, in reading order. Kotlin's twin is
/// `HostAutofill.MAX_FIELDS`.
pub const MAX_AUTOFILL_FIELDS: usize = 32;
/// Numbers per field in `nativeAutofillFields`' array. Kotlin's twin is `HostAutofill.FIELD_INTS`.
pub const FIELD_INTS: usize = 8;
/// A field's slots, the box in view px. Kotlin's twins are `HostAutofill.FIELD_*`.
pub const FIELD_ID: usize = 0;
pub const FIELD_HINT: usize = 1;
pub const FIELD_INPUT_TYPE: usize = 2;
pub const FIELD_LEFT: usize = 3;
pub const FIELD_TOP: usize = 4;
pub const FIELD_WIDTH: usize = 5;
pub const FIELD_HEIGHT: usize = 6;
pub const FIELD_FOCUSED: usize = 7;
pub const MAX_FIELD_INTS: usize = FIELD_INTS * MAX_AUTOFILL_FIELDS;

/// The hint's place in Kotlin's `HostAutofill.HINTS`.
pub const fn hint_number(hint: AutofillHint) -> i32 {
    match hint {
        AutofillHint::Username => 0,
        AutofillHint::Password => 1,
        AutofillHint::NewPassword => 2,
        AutofillHint::OneTimeCode => 3,
        AutofillHint::Email => 4,
        AutofillHint::Name => 5,
        AutofillHint::GivenName => 6,
        AutofillHint::FamilyName => 7,
        AutofillHint::Phone => 8,
        AutofillHint::StreetAddress => 9,
        AutofillHint::City => 10,
        AutofillHint::PostalCode => 11,
        AutofillHint::Country => 12,
    }
}

#[derive(Clone, Copy)]
pub(super) struct Shown {
    /// Between `onStart` and `onStop`.
    pub started: bool,
    /// Between `onResume` and `onPause`.
    pub resumed: bool,
}

/// What Android was told, and what it has to be told next.
#[derive(Default)]
pub(super) struct Autofill {
    /// Whether to look at the fields at all. Set once a hinted field has had the focus, until
    /// Android was told that the form has gone.
    watching: bool,
    /// A field was entered since the last cancel.
    session: bool,
    entered: Option<Entered>,
    /// The last frame wanted another one, so things still move.
    pub moving: bool,
    /// Kept between calls for its allocation.
    fields: Vec<AutofillField>,
}

#[derive(Clone, Copy)]
struct Entered {
    id: AutofillId,
    /// The box Android was given, from which it hangs its menu.
    bounds: [f32; 4],
    /// The text's revision then, or when the field was last seen empty.
    revision: u64,
    /// Android shows suggestions: false from the first edit until the field is empty again.
    offers: bool,
}

/// The focused field that can be filled now.
#[derive(Clone, Copy)]
struct Current {
    id: AutofillId,
    bounds: [f32; 4],
    revision: u64,
    empty: bool,
}

impl Autofill {
    pub fn started(&mut self, config: &InputConfig) {
        self.watching |= config.autofill.is_some();
    }

    /// The next thing to tell Android. Called when the app has no request left.
    ///
    /// In the background nothing is told and the session stays open, as the password manager's own
    /// unlock screen covers the activity during a fill. Between start and resume Android ignores a
    /// field entered or left, so only the cancel is told then.
    pub fn next(&mut self, app: &mut App, shown: Shown) -> Option<Request> {
        if !self.watching || !shown.started {
            return None;
        }
        app.autofill_fields(&mut self.fields);
        if !shown.resumed {
            return self.cancel_if_gone();
        }
        let current = self.current(app);
        let told = self.tell(current);
        self.watching = self.session
            || current.is_some()
            || app.input_config().is_some_and(|c| c.autofill.is_some());
        told
    }

    #[cfg(test)]
    pub fn looked(&self) -> bool {
        self.fields.capacity() > 0
    }

    fn current(&self, app: &App) -> Option<Current> {
        let field = self.fields.iter().find(|field| field.focused)?;
        let (_, len_utf16) = app.ime_selection()?;
        Some(Current {
            id: field.id,
            bounds: field.bounds,
            revision: app.ime_revision()?,
            empty: len_utf16 == 0,
        })
    }

    /// One step from what Android was told towards `current`. Leaving one field for another takes
    /// two.
    fn tell(&mut self, current: Option<Current>) -> Option<Request> {
        let Some(now) = current else {
            return self.left_the_fields();
        };
        let Some(was) = self.entered.filter(|entered| entered.id == now.id) else {
            if let Some(id) = self.leave() {
                return Some(ime::autofill_request(REQUEST_AUTOFILL_EXIT, Some(id)));
            }
            return Some(self.enter(now));
        };
        if was.offers && now.revision != was.revision && !now.empty {
            self.entered = Some(Entered {
                offers: false,
                ..was
            });
            return Some(ime::autofill_request(REQUEST_AUTOFILL_EXIT, Some(now.id)));
        }
        if was.offers && now.bounds != was.bounds && !self.moving {
            // Left now and entered again by the next step: Android ignores a field entered twice,
            // and its menu would stay at the old place.
            self.entered = None;
            return Some(ime::autofill_request(REQUEST_AUTOFILL_EXIT, Some(now.id)));
        }
        if !was.offers && now.empty {
            return Some(self.enter(now));
        }
        if was.offers {
            self.entered = Some(Entered {
                revision: now.revision,
                ..was
            });
        }
        None
    }

    fn left_the_fields(&mut self) -> Option<Request> {
        if let Some(id) = self.leave() {
            return Some(ime::autofill_request(REQUEST_AUTOFILL_EXIT, Some(id)));
        }
        self.cancel_if_gone()
    }

    /// Cancels the session once no hinted field is left on the screen. This takes the suggestions
    /// away too.
    fn cancel_if_gone(&mut self) -> Option<Request> {
        if !self.session || !self.fields.is_empty() {
            return None;
        }
        self.session = false;
        self.entered = None;
        Some(ime::autofill_request(REQUEST_AUTOFILL_CANCEL, None))
    }

    /// Forgets the field last entered. Returns its id when Android still shows suggestions for it.
    fn leave(&mut self) -> Option<AutofillId> {
        self.entered.take().filter(|e| e.offers).map(|e| e.id)
    }

    fn enter(&mut self, now: Current) -> Request {
        self.session = true;
        self.entered = Some(Entered {
            id: now.id,
            bounds: now.bounds,
            revision: now.revision,
            offers: true,
        });
        ime::autofill_request(REQUEST_AUTOFILL_ENTER, Some(now.id))
    }
}

/// `field` as `nativeAutofillFields` hands it over, with nothing about its text. A revealed secret
/// has the masked input type too, as the service need not know that it is shown.
pub fn field_numbers(field: &AutofillField) -> [i32; FIELD_INTS] {
    // `as` saturates, and NaN becomes 0.
    let px = |v: f32| v.round() as i32;
    let [x, y, w, h] = field.bounds;
    let config = match field.config.kind {
        InputKind::Secret { .. } => field
            .config
            .with_kind(InputKind::Secret { revealed: false }),
        _ => field.config,
    };
    let mut numbers = [0; FIELD_INTS];
    numbers[FIELD_ID] = field.id.get();
    numbers[FIELD_HINT] = hint_number(field.hint);
    numbers[FIELD_INPUT_TYPE] = ime::editor_info(&config).0;
    numbers[FIELD_LEFT] = px(x);
    numbers[FIELD_TOP] = px(y);
    numbers[FIELD_WIDTH] = px(w);
    numbers[FIELD_HEIGHT] = px(h);
    numbers[FIELD_FOCUSED] = i32::from(field.focused);
    numbers
}

impl Host {
    /// Writes the fields that can be filled now to `out` and returns how many.
    pub fn autofill_fields(&mut self, out: &mut [i32]) -> usize {
        let fields = &mut self.autofill.fields;
        self.core.app_mut().autofill_fields(fields);
        let (places, _) = out.as_chunks_mut::<FIELD_INTS>();
        let mut written = 0;
        for (place, field) in places
            .iter_mut()
            .zip(fields.iter())
            .take(MAX_AUTOFILL_FIELDS)
        {
            *place = field_numbers(field);
            written += 1;
        }
        written
    }

    /// See [`HostCore::autofill`](framebind_host::host::HostCore::autofill).
    pub fn autofill(&mut self, id: i32, text: &[u16]) -> bool {
        self.core.autofill(id, text)
    }
}
