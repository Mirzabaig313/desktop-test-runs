//! The text argument of the widgets: a fixed text or a closure that follows signals.

use std::fmt;
use std::rc::Rc;

/// A text argument: a `&'static str`, a `String`, or a closure that follows the signals it
/// reads.
///
/// A widget that takes text takes `impl Into<TextValue>`, so each of these works:
///
/// ```
/// use framebind_widgets::TextValue;
///
/// let fixed: TextValue = "Save".into();
/// let owned: TextValue = String::from("Saved").into();
/// let followed: TextValue = (|| "Saved".to_owned()).into();
/// # let _ = (fixed, owned, followed);
/// ```
///
/// A closure whose return type is left to inference converts too: the closure conversion is
/// the only one that fits, so its return type is `String`.
///
/// ```
/// use framebind_widgets::TextValue;
///
/// let _: TextValue = (|| "x".into()).into();
/// ```
///
/// A borrowed text that is not `'static` (a `&str` from a local, a `&String`) does not
/// convert: pass `s.to_owned()` or `s.clone()`.
///
/// For labels, not secrets: a `TextValue` is not wiped when it is dropped, and the text it
/// gives reaches the accessibility tree. A secret goes in a text field whose
/// [`InputKind`](framebind_core::InputKind) holds a secret ([`secret_field`](crate::secret_field)).
///
/// Cost: a `&'static str` is stored as it is given, not copied; a `String` is copied once,
/// when it is converted, into a shared `Rc<str>`. A widget turns a fixed text into one reader closure
/// (a closure value is used as it is), and each run of a text binding makes one `String`, as
/// the element's text owns its content. A fixed text reads no signal, so its binding runs
/// once, at the build; a closure's binding runs again only when a signal it read changes,
/// never per frame.
///
/// `Debug` shows the kind and, for a fixed text, its length: never the text.
#[derive(Clone)]
pub struct TextValue(Inner);

#[derive(Clone)]
enum Inner {
    Static(&'static str),
    Owned(Rc<str>),
    Dynamic(Rc<dyn Fn() -> String>),
}

impl From<&'static str> for TextValue {
    fn from(s: &'static str) -> Self {
        TextValue(Inner::Static(s))
    }
}

impl From<String> for TextValue {
    fn from(s: String) -> Self {
        TextValue(Inner::Owned(Rc::from(s)))
    }
}

impl<F: Fn() -> String + 'static> From<F> for TextValue {
    fn from(f: F) -> Self {
        TextValue(Inner::Dynamic(Rc::new(f)))
    }
}

impl TextValue {
    /// The current text. For the closure form it calls the closure, so inside a binding it
    /// follows the signals the closure reads.
    ///
    /// For labels, not secrets: the `String` it returns is not wiped when it is dropped.
    pub fn get(&self) -> String {
        match &self.0 {
            Inner::Static(s) => (*s).to_owned(),
            Inner::Owned(s) => String::from(&**s),
            Inner::Dynamic(f) => f(),
        }
    }

    /// A closure that reads the text, for a widget that hands the text on to a binding (an
    /// accessibility label, a text element); a closure value is handed on as it is.
    ///
    /// For labels, not secrets: neither the closure nor the text it gives is wiped.
    pub fn into_reader(self) -> Rc<dyn Fn() -> String> {
        match self.0 {
            Inner::Static(s) => Rc::new(move || s.to_owned()),
            Inner::Owned(s) => Rc::new(move || String::from(&*s)),
            Inner::Dynamic(f) => f,
        }
    }
}

impl fmt::Debug for TextValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Lengths only: the text may be the user's (rule 7).
        match &self.0 {
            Inner::Static(s) => f
                .debug_struct("TextValue::Static")
                .field("len", &s.len())
                .finish(),
            Inner::Owned(s) => f
                .debug_struct("TextValue::Owned")
                .field("len", &s.len())
                .finish(),
            Inner::Dynamic(_) => f.write_str("TextValue::Closure"),
        }
    }
}
