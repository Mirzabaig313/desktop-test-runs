use std::fmt;
use std::rc::Rc;

/// A text argument: a `&'static str`, a `String`, or a closure that follows the signals it reads.
/// Widgets take `impl Into<TextValue>`.
///
/// ```
/// use framebind_widgets::TextValue;
///
/// let fixed: TextValue = "Save".into();
/// let owned: TextValue = String::from("Saved").into();
/// let followed: TextValue = (|| "Saved".to_owned()).into();
/// # let _ = (fixed, owned, followed);
/// ```
/// The closure's return type can be left to inference:
///
/// ```
/// use framebind_widgets::TextValue;
///
/// let _: TextValue = (|| "x".into()).into();
/// ```
///
/// A borrowed text that is not `'static` does not convert: pass `s.to_owned()`.
///
/// For labels, not for secrets. The text is not wiped on drop, and it reaches the accessibility
/// tree. A secret belongs in a [`secret_field`](crate::secret_field). `Debug` prints only the kind
/// and the length.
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
    /// The current text. Inside a binding it follows the signals that a closure reads.
    ///
    /// The returned `String` is not wiped on drop.
    pub fn get(&self) -> String {
        match &self.0 {
            Inner::Static(s) => (*s).to_owned(),
            Inner::Owned(s) => String::from(&**s),
            Inner::Dynamic(f) => f(),
        }
    }

    /// A closure that reads the text, for a binding. Neither the closure nor the text it returns is
    /// wiped on drop.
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
        // Lengths only, as the text may be the user's.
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
